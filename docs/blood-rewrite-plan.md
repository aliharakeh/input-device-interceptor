# Blood rewrite plan

Rewrite Input Device Interceptor from Rust/Rune to [Blood](https://github.com/anomalyco/blood), **for Windows and
Linux**. The features and the UI stay the same: `README.md` is the parity checklist, `docs/ui-screens/` shows the
target UI. The Rust app was removed in Phase 9 (switchover); its code is in the Git history.

The code for both systems is written, and GitHub Actions builds it for both. Next is trying it with real devices.

## Toolchain

Blood 0.0.25, pinned in `blood/workspace.blood`. Blood is before 1.0 and breaks compatibility between releases, and
its Windows support is experimental, so upgrade the pin on purpose and in a commit of its own.

On Linux, install what `tools/build-linux.sh` lists. On Windows, install:

- LLVM (Clang 16 or newer, with `lld-link`) and Visual Studio Build Tools (C++ desktop workload, Windows SDK)
- Blood, with `tools/install/install.ps1 -Version 0.0.25` from its repository

## Ground rules for every phase

- The Blood workspace lives in `blood/`. `tools/Build.ps1` builds the app for Windows into `publish/`.
- `idi.core` has no system and no UI dependency. `idi.platform` holds every system call. Only `idi.app` depends on
  `ui`.
- In `idi.platform`, `linux_*` and `windows_*` files belong to one system; the rest is shared. Each system sits behind
  services, so both engines are tested with fakes on any machine. `app/main.blood` is the only place that chooses.
- The core asks the outside world through services (`HidParser`, `TouchDriver`, `std.sys.Fs`); the platform
  provides the real layers and tests provide fakes.
- The JSON files in `%APPDATA%\InputDeviceInterceptor\` keep the format of the earlier apps.
- From `blood/`, `blood check`, `blood lint` and `blood test` must pass with no findings.
- C or C++ is allowed only where Blood cannot express the call, in `blood/platform/win/idi.c`, which only
  carries data; decisions stay in Blood.
- Each phase ends with a report in `docs/blood-rewrite-progress.md`: done, verified and how, open issues.

## Working without Windows

```sh
cd blood
blood check && blood lint && blood test
blood build idi.app.main --emit-ir --target x86_64-pc-windows-msvc -o target/ir-win
../tools/check-windows-shim.sh   # compiles the Win32 shim with MinGW and runs its test under Wine
```

That proves types, code generation, and the shim's hook, sending, tray and sign-out handling in Wine. The workflow below
proves linking with the Microsoft tools. Nothing here proves behavior with real devices, Bluetooth and HidHide.

`.github/workflows/blood.yml` does the checks, tests and builds on Linux and Windows for each push that touches the
rewrite, starts the app on both, and keeps the programs and a screenshot as artifacts of the run. Its Blood version and
checksums must follow `blood/workspace.blood`.

## Layout

```
blood/
├─ workspace.blood, package.lock
├─ core/        idi.core      pure logic
├─ platform/    idi.platform  input engine, Bluetooth, audio, touch and desktop of each system
│  └─ win/      idi.c         the Win32 shim and its test
└─ app/         idi.app       window, views, theme, start-up
```

## How each system does it

| | Linux | Windows |
|---|---|---|
| Reading | `/dev/input/event*` | Raw Input |
| Stopping one device's input | takes the device (`EVIOCGRAB`) and passes the rest on through a virtual copy | keyboard hook holds keys back until Raw Input names the device, then swallows or sends them again |
| Sending | `/dev/uinput` | `SendInput` |
| Blocking touch | takes the touch device | HidHide, with approval; the app reads the hidden channel itself |
| Bluetooth | `bluetoothctl` | Plug and Play properties |
| Volume | `pactl` | Core Audio |
| Sign-in start | freedesktop autostart entry | Run key |
| In the background | hidden window; start the app again to show it | the same, and a tray icon |

## Phases

| # | Phase | Linux | Windows |
|---|---|---|---|
| 0 | Toolchain and spike | done | done; the questions below need a PC |
| 1 | Workspace scaffold | done | done |
| 2 | Core port and tests | done | done |
| 3 | Reading devices, the input thread | written, try with devices | written, try with devices |
| 4 | Mappings, blocking, sending | written, try with devices | written, try with devices |
| 5 | Bluetooth | written, try with devices | written, try with devices |
| 6 | Touch blocking | written, try with devices | written, try with devices |
| 7 | Default volume (no GPU choice: see the report) | written, try with devices | written, try with devices |
| 8 | Theme, views, tray, settings | done | works in Wine, try on a PC |
| 9 | Parity and switchover | done, before trying devices | done, before trying devices |

The sections below are the original descriptions for Windows. Their **checks** still have to be done there.

### 0. Toolchain and spike
Install Blood; prove that a `ui` window plus a Win32 import type-checks and generates Windows code. **Gate:**
`tools/Build.ps1` links on Windows and the window opens, reacts to the switch and closes. If it does not, stop
and settle that before Phase 3. Blood's own Windows guide says its `ui` package has not been re-run on Windows since
the compiler's store was rewritten.

Also answer here, because Phase 8 depends on them: can the close button hide the window instead of ending the app; can
a second thread wake the UI; does a 2000-row list stay smooth with inserts at the top.

### 1. Scaffold
Workspace, `idi.core`, `idi.app` with icon and version info, `tools/Build.ps1`, ignore rules, AGENTS.md section.

### 2. Core
Port `rust/crates/core` with its tests: key and usage tables, triggers, text, GUIDs, device and event model, naming,
decoding and gestures, mapping rules and engine, key-blocking state machine, touch session, volumes, JSON store.

### 3. Raw Input, HID and the input thread
As built: the shim owns the window and the hook on threads of its own and fills a queue that the Blood input thread
drains. The hook never waits for Blood: it holds back only keys some rule blocks, and lets all pass when the queue
hasn't been drained for a second. Originally planned: message-only window, `RegisterRawInputDevices`
(`RIDEV_INPUTSINK | RIDEV_DEVNOTIFY`), enumeration, arrival and removal, device naming, preparsed data with cleanup, the `HidParser`
layer over `HidP_*`. The input thread owns the decoder, key blocker and mapping engine; commands go in and events come
out over channels, so the keyboard hook never waits for the UI. **Check:** a console `dump` program prints the same
lines as the Rust `dump` example for the same presses.

### 4. Mappings, key blocking, SendInput
`WH_KEYBOARD_LL` hook on the input thread, `SendInput` for scrolls, key combinations and replays (all signed with
the app's extra-info value), the 30 ms expiry timer. **Check:** a headless mapper runs a `mappings.json`; volume keys
blocked on one device still work on another; the hook stays within Windows' time limit under load.

### 5. Bluetooth
As built: Plug and Play properties of the paired devices, looked up every 3 seconds, instead of WinRT. Originally
planned: classic and LE watchers merged by container, connection state, container and instance ids for interface
paths. This is WinRT, which Blood has no bindings for: call the COM interfaces from Blood if that stays readable,
otherwise use a small C++ file. **Check:** same list and connection changes as the Rust `bt` example.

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
As built: done at the user's request before the app was tried with real devices. Originally planned: go through
`README.md` beside the Rust app. Then `tools/Build.ps1` builds the Blood app to `publish/InputDeviceInterceptor.exe`
(the same path keeps HidHide's allowed app and the Run key valid), README and AGENTS.md are updated, and `rust/` is
removed. The removal is a separate commit, made only after approval.

## Risks

| Risk | What we do |
|---|---|
| Blood's `ui` fails or misbehaves on Windows | Phase 0 gate, before any platform work |
| Breaking Blood releases | Pinned version, separate upgrade commits |
| The "connected" Bluetooth property isn't documented by Microsoft | Compare with Windows' own list in Phase 5; WinRT from C is the fallback |
| No tray support in `ui` | Own Win32 code; Linux does without one |
