// The Win32 side of idi.platform. It only carries data: keys, reports and lookups go out as records and plain
// buffers, and every decision is made in Blood (windows_engine.blood, windows_touch.blood).
//
// Threads: "input" owns the Raw Input window and the keyboard hook, "shell" owns the tray icon and the session-end
// window, and each hidden touch channel has a reader. They all put records into one queue, which the Blood input
// thread drains. Text crosses the boundary as UTF-8; functions that fill a buffer return the length, or -1.

#ifndef UNICODE
#define UNICODE
#endif
#ifndef _UNICODE
#define _UNICODE
#endif
#ifndef COBJMACROS
#define COBJMACROS
#endif
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef _WIN32_WINNT
#define _WIN32_WINNT 0x0A00
#endif

#include <windows.h>
#include <windowsx.h>
#include <shellapi.h>
#include <objbase.h>
#include <hidsdi.h>
#include <hidpi.h>
#include <cfgmgr32.h>
#include <mmdeviceapi.h>
#include <endpointvolume.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifdef __MINGW32__ // its headers miss this one
CMAPI CONFIGRET WINAPI CM_Get_Device_Interface_PropertyW(LPCWSTR, const DEVPROPKEY *, DEVPROPTYPE *, PBYTE, PULONG, ULONG);
#endif

// "RING": marks the input this app sends, so its own hook lets it pass.
#define SIGNATURE ((ULONG_PTR)0x52494E47)
#define DIRECT_BASE (1ull << 63)
#define QUEUE_LIMIT (1u << 20)
#define RECORD_LIMIT (32u << 10)
#define MAX_USAGES 512
// The hook lets keys pass when nobody has drained the queue for this long, so a stuck app never eats a key.
#define STALL_MS 1000

enum { REC_KEY = 1, REC_MOUSE, REC_HID, REC_HOOK, REC_ARRIVED, REC_REMOVED, REC_OPENED, REC_SHELL };
enum { SHELL_SHOW = 1, SHELL_MAPPINGS, SHELL_QUIT, SHELL_SESSION_ENDING, SHELL_SESSION_KEPT };

typedef struct {
    uint32_t kind;
    uint32_t a;
    uint64_t device;
    int32_t b, c, d;
    uint32_t len;
} Record;

// ------------------------------------------------------------------------------------------------ text

static wchar_t *wide(const uint8_t *text, size_t len) {
    int n = len ? MultiByteToWideChar(CP_UTF8, 0, (const char *)text, (int)len, NULL, 0) : 0;
    wchar_t *out = calloc((size_t)n + 1, sizeof *out);
    if (out && n) MultiByteToWideChar(CP_UTF8, 0, (const char *)text, (int)len, out, n);
    return out;
}

static int32_t utf8(const wchar_t *text, uint8_t *out, size_t cap) {
    int chars = (int)wcslen(text);
    if (!chars) return 0;
    int n = WideCharToMultiByte(CP_UTF8, 0, text, chars, NULL, 0, NULL, NULL);
    if (n <= 0 || (size_t)n > cap) return -1;
    return WideCharToMultiByte(CP_UTF8, 0, text, chars, (char *)out, n, NULL, NULL);
}

// Appends to a text buffer; a line that doesn't fit is left out whole by the caller's `mark`.
typedef struct {
    uint8_t *out;
    size_t cap, len;
    BOOL full;
} Text;

static void put_ascii(Text *t, const char *s) {
    size_t n = strlen(s);
    if (t->full || t->len + n > t->cap) {
        t->full = TRUE;
        return;
    }
    memcpy(t->out + t->len, s, n);
    t->len += n;
}

// Tabs and line breaks separate fields, so they can't be part of one.
static void put_wide(Text *t, const wchar_t *s) {
    if (t->full) return;
    int32_t n = utf8(s, t->out + t->len, t->cap - t->len);
    if (n < 0) {
        t->full = TRUE;
        return;
    }
    for (int32_t i = 0; i < n; i++)
        if (t->out[t->len + i] < ' ') t->out[t->len + i] = ' ';
    t->len += n;
}

static void put_guid(Text *t, const GUID *g) {
    char s[40];
    snprintf(s, sizeof s, "%08lx-%04x-%04x-%02x%02x-%02x%02x%02x%02x%02x%02x", (unsigned long)g->Data1, g->Data2, g->Data3,
             g->Data4[0], g->Data4[1], g->Data4[2], g->Data4[3], g->Data4[4], g->Data4[5], g->Data4[6], g->Data4[7]);
    put_ascii(t, s);
}

// ------------------------------------------------------------------------------------------------ queue

static SRWLOCK queue_lock = SRWLOCK_INIT;
static uint8_t *queue;
static size_t queue_len, queue_cap;
static HANDLE queue_ready;
static volatile LONG64 last_drain;

static BOOL push(uint32_t kind, uint64_t device, uint32_t a, int32_t b, int32_t c, int32_t d, const void *data, uint32_t len) {
    if (len > RECORD_LIMIT) return FALSE;
    Record r = {kind, a, device, b, c, d, len};
    size_t padded = ((size_t)len + 7) & ~(size_t)7;
    size_t need = sizeof r + padded;
    BOOL ok = FALSE;
    AcquireSRWLockExclusive(&queue_lock);
    if (queue_len + need <= QUEUE_LIMIT) {
        if (queue_len + need > queue_cap) {
            size_t cap = queue_cap ? queue_cap * 2 : 4096;
            while (cap < queue_len + need) cap *= 2;
            uint8_t *grown = realloc(queue, cap);
            if (grown) {
                queue = grown;
                queue_cap = cap;
            }
        }
        if (queue_len + need <= queue_cap) {
            memcpy(queue + queue_len, &r, sizeof r);
            if (padded) {
                memset(queue + queue_len + sizeof r, 0, padded);
                memcpy(queue + queue_len + sizeof r, data, len);
            }
            queue_len += need;
            ok = TRUE;
        }
    }
    ReleaseSRWLockExclusive(&queue_lock);
    if (ok) SetEvent(queue_ready);
    return ok;
}

// Moves whole records into `out` and returns their length.
int32_t idi_drain(uint8_t *out, size_t cap) {
    InterlockedExchange64(&last_drain, (LONG64)GetTickCount64());
    size_t n = 0;
    AcquireSRWLockExclusive(&queue_lock);
    while (n + sizeof(Record) <= queue_len) {
        Record r;
        memcpy(&r, queue + n, sizeof r);
        size_t size = sizeof r + (((size_t)r.len + 7) & ~(size_t)7);
        if (n + size > cap) break;
        n += size;
    }
    if (n) {
        memcpy(out, queue, n);
        memmove(queue, queue + n, queue_len - n);
        queue_len -= n;
    }
    ReleaseSRWLockExclusive(&queue_lock);
    return (int32_t)n;
}

// Sleeps until there are records or the time is over.
void idi_wait(int32_t timeout_ms) {
    AcquireSRWLockShared(&queue_lock);
    BOOL waiting = queue_len > 0;
    ReleaseSRWLockShared(&queue_lock);
    if (!waiting) WaitForSingleObject(queue_ready, timeout_ms < 0 ? 0 : (DWORD)timeout_ms);
}

// ------------------------------------------------------------------------------------------------ input thread

static const struct {
    USHORT page, usage;
} subscriptions[] = {
    {0x01, 0x02}, // mouse
    {0x01, 0x06}, // keyboard
    {0x01, 0x04}, // joystick
    {0x01, 0x05}, // gamepad
    {0x01, 0x80}, // system control
    {0x0B, 0x00}, // telephony, the whole page
    {0x0C, 0x00}, // consumer and media keys, the whole page
    {0x0D, 0x00}, // digitizers, the whole page
};
#define SUBSCRIPTIONS (sizeof subscriptions / sizeof subscriptions[0])

static HANDLE input_thread, shell_thread;
static HWND input_window, shell_window;
static HANDLE input_started, shell_started;
static HHOOK hook;
static uint32_t start_problems;
static volatile LONG candidates[8];
static BOOL passed_down[256];

static uint32_t register_input(HWND window) {
    uint32_t refused = 0;
    for (size_t i = 0; i < SUBSCRIPTIONS; i++) {
        DWORD flags = RIDEV_INPUTSINK | RIDEV_DEVNOTIFY | (subscriptions[i].usage ? 0 : RIDEV_PAGEONLY);
        RAWINPUTDEVICE d = {subscriptions[i].page, subscriptions[i].usage, flags, window};
        if (!RegisterRawInputDevices(&d, 1, sizeof d)) refused |= 1u << i;
    }
    return refused;
}

static void unregister_input(void) {
    for (size_t i = 0; i < SUBSCRIPTIONS; i++) {
        DWORD flags = RIDEV_REMOVE | (subscriptions[i].usage ? 0 : RIDEV_PAGEONLY);
        RAWINPUTDEVICE d = {subscriptions[i].page, subscriptions[i].usage, flags, NULL};
        RegisterRawInputDevices(&d, 1, sizeof d);
    }
}

// Registrations belong to the process: another library in it can replace them.
static void keep_registered(HWND window) {
    RAWINPUTDEVICE list[64];
    UINT count = 64;
    UINT n = GetRegisteredRawInputDevices(list, &count, sizeof list[0]);
    if (n == (UINT)-1) n = 0;
    for (size_t i = 0; i < SUBSCRIPTIONS; i++) {
        BOOL found = FALSE;
        for (UINT k = 0; k < n; k++)
            if (list[k].usUsagePage == subscriptions[i].page && list[k].hwndTarget == window &&
                (!subscriptions[i].usage || list[k].usUsage == subscriptions[i].usage))
                found = TRUE;
        if (!found) {
            register_input(window);
            return;
        }
    }
}

static void on_raw_input(HRAWINPUT handle) {
    static uint64_t *buffer;
    static UINT cap;
    UINT size = 0;
    GetRawInputData(handle, RID_INPUT, NULL, &size, sizeof(RAWINPUTHEADER));
    if (!size) return;
    if (size > cap) {
        UINT want = (size + 1024) & ~(UINT)7;
        uint64_t *grown = realloc(buffer, want);
        if (!grown) return;
        buffer = grown;
        cap = want;
    }
    UINT got = GetRawInputData(handle, RID_INPUT, buffer, &size, sizeof(RAWINPUTHEADER));
    if (got == (UINT)-1 || got < sizeof(RAWINPUTHEADER)) return;
    const RAWINPUT *raw = (const RAWINPUT *)buffer;
    uint64_t device = (uint64_t)(uintptr_t)raw->header.hDevice;
    if (raw->header.dwType == RIM_TYPEKEYBOARD) {
        const RAWKEYBOARD *k = &raw->data.keyboard;
        push(REC_KEY, device, k->MakeCode, k->Flags, k->VKey, 0, NULL, 0);
    } else if (raw->header.dwType == RIM_TYPEMOUSE) {
        const RAWMOUSE *m = &raw->data.mouse;
        push(REC_MOUSE, device, m->usFlags | (uint32_t)m->usButtonFlags << 16, (SHORT)m->usButtonData, m->lLastX, m->lLastY, NULL, 0);
    } else if (raw->header.dwType == RIM_TYPEHID) {
        const RAWHID *h = &raw->data.hid;
        size_t start = (size_t)((const uint8_t *)h->bRawData - (const uint8_t *)raw);
        uint64_t len = (uint64_t)h->dwSizeHid * h->dwCount;
        if (start + len > got) len = got > start ? got - start : 0;
        if (len <= RECORD_LIMIT) push(REC_HID, device, h->dwSizeHid, (int32_t)h->dwCount, 0, 0, h->bRawData, (uint32_t)len);
    }
}

static LRESULT CALLBACK hook_proc(int code, WPARAM wparam, LPARAM lparam) {
    if (code == HC_ACTION) {
        const KBDLLHOOKSTRUCT *k = (const KBDLLHOOKSTRUCT *)lparam;
        BOOL down = !(k->flags & LLKHF_UP);
        if (k->dwExtraInfo != SIGNATURE && k->vkCode < 256) {
            BOOL held_back = candidates[k->vkCode / 32] >> (k->vkCode % 32) & 1;
            if (GetTickCount64() - (ULONGLONG)last_drain > STALL_MS) held_back = FALSE;
            // The release of a key the system saw go down must reach the system too.
            if (!down && passed_down[k->vkCode]) held_back = FALSE;
            int32_t flags = (down ? 1 : 0) | (k->flags & LLKHF_EXTENDED ? 2 : 0);
            if (held_back && push(REC_HOOK, 0, k->vkCode, (int32_t)k->scanCode, flags, 0, NULL, 0)) return 1;
            passed_down[k->vkCode] = down;
        }
    }
    return CallNextHookEx(NULL, code, wparam, lparam);
}

static LRESULT CALLBACK input_proc(HWND window, UINT msg, WPARAM wparam, LPARAM lparam) {
    switch (msg) {
    case WM_INPUT:
        on_raw_input((HRAWINPUT)lparam);
        break; // DefWindowProc frees the input
    case WM_INPUT_DEVICE_CHANGE:
        push(wparam == GIDC_ARRIVAL ? REC_ARRIVED : REC_REMOVED, (uint64_t)(uintptr_t)lparam, 0, 0, 0, 0, NULL, 0);
        return 0;
    case WM_TIMER:
        keep_registered(window);
        return 0;
    case WM_CLOSE:
        DestroyWindow(window);
        return 0;
    case WM_DESTROY:
        PostQuitMessage(0);
        return 0;
    }
    return DefWindowProcW(window, msg, wparam, lparam);
}

static HWND make_window(const wchar_t *class_name, WNDPROC proc, HWND parent) {
    WNDCLASSEXW c = {.cbSize = sizeof c, .lpfnWndProc = proc, .hInstance = GetModuleHandleW(NULL), .lpszClassName = class_name};
    RegisterClassExW(&c);
    return CreateWindowExW(parent ? 0 : WS_EX_TOOLWINDOW, class_name, L"Input Device Interceptor", parent ? WS_OVERLAPPED : WS_POPUP, 0,
                           0, 0, 0, parent, NULL, c.hInstance, NULL);
}

static void pump(void) {
    MSG msg;
    while (GetMessageW(&msg, NULL, 0, 0) > 0) {
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
}

static DWORD WINAPI run_input(LPVOID unused) {
    (void)unused;
    HWND window = make_window(L"InputDeviceInterceptor.Input", input_proc, HWND_MESSAGE);
    if (!window) {
        start_problems |= 1;
        SetEvent(input_started);
        return 1;
    }
    SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
    start_problems |= register_input(window) << 8;
    SetTimer(window, 1, 500, NULL);
    hook = SetWindowsHookExW(WH_KEYBOARD_LL, hook_proc, GetModuleHandleW(NULL), 0);
    if (!hook) start_problems |= 2;
    input_window = window;
    SetEvent(input_started);
    pump();
    if (hook) UnhookWindowsHookEx(hook);
    hook = NULL;
    unregister_input();
    return 0;
}

// ------------------------------------------------------------------------------------------------ shell thread

#define WM_TRAY (WM_APP + 1)
#define TIMER_TRAY 1
#define SESSION_WAIT_MS 30000

static UINT taskbar_created;
static volatile LONG mappings_on = 1;
static HANDLE session_done;
static BOOL session_asked;

static void add_tray(HWND window) {
    NOTIFYICONDATAW n = {.cbSize = sizeof n, .hWnd = window, .uID = 1};
    n.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
    n.uCallbackMessage = WM_TRAY;
    wchar_t exe[MAX_PATH * 2];
    HICON icon = NULL;
    if (GetModuleFileNameW(NULL, exe, MAX_PATH * 2)) ExtractIconExW(exe, 0, NULL, &icon, 1);
    n.hIcon = icon ? icon : LoadIconW(NULL, (LPCWSTR)IDI_APPLICATION);
    lstrcpynW(n.szTip, L"Input Device Interceptor", ARRAYSIZE(n.szTip));
    if (Shell_NotifyIconW(NIM_ADD, &n)) {
        n.uVersion = NOTIFYICON_VERSION_4;
        Shell_NotifyIconW(NIM_SETVERSION, &n);
        KillTimer(window, TIMER_TRAY);
    } else {
        SetTimer(window, TIMER_TRAY, 3000, NULL); // the taskbar isn't there yet
    }
    if (icon) DestroyIcon(icon);
}

static void show_menu(HWND window, int x, int y) {
    HMENU menu = CreatePopupMenu();
    if (!menu) return;
    AppendMenuW(menu, MF_STRING, SHELL_SHOW, L"Open");
    AppendMenuW(menu, MF_STRING | (mappings_on ? MF_CHECKED : 0), SHELL_MAPPINGS, L"Mappings");
    AppendMenuW(menu, MF_SEPARATOR, 0, NULL);
    AppendMenuW(menu, MF_STRING, SHELL_QUIT, L"Quit");
    SetMenuDefaultItem(menu, SHELL_SHOW, FALSE);
    SetForegroundWindow(window); // else the menu stays open when the user clicks elsewhere
    int chosen = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY, x, y, 0, window, NULL);
    PostMessageW(window, WM_NULL, 0, 0);
    DestroyMenu(menu);
    if (chosen) push(REC_SHELL, 0, (uint32_t)chosen, 0, 0, 0, NULL, 0);
}

// Has touch given back before Windows signs the user out.
static void ask_session_end(HWND window) {
    ResetEvent(session_done);
    BOOL blocked = ShutdownBlockReasonCreate(window, L"Restoring touch input\u2026");
    if (push(REC_SHELL, 0, SHELL_SESSION_ENDING, 0, 0, 0, NULL, 0)) WaitForSingleObject(session_done, SESSION_WAIT_MS);
    if (blocked) ShutdownBlockReasonDestroy(window);
    session_asked = TRUE;
}

static LRESULT CALLBACK shell_proc(HWND window, UINT msg, WPARAM wparam, LPARAM lparam) {
    switch (msg) {
    case WM_TRAY:
        if (LOWORD(lparam) == NIN_SELECT || LOWORD(lparam) == NIN_KEYSELECT) push(REC_SHELL, 0, SHELL_SHOW, 0, 0, 0, NULL, 0);
        if (LOWORD(lparam) == WM_CONTEXTMENU) show_menu(window, GET_X_LPARAM(wparam), GET_Y_LPARAM(wparam));
        return 0;
    case WM_TIMER:
        add_tray(window);
        return 0;
    case WM_QUERYENDSESSION:
        ask_session_end(window);
        return TRUE; // never stops the sign-out
    case WM_ENDSESSION:
        if (wparam && !session_asked) ask_session_end(window);
        if (!wparam && session_asked) push(REC_SHELL, 0, SHELL_SESSION_KEPT, 0, 0, 0, NULL, 0);
        session_asked = FALSE;
        return 0;
    case WM_CLOSE:
        DestroyWindow(window);
        return 0;
    case WM_DESTROY: {
        NOTIFYICONDATAW n = {.cbSize = sizeof n, .hWnd = window, .uID = 1};
        Shell_NotifyIconW(NIM_DELETE, &n);
        PostQuitMessage(0);
        return 0;
    }
    }
    if (msg == taskbar_created && taskbar_created) add_tray(window);
    return DefWindowProcW(window, msg, wparam, lparam);
}

static DWORD WINAPI run_shell(LPVOID unused) {
    (void)unused;
    taskbar_created = RegisterWindowMessageW(L"TaskbarCreated");
    HWND window = make_window(L"InputDeviceInterceptor.Shell", shell_proc, NULL);
    if (!window) {
        start_problems |= 4;
        SetEvent(shell_started);
        return 1;
    }
    shell_window = window;
    SetEvent(shell_started);
    add_tray(window);
    pump();
    return 0;
}

void idi_tray_mappings(int32_t on) { InterlockedExchange(&mappings_on, on ? 1 : 0); }

void idi_session_done(void) {
    if (session_done) SetEvent(session_done);
}

// Starts the threads. The answer has bit 0 for no input window, 1 for no hook, 2 for no shell window, and from bit 8
// on one bit per refused subscription.
int32_t idi_start(void) {
    queue_ready = CreateEventW(NULL, FALSE, FALSE, NULL);
    session_done = CreateEventW(NULL, TRUE, FALSE, NULL);
    input_started = CreateEventW(NULL, TRUE, FALSE, NULL);
    shell_started = CreateEventW(NULL, TRUE, FALSE, NULL);
    last_drain = (LONG64)GetTickCount64();
    start_problems = 0;
    input_thread = CreateThread(NULL, 0, run_input, NULL, 0, NULL);
    if (input_thread) WaitForSingleObject(input_started, INFINITE);
    else start_problems |= 1;
    shell_thread = CreateThread(NULL, 0, run_shell, NULL, 0, NULL);
    if (shell_thread) WaitForSingleObject(shell_started, INFINITE);
    else start_problems |= 4;
    return (int32_t)start_problems;
}

static void end_thread(HANDLE *thread, HWND *window) {
    if (!*thread) return;
    if (*window) PostMessageW(*window, WM_CLOSE, 0, 0);
    WaitForSingleObject(*thread, 5000);
    CloseHandle(*thread);
    *thread = NULL;
    *window = NULL;
}

// Removes the hook, the registrations and the tray icon. Records already queued can still be drained.
void idi_stop(void) {
    idi_session_done();
    end_thread(&input_thread, &input_window);
    end_thread(&shell_thread, &shell_window);
}

// Which virtual keys the hook holds back: 256 bits.
void idi_set_candidates(const uint8_t *bits, size_t len) {
    for (size_t i = 0; i < 8; i++) {
        uint32_t word = 0;
        for (size_t b = 0; b < 4; b++)
            if (i * 4 + b < len) word |= (uint32_t)bits[i * 4 + b] << (8 * b);
        InterlockedExchange(&candidates[i], (LONG)word);
    }
}

// ------------------------------------------------------------------------------------------------ sending

// Keys as pairs: vk | up << 16 | extended << 17 | has_scan << 18, then the scan code.
int32_t idi_send_keys(const uint32_t *keys, size_t len) {
    INPUT in[32];
    UINT n = 0;
    for (size_t i = 0; i + 1 < len && n < 32; i += 2, n++) {
        uint32_t k = keys[i];
        WORD vk = (WORD)k;
        in[n] = (INPUT){.type = INPUT_KEYBOARD};
        in[n].ki.wVk = vk;
        in[n].ki.wScan = k & 1u << 18 ? (WORD)keys[i + 1] : (WORD)MapVirtualKeyW(vk, MAPVK_VK_TO_VSC);
        in[n].ki.dwFlags = (k & 1u << 16 ? KEYEVENTF_KEYUP : 0) | (k & 1u << 17 ? KEYEVENTF_EXTENDEDKEY : 0);
        in[n].ki.dwExtraInfo = SIGNATURE;
    }
    return SendInput(n, in, sizeof in[0]) == n;
}

int32_t idi_send_wheel(int32_t units) {
    INPUT in = {.type = INPUT_MOUSE};
    in.mi.mouseData = (DWORD)units;
    in.mi.dwFlags = MOUSEEVENTF_WHEEL;
    in.mi.dwExtraInfo = SIGNATURE;
    return SendInput(1, &in, sizeof in) == 1;
}

// ------------------------------------------------------------------------------------------------ devices

int32_t idi_devices(uint64_t *out, size_t cap) {
    RAWINPUTDEVICELIST list[512];
    UINT count = 512;
    UINT n = GetRawInputDeviceList(list, &count, sizeof list[0]);
    if (n == (UINT)-1) return -1;
    if (n > cap) n = (UINT)cap;
    for (UINT i = 0; i < n; i++) out[i] = (uint64_t)(uintptr_t)list[i].hDevice;
    return (int32_t)n;
}

// Type (0 mouse, 1 keyboard, 2 HID), vendor, product, usage page, usage.
int32_t idi_device_info(uint64_t device, uint32_t *out, size_t cap) {
    RID_DEVICE_INFO info = {.cbSize = sizeof info};
    UINT size = sizeof info;
    UINT n = GetRawInputDeviceInfoW((HANDLE)(uintptr_t)device, RIDI_DEVICEINFO, &info, &size);
    if (n == 0 || n == (UINT)-1 || cap < 5) return -1;
    memset(out, 0, 5 * sizeof *out);
    out[0] = info.dwType;
    if (info.dwType == RIM_TYPEHID) {
        out[1] = info.hid.dwVendorId;
        out[2] = info.hid.dwProductId;
        out[3] = info.hid.usUsagePage;
        out[4] = info.hid.usUsage;
    }
    return 5;
}

int32_t idi_device_path(uint64_t device, uint8_t *out, size_t cap) {
    wchar_t path[1024];
    UINT chars = 1024;
    UINT n = GetRawInputDeviceInfoW((HANDLE)(uintptr_t)device, RIDI_DEVICENAME, path, &chars);
    if (n == 0 || n == (UINT)-1) return -1;
    path[1023] = 0;
    return utf8(path, out, cap);
}

// The product (0) or manufacturer (1) string of a HID interface.
int32_t idi_hid_string(const uint8_t *path, size_t path_len, int32_t which, uint8_t *out, size_t cap) {
    wchar_t *name = wide(path, path_len);
    if (!name) return -1;
    HANDLE file = CreateFileW(name, 0, FILE_SHARE_READ | FILE_SHARE_WRITE, NULL, OPEN_EXISTING, 0, NULL);
    free(name);
    if (file == INVALID_HANDLE_VALUE) return -1;
    wchar_t text[256] = {0};
    BOOLEAN ok = which ? HidD_GetManufacturerString(file, text, sizeof text) : HidD_GetProductString(file, text, sizeof text);
    CloseHandle(file);
    text[255] = 0;
    return ok ? utf8(text, out, cap) : -1;
}

// Report descriptors by device: read once from Raw Input, or by a reader of a hidden channel.
typedef struct Parsed {
    struct Parsed *next;
    uint64_t device;
    PHIDP_PREPARSED_DATA data;
    BOOL from_hid; // freed with HidD_FreePreparsedData
} Parsed;

static SRWLOCK parsed_lock = SRWLOCK_INIT;
static Parsed *parsed_list;

static PHIDP_PREPARSED_DATA parsed_of(uint64_t device) {
    for (Parsed *p = parsed_list; p; p = p->next)
        if (p->device == device) return p->data;
    return NULL;
}

// Keeps `data`, or frees it when the device already has some: it is the same descriptor.
static void add_parsed(uint64_t device, PHIDP_PREPARSED_DATA data, BOOL from_hid) {
    Parsed *p = malloc(sizeof *p);
    AcquireSRWLockExclusive(&parsed_lock);
    if (p && !parsed_of(device)) {
        *p = (Parsed){parsed_list, device, data, from_hid};
        parsed_list = p;
        p = NULL;
        data = NULL;
    }
    ReleaseSRWLockExclusive(&parsed_lock);
    free(p);
    if (data && from_hid) HidD_FreePreparsedData(data);
    if (data && !from_hid) free(data);
}

void idi_device_forget(uint64_t device) {
    AcquireSRWLockExclusive(&parsed_lock);
    for (Parsed **at = &parsed_list; *at; at = &(*at)->next) {
        Parsed *p = *at;
        if (p->device != device) continue;
        *at = p->next;
        if (p->from_hid) HidD_FreePreparsedData(p->data);
        else free(p->data);
        free(p);
        break;
    }
    ReleaseSRWLockExclusive(&parsed_lock);
}

#define CAP_FIELDS 10

// Usage page, usage, most buttons at once, number of values; then for each value: report id, page, link collection,
// first and last usage, logical minimum and maximum, bits, count, absolute.
int32_t idi_hid_layout(uint64_t device, int32_t *out, size_t cap) {
    AcquireSRWLockShared(&parsed_lock);
    BOOL known = parsed_of(device) != NULL;
    ReleaseSRWLockShared(&parsed_lock);
    if (!known && !(device & DIRECT_BASE)) {
        UINT size = 0;
        GetRawInputDeviceInfoW((HANDLE)(uintptr_t)device, RIDI_PREPARSEDDATA, NULL, &size);
        if (!size || size > 1u << 20) return -1;
        void *data = malloc(size);
        if (!data) return -1;
        UINT n = GetRawInputDeviceInfoW((HANDLE)(uintptr_t)device, RIDI_PREPARSEDDATA, data, &size);
        if (n == 0 || n == (UINT)-1) {
            free(data);
            return -1;
        }
        add_parsed(device, data, FALSE);
    }
    int32_t len = -1;
    HIDP_VALUE_CAPS *values = NULL;
    AcquireSRWLockShared(&parsed_lock);
    PHIDP_PREPARSED_DATA data = parsed_of(device);
    HIDP_CAPS caps;
    if (data && cap >= 4 && HidP_GetCaps(data, &caps) == HIDP_STATUS_SUCCESS) {
        USHORT n = caps.NumberInputValueCaps;
        if (n) values = calloc(n, sizeof *values);
        if (!values || HidP_GetValueCaps(HidP_Input, values, &n, data) != HIDP_STATUS_SUCCESS) n = 0;
        if (n > (cap - 4) / CAP_FIELDS) n = (USHORT)((cap - 4) / CAP_FIELDS);
        ULONG usages = HidP_MaxUsageListLength(HidP_Input, 0, data);
        out[0] = caps.UsagePage;
        out[1] = caps.Usage;
        out[2] = (int32_t)(usages > MAX_USAGES ? MAX_USAGES : usages);
        out[3] = n;
        len = 4;
        for (USHORT i = 0; i < n; i++) {
            const HIDP_VALUE_CAPS *v = &values[i];
            out[len++] = v->ReportID;
            out[len++] = v->UsagePage;
            out[len++] = v->LinkCollection;
            out[len++] = v->IsRange ? v->Range.UsageMin : v->NotRange.Usage;
            out[len++] = v->IsRange ? v->Range.UsageMax : v->NotRange.Usage;
            out[len++] = v->LogicalMin;
            out[len++] = v->LogicalMax;
            out[len++] = v->BitSize;
            out[len++] = v->ReportCount;
            out[len++] = v->IsAbsolute ? 1 : 0;
        }
    }
    ReleaseSRWLockShared(&parsed_lock);
    free(values);
    return len;
}

// The pressed buttons as page << 16 | usage.
int32_t idi_hid_usages(uint64_t device, const uint8_t *report, size_t len, uint32_t max, uint32_t *out, size_t cap) {
    if (!len) return -1;
    USAGE_AND_PAGE list[MAX_USAGES];
    ULONG n = max < 1 ? 1 : max > MAX_USAGES ? MAX_USAGES : max;
    int32_t count = -1;
    AcquireSRWLockShared(&parsed_lock);
    PHIDP_PREPARSED_DATA data = parsed_of(device);
    if (data && HidP_GetUsagesEx(HidP_Input, 0, list, &n, data, (PCHAR)report, (ULONG)len) == HIDP_STATUS_SUCCESS) {
        count = (int32_t)(n > cap ? cap : n);
        for (int32_t i = 0; i < count; i++) out[i] = (uint32_t)list[i].UsagePage << 16 | list[i].Usage;
    }
    ReleaseSRWLockShared(&parsed_lock);
    return count;
}

int32_t idi_hid_value(uint64_t device, uint32_t page, uint32_t link, uint32_t usage, const uint8_t *report, size_t len, uint32_t *out) {
    if (!len) return 0;
    ULONG value = 0;
    BOOL ok = FALSE;
    AcquireSRWLockShared(&parsed_lock);
    PHIDP_PREPARSED_DATA data = parsed_of(device);
    if (data)
        ok = HidP_GetUsageValue(HidP_Input, (USAGE)page, (USHORT)link, (USAGE)usage, &value, data, (PCHAR)report, (ULONG)len) ==
             HIDP_STATUS_SUCCESS;
    ReleaseSRWLockShared(&parsed_lock);
    *out = value;
    return ok;
}

// ------------------------------------------------------------------------------------------------ hidden channels

enum { READER_STARTING, READER_READING, READER_NO_DESCRIPTOR, READER_CANT_OPEN, READER_FAILED };
#define READER_RETRY_MS 5000

typedef struct Reader {
    struct Reader *next;
    uint64_t id;
    wchar_t *path;
    HANDLE thread, cancel;
    volatile LONG64 status; // state << 32 | error
} Reader;

static SRWLOCK reader_lock = SRWLOCK_INIT;
static Reader *readers;
static uint64_t next_reader = 1;

static void set_status(Reader *r, uint32_t state, DWORD error) {
    InterlockedExchange64(&r->status, (LONG64)((uint64_t)state << 32 | error));
}

// Reads until the channel closes; FALSE when it was told to stop.
static BOOL read_channel(Reader *r, HANDLE file, HANDLE done, uint8_t *buffer, DWORD size) {
    for (;;) {
        OVERLAPPED ov = {.hEvent = done};
        DWORD got = 0;
        ResetEvent(done);
        if (!ReadFile(file, buffer, size, NULL, &ov) && GetLastError() != ERROR_IO_PENDING) {
            set_status(r, READER_FAILED, GetLastError());
            return TRUE;
        }
        HANDLE both[] = {done, r->cancel};
        BOOL cancelled = WaitForMultipleObjects(2, both, FALSE, INFINITE) == WAIT_OBJECT_0 + 1;
        if (cancelled) CancelIoEx(file, &ov);
        // Waits until the kernel is done with `buffer`, also after the cancel.
        BOOL ok = GetOverlappedResult(file, &ov, &got, TRUE);
        if (cancelled) return FALSE;
        if (!ok) {
            set_status(r, READER_FAILED, GetLastError());
            return TRUE;
        }
        if (!got) return TRUE;
        push(REC_HID, r->id, got, 1, 0, 0, buffer, got);
    }
}

static BOOL open_and_read(Reader *r) {
    DWORD share = FILE_SHARE_READ | FILE_SHARE_WRITE;
    HANDLE file = CreateFileW(r->path, GENERIC_READ | GENERIC_WRITE, share, NULL, OPEN_EXISTING, FILE_FLAG_OVERLAPPED, NULL);
    if (file == INVALID_HANDLE_VALUE && GetLastError() == ERROR_ACCESS_DENIED)
        file = CreateFileW(r->path, GENERIC_READ, share, NULL, OPEN_EXISTING, FILE_FLAG_OVERLAPPED, NULL);
    if (file == INVALID_HANDLE_VALUE) {
        set_status(r, READER_CANT_OPEN, GetLastError());
        return TRUE;
    }
    BOOL again = TRUE;
    PHIDP_PREPARSED_DATA data = NULL;
    HIDP_CAPS caps;
    if (!HidD_GetPreparsedData(file, &data) || HidP_GetCaps(data, &caps) != HIDP_STATUS_SUCCESS) {
        if (data) HidD_FreePreparsedData(data);
        set_status(r, READER_NO_DESCRIPTOR, 0);
    } else {
        DWORD size = caps.InputReportByteLength ? caps.InputReportByteLength : 1;
        add_parsed(r->id, data, TRUE);
        uint8_t *buffer = malloc(size);
        HANDLE done = CreateEventW(NULL, TRUE, FALSE, NULL);
        if (buffer && done) {
            push(REC_OPENED, r->id, 0, 0, 0, 0, NULL, 0);
            set_status(r, READER_READING, 0);
            again = read_channel(r, file, done, buffer, size);
        }
        if (done) CloseHandle(done);
        free(buffer);
    }
    CloseHandle(file);
    return again;
}

static DWORD WINAPI run_reader(LPVOID arg) {
    Reader *r = arg;
    while (open_and_read(r))
        if (WaitForSingleObject(r->cancel, READER_RETRY_MS) == WAIT_OBJECT_0) break;
    return 0;
}

// Starts reading a hidden channel. Its records carry the returned device id; 0 means it could not start.
uint64_t idi_reader_start(const uint8_t *path, size_t len) {
    Reader *r = calloc(1, sizeof *r);
    if (!r) return 0;
    r->path = wide(path, len);
    r->cancel = CreateEventW(NULL, TRUE, FALSE, NULL);
    AcquireSRWLockExclusive(&reader_lock);
    r->id = DIRECT_BASE | next_reader++;
    if (r->path && r->cancel) r->thread = CreateThread(NULL, 0, run_reader, r, 0, NULL);
    uint64_t id = r->thread ? r->id : 0;
    if (id) {
        r->next = readers;
        readers = r;
    }
    ReleaseSRWLockExclusive(&reader_lock);
    if (!id) {
        if (r->cancel) CloseHandle(r->cancel);
        free(r->path);
        free(r);
    }
    return id;
}

uint64_t idi_reader_status(uint64_t id) {
    uint64_t status = 0;
    AcquireSRWLockShared(&reader_lock);
    for (Reader *r = readers; r; r = r->next)
        if (r->id == id) status = (uint64_t)r->status;
    ReleaseSRWLockShared(&reader_lock);
    return status;
}

void idi_reader_stop(uint64_t id) {
    Reader *found = NULL;
    AcquireSRWLockExclusive(&reader_lock);
    for (Reader **at = &readers; *at; at = &(*at)->next)
        if ((*at)->id == id) {
            found = *at;
            *at = found->next;
            break;
        }
    ReleaseSRWLockExclusive(&reader_lock);
    if (!found) return;
    SetEvent(found->cancel);
    WaitForSingleObject(found->thread, INFINITE);
    CloseHandle(found->thread);
    CloseHandle(found->cancel);
    idi_device_forget(id);
    free(found->path);
    free(found);
}

// ------------------------------------------------------------------------------------------------ Plug and Play

static const DEVPROPKEY KEY_INSTANCE_ID = {{0x78c34fc8, 0x104a, 0x4aca, {0x9e, 0xa4, 0x52, 0x4d, 0x52, 0x99, 0x6e, 0x57}}, 256};
static const DEVPROPKEY KEY_CONTAINER = {{0x8c7ed206, 0x3f8a, 0x4827, {0xb3, 0xab, 0xae, 0x9e, 0x1f, 0xae, 0xfc, 0x6c}}, 2};
static const DEVPROPKEY KEY_FRIENDLY_NAME = {{0xa45c254e, 0xdf1c, 0x4efd, {0x80, 0x20, 0x67, 0xd1, 0x46, 0xa8, 0x50, 0xe0}}, 14};
static const DEVPROPKEY KEY_CONNECTED = {{0x83da6326, 0x97a6, 0x4088, {0x94, 0x53, 0xa1, 0x92, 0x3f, 0x57, 0x3b, 0x29}}, 15};

static BOOL instance_of(const uint8_t *path, size_t len, wchar_t *out, ULONG chars) {
    wchar_t *name = wide(path, len);
    if (!name) return FALSE;
    DEVPROPTYPE type = 0;
    ULONG size = chars * sizeof *out;
    BOOL ok = CM_Get_Device_Interface_PropertyW(name, &KEY_INSTANCE_ID, &type, (PBYTE)out, &size, 0) == CR_SUCCESS && type == DEVPROP_TYPE_STRING;
    free(name);
    return ok;
}

// The PnP instance id of an interface path.
int32_t idi_interface_instance(const uint8_t *path, size_t len, uint8_t *out, size_t cap) {
    wchar_t id[MAX_DEVICE_ID_LEN + 1] = {0};
    return instance_of(path, len, id, MAX_DEVICE_ID_LEN) ? utf8(id, out, cap) : -1;
}

static BOOL container_of(DEVINST node, GUID *out) {
    DEVPROPTYPE type = 0;
    ULONG size = sizeof *out;
    return CM_Get_DevNode_PropertyW(node, &KEY_CONTAINER, &type, (PBYTE)out, &size, 0) == CR_SUCCESS && type == DEVPROP_TYPE_GUID;
}

// The container (physical device) of an interface path, as text.
int32_t idi_interface_container(const uint8_t *path, size_t len, uint8_t *out, size_t cap) {
    wchar_t id[MAX_DEVICE_ID_LEN + 1] = {0};
    DEVINST node = 0;
    GUID g;
    if (!instance_of(path, len, id, MAX_DEVICE_ID_LEN)) return -1;
    if (CM_Locate_DevNodeW(&node, id, CM_LOCATE_DEVNODE_NORMAL) != CR_SUCCESS || !container_of(node, &g)) return -1;
    Text t = {out, cap, 0, FALSE};
    put_guid(&t, &g);
    return t.full ? -1 : (int32_t)t.len;
}

static void list_bluetooth(Text *t, const wchar_t *enumerator, const char *kind) {
    ULONG flags = CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT;
    ULONG chars = 0;
    if (CM_Get_Device_ID_List_SizeW(&chars, enumerator, flags) != CR_SUCCESS || chars < 2) return;
    chars += 1024; // devices can appear in between
    wchar_t *ids = calloc(chars, sizeof *ids);
    if (ids && CM_Get_Device_ID_ListW(enumerator, ids, chars, flags) == CR_SUCCESS) {
        for (const wchar_t *id = ids; *id; id += wcslen(id) + 1) {
            // The others are the device's services.
            const wchar_t *tail = wcschr(id, L'\\');
            if (!tail || _wcsnicmp(tail, L"\\DEV_", 5) != 0) continue;
            DEVINST node = 0;
            GUID g;
            if (CM_Locate_DevNodeW(&node, (DEVINSTID_W)id, CM_LOCATE_DEVNODE_NORMAL) != CR_SUCCESS || !container_of(node, &g)) continue;
            wchar_t name[256] = {0};
            ULONG size = sizeof name - sizeof name[0];
            DEVPROPTYPE type = 0;
            if (CM_Get_DevNode_PropertyW(node, &KEY_FRIENDLY_NAME, &type, (PBYTE)name, &size, 0) != CR_SUCCESS) name[0] = 0;
            BYTE connected = 0;
            size = sizeof connected;
            if (CM_Get_DevNode_PropertyW(node, &KEY_CONNECTED, &type, &connected, &size, 0) != CR_SUCCESS) connected = 0;
            put_guid(t, &g);
            put_ascii(t, kind);
            put_ascii(t, connected ? "1\t" : "0\t");
            put_wide(t, name);
            put_ascii(t, "\n");
        }
    }
    free(ids);
}

// Paired devices, one per line: container, "classic" or "le", 1 when connected, name.
int32_t idi_bluetooth(uint8_t *out, size_t cap) {
    Text t = {out, cap, 0, FALSE};
    list_bluetooth(&t, L"BTHENUM", "\tclassic\t");
    list_bluetooth(&t, L"BTHLE", "\tle\t");
    return t.full ? -1 : (int32_t)t.len;
}

// ------------------------------------------------------------------------------------------------ audio

static const GUID ID_ENUMERATOR_CLASS = {0xBCDE0395, 0xE52F, 0x467C, {0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E}};
static const GUID ID_ENUMERATOR = {0xA95664D2, 0x9614, 0x4F35, {0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6}};
static const GUID ID_VOLUME = {0x5CDF2C82, 0x841E, 0x4546, {0x97, 0x22, 0x0C, 0xF7, 0x40, 0x78, 0x22, 0x9A}};

static IMMDeviceEnumerator *enumerator(void) {
    IMMDeviceEnumerator *e = NULL;
    HRESULT hr = CoCreateInstance(&ID_ENUMERATOR_CLASS, NULL, CLSCTX_ALL, &ID_ENUMERATOR, (void **)&e);
    return SUCCEEDED(hr) ? e : NULL;
}

static IAudioEndpointVolume *volume_of(IMMDevice *device) {
    IAudioEndpointVolume *v = NULL;
    return SUCCEEDED(IMMDevice_Activate(device, &ID_VOLUME, CLSCTX_ALL, NULL, (void **)&v)) ? v : NULL;
}

static void list_output(Text *t, IMMDevice *device) {
    IPropertyStore *store = NULL;
    if (FAILED(IMMDevice_OpenPropertyStore(device, STGM_READ, &store))) return;
    PROPERTYKEY container_key = {KEY_CONTAINER.fmtid, KEY_CONTAINER.pid};
    PROPERTYKEY name_key = {KEY_FRIENDLY_NAME.fmtid, KEY_FRIENDLY_NAME.pid};
    PROPVARIANT container, name;
    PropVariantInit(&container);
    PropVariantInit(&name);
    IPropertyStore_GetValue(store, &container_key, &container);
    IPropertyStore_GetValue(store, &name_key, &name);
    LPWSTR id = NULL;
    DWORD state = 0;
    IMMDevice_GetState(device, &state);
    if (container.vt == VT_CLSID && container.puuid && SUCCEEDED(IMMDevice_GetId(device, &id))) {
        int percent = -1;
        BOOL muted = FALSE;
        IAudioEndpointVolume *v = state == DEVICE_STATE_ACTIVE ? volume_of(device) : NULL;
        if (v) {
            float level = 0;
            if (SUCCEEDED(IAudioEndpointVolume_GetMasterVolumeLevelScalar(v, &level))) percent = (int)(level * 100.0f + 0.5f);
            IAudioEndpointVolume_GetMute(v, &muted);
            IAudioEndpointVolume_Release(v);
        }
        char fields[32];
        snprintf(fields, sizeof fields, "\t%d\t%d\t%d\t", state == DEVICE_STATE_ACTIVE, percent, muted ? 1 : 0);
        put_wide(t, id);
        put_ascii(t, "\t");
        put_guid(t, container.puuid);
        put_ascii(t, fields);
        put_wide(t, name.vt == VT_LPWSTR && name.pwszVal ? name.pwszVal : L"");
        put_ascii(t, "\n");
    }
    CoTaskMemFree(id);
    PropVariantClear(&container);
    PropVariantClear(&name);
    IPropertyStore_Release(store);
}

// Audio outputs, one per line: id, container, 1 when active, volume in percent or -1, 1 when muted, name.
int32_t idi_audio(uint8_t *out, size_t cap) {
    Text t = {out, cap, 0, FALSE};
    BOOL ok = FALSE;
    HRESULT com = CoInitializeEx(NULL, COINIT_MULTITHREADED);
    IMMDeviceEnumerator *e = enumerator();
    IMMDeviceCollection *all = NULL;
    DWORD states = DEVICE_STATE_ACTIVE | DEVICE_STATE_UNPLUGGED | DEVICE_STATE_DISABLED;
    if (e && SUCCEEDED(IMMDeviceEnumerator_EnumAudioEndpoints(e, eRender, states, &all))) {
        UINT count = 0;
        ok = SUCCEEDED(IMMDeviceCollection_GetCount(all, &count));
        for (UINT i = 0; i < count; i++) {
            IMMDevice *device = NULL;
            if (FAILED(IMMDeviceCollection_Item(all, i, &device))) continue;
            list_output(&t, device);
            IMMDevice_Release(device);
        }
        IMMDeviceCollection_Release(all);
    }
    if (e) IMMDeviceEnumerator_Release(e);
    if (SUCCEEDED(com)) CoUninitialize();
    return ok && !t.full ? (int32_t)t.len : -1;
}

int32_t idi_audio_set(const uint8_t *id, size_t len, int32_t percent) {
    BOOL ok = FALSE;
    wchar_t *name = wide(id, len);
    HRESULT com = CoInitializeEx(NULL, COINIT_MULTITHREADED);
    IMMDeviceEnumerator *e = enumerator();
    IMMDevice *device = NULL;
    if (name && e && SUCCEEDED(IMMDeviceEnumerator_GetDevice(e, name, &device))) {
        IAudioEndpointVolume *v = volume_of(device);
        if (v) {
            ok = SUCCEEDED(IAudioEndpointVolume_SetMasterVolumeLevelScalar(v, (float)percent / 100.0f, NULL));
            IAudioEndpointVolume_Release(v);
        }
        IMMDevice_Release(device);
    }
    if (e) IMMDeviceEnumerator_Release(e);
    if (SUCCEEDED(com)) CoUninitialize();
    free(name);
    return ok;
}

// ------------------------------------------------------------------------------------------------ desktop

typedef struct {
    wchar_t *file, *arguments;
    BOOL elevated;
    BOOL ok;
} Execute;

// ShellExecute may need a single-threaded apartment, which the caller's thread can't promise.
static DWORD WINAPI run_execute(LPVOID arg) {
    Execute *x = arg;
    HRESULT com = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    SHELLEXECUTEINFOW info = {.cbSize = sizeof info, .lpFile = x->file, .lpParameters = x->arguments};
    info.fMask = SEE_MASK_FLAG_NO_UI | (x->elevated ? SEE_MASK_NOCLOSEPROCESS : 0);
    info.lpVerb = x->elevated ? L"runas" : L"open";
    info.nShow = x->elevated ? SW_HIDE : SW_SHOWNORMAL;
    x->ok = ShellExecuteExW(&info);
    if (x->ok && x->elevated) {
        DWORD code = 1;
        x->ok = info.hProcess && WaitForSingleObject(info.hProcess, INFINITE) == WAIT_OBJECT_0 && GetExitCodeProcess(info.hProcess, &code) && code == 0;
        if (info.hProcess) CloseHandle(info.hProcess);
    }
    if (SUCCEEDED(com)) CoUninitialize();
    return 0;
}

static int32_t execute(Execute x) {
    HANDLE thread = x.file ? CreateThread(NULL, 0, run_execute, &x, 0, NULL) : NULL;
    if (thread) {
        WaitForSingleObject(thread, INFINITE);
        CloseHandle(thread);
    }
    free(x.file);
    free(x.arguments);
    return x.ok;
}

// Runs a program as administrator, after the user approves, and waits for it. 1 when it ended with code 0.
int32_t idi_run_elevated(const uint8_t *file, size_t file_len, const uint8_t *arguments, size_t arguments_len) {
    return execute((Execute){wide(file, file_len), wide(arguments, arguments_len), TRUE, FALSE});
}

int32_t idi_open_url(const uint8_t *url, size_t len) { return execute((Execute){wide(url, len), NULL, FALSE, FALSE}); }

static const wchar_t *RUN_KEY = L"Software\\Microsoft\\Windows\\CurrentVersion\\Run";

int32_t idi_run_entry_exists(const uint8_t *name, size_t len) {
    wchar_t *value = wide(name, len);
    BOOL ok = value && RegGetValueW(HKEY_CURRENT_USER, RUN_KEY, value, RRF_RT_REG_SZ, NULL, NULL, NULL) == ERROR_SUCCESS;
    free(value);
    return ok;
}

// Starts `command` at sign-in; an empty one removes the entry.
int32_t idi_run_entry_set(const uint8_t *name, size_t name_len, const uint8_t *command, size_t command_len) {
    wchar_t *value = wide(name, name_len);
    wchar_t *text = wide(command, command_len);
    LSTATUS status = ERROR_OUTOFMEMORY;
    if (value && text && command_len) {
        DWORD bytes = (DWORD)((wcslen(text) + 1) * sizeof *text);
        status = RegSetKeyValueW(HKEY_CURRENT_USER, RUN_KEY, value, REG_SZ, text, bytes);
    } else if (value && text) {
        status = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, value);
        if (status == ERROR_FILE_NOT_FOUND) status = ERROR_SUCCESS;
    }
    free(value);
    free(text);
    return status == ERROR_SUCCESS;
}

int32_t idi_program_files(uint8_t *out, size_t cap) {
    wchar_t path[MAX_PATH] = {0};
    DWORD n = GetEnvironmentVariableW(L"ProgramFiles", path, MAX_PATH);
    return n && n < MAX_PATH ? utf8(path, out, cap) : -1;
}

int32_t idi_prefers_dark(void) {
    DWORD light = 0, size = sizeof light;
    const wchar_t *key = L"Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";
    if (RegGetValueW(HKEY_CURRENT_USER, key, L"AppsUseLightTheme", RRF_RT_REG_DWORD, NULL, &light, &size) != ERROR_SUCCESS) return 1;
    return light == 0;
}

// ---------------------------------------------------------------------------------------------- the window's place

static WINDOWPLACEMENT place;
static BOOL placed;

static BOOL CALLBACK match_window(HWND window, LPARAM found) {
    if (!(GetWindowLongPtrW(window, GWL_STYLE) & WS_THICKFRAME) || GetWindow(window, GW_OWNER)) return TRUE;
    *(HWND *)found = window;
    return FALSE;
}

// The calling thread's own resizable window.
static HWND app_window(void) {
    HWND found = NULL;
    EnumThreadWindows(GetCurrentThreadId(), match_window, (LPARAM)&found);
    return found;
}

void idi_window_keep(void) {
    HWND window = app_window();
    place.length = sizeof place;
    placed = window && GetWindowPlacement(window, &place);
}

// A maximized window is shown at once, because Windows can't maximize a hidden one. Others stay hidden.
void idi_window_restore(void) {
    HWND window = app_window();
    if (!window || !placed) return;
    BOOL maximized = place.showCmd == SW_SHOWMAXIMIZED || (place.showCmd == SW_SHOWMINIMIZED && place.flags & WPF_RESTORETOMAXIMIZED);
    WINDOWPLACEMENT next = place;
    next.flags = 0;
    next.showCmd = maximized ? SW_SHOWMAXIMIZED : SW_HIDE;
    SetWindowPlacement(window, &next);
}

// Graphics drivers stay loaded after the window is gone. This lets Windows take the pages; those still needed come
// back by themselves when they are used.
void idi_release_memory(void) { SetProcessWorkingSetSize(GetCurrentProcess(), (SIZE_T)-1, (SIZE_T)-1); }

// Blood's renderer follows Windows' own setting unless this variable says no.
void idi_allow_clear_type(int32_t on) { SetEnvironmentVariableW(L"BLOOD_UI_CLEARTYPE", on ? NULL : L"0"); }
