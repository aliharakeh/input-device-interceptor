# Blood rewrite plan

Rewrite Input Device Interceptor from Rust/Rune to [Blood](https://github.com/anomalyco/blood). The features and the
UI stay the same: `README.md` is the parity checklist, `docs/ui-screens/` shows the target UI. The Rust app stays
in `rust/` and keeps working until Phase 9 (switchover).

## Toolchain

Blood 0.0.25, pinned in `blood/workspace.blood`. Blood is before 1.0 and breaks compatibility between releases, and
its Windows support is experimental, so upgrade the pin on purpose and in a commit of its own.

On Windows, install:

- LLVM (Clang 16 or newer, with `lld-link`) and Visual Studio Build Tools (C++ desktop workload, Windows SDK)
- Blood, with `tools/install/install.ps1 -Version 0.0.25` from its repository

## Ground rules for every phase

- The Blood workspace lives in `blood/`. Do not change `rust/` before Phase 9.
- Until Phase 9, Blood builds go to `blood/target/` (`tools/Build-Blood.ps1`), never to `publish/`.
- `idi.core` has no Windows and no UI dependency. `idi.platform` holds every Win32/WinRT call. Only `idi.app`
  depends on `ui`.
- The core asks the outside world through services (`HidParser`, `TouchDriver`, `std.sys.Fs`); the platform
  provides the real layers and tests provide fakes.
- The JSON files in `%APPDATA%\InputDeviceInterceptor\` stay readable and writable by both apps.
- From `blood/`, `blood check`, `blood lint` and `blood test` must pass with no findings.
- C or C++ is allowed only where Blood cannot express the call, in `blood/platform/c/`, behind a small C interface.
- Each phase ends with a report in `docs/blood-rewrite-progress.md`: done, verified and how, open issues.

## Working without Windows

Checking, linting, core tests and Windows code generation work on Linux and macOS:

```sh
cd blood
blood check && blood lint && blood test
blood build idi.app.main --emit-ir --target x86_64-pc-windows-msvc -o target/ir-win
```

That proves types and code generation. It does not prove linking or behavior, so a phase that touches Windows is done
only after its check has run on Windows.

## Layout

```
blood/
├─ workspace.blood, package.lock
├─ core/        idi.core      pure logic, tested everywhere
├─ platform/    idi.platform  Win32/WinRT layers and the input thread (Phase 3)
└─ app/         idi.app       window, views, theme, tray → InputDeviceInterceptor.exe
```

## Phases

| # | Phase | Depends on | Needs Windows |
|---|---|---|---|
| 0 | Toolchain and spike | – | to finish |
| 1 | Workspace scaffold | 0 | to finish |
| 2 | Core port and tests | 1 | no |
| 3 | Raw Input, HID and the input thread | 0, 2 | yes |
| 4 | Mappings, key blocking, SendInput | 3 | yes |
| 5 | Bluetooth | 1 | yes |
| 6 | Touch blocking | 3, 5 | yes |
| 7 | Default volume and GPU choice | 5 | yes |
| 8 | Theme, views, tray, settings | 0, 2 (live data: 3 to 7) | to finish |
| 9 | Parity and switchover | all | yes |

### 0. Toolchain and spike
Install Blood; prove that a `ui` window plus a Win32 import type-checks and generates Windows code. **Gate:**
`tools/Build-Blood.ps1` links on Windows and the window opens, reacts to the switch and closes. If it does not, stop
and settle that before Phase 3. Blood's own Windows guide says its `ui` package has not been re-run on Windows since
the compiler's store was rewritten.

Also answer here, because Phase 8 depends on them: can the close button hide the window instead of ending the app; can
a second thread wake the UI; does a 2000-row list stay smooth with inserts at the top.

### 1. Scaffold
Workspace, `idi.core`, `idi.app` with icon and version info, `tools/Build-Blood.ps1`, ignore rules, AGENTS.md section.

### 2. Core
Port `rust/crates/core` with its tests: key and usage tables, triggers, text, GUIDs, device and event model, naming,
decoding and gestures, mapping rules and engine, key-blocking state machine, touch session, volumes, JSON store.

### 3. Raw Input, HID and the input thread
Message-only window, `RegisterRawInputDevices` (`RIDEV_INPUTSINK | RIDEV_DEVNOTIFY`), enumeration, arrival and removal,
device naming, preparsed data with cleanup, the `HidParser` layer over `HidP_*`. The input thread owns the decoder,
key blocker and mapping engine; commands go in and events come out over channels, so the keyboard hook never waits
for the UI. **Check:** a console `dump` program prints the same lines as the Rust `dump` example for the same presses.

### 4. Mappings, key blocking, SendInput
`WH_KEYBOARD_LL` hook on the input thread, `SendInput` for scrolls, key combinations and replays (all signed with
the app's extra-info value), the 30 ms expiry timer. **Check:** a headless mapper runs a `mappings.json`; volume keys
blocked on one device still work on another; the hook stays within Windows' time limit under load.

### 5. Bluetooth
Classic and LE watchers merged by container, connection state, container and instance ids for interface paths. This is
WinRT, which Blood has no bindings for: call the COM interfaces from Blood if that stays readable, otherwise use a small
C++ file. **Check:** same list and connection changes as the Rust `bt` example.

### 6. Touch blocking
HidHide queries, elevated hide and unhide with one UAC prompt, direct reads of hidden collections with reconnect,
reapply on connect, restore on quit, `WM_QUERYENDSESSION`/`WM_ENDSESSION`. **Check:** block, quit, reopen, sign out,
declined UAC. A failed restore must keep the app open.

### 7. Default volume and GPU choice
Core Audio endpoints by container, set on start and on connect; DXGI adapter list. Find out whether Blood's `ui` lets
an app choose its adapter; if not, record the feature as a gap and ask before dropping it.

### 8. Theme, views, tray, settings
Port the state and views in the order they can be shown with demo data: theme, shell and sidebar, signal card, stream,
mappings, touch, sound, settings. Then the tray icon (`Shell_NotifyIconW`, ours: Blood has no tray support),
close-to-tray, single instance, start with Windows (`--startup`), light and dark, reduced motion. **Check:** each
screen beside `docs/ui-screens/`, at 100 % and 150 %.

### 9. Parity and switchover
Go through `README.md` beside the Rust app. Then `tools/Build.ps1` builds the Blood app to
`publish/InputDeviceInterceptor.exe` (the same path keeps HidHide's allowed app and the Run key valid), README and
AGENTS.md are updated, and `rust/` is removed. The removal is a separate commit, made only after approval.

## Risks

| Risk | What we do |
|---|---|
| Blood's `ui` fails or misbehaves on Windows | Phase 0 gate, before any platform work |
| Breaking Blood releases | Pinned version, separate upgrade commits |
| WinRT and COM from Blood | Small C++ file as the fallback (Phase 5) |
| Callback into Blood from the keyboard hook is too slow or unsafe | Measure first in Phase 4; fallback is a C hook with a queue |
| No tray, unknown close-to-tray and adapter support in `ui` | Own Win32 code; answers recorded in Phase 0 and 7 |
