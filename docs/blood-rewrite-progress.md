# Blood rewrite progress

Each phase of [`blood-rewrite-plan.md`](blood-rewrite-plan.md) adds a short report here: what was done, what was
verified and how, and open issues.

| Phase | State |
|---|---|
| 0, 1 Toolchain and scaffold | Done; both build in GitHub Actions |
| 2 Core | Done |
| 3 to 7 Platform | Written for Linux and Windows; **not tried with real devices on either** |
| 8 Window | Done on Linux; on Windows it opens and draws, not used yet |
| 9 Switchover | Not started |

## Phase 0: toolchain and spike

- Installed Blood 0.0.25 on Linux. A Windows build of the same version is published.
- A `ui` window with a Win32 import (`GetTickCount`) passes `blood check` and generates Windows x86-64 code.
- The Windows build links, and its window opens and draws, on GitHub's Windows Server 2025 machine. Still to do by hand on
  Windows: use `blood/target/windows/InputDeviceInterceptor.exe` and answer the questions listed under Phase 0 in the plan.
- Blood's packages have no tray icon support, so the tray will be our own Win32 code.

## Phase 1: scaffold

- `blood/` workspace with `idi.core` and `idi.app`, compiler version and dependencies pinned.
- `idi.app` opens one window showing a key description from the core and a dark theme switch. It is the program for the
  Phase 0 gate, not the start of the real UI. It has the app's icon and version info.
- `tools/Build-Blood.ps1` checks, tests and builds into `blood/target/windows/`. It puts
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

The plan changed: the app is to work on Linux as well as on Windows, and the code for both comes before the Windows
build.

**Linux.** One engine reads every input device. To stop an input it takes the device and passes everything else on through
a virtual copy; to block touch it takes the touch device. The kernel gives devices back if the app crashes. Bluetooth,
volume and links use `bluetoothctl`, `pactl` and `xdg-open`.

**Windows.** `platform/win/idi.c` holds the Win32 calls (Raw Input, keyboard hook, `SendInput`, HID parsing, readers for
hidden channels, Plug and Play, Core Audio, tray, sign-out). The logic is in Blood: `windows_engine` (with the core's
`KeyBlocker`), `windows_touch` and `windows_hidhide`. Touch changes run on the thread of the slow lookups, so the
approval prompt never delays input.

**Verified on Linux:** `blood check` passes, `blood lint` has no findings, 130 tests pass; both engines, the touch worker and
all parsers run against fakes. The shim compiles without warnings with GCC and Clang, and its test passes in Wine: holding a key
back, letting other keys and our own pass, releases, a stalled app, tray click, sign-out and its cancelling, the
sign-in entry. The whole app generates Windows code.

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

- **No GPU choice.** Blood's `ui` can't select an adapter. The saved setting is kept but unused. Decide before Phase 9
  whether to drop the feature.
- **No tray icon on Linux.** Closing hides the window; starting the app again shows it.
- A shortcut is chosen with modifier buttons and a key list instead of being recorded.
- The stream draws the newest 200 matching rows. Search and Copy cover all kept rows.
- It uses the system's fonts, not the embedded ones.
