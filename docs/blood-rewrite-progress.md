# Blood rewrite progress

Each phase of [`blood-rewrite-plan.md`](blood-rewrite-plan.md) adds a short report here: what was done, what was
verified and how, and open issues.

| Phase | State |
|---|---|
| 0, 1 Toolchain and scaffold | Done; both build in GitHub Actions |
| 2 Core | Done |
| 3 to 7 Platform | Written for Linux and Windows; **not tried with real devices on either** |
| 8 Window | Done on Linux; works in Wine, not yet used on a Windows PC |
| 9 Switchover | Done, before trying real devices; the Rust app is removed |

## Phase 0: toolchain and spike

- Installed Blood 0.0.25 on Linux. A Windows build of the same version is published.
- A `ui` window with a Win32 import (`GetTickCount`) passes `blood check` and generates Windows x86-64 code.
- The Windows build links, and its window opens and draws, on GitHub's Windows Server 2025 machine. Still to do by hand on
  Windows: use `publish/InputDeviceInterceptor.exe` and answer the questions listed under Phase 0 in the plan.
- Blood's packages have no tray icon support, so the tray is our own Win32 code.

## Phase 1: scaffold

- `blood/` workspace with `idi.core` and `idi.app`, compiler version and dependencies pinned.
- `idi.app` opened one window for the Phase 0 gate, with the app's icon and version info. Phase 8 replaced it.
- `tools/Build.ps1` checks, tests and builds; the result now goes to `publish/`. It puts
  `vcruntime140.dll` beside the program, which Blood links and Windows lacks.

## Phase 2: core

Ported from `rust/crates/core`: `tables`, `text`, `triggers`, `model`, `naming`, `decode`, `mapping`, `key_block`,
`touch`, `volume` and `store`, plus `guid`.

**Verified on Linux:** `blood check` passes, `blood lint` has no findings, 76 tests pass. The tests are the Rust ones
rewritten, including the JSON files written by the C# app. Windows code generation for the whole workspace succeeds.

Differences from the Rust core, all internal:

- `HidParser` and `TouchDriver` are services instead of trait objects. `HidParser` gets the device id, because one
  provider serves every device.
- Matching rules returns the rules themselves; the caller asks each one for its `action()`.
- Loading a file returns the value together with the problem, if any, so the app decides how to report it.
- A shortcut's modifiers are grouped in `Modifiers`. The JSON is unchanged.

As in the Rust app, an invalid JSON file loads as defaults and the next save replaces it. The window now says so with a
toast.

## Phases 3 to 7: platform, for Linux and Windows

The plan changed: the app is to work on Linux as well as on Windows, and the code for both came before the Windows
build.

**Linux.** One engine reads every input device. To stop an input it takes the device and passes everything else on through
a virtual copy; to block touch it takes the touch device. The kernel gives devices back if the app crashes. Bluetooth,
volume and links use `bluetoothctl`, `pactl` and `xdg-open`.

**Windows.** `platform/win/idi.c` holds the Win32 calls (Raw Input, keyboard hook, `SendInput`, HID parsing, readers for
hidden channels, Plug and Play, Core Audio, tray, sign-out). The logic is in Blood: `windows_engine` (with the core's
`KeyBlocker`), `windows_touch` and `windows_hidhide`. Touch changes run on the thread of the slow lookups, so the
approval prompt never delays input.

**Verified on Linux:** `blood check` passes, `blood lint` has no findings, 130 tests pass; both engines, the touch
worker and all parsers run against fakes. The shim compiles without warnings with GCC and Clang, and its test passes
in Wine: holding a key back, letting other keys and our own pass, releases, a stalled app, tray click, sign-out and
its cancelling, the sign-in entry. The whole app generates Windows code.

**Verified in Wine 9** with the whole Windows program, linked on Linux with Microsoft's SDK libraries: it lists Wine's
keyboard and mouse, shows their input, blocks a mapped key in another program and scrolls or sends a shortcut instead,
types normally with mappings off, hides on close, returns on a second start, adds and removes the sign-in entry, quits,
and loads its mappings again. Two calls Wine lacks were replaced for this (interface properties and local time), and it
needs vkd3d-proton and DXVK to draw.

**Not verified:**

- Real devices on Linux. The build machine has no `/dev/input` or `/dev/uinput`.
- Real devices on Windows: HID reports, Bluetooth (Wine lacks the calls), volumes with
  an audio device, and HidHide. The shim's own test and all 130 tests pass there.

Different from the Rust app:

- Windows Bluetooth uses Plug and Play properties, looked up every 3 seconds, instead of WinRT notifications.
- The release of a key that Windows saw go down always passes, so switching a rule on while its key is held can't leave
  the key stuck.

## Phase 8: window

All screens are ported and compared by eye with `docs/ui-screens/`. `--demo` shows them with made-up devices, together
with `--mappings`, `--touch`, `--sound`, `--settings`, `--light` or `--dark`.

**Verified on Linux** by driving the program: menus, sliders, search, row details, theme, closing to the background, a second
start showing the window, starting hidden, quitting with exit code 0; also with one and two processors. It uses no
processor time when idle.

Gaps against the Rust app:

- **No GPU choice.** Blood's `ui` can't select an adapter. The saved setting is kept but unused.
- **No tray icon on Linux.** Closing hides the window; starting the app again shows it.
- A shortcut is chosen with modifier buttons and a key list instead of being recorded.
- The stream draws the newest 200 matching rows. Search and Copy cover all kept rows.
- It uses the system's fonts, not the embedded ones.

## Builds

`.github/workflows/blood.yml` checks, tests, builds and starts the app on Ubuntu 24.04 and Windows Server 2025, and keeps
both programs as artifacts. The first runs showed that a fresh clone needs `blood pkg fetch`, that wgpu-native's headers
must be in a system folder, and that the Windows program needs `vcruntime140.dll`; the build scripts now handle or
explain all three.

## Compared with the Rust app

Measured on 27 December 2026 on one Linux machine with 4 cores. Both were built for Windows with the same Microsoft
libraries and run in Wine 9 with a software graphics driver.

| | Rust | Blood |
|---|---|---|
| Release build from scratch | 546 s | 37 s |
| Release build after changing one line | 174 s | 2.5 to 3.5 s (Linux build) |
| Debug build after changing one line | 11 s | 1.6 to 2.5 s (Linux build) |
| Peak memory of the release build | 5.7 GB | 1.3 GB |
| Program | 42.7 MB | 2.7 MB |
| Memory while running | 640 MB | 320 MB |
| Start until the window is drawn | 0.3 s | 0.6 s |
| Mapped key until another program scrolls (median) | 1.0 ms | 1.4 ms |

Build times and sizes should carry over to a PC. The running numbers will not: without a graphics card, graphics memory
counts as the program's own. Processor use when idle isn't compared, because a Wine quirk keeps waking the Rust app.

## Memory

A hidden window doesn't exist: hiding closes it and frees its graphics device and textures, and showing it opens a new one
with the same size, place and maximized state (on Linux the window manager chooses the place). Started hidden, the app
opens no window at all. What the window alone remembers, such as how far a list was scrolled, is lost. Mappings don't
notice; they run on the input thread.

`tools/Test-App.ps1` checks this in every build. On Windows Server 2025 with software graphics:

| | In use | Reserved |
|---|---|---|
| Window open | 110 MB | 143 MB |
| Hidden | 5 MB | 67 MB, then steady at about 82 MB |
| Started hidden | 10 MB | 9 MB |
| Until the window is back | about 0.1 s | |

Hidden used to need as much as open. The rest of the reserved memory belongs to the graphics driver, which stays loaded,
so a PC with a graphics card will differ.

The table was measured with ClearType on. ClearType takes 49 MB of the 110, because Blood keeps three copies of a large
glyph texture for it, so it is off unless the user turns on **Sharper text (ClearType)** in the settings: about 60 MB in
use with the window open, and 36 MB reserved while hidden. Text is then slightly softer than in the Rust app, which uses ClearType. Switching it reopens
the window, because the renderer frees those textures only then.

Smaller interface buffers and a more compact event list were tried and saved next to nothing.

## Phase 9: switchover

`tools/Build.ps1` now builds this app to `publish/InputDeviceInterceptor.exe`, where the Rust app was. HidHide's allowed
app, the sign-in entry, the settings folder and its files stay valid. `rust/` is deleted; the last commit with it is the
parent of its removal, and `master` had it at `339dd47`.

The gaps listed under Phase 8 remain, and trying real devices is still to do.
