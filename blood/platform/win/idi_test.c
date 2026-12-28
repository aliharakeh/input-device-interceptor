// Runs the shim for real, on Windows or under Wine: see tools/check-windows-shim.sh. It touches nothing it doesn't
// put back: the sign-in entry has a test name, and the keys sent are F21 to F24.
#include "idi.c"

static int failures;

static void check(BOOL ok, const char *what) {
    printf("%s %s\n", ok ? "ok  " : "FAIL", what);
    if (!ok) failures++;
}

static void send_foreign(WORD vk, DWORD flags) {
    INPUT in = {.type = INPUT_KEYBOARD};
    in.ki.wVk = vk;
    in.ki.wScan = 0x40;
    in.ki.dwFlags = flags;
    SendInput(1, &in, sizeof in);
}

// Drains for `ms` and counts records of `kind`, with `a` when it isn't 0.
static int count_records(uint32_t kind, uint32_t a, int ms) {
    static uint8_t buffer[65536];
    int found = 0;
    ULONGLONG end = GetTickCount64() + (ULONGLONG)ms;
    while (GetTickCount64() < end) {
        idi_wait(20);
        int32_t n = idi_drain(buffer, sizeof buffer);
        for (int32_t at = 0; at < n;) {
            Record r;
            memcpy(&r, buffer + at, sizeof r);
            if (r.kind == kind && (!a || r.a == a)) found++;
            at += (int32_t)(sizeof r + ((r.len + 7) & ~7u));
        }
    }
    return found;
}

int main(void) {
    static uint8_t text[65536];
    int32_t problems = idi_start();
    printf("start problems: 0x%x\n", (unsigned)problems);
    check(!(problems & 7), "windows and hook");

    uint8_t bits[32] = {0};
    bits[VK_F21 / 8] |= 1 << (VK_F21 % 8);
    idi_set_candidates(bits, sizeof bits);
    send_foreign(VK_F21, 0);
    send_foreign(VK_F21, KEYEVENTF_KEYUP);
    check(count_records(REC_HOOK, VK_F21, 300) == 2, "a candidate is held back, down and up");
    send_foreign(VK_F22, 0);
    send_foreign(VK_F22, KEYEVENTF_KEYUP);
    check(count_records(REC_HOOK, VK_F22, 300) == 0, "another key passes");
    uint32_t own[] = {VK_F21, 0, VK_F21 | 1u << 16, 0};
    check(idi_send_keys(own, 4), "send keys");
    check(count_records(REC_HOOK, VK_F21, 300) == 0, "our own input passes");
    memset(bits, 0, sizeof bits);
    idi_set_candidates(bits, sizeof bits);
    send_foreign(VK_F21, 0);
    count_records(REC_HOOK, 0, 100);
    bits[VK_F21 / 8] |= 1 << (VK_F21 % 8);
    idi_set_candidates(bits, sizeof bits);
    send_foreign(VK_F21, KEYEVENTF_KEYUP);
    check(count_records(REC_HOOK, VK_F21, 300) == 0, "the release of a key that went through passes");
    Sleep(STALL_MS + 200);
    send_foreign(VK_F21, 0);
    send_foreign(VK_F21, KEYEVENTF_KEYUP);
    check(count_records(REC_HOOK, VK_F21, 300) == 0, "keys pass while nobody drains");

    uint64_t devices[64];
    int32_t n = idi_devices(devices, 64);
    printf("devices: %d\n", (int)n);
    for (int32_t i = 0; i < n; i++) {
        uint32_t info[5];
        int32_t layout[1024];
        int32_t len = idi_device_path(devices[i], text, sizeof text);
        idi_device_info(devices[i], info, 5);
        printf("  type %u %04x:%04x page %x usage %x layout %d %.*s\n", info[0], info[1], info[2], info[3], info[4],
               (int)idi_hid_layout(devices[i], layout, 1024), len < 0 ? 0 : (int)len, text);
        idi_device_forget(devices[i]);
    }

    const uint8_t *missing = (const uint8_t *)"\\\\?\\HID#missing";
    uint64_t reader = idi_reader_start(missing, 15);
    check((reader & DIRECT_BASE) != 0, "a reader starts");
    Sleep(200);
    check(idi_reader_status(reader) == ((uint64_t)READER_CANT_OPEN << 32 | ERROR_FILE_NOT_FOUND) ||
              idi_reader_status(reader) == ((uint64_t)READER_CANT_OPEN << 32 | ERROR_PATH_NOT_FOUND),
          "and says the channel isn't there");
    idi_reader_stop(reader);
    check(idi_reader_status(reader) == 0, "and stops");
    // Wine has no Plug and Play properties and stops the program when they are asked for.
    if (GetProcAddress(GetModuleHandleW(L"ntdll.dll"), "wine_get_version")) {
        printf("skip Plug and Play: not in Wine\n");
    } else {
        check(idi_interface_instance(missing, 15, text, sizeof text) == -1, "no instance for a missing interface");
        n = idi_bluetooth(text, sizeof text);
        check(n >= 0, "bluetooth list");
        printf("%.*s", n > 0 ? (int)n : 0, text);
    }
    HWND first = CreateWindowW(L"STATIC", L"", WS_OVERLAPPEDWINDOW, 40, 50, 400, 300, NULL, NULL, NULL, NULL);
    RECT old_place, new_place;
    GetWindowRect(first, &old_place);
    idi_window_keep();
    DestroyWindow(first);
    HWND second = CreateWindowW(L"STATIC", L"", WS_OVERLAPPEDWINDOW, 0, 0, 200, 200, NULL, NULL, NULL, NULL);
    idi_window_restore();
    GetWindowRect(second, &new_place);
    check(EqualRect(&old_place, &new_place) && !IsWindowVisible(second), "a new window gets the old one's place, hidden");
    ShowWindow(second, SW_MAXIMIZE);
    idi_window_keep();
    ShowWindow(second, SW_HIDE);
    ShowWindow(second, SW_RESTORE);
    idi_window_restore();
    check(IsZoomed(second) && IsWindowVisible(second), "a maximized one is maximized again");
    DestroyWindow(second);

    n = idi_audio(text, sizeof text);
    printf("audio list %d\n%.*s", (int)n, n > 0 ? (int)n : 0, text);

    const uint8_t *name = (const uint8_t *)"InputDeviceInterceptorTest";
    check(!idi_run_entry_exists(name, 26), "no sign-in entry");
    check(idi_run_entry_set(name, 26, (const uint8_t *)"\"x\" --startup", 13) && idi_run_entry_exists(name, 26), "added");
    check(idi_run_entry_set(name, 26, NULL, 0) && !idi_run_entry_exists(name, 26), "removed");
    printf("prefers dark: %d\n", (int)idi_prefers_dark());

    n = idi_program_files(text, sizeof text);
    check(n > 3 && text[1] == ':', "the programs folder");

    PostMessageW(shell_window, WM_TRAY, 0, NIN_SELECT);
    check(count_records(REC_SHELL, SHELL_SHOW, 300) == 1, "a click on the tray icon");
    ULONGLONG before = GetTickCount64();
    PostMessageW(shell_window, WM_QUERYENDSESSION, 0, 0);
    check(count_records(REC_SHELL, SHELL_SESSION_ENDING, 300) == 1, "a sign-out is announced");
    idi_session_done();
    PostMessageW(shell_window, WM_ENDSESSION, FALSE, 0);
    check(count_records(REC_SHELL, SHELL_SESSION_KEPT, 300) == 1, "and a cancelled one");
    check(GetTickCount64() - before < 5000, "without waiting for the timeout");
    idi_stop();
    check(!input_thread && !shell_thread && !hook, "everything stopped");
    printf(failures ? "%d failed\n" : "all passed\n", failures);
    return failures != 0;
}
