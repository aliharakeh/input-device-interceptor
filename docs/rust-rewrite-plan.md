# Rust rewrite plan (Rune UI)

Rewrite Input Device Interceptor from C#/WPF to Rust, with a **new UI and theme** built on
[Rune](https://github.com/anomalyco/rune) and its `rune-kit` components. The C# app stays in the repository
root and keeps working until Phase 8 (switchover). Read `README.md` for the full feature list; it is the parity
checklist.

## Ground rules for every phase

- The Rust workspace lives in `rust/` (root `rust/Cargo.toml`). Crates: `rust/crates/core`,
  `rust/crates/platform`, `rust/app`. Do not touch the C# sources before Phase 8.
- Until Phase 8, Rust builds stay in `rust/target/`. Do **not** write into `publish/` (it holds the C# app).
- `core` has no Windows and no Rune dependency, so its logic is unit-testable. `platform` holds every
  `unsafe` Win32/WinRT call behind safe wrappers; it does not depend on Rune. Only `app` depends on Rune.
- Keep the JSON formats of `%AppData%\InputDeviceInterceptor\` (`mappings.json`, `touch-block.json`,
  `settings.json`) readable and writable by both apps (System.Text.Json defaults: PascalCase property names,
  enums as strings in `mappings.json`, Guids as strings).
- `cargo fmt`, `cargo clippy --all-targets -- -D warnings` and `cargo test` must pass for the crates you touch.
- Phases running in parallel own different files. Edit only your phase's files; when you must add a dependency,
  add it to your own crate's `Cargo.toml` (shared versions go in `[workspace.dependencies]`, append only).
- Each phase ends with a short report appended to `docs/rust-rewrite-progress.md`: what was done, what was
  verified and how, open issues for later phases.

## Libraries

| Need | Choice |
|---|---|
| Win32 (Raw Input, HidP/HidD, LL hook, SendInput, CreateFile/ReadFile, ShellExecuteEx) and WinRT (DeviceWatcher, DeviceInformation) | `windows` crate |
| UI, layout, springs, accessibility, tray, single instance, hide/show | `rune` (pinned `dev` rev + workspace `[patch.crates-io]`) |
| Components | `rune-kit` (generic components; **not** `rune-theme-opencode`) |
| JSON | `serde`, `serde_json` |
| Startup Run key | `rune::login_item` if it supports `--startup`, else `winreg` |
| Threads | `std::thread`, `crossbeam-channel`, `arc-swap` |
| Errors / logs | `thiserror`, `anyhow`, `tracing` |
| Fonts | Inter (UI), JetBrains Mono (codes, hex), OFL, bundled |
| Exe icon / manifest | `embed-resource` or `winresource` in `app/build.rs`, `#![windows_subsystem = "windows"]` |

## Architecture

```
rust/
├─ Cargo.toml                      workspace + Rune [patch.crates-io]
├─ crates/core/src/                pure logic
│   model.rs      DeviceInfo data, InputEvent, BluetoothDevice
│   tables.rs     KeyTable, UsageTable            (port Input/KeyTable.cs, Input/UsageTable.cs)
│   triggers.rs   trigger ids, describe, can_block, consumer→VK (port Mapping/Triggers.cs)
│   decode.rs     keyboard/mouse/HID decoding, gestures, per-device state (port RawInputListener.cs logic;
│                 HID parsing behind a `HidParser` trait so tests can fake HidP)
│   mapping.rs    MappingRule, MappingEngine; actions returned as data (`Action::Scroll`, `Action::Keys`)
│   key_block.rs  KeyBlocker state machine with injected clock (port Mapping/KeyBlocker.cs)
│   touch.rs      TouchBlockSession over a `TouchDriver` trait (port Mapping/TouchBlockSession.cs)
│   store.rs      mappings / touch-block / settings JSON
├─ crates/platform/src/            unsafe Win32 behind safe APIs
│   raw_input.rs  message-only window, RegisterRawInputDevices, WM_INPUT, device change, enumeration, naming
│   hid.rs        preparsed data (freed on Drop), caps, HidP_GetUsagesEx/GetUsageValue, product strings
│   hook.rs       WH_KEYBOARD_LL
│   send.rs       SendInput scroll / key combo / replay, ExtraInfo signature 0x52494E47
│   input_thread.rs  the input thread: owns raw input, hook, decoder, KeyBlocker, MappingEngine;
│                 commands in, events out (channels); rules read lock-free via arc-swap
│   bluetooth.rs  DeviceWatcher (Classic + LE merged by ContainerId), ContainerId / InstanceId lookup
│   hidden_reader.rs  direct reads of HidHide-hidden collections (thread + ReadFile, CancelIoEx)
│   hidhide.rs    CLI state queries, elevated hide/unhide + pnputil restart (one UAC prompt)
│   startup.rs    Run key (unless rune::login_item covers it)
└─ app/                            Rune UI, tray, wiring → InputDeviceInterceptor.exe
    src/theme.rs, src/main.rs, src/views/*.rs, build.rs, assets/
```

The input thread is separate from the UI so the low-level keyboard hook never waits on rendering.

## New UI (do not reproduce the WPF layout)

Sidebar + workspace shell (`rune_kit::shell`).

- **Sidebar:** Bluetooth devices (expandable to their input collections), then "Other inputs". Each row has a
  connection dot, an event-count badge and a short accent **pulse** when that device sends input. Bottom: master
  **Mappings** switch, **Settings**.
- **Workspace header:** device name, connection/transport/VID:PID pills.
- **Signal card:** large keycap/gesture tile that springs in on each input; lines for *what it is*, *what Windows
  does*, *mapping result*, with status chips (mapped = green, blocked = rose, default still runs = amber);
  **Remap this** button (replaces "Map last input"); timestamp.
- **Sections** (`SegmentedControl` as tabs): **Stream**, **Mappings** (count badge), **Touch** (only if the device
  has touch).
  - Stream: virtualized `Table` (mono font for time/code/bytes), filter chips Applied / Releases & repeats /
    Movement, search, Copy (same TSV as today), Clear, Pause; row click opens a detail drawer. Cap 2000 rows,
    merge movement within 400 ms.
  - Mappings: one sentence row per rule: switch · "When ⟨trigger⟩ do ⟨action Select⟩" · Slider (notches) or
    Keybind recorder (shortcut) · "Block Windows default" switch (disabled + tooltip when not blockable) · ⋯ menu
    (Duplicate, Delete with Undo toast). "+ Add mapping" opens a fuzzy `Combobox` of triggers. Empty state hint.
  - Touch: status `Callout`, one primary action (Block touch from Windows / Allow touch again / Get HidHide),
    spinner while waiting for UAC, "Read touch for mappings" switch, reader status.
- **Settings:** `Dialog` sheet: Start with Windows, Close to tray, Theme (System/Light/Dark), Reduce motion,
  About (version, data folder, HidHide status).
- Status messages → `Toast`s. "Could not restore touch" on Quit → modal `MessageDialog`.
- Tray: Open · Mappings on/off · Quit. Double-click opens. Close-to-tray, `--startup` starts hidden,
  single instance.

## "Signal" theme

`Kit::from_palette(PaletteSeed { bg, fg, accent })` plus overrides, all in `app/src/theme.rs`.

| Token | Dark (default) | Light |
|---|---|---|
| bg | `#0D1015` | `#F6F7F9` |
| surface / raised | `#141922` / `#1A2130` | `#FFFFFF` / `#EEF1F5` |
| fg / muted | `#E7ECF3` / `#8A94A6` | `#121722` / `#5B6576` |
| accent (signal) | `#3EE6C1` | `#0FA987` |
| mapped | `#4ADE80` | `#16A34A` |
| blocked | `#FB7185` | `#E11D48` |
| default still runs | `#FBBF24` | `#B45309` |
| info / Bluetooth | `#7AA2FF` | `#3B63D9` |

Radii 8 (controls) / 14 (cards) / 20 (signal tile); hairline borders, few shadows; frosted popups. Inter
12/13/15/20/28; JetBrains Mono for codes. Snappy springs for pulses, soft for panels; static under Reduce motion.
Follow the system scheme by default.

## Phases

| # | Phase | Depends on | Can run with |
|---|---|---|---|
| 1 | Workspace scaffold | – | – |
| 0 | Rune spikes (in `app`) | 1 | 2 |
| 2 | `core` port + tests | 1 | 0 |
| 3 | Raw Input + HID decoding + input thread | 2 | 5 |
| 5 | Bluetooth watcher | 1 | 3 |
| 4 | Mappings, key blocking, SendInput | 3 | 6 |
| 6 | Touch blocking (HidHide, hidden reader, lifecycle) | 3, 5 | 4 |
| 7 | Theme and UI | 0, 3, 4, 5, 6 | – |
| 8 | Parity, switchover to `publish/`, remove C# | 7 | – |

### 1. Scaffold
Workspace, three crates compiling, lints, `rustfmt.toml`, `tools/Build-Rust.ps1` (`cargo build --release` in
`rust/`), `.gitignore` for `rust/target`. AGENTS.md section on the Rust workspace.

### 0. Rune spikes
Pin a Rune `dev` rev and its patches. In `app`: window opens; `App::tray` with Open/Quit; close button hides to
tray (find how to intercept close; fallback: subclass the HWND); `AppHandle::hide`/`show`; `single_instance`;
wake the UI from a plain `std::thread` sending events at 1 kHz; `Table` with 2000 rows and inserts at the top
stays smooth; check `rune::login_item` with an argument. Record findings in the progress file.

### 2. core
Port the pure logic listed above with unit tests: tables, triggers, gestures, signed value conversion, mapping
matching and scope (`bt:{container}` / `dev:{path}`), KeyBlocker timing (150 ms pending, 300 ms raw note,
auto-repeat of held blocked keys), TouchBlockSession (replaces `tools/Test-TouchSession.ps1`), JSON stores with
tests on sample files in the C# format.

### 3. Raw Input + input thread
Message-only window (`RIDEV_INPUTSINK | RIDEV_DEVNOTIFY`; fall back to a hidden top-level window if needed),
subscriptions, enumeration, arrival/removal, naming (HID interface path, product/manufacturer, sibling by
VID:PID, Bluetooth detection), preparsed data with `Drop`, decoding through `core::decode`. `examples/dump.rs`
prints decoded events.

### 5. Bluetooth
Classic + LE watchers merged by ContainerId, connected state, transport; ContainerId and DeviceInstanceId lookup
for interface paths (fallback derivation from the path as in C#). `examples/bt.rs`.

### 4. Mappings and key blocking
SendInput helpers, LL hook on the input thread wired to `core::key_block`, 30 ms expiry timer, mapping execution
on the input thread, rule updates from the UI via arc-swap. `examples/headless_mapper.rs` runs mappings from a
JSON file without UI.

### 6. Touch blocking
`hidhide.rs`, `hidden_reader.rs` (reconnect every 5 s, status messages for errors 2/3/5/32), session wiring:
reapply on connect, restore on quit (failure keeps the app open), `WM_QUERYENDSESSION`/`WM_ENDSESSION` with
`ShutdownBlockReasonCreate`, serialized operations.

### 7. Theme and UI
`theme.rs` + hidden `--gallery`; shell + sidebar; signal card; Stream; Mappings; Touch; Settings, toasts, tray.
After each screen, headless PNGs (light, dark, 150 %) reviewed.

### 8. Parity and switchover
README checklist side by side with the C# app; exe at `publish/InputDeviceInterceptor.exe` (same path keeps
HidHide's allowed app and the Run key valid); replace `tools/Test-App.ps1` with headless tests; delete C#
sources; update README and AGENTS.md.
