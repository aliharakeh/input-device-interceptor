# Rust rewrite progress

Each phase of [`rust-rewrite-plan.md`](rust-rewrite-plan.md) appends a short report here: what was done, what was
verified and how, and open issues for later phases.

## Phase 1 — Scaffold

### Done

- `rust/Cargo.toml`: workspace (resolver 3, edition 2024), members `crates/core` (`idi-core`),
  `crates/platform` (`idi-platform`), `app` (`input-device-interceptor`, binary `InputDeviceInterceptor`).
  - `[workspace.package]`: version 0.1.0, edition 2024, license MIT, `publish = false`.
  - `[workspace.lints]`: `rust::unsafe_op_in_unsafe_fn = "deny"`, `clippy::all = "warn"`; every crate has
    `lints.workspace = true`.
  - `[workspace.dependencies]`: `idi-core`, `idi-platform` (path), `windows = 0.101.0` (`default-features = false`,
    no features; each crate picks its own), `serde` (derive), `serde_json`, `thiserror`, `anyhow`, `tracing`,
    `tracing-subscriber` (fmt, env-filter), `crossbeam-channel`, `arc-swap`, `embed-resource`. No Rune yet
    (Phase 0 adds `rune`/`rune-kit` and `[patch.crates-io]`).
  - `[profile.release]`: thin LTO, `codegen-units = 1`.
- `idi-core`: empty modules `model`, `tables`, `triggers`, `decode`, `mapping`, `key_block`, `touch`, `store`
  (doc comment + empty `#[cfg(test)] mod tests`). No dependencies.
- `idi-platform`: empty modules `raw_input`, `hid`, `hook`, `send`, `input_thread`, `bluetooth`, `hidden_reader`,
  `hidhide`, `startup`. Depends on `idi-core` and, under `cfg(windows)`, `windows` (feature `std` only).
- `app`: `src/main.rs` with `#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]`, initializes
  `tracing-subscriber` (`RUST_LOG`, default `info`), logs one line and exits.
  `build.rs` compiles `resources/app.rc` with `embed-resource` (`manifest_required()`): icon
  `assets/App.ico` (a copy of `Assets/App.ico`), `VERSIONINFO`, and `resources/app.manifest` (asInvoker,
  Windows 10/11 `supportedOS`, PerMonitorV2 DPI awareness with `true/pm` fallback, longPathAware,
  Common Controls v6).
- `rust/rustfmt.toml` (`max_width = 120`), `rust/rust-toolchain.toml` (stable, rustfmt + clippy).
- `.gitignore`: `rust/target/`.
- `tools/Build-Rust.ps1`: `cargo build --release` in `rust/` (`-Debug` for a debug build), throws on failure,
  prints `rust/target/<profile>/InputDeviceInterceptor.exe`. Copies nothing into `publish/`.
- `AGENTS.md`: "Rust rewrite (in progress)" section.

### Verified (Rust 1.100.1 stable MSVC)

- In `rust/`: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` (0 tests, all
  binaries run), `cargo build --release` all succeed.
- `rust/target/release/InputDeviceInterceptor.exe` exists. Its file version info reads
  "Input Device Interceptor" / 0.1.0; the manifest strings (PerMonitorV2, asInvoker) are in the binary; the icon
  extracted from the exe is pixel-identical to `Assets/App.ico` (SHA-256 of the 32×32 bitmap matches, and differs
  from a stock exe icon).
- The release exe runs and exits with code 0; `cargo run` (debug) prints the tracing line to the console.
- `tools/Build-Rust.ps1` with and without `-Debug` succeeds; with a forced cargo failure it exits 1.
- The C# app still builds (`dotnet build -c Release` to a temporary folder: 0 warnings, 0 errors). `publish/`
  was not touched.

### Notes for later phases

- **Unused-dependency warnings.** Cargo 1.100 warns about unused dependencies. To keep the scaffold clean,
  `idi-platform/src/lib.rs` and `app/src/main.rs` contain `use idi_core as _;` / `use idi_platform as _;` /
  `use windows as _;` placeholders: remove them once the crate really uses the dependency. Cargo still prints
  "unused workspace dependency" warnings for `serde`, `serde_json`, `thiserror`, `crossbeam-channel`,
  `arc-swap` until a crate opts into them; these are manifest warnings, not compile errors, so `-D warnings`
  does not fail on them.
- **`windows` features.** The workspace entry has no features and `default-features = false`; add features in
  your own crate's `Cargo.toml`, e.g. `windows = { workspace = true, features = ["std", "Win32_UI_Input"] }`.
- **Icon.** `rust/app/assets/App.ico` is a copy. If `tools/Generate-Icon.ps1` regenerates `Assets/App.ico`, copy
  it again (Phase 8 can make `rust/app/assets/` the only source when the C# sources go).
- **Manifest.** Phase 0 should check that Rune does not also embed a manifest or set DPI awareness itself
  (a duplicate `RT_MANIFEST` id 1 would fail the link). Common Controls v6 is declared for the
  `MessageDialog`/`TaskDialog` path; drop it if Rune does not need it.
- **Console in debug.** Debug builds are console apps (logs visible); release builds are GUI apps, so `tracing`
  output is lost in release unless a later phase adds a file writer.
- Test executables are under `rust/target/debug/build/<crate>/<hash>/out/` with this cargo version's build-dir
  layout; the final binaries are still in `rust/target/<profile>/`.

## Phase 2 — core

### Done

`idi-core` (`rust/crates/core`) now holds all the pure logic, with no Windows or Rune dependency
(dependencies: `serde`, `serde_json`, `thiserror`, `tracing`, all from `[workspace.dependencies]`; nothing added
to the workspace). No `unsafe`.

| Module | Ported from | Public API used by platform/app |
|---|---|---|
| `model` | `DeviceInfo.cs`, `InputEvent.cs`, `BluetoothDeviceItem`, naming bits of `RawInputListener.cs`, display texts of `MainWindow.xaml.cs` | `Guid` (u128 newtype, .NET `D` format, parse D/B/P/N, serde as string, `from_fields`/`to_fields` for Win32 `GUID`, `new_v4`); `EventTime { unix_ms, utc_offset_minutes }` + `time_text()` (`HH:mm:ss.fff`); `DeviceId(u64)` with `DeviceId::INJECTED` (0); `DeviceInfo` (+ `injected()`, `direct(..)`, `display()`, `tooltip()`, `device_line(owner)`); `naming::{to_hid_interface_path, is_bluetooth_path, vid_pid_text, vid_pid_from_path, fallback_name}`; `BluetoothDevice` (+ `status()`, `input_summary_text()`, `device_key()`); `InputEvent` (+ `can_merge`, `merge_with`, `tsv_row`), `MOVEMENT_MERGE_WINDOW_MS` = 400, `MAX_EVENTS` = 2000 |
| `tables` | `KeyTable.cs`, `UsageTable.cs` | `KeyTable::{describe, name}`, `UsageTable::{describe, page_name, collection_name, has_default_action, is_movement}` |
| `triggers` | `Triggers.cs` | `key`, `hid`, `mouse`, `wheel`, `gesture`, `describe`, `blockable_vk`, `can_block`, `why_cant_block`, `suggested`, `consumer_to_vk`, `CONSUMER_TO_VK`, `MOUSE_BUTTON_NAMES` |
| `decode` | `RawInputListener.cs` (`OnKeyboard`, `OnMouse`, `OnHid`, `OnHidReport`, `DescribeGesture`, `ToSigned`, `ReadLayout`'s touch range) | `Decoder::{new, add_device(id, info, Option<(HidLayout, Box<dyn HidParser>)>), remove_device, device, device_mut, devices, layout, state, event_count, reset_event_counts, set_direct_path, clear_direct_path, is_direct_path, keyboard, mouse, hid_input, hid_reports, hid_report}`; inputs `KeyboardData`, `MouseData`, `ValueCap`, `HidLayout::new` (computes `touch_range`); trait `HidParser { usages(report, max, &mut Vec<(page, usage)>) -> bool; usage_value(cap, usage, report) -> Option<u32> }`; output `DecodeOutput { events, raw_keys: Vec<RawKey> }`; `describe_gesture`, `to_signed`, `MOUSE_BUTTONS` |
| `mapping` | `MappingRule.cs`, `MappingEngine.cs`, mapping part of `MainWindow.xaml.cs` | `MappingRule` (serde = C# JSON; `new`, `summary`, `key_combo_text`, `trigger_label`, `can_block`, `block_hint`, `action`), `MappingOperation`, `MappingOptions::{OPERATIONS, keys, key_name}`, `MappingEngine::{new, rules, set_rules, edit, rules_for, enabled, set_enabled, execute(event, device) -> Vec<FiredRule>, is_block_candidate, should_block}`, `Action::{Scroll { notches }, KeyCombo { .. }}`, `apply_fired(event, fired)` (the "→ summary" / "Mapped to…" rewrite), `device_key_bt`, `device_key_dev`, `in_scope` |
| `key_block` | `KeyBlocker.cs` | `KeyBlocker::{new, on_hook_key(policy, HookKey, now_ms) -> HookDecision, note_raw(policy, device, vk, down, now_ms) -> Option<Replay>, expire(now_ms) -> Vec<Replay>, has_pending, is_held_blocked}`, trait `BlockPolicy` (implemented by `MappingEngine`), constants `PENDING_TIMEOUT_MS` 150, `RAW_NOTE_LIFETIME_MS` 300, `EXPIRE_INTERVAL_MS` 30 |
| `touch` | `TouchBlockSession.cs`, `TouchBlockStore.cs` | `BlockedCollection`, `TouchBlockState`, trait `TouchDriver { hide, unhide, cloak_state }` (synchronous), `TouchBlockSession::{new, is_applied, forget, apply(state, driver, connected), restore(state, driver, connected)}` |
| `store` | `MappingStore.cs`, `TouchBlockStore.cs`, `AppSettings.cs` | `Store::new(dir)` + `load_/save_{mappings, touch_block, settings}` and `*_path()`; `data_dir(appdata)`, `data_dir_from_env()` (`%APPDATA%\InputDeviceInterceptor`); `AppSettings { close_to_tray (true), theme: Theme (System/Light/Dark, default System), reduce_motion (false) }`; `to_json`, `from_json` |
| `text` (new) | .NET format strings | `hex_bytes`, `signed` (`+0;-0;0`), `signed_no_zero` (`+0;-0`), `fixed(x, decimals)` (`0.##`, .NET Core rounding: 15 significant digits then half away from zero) |

### Verified

- `cargo test -p idi-core`: **68 tests pass** — tables spot checks incl. the WPF fallback key names, triggers
  (ids, describe, blocking, suggestions), every gesture direction, tap thresholds and ties, `ToSigned` edge cases
  (8/12/16/32-bit, bit size 0/1), hex and number formats, keyboard press/repeat/release, modifiers, fake key 0xFF,
  injected/unknown devices, mouse relative drag, absolute swipe/tap, buttons, wheels, HID button diff and report-id
  separation with a fake `HidParser`, value rules (absolute changed / relative non-zero / sign extension),
  movement-only reports, touch swipe in 4 directions + tap + minimum threshold, RAWHID block splitting and direct-path
  suppression, mapping scope (`bt:`/`dev:`, unresolved container, case-sensitive keys, injected device ignored),
  execute/enable switch/blocking, event rewrite, KeyBlocker both orders × blocked/not blocked, timeouts at the exact
  boundaries, auto-repeat, stale notes, all 14 checks of `tools/Test-TouchSession.ps1` (same order) plus unknown
  driver state and case-insensitive ids, JSON fixtures and store round trips.
- `cargo clippy -p idi-core --all-targets -- -D warnings` clean; `rustfmt --check` clean on `crates/core/src/*.rs`.
- JSON compatibility checked against real System.Text.Json (pwsh 7.6 / .NET 10 `Add-Type` with copies of the C#
  classes): the C# output for mappings / touch-block / settings is embedded verbatim as test fixtures (including
  `&`-style escapes and `"ScrollAmount": 3`), and Rust-style output (`3.0`, raw `&<>'`, non-ASCII, extra
  `Theme`/`ReduceMotion`) deserializes in C# without error.

### Deviations from C#

- **Expired pending keys replay oldest first.** C# iterated `_pending` backwards, so a down+up expiring in the same
  30 ms tick replayed up before down (stuck key). Rust replays in chronological order.
- **Number formatting is invariant** (`.` decimal separator). C# used the current culture (`0,5 notch` on a French
  system) for the wheel notch text and `Scroll up 2,5` summaries.
- **Malformed trigger ids** (`key:zz`, `hid:000C`) are returned unchanged by `describe` and are not blockable; C#
  threw.
- **Event time** is `EventTime` (UTC ms + offset) instead of `DateTime.Now`; the platform supplies the offset.
- **Events reference devices by `DeviceId`**, not by object: `MappingEngine::execute` and `KeyBlocker::note_raw`
  take the `DeviceInfo` explicitly. Injected input is detected by `DeviceId::INJECTED`.
- `hid_input`/`hid_reports` ignore blocks with `dwSizeHid == 0` (C# would emit `count` empty "Raw HID report" rows).
- Saves go through `file.tmp` + rename for all three files (C# did that only for settings). Files are written with
  LF line endings and serde's escaping (C# reads both).
- Mapping JSON reading is a little more lenient: `null` strings become `""`, `Operation` accepts any case or the
  numeric value (as `JsonStringEnumConverter` does), unknown `Theme` values fall back to `System`.
- Arithmetic on drag/touch deltas wraps instead of overflowing (C# `Math.Abs(int.MinValue)` would throw).

### Notes for later phases

- **Phase 3 (raw input):** register every device with `Decoder::add_device` before feeding its input (unknown ids
  are ignored; `DeviceId::INJECTED` is pre-registered for handle 0). Build `DeviceInfo` with `naming::*` (kind from
  `UsageTable::collection_name` for HID, "Keyboard"/"Mouse" otherwise; name = product string, else sibling product
  by VID:PID, else `fallback_name`, `name_is_fallback` accordingly). Fill `ValueCap`s from `HIDP_VALUE_CAPS`
  (`usage_min/max` from `Range` or `NotRange.Usage`), cap `max_usages` at 512, and use `HidLayout::new`.
  `HidParser::usages` must return false on any `HidP_GetUsagesEx` status other than success. Pass `RAWHID` bytes
  (after the header) to `hid_input`. Direct-read collections: give them ids that can't collide with handles (e.g.
  high bit set), create their info with `DeviceInfo::direct`, call `set_direct_path` and feed reports with
  `hid_report`. Process `DecodeOutput::raw_keys` (→ `KeyBlocker::note_raw`) before running mappings on `events`.
- **Phase 4 (mappings):** `MappingEngine` implements `BlockPolicy`; call `expire` every `EXPIRE_INTERVAL_MS`, perform
  each `Replay` with `SendInput` (signature `0x52494E47`, `KEYEVENTF_KEYUP` when `up`, `KEYEVENTF_EXTENDEDKEY` when
  `extended`) and set `HookKey::ours` from `dwExtraInfo`. `Action::Scroll { notches }` → `round(notches × 120)`
  wheel units. The arc-swap snapshot can simply be a `MappingEngine` clone (it is `Clone`; `edit`/`set_rules`
  keep the blockable-key set in sync). Use `apply_fired` to decorate the event sent to the UI.
- **Phase 6 (touch):** implement `TouchDriver` over HidHide; calls are synchronous, run the session on a worker and
  serialize it with manual block/allow. Persist `TouchBlockState` with `Store::save_touch_block` after each apply /
  restore (the session updates `cloak_enabled_by_app`).
- **Phase 7 (UI):** reuse the strings from `InputEvent`, `MappingRule::{summary, trigger_label, block_hint}`,
  `MappingOptions`, `triggers::suggested`, `BluetoothDevice::{status, input_summary_text}`,
  `DeviceInfo::{display, tooltip, device_line}`; Stream merge with `can_merge`/`merge_with`, copy with `tsv_row`.
  Event counts: `Decoder` counts per collection on the input thread; the UI can keep its own per-row/per-Bluetooth
  counts from received non-movement events (the C# window did the Bluetooth one). `AppSettings.theme` /
  `reduce_motion` are ready for the Settings sheet; note that saving settings from the C# app drops them.

## Phase 5 — Bluetooth

### Done

`idi-platform::bluetooth` (`rust/crates/platform/src/bluetooth.rs`), ported from `Input/BluetoothWatcher.cs` and
`ResolveContainerAsync` / `GetInstanceIdAsync` of `MainWindow.xaml.cs`. `windows` features added to the platform
`Cargo.toml`: `Foundation`, `Foundation_Collections`, `Devices_Enumeration`, `Devices_Bluetooth` (no workspace change).

| Item | API |
|---|---|
| Watcher | `BluetoothWatcher::start(tx: crossbeam_channel::Sender<BluetoothMsg>, waker: Option<Waker>) -> windows::core::Result<BluetoothWatcher>`; `devices() -> Vec<BluetoothDevice>` (snapshot, order of appearance); `stop()` (idempotent; also on `Drop`) |
| Messages | `BluetoothMsg::{Added, Changed, Removed}(BluetoothDevice)` (full state each time; `Removed` carries the last state), `BluetoothMsg::device()` |
| Waker | `pub type Waker = Box<dyn Fn() + Send + Sync>`, called after each batch of messages |
| Lookups (blocking) | `container_id_for_interface(path) -> Option<Guid>` (`System.Devices.ContainerId`), `instance_id_for_interface(path) -> String` (`System.Devices.DeviceInstanceId`, else the path fallback) |
| Pure helpers | `instance_id_from_path(path)` (`\\?\HID#a#b#{guid}` → `HID\a\b`, exactly the C# trim/split/join), `transport_text(classic, le)`, `UNNAMED_DEVICE` |

Behaviour: two `DeviceWatcher`s (`BluetoothDevice` / `BluetoothLEDevice::GetDeviceSelectorFromPairingState(true)`,
kind `AssociationEndpoint`, properties `System.Devices.Aep.IsConnected` and `System.Devices.Aep.ContainerId`).
Endpoints are merged by ContainerId in a pure `MergeState` (unit-tested): name = first non-blank endpoint name in
arrival order, else "Unnamed Bluetooth device"; connected = any endpoint; transport "Classic + LE" / "Bluetooth LE" /
"Bluetooth Classic"; endpoints without a container are kept but never shown. `Changed` is only sent when name,
connection or transport actually changed. Property values are read through `IPropertyValue` with a type check.

### Threading model

- WinRT callbacks run on thread-pool threads. Each one locks the shared state (`Mutex`; poisoning is ignored),
  applies the change, **sends the messages while holding the lock** (so the channel order is the state order across
  threads), releases it, then calls the waker if anything was sent. After `stop()` late callbacks are dropped.
- `stop()` stops both watchers (if `Started`/`EnumerationCompleted`) and unregisters the three handlers, which
  releases their `Arc` to the shared state. It does not send `Removed` for the known devices.
- No explicit apartment setup: `windows-core` joins the process MTA implicitly (`CoIncrementMTAUsage`) when the
  calling thread has none. `start` can be called from any thread, including an STA UI thread.
- `container_id_for_interface` / `instance_id_for_interface` block on the `IAsyncOperation` (`.join()`): call them
  from a worker thread, not the UI thread or the input thread. Measured: 2–18 ms on this machine.

### Verified

- `cargo test -p idi-platform`: 10 Bluetooth tests pass (merge Classic+LE, separate containers, first non-blank /
  unnamed name, arrival order kept on update, `Changed` only on real changes, connected = any endpoint, removal of
  one/last endpoint, re-pairing, container change on update rebuilds old and new container, NIL container ignored,
  transport texts, instance-id fallback incl. a Bluetooth HID path, no `#`, empty).
- `rustfmt --check` (workspace `rustfmt.toml`) clean on `bluetooth.rs` and `examples/bt.rs`. `bluetooth.rs` and the
  example compile without clippy warnings. `cargo clippy -p idi-platform --all-targets -- -D warnings` is clean and
  `cargo test -p idi-platform` passes (18 tests, including Phase 3's) with both phases' code in place.
- **Live** (`cargo run -p idi-platform --example bt -- --seconds 10`): listed the 6 paired devices of this machine
  within 3 ms of start (4 Classic, 2 LE; two phones were first `Added` as Classic then `Changed` to "Classic + LE";
  one connected Classic device shown as "Connected"); clean exit on drop. Container ids match the ones Windows
  reports for the LE HID devices (`Get-PnpDeviceProperty … DEVPKEY_Device_ContainerId`).
- **Live** lookups: for `\\?\HID#VID_1EA7&PID_0064&COL01#6&2a7d9a82&0&0000#{4d1e55b2-…}` the container
  (`6fddc8a2-afde-11f0-b03a-3800259ef006`) matches `Get-PnpDeviceProperty`, and the instance id came from PnP
  (`HID\VID_1EA7&PID_0064&Col01\…`, PnP's casing, not the path's). A non-existent HID path gives `None` and the path
  fallback; a path without `#` gives `""`.
- **Not verified live:** connect/disconnect and pair/unpair transitions (`Changed` on IsConnected, `Removed`) — no
  device was toggled during the test; covered by the merge unit tests only.

### Notes for later phases

- **Phase 7 (UI):** create the channel, pass a waker that wakes the Rune loop, drain `BluetoothMsg` on the UI thread
  and keep the list keyed by `container_id` (the UI owns `input_summary` / `event_count`; the watcher leaves them
  empty/0, so copy them over on `Changed`). Resolve `DeviceInfo.container_id` with `container_id_for_interface` on a
  worker for every new collection path, then recompute input summaries (as `ResolveContainerAsync` did).
  Internal/USB devices get `00000000-0000-0000-ffff-ffffffffffff` (the "no physical container" id), as in C#.
- **Phase 6 (touch):** `instance_id_for_interface` is the `GetInstanceIdAsync` replacement for `BlockedCollection`;
  run it on the touch worker. Watch connect state through `BluetoothMsg::Changed(d)` with `d.is_connected`.
- The doc comment on `idi_core::model::BluetoothDevice::transport` lists "Bluetooth" / "Bluetooth + LE"; the actual
  texts (as in C#) are "Bluetooth Classic" / "Bluetooth LE" / "Classic + LE". Core was not edited.

## Phase 3 — Raw Input + input thread

### Done

`idi-platform` (`rust/crates/platform`): `hid.rs`, `raw_input.rs`, `input_thread.rs`, `examples/dump.rs`. Dependencies
added to the platform `Cargo.toml`: `crossbeam-channel`, `tracing` (workspace), and `windows` features
`Win32_Foundation`, `Win32_Devices_HumanInterfaceDevice`, `Win32_Graphics_Gdi` (for `WNDCLASSEXW`), `Win32_Security`,
`Win32_Storage_FileSystem`, `Win32_System_Console` (dump's Ctrl+C), `Win32_System_LibraryLoader`, `Win32_System_Time`,
`Win32_UI_Input`, `Win32_UI_WindowsAndMessaging` (Phase 5's WinRT features are kept). The `use … as _;`
placeholders in `lib.rs` are gone. `idi-core` was not modified.

| Module | API |
|---|---|
| `hid` | `PreparsedData::{from_raw_input(HANDLE), from_handle(HANDLE) /* HidD_GetPreparsedData, HidD_FreePreparsedData on Drop */, from_path(path), caps() -> Option<HidCaps>, max_usage_list_length(), value_caps(n) -> Vec<ValueCap>, layout() -> HidLayout}` (C# `ReadLayout`: max usages capped at `MAX_USAGES` = 512); `PreparsedData: Send` and implements `idi_core::decode::HidParser` (`HidP_GetUsagesEx`, false on any status but success; `HidP_GetUsageValue` with the cap's page + link collection); `DeviceFile::open_query(path)` (CreateFileW, zero access, share read/write, closed on Drop); `hid_string(path, HidString::{Product, Manufacturer})`; `wide_to_trimmed`; re-export of `to_hid_interface_path` |
| `raw_input` | `SUBSCRIPTIONS` (the 8 C# entries); `register(hwnd) -> Vec<String>` (`RIDEV_INPUTSINK | RIDEV_DEVNOTIFY`, `| RIDEV_PAGEONLY` for usage 0; refused ones as `"{label} ({error message})"`), `unregister()`; `RawInputReader::read(lparam) -> Option<RawInputData>` (typed `RAWINPUT`, 8-byte aligned buffer, no manual offsets; `Keyboard`/`Mouse` → core `KeyboardData`/`MouseData`, `Hid { size, count, data }`); `device_list()`, `device_name`, `device_info`, `create_device(handle) -> RawDevice { id, info, hid: Option<(HidLayout, PreparsedData)> }` (exactly C# `CreateDevice`), `find_sibling_product_name`; `device_id(HANDLE)` / `device_handle(DeviceId)`; direct ids `DIRECT_ID_BASE` (bit 63), `direct_device_id(n)`, `is_direct_id`; UI helpers `is_listed(info)` (drops `Vendor…` kinds) and `display_order` (Bluetooth first, then `display()` case-insensitive); `DeviceEntry { id, info }`; `LocalClock::now() -> EventTime` (UTC offset from `GetTimeZoneInformation`, refreshed every minute) |
| `input_thread` | `InputThread::spawn(InputThreadOptions { waker, force_top_level_window }) -> io::Result<(InputThread, Receiver<InputMsg>)>`, `send(InputCommand) -> bool`, `commands() -> InputCommands` (cloneable, `Send`, for other threads such as the hidden reader), `window_kind()`, `shutdown()` (also on Drop: posts `Shutdown`, joins). `InputMsg` (`#[non_exhaustive]`): `SubscriptionsRefused(Vec<String>)` (start, only if any), `Devices(Vec<DeviceEntry>)` (start + each `EnumerateDevices`; sorted, injected excluded, direct included), `DeviceArrived`, `DeviceRemoved`, `DeviceChanged`, `Event(InputEvent)`. `InputCommand` (`#[non_exhaustive]`): `EnumerateDevices` (creates missing, removes vanished with `DeviceRemoved`, then `Devices`), `SetContainerId { device, container }` (→ `DeviceChanged`), `AddDirectDevice { path, name, container, preparsed }` (→ `DeviceArrived` with a direct id; `set_direct_path`), `RemoveDirectDevice { path }` (→ `DeviceRemoved`), `DirectReport { path, bytes }`, `Shutdown` |

Thread design: the thread creates the window, registers raw input, then runs `GetMessageW`/`DispatchMessageW`. All
handling happens in the window procedure on a thread-local `ThreadState` (`with_state(|s| …)`, borrowed for one
message, re-entrant calls get `None`, panics are caught and logged, the waker runs once per handled message if
anything was sent). `WM_INPUT` is decoded and then passed to `DefWindowProcW`; `WM_INPUT_DEVICE_CHANGE`
(`GIDC_ARRIVAL` / `GIDC_REMOVAL`), `WM_TIMER` and `WM_IDI_COMMAND` (= `WM_APP + 1`, posted by `InputCommands::send`
to wake the loop) are handled. On shutdown: `PostQuitMessage`, `RIDEV_REMOVE` for every subscription, state dropped
(preparsed data freed), `DestroyWindow`.

Device lifecycle: at start every enumerated device is created silently and one `Devices` snapshot is sent; arrival
notifications (Windows sends one per existing device right after registration with `RIDEV_DEVNOTIFY`) only produce
`DeviceArrived` for handles not yet known, so there are no duplicates. Input from an unknown handle creates the device
and sends `DeviceArrived` (C# created it silently and never listed it).

**Message-only window finding:** `HWND_MESSAGE` + `RIDEV_INPUTSINK` **does** receive background input on Windows 11
(10.0.26300): the dump example (a message-only window that is never foreground) received a physical USB mouse's moves
and clicks and SendInput-injected keys/wheel while another window had focus. The hidden top-level tool window
(`WS_EX_TOOLWINDOW | WS_POPUP`, never shown) is only used if `CreateWindowExW(HWND_MESSAGE)` fails or with
`force_top_level_window` (covered by a unit test).

`examples/dump.rs`: `cargo run -p idi-platform --example dump -- [--seconds N] [--movement] [--all-devices]`; prints the
window kind, refused subscriptions, the device list (id, display, VID:PID, manufacturer, Bluetooth, fallback flag,
path; vendor collections hidden unless `--all-devices`), arrivals/removals, and each event tab-separated: time, device
display, action, name, code, behavior, details. Stops on Ctrl+C (`SetConsoleCtrlHandler`) or after `--seconds`.

### Verified

- `cargo fmt --check -p idi-platform -p idi-core`, `cargo clippy -p idi-platform --all-targets -- -D warnings`,
  `cargo test -p idi-platform -p idi-core` (68 core + 18 platform tests, incl. Phase 5's) all pass.
- Platform unit tests: `wide_to_trimmed`, missing HID paths give no strings/preparsed data, subscription table,
  direct ids, `is_listed` / `display_order`, `create_device` names every device of the machine, the input thread
  starts (message-only), enumerates, re-enumerates with the same ids, wakes the waker, shuts down (the command sender
  then reports the thread gone), and the hidden-window fallback ignores unknown direct paths.
- **Live** (`dump --seconds 8 --movement` + `SendInput` from PowerShell): 13 Raw Input devices, 9 listed with sensible
  names — `2.4G Mouse · Mouse` (own product string, VID:PID from the path), `ASUSTeK Computer Inc. · Keyboard` (name from
  a sibling HID collection with the same VID:PID), `ASUSTeK Computer Inc. · Consumer Control (media keys)` (manufacturer
  read), `HIDI2C Device · Touch Pad` / `· Mouse`, `Unnamed device · Keyboard` for the ACPI keyboard, `Unnamed device
  (0000:0000) · Wireless Radio Controls (airplane mode key)`. Events matched the C# texts: injected F24 `Pressed` →
  `Held (auto-repeat)` → `Released` (`VK 0x87 · scan 00`, `flags=0x1`), Shift, `WHEEL +120` (1 notch), `WHEEL -60`
  (0.5 notch), `HWHEEL +120`, `Δ +5, -3` moves, all on `Injected input`; physical mouse moves, `Pressed Left button`,
  `Released — click`. The thread stopped cleanly at the deadline.
- **Only compiled / unit-tested:** HID value/button decoding through real `HidP_*` on a live report (no consumer/touch
  input was generated during the run; the parser itself is core-tested with a fake), device arrival/removal
  notifications (no device was plugged during the run), `AddDirectDevice` with real preparsed data (Phase 6), the
  dump's Ctrl+C path. Names were not compared side by side with the C# app.

### Notes for later phases

- **Phase 4:** add the hook, `KeyBlocker` and `MappingEngine` (arc-swap snapshot) as fields of `ThreadState` and new
  `InputThreadOptions` fields. Extension points are marked `Phase 4:` in `input_thread.rs`: `ThreadState::process`
  (feed `out.raw_keys` to `note_raw` before running mappings on `out.events`), `on_timer` (use
  `set_timer(id, EXPIRE_INTERVAL_MS)` / `kill_timer`), and the LL hook procedure can call `with_state` (hooks run while
  the thread waits in `GetMessage`, when no borrow is active; if it ever gets `None`, pass the key through). Add new
  `InputCommand`/`InputMsg` variants freely (both are `#[non_exhaustive]`).
- **Phase 6:** open the hidden collection, build `PreparsedData::from_handle`, send
  `AddDirectDevice { path, name, container, preparsed }`, then one `DirectReport` per `ReadFile`, and
  `RemoveDirectDevice` when the reader stops. The UI should drop raw entries with the same path when the direct
  `DeviceArrived` comes (C# `RemoveDevicesWithPath`) and send `EnumerateDevices` after restoring touch.
- **Phase 7 (UI):** spawn with a waker that wakes Rune; keep a `DeviceId → DeviceInfo` map from `Devices` /
  `DeviceArrived` / `DeviceRemoved` / `DeviceChanged`, filter with `is_listed`, order with `display_order`; resolve
  container ids (Phase 5's `container_id_for_interface`) on a worker and send `SetContainerId` so mapping scopes on the
  input thread see them. Show `SubscriptionsRefused` as "Could not subscribe to: …".
- In the dump output redirected through PowerShell, non-ASCII characters (`·`, `Δ`, `—`) can show as `?` depending on
  the console code page; the program writes UTF-8.
- `cargo fmt -p idi-platform` was run once during this phase; it formats every file of the crate, including Phase 5's
  `bluetooth.rs` (no change is expected if that file was already formatted).

## Phase 4 — Mappings and key blocking

### Done

`idi-platform`: `send.rs`, `hook.rs`, additions to `input_thread.rs`, `examples/headless_mapper.rs`. Platform
`Cargo.toml`: `arc-swap` (workspace) and the `windows` feature `Win32_UI_Input_KeyboardAndMouse` (appended; Phase 6's
entries untouched). `lib.rs` and `idi-core` were not changed.

| Module | API |
|---|---|
| `send` | `SIGNATURE` = `0x52494E47` ("RING"), `EXTENDED_KEYS` / `is_extended(vk)` (the C# set), `wheel_delta(notches)` (`notches × 120`, ties to even like C# `Math.Round`, NaN → 0, saturating), `combo_keys(ctrl, alt, shift, win, vk) -> Vec<(vk, up)>` (modifiers down Ctrl, Alt, Shift, Win; key down/up; modifiers up in reverse), `describe_action`; Windows: `keyboard_input(vk, scan, up, extended)`, `wheel_input(notches)`, `scan_code(vk)` (`MapVirtualKeyW(MAPVK_VK_TO_VSC)`), `combo_inputs(.., scan_of)`, `scroll(notches)`, `key_combo(..)` (one `SendInput` call), `replay(vk, scan, up, extended)`, `replay_key(Replay)`, `perform(&Action)`. All return `bool` (all inputs sent; a short count is logged with `tracing::warn!`). Every input has `dwExtraInfo = SIGNATURE` |
| `hook` | `hook_key(vk, scan, flags, extra) -> HookKey` (`LLKHF_UP`/`LLKHF_EXTENDED`, `ours` = signature), `KeyboardHook::install(fn(HookKey) -> HookDecision)` (`WH_KEYBOARD_LL` on the calling thread; one per thread; `!Send`; unhooks on `Drop`), `is_installed()`, `HookHandler` |
| `input_thread` | `Mappings` (shared `Arc<ArcSwap<MappingEngine>>`: `new(rules, enabled)`, `load()`, `set_rules`, `set_enabled` (both `rcu`, each keeps the other half), `rules()`, `enabled()`); `InputThreadOptions { keyboard_hook (default false), rules, mappings_enabled (default true), .. }` (now a manual `Default`); `InputThread::mappings()`, `hook_active()`; `InputCommand::SetRules(Vec<MappingRule>)`, `InputCommand::SetMappingsEnabled(bool)`; `InputMsg::HookFailed(String)` (once at start, before `Devices`). `Event` messages for inputs that fired rules carry the `apply_fired` rewrite |

Behaviour on the input thread:

- **Hook.** Installed in `run` after the thread state exists (so the first call finds it), removed at shutdown before
  raw input is unregistered. The hook procedure lets tagged input (`ours`) and `nCode != HC_ACTION` through without
  touching the state, otherwise calls `with_state(|s| s.on_hook_key(key))` → `KeyBlocker::on_hook_key` with the
  current `Mappings` snapshot (`ArcSwap::load`, lock-free) and a monotonic ms clock (`Instant` since thread start).
  A busy state (re-entrant call) or a panic means **Pass**; `catch_unwind` guards the FFI boundary.
- **Raw keys** (`DecodeOutput::raw_keys`) go to `note_raw` before the events of the same call (only when the hook is
  installed); a returned `Replay` is sent at once.
- **Expiry timer.** `TIMER_EXPIRE` (id 1, `EXPIRE_INTERVAL_MS` = 30 ms) runs only while `KeyBlocker::has_pending()`
  (started after a hook decision / note, killed once idle), so an idle thread does not wake 33×/s. Each tick replays
  what `expire` returns (oldest first).
- **Shutdown.** Unhook, then `expire(u64::MAX)` replays every key still held back, then kill the timer. Nothing is
  left pending.
- **Mappings.** For each event with a trigger id from a non-injected device that is in the registry:
  `engine.execute(event, info)`; each fired action is performed with `send::perform`; the event is rewritten with
  `apply_fired` and sent instead of the original. The thread never writes rules to disk.

`examples/headless_mapper.rs`:
`cargo run -p idi-platform --example headless_mapper -- [--rules path] [--seconds N (20)] [--no-hook] [--movement] [--self-test]`.
Loads `%AppData%\InputDeviceInterceptor\mappings.json` (read only) or `--rules`, prints the rules, starts the input
thread with the hook, resolves container ids on a worker (`container_id_for_interface` → `SetContainerId`, so `bt:`
rules match), prints every event with the ms since start and `[mapped]` for rewritten ones, and stops on Ctrl+C or the
deadline with `InputThread::shutdown` (unhook + replay). `--self-test` injects wheel/key-combo input through `send` and
untagged F21/F22 presses, then reports keys still down (`GetAsyncKeyState` of Shift, F20–F22).

### Verified

- In a copy of the workspace where Phase 6's in-progress `hidhide.rs` / `hidden_reader.rs` were stubbed (they did not
  compile in the shared tree at the time: missing `windows` features, then clippy errors): `cargo clippy -p idi-platform
  --all-targets -- -D warnings` clean, `cargo test -p idi-platform -p idi-core` → 68 core + 31 platform tests pass
  (4 consecutive runs). In the shared tree, `rustfmt --check` passes on the four Phase 4 files and every remaining
  clippy/fmt finding is in Phase 6 files.
- **Unit:** wheel rounding (incl. exact ties 7.5 → 8, 22.5 → 22, NaN, saturation), combo order with 0/2/4 modifiers,
  extended-key set = C# for all VKs 0–255, signature bytes, `INPUT` construction (type, flags, scan, extended for Win
  and arrows, wheel `mouseData` −60, signature on every input), `MapVirtualKeyW` scan codes, `KBDLLHOOKSTRUCT` →
  `HookKey`, hook install / refused second install / unhook / reinstall, `Mappings` updates keep the other half,
  `SetRules` / `SetMappingsEnabled` commands reach the shared snapshot.
- **Live (tests):** `hook_sees_untagged_keys_only` — the hook procedure sees untagged injected F23 down+up and never the
  tagged ones. `hook_holds_candidates_and_replays_them` — input thread with the hook and a rule blocking F22 for another
  device: untagged F21 (not a candidate) reaches raw input immediately; untagged F22 arrives ≥ 140 ms later (held, no raw
  input came for it, replayed by the timer), Pressed before Released; neither key is down afterwards. Tests that
  register raw input or install hooks are serialized (`hook::live_input_test_lock`): in parallel they stole each
  other's raw input (registration is per process) and lost hook calls.
- **Live (`headless_mapper --self-test`, twice):** hook installed; `scroll(1.0)` → `WHEEL +120`, `scroll(-0.5)` →
  `WHEEL -60`; `key_combo(Shift+F20)` → Shift↓ F20↓ F20↑ Shift↑ within 3 ms; untagged F21 passed within 1 ms;
  untagged F22 appeared **157 ms / 162 ms** after injection, down then up; all on `Injected input`; "keys still down:
  none"; clean exit. Default path: 8 rules read from the real `mappings.json`, `--no-hook` run, clean exit; bad
  argument → usage, exit 2.
- **Observation:** a key swallowed by the LL hook produces **no raw input** (the held F22 had no `WM_INPUT` until it was
  replayed). So for keyboards whose keys reach the hook before raw input, the decision comes from the raw note (raw
  first) or from the 150 ms timeout; consumer-control media keys still get their raw HID report independently.

**Not verified live:** a mapping firing from a real device (mapping execution is core-tested + `send::perform` is
exercised by the self-test; no physical ring/remote was used), blocking a key of a real device, the Ctrl+C path of the
example (only the deadline path ran), `HookFailed`.

### Notes for later phases

- **Phase 7 (UI):** spawn with `keyboard_hook: true`, the rules from `Store::load_mappings` and the master switch; on
  every rule edit save with `Store::save_mappings` (UI side) and send `SetRules(rules)` (or call
  `thread.mappings().set_rules`); the "Mappings" switch / tray item → `SetMappingsEnabled`. Show `HookFailed` as a
  toast. Mapped events come pre-rewritten (`is_applied`, "→ summary", "Mapped to …" behavior): don't apply
  `apply_fired` again. Keep resolving container ids (`SetContainerId`), otherwise `bt:` rules never match.
- **Phase 6:** if a test spawns an `InputThread` or installs a hook, take `crate::hook::live_input_test_lock()` in it
  (`#[cfg(test)]`) to avoid the per-process raw input race described above.
- Re-entrancy: if Windows ever calls the hook while the thread state is borrowed (e.g. during a `SendInput` inside a
  message handler), the key passes instead of being held. Not observed; logged nowhere (cheap path).
- `held_blocked` keys at shutdown: the later release reaches Windows unblocked (as in C#); harmless.

## Phase 6 — Touch blocking

### Done

`idi-platform`: `hidhide.rs`, `hidden_reader.rs`, `touch_service.rs`, `session_end.rs`, `examples/touch.rs`; `pub mod
session_end; pub mod touch_service;` added to `lib.rs`; `windows` features appended to the platform `Cargo.toml`:
`Win32_System_Com`, `Win32_System_IO`, `Win32_System_Registry` (needed by `SHELLEXECUTEINFOW`), `Win32_System_Shutdown`,
`Win32_System_Threading`, `Win32_UI_Shell`. `idi-core`, `input_thread.rs`, `hook.rs`, `send.rs` and `rust/app` were not
changed (only the existing `InputCommand` API is used).

| Module | API |
|---|---|
| `hidhide` (port of `HidHide.cs`) | `DOWNLOAD_URL`; Windows: `cli_path()`, `is_installed()`, `cloak_state() -> Option<bool>`, `hidden_devices() -> Option<Vec<String>>`, `hide(ids, turn_cloak_on) -> bool`, `unhide(ids, turn_cloak_off) -> bool` (both **block** until the elevated process exits), `HidHideDriver` (implements `idi_core::touch::TouchDriver`). Pure: `quote` (C# `Quote`), `hide_args` / `unhide_args` (`--app-reg` gets `std::env::current_exe()`), `elevated_script`, `encode_command` (UTF-16LE base64), `powershell_parameters`, `parse_cloak_state`, `parse_dev_list` (exactly the C# split/trim), `decode_output`, `all_hidden` / `none_hidden` (case-insensitive verification) |
| `hidden_reader` (port of `HiddenDeviceReader.cs`) | `HiddenReader::start(path, name, container, sink: Arc<dyn DirectSink>, on_status: StatusCallback) -> io::Result<_>`, `path()`, `status()`, `stop()` (also on `Drop`); trait `DirectSink { add (AddDirectDevice), report (DirectReport), remove (RemoveDirectDevice), enumerate_devices (EnumerateDevices, default no-op) }`, implemented for `InputCommands`; `ReaderStatus { path, status }`, `StatusCallback = Arc<dyn Fn(ReaderStatus) + Send + Sync>`, `channel_status(tx, waker)`; `RETRY_DELAY` (5 s); status constants + `open_error_status(code)`, `read_error_status(msg)` |
| `touch_service` (port of the touch part of `MainWindow.xaml.cs`) | `TouchService::spawn(TouchServiceOptions) -> io::Result<(TouchService, Receiver<TouchEvent>)>` (derefs to `TouchHandle`; `handle()`, `shutdown()`; `Drop` stops **without** restoring); `TouchServiceOptions { store, driver: Box<dyn TouchDriver + Send>, hidhide_installed, resolve_instance_id, sink, waker }` + `TouchServiceOptions::hidhide(store, sink, waker)` (real HidHide, `bluetooth::instance_id_for_interface`); `TouchHandle` (Clone, any thread): `send(TouchCommand)`, `snapshot()`, `connection_changed(&[BluetoothDevice])`, `block(&BluetoothDevice, paths)`, `allow(key)`, `set_read_while_blocked(b)`, `restore_for_exit(session_ending, timeout) -> bool`, `flush(timeout)`; `TouchCommand::{ConnectionChanged{connected}, Block{device_key, device_name, container, collections}, Allow{device_key}, SetReadWhileBlocked, RestoreForExit{session_ending, reply}, Resume, Flush, Shutdown}`; `TouchEvent::{Changed, Status(String)}`; `TouchSnapshot { hidhide_installed, busy, exit_pending, exited, read_while_blocked, collections: Vec<CollectionStatus { entry, applied, reader_status }>, messages: device_key → text, connected }` with `panel(&bt, visible_touch_collections) -> Option<TouchPanel>`, `blocked_for`, `hidden_paths`, `is_read_directly`; `TouchPanel { title, status, action: TouchAction::{GetHidHide, Allow, Block} (+ label()), action_enabled, busy, read_switch_visible/checked/enabled }`; `is_touch_kind`, `connected_containers` |
| `session_end` | `SessionEndWatcher::start(SessionEndOptions { on_query_end, on_end })`, `SessionEndWatcher::for_touch(touch_handle, timeout, on_end)`, `hwnd()`, `stop()` (also `Drop`); `SHUTDOWN_BLOCK_REASON` = "Restoring touch input…", `DEFAULT_RESTORE_TIMEOUT` (30 s) |

**HidHide.** Queries run `HidHideCLI.exe` with `CREATE_NO_WINDOW`, stdout captured, 5 s timeout, exit code 0
required (else `None`). Changes build the same script as C# (`& 'cli' --dev-hide '…' --app-reg '…' [--cloak-on]`,
then `pnputil /restart-device '…' | Out-Null` per id, `exit 0`), run `powershell.exe -NoProfile -NonInteractive
-WindowStyle Hidden -EncodedCommand …` through `ShellExecuteExW` (verb `runas`, `SEE_MASK_NOCLOSEPROCESS`, `SW_HIDE`)
on a short-lived STA thread (COM initialized for ShellExecute), wait for exit, and require exit code 0. A declined
prompt (`ERROR_CANCELLED`) or any start failure → false. Success is then verified by re-reading `--dev-list`
(every id hidden / none hidden, case-insensitive), as in C#.

**Hidden reader.** One thread per path: `CreateFileW(GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE,
FILE_FLAG_OVERLAPPED)`, retried read-only on `ERROR_ACCESS_DENIED`; `PreparsedData::from_handle` → `DirectSink::add`;
overlapped `ReadFile` of `InputReportByteLength` bytes, `WaitForMultipleObjects([io event, cancel event])`; on cancel
`CancelIoEx` + `GetOverlappedResult(wait)` so the buffer outlives the I/O. 0 bytes → reconnect; a read error →
"Reading stopped: {system message}"; then wait 5 s on the cancel event and retry. Status changes are reported only when
the text changes (C# raised the same text every 5 s). `stop()` sets the cancel event, joins, then sends
`RemoveDirectDevice`.

**Touch service threading.** One worker thread (`touch`) processes commands strictly in order — this replaces
`_touchGate`; UAC prompts block only this thread. State (`TouchBlockState`, `TouchBlockSession`, readers keyed by
upper-cased path, connected containers, per-device messages, busy / exit flags) is owned by the worker. The shared
`TouchSnapshot` (`Arc<Mutex<_>>`) is rebuilt by the worker after each step and patched by reader threads (their
`reader_status`); each change sends `TouchEvent::Changed` and calls the waker. Lock order: worker takes snapshot → reader
status; readers release their own lock before touching the snapshot (no inversion). Saves go to `Store::save_touch_block`
after each apply/restore/change, exactly where C# called `TouchBlockStore.Save`.

Flows (as C#):
- `ConnectionChanged`: ignored if the connected set is unchanged; while exiting only the set is recorded. Stops readers of
  paths no longer connected (→ `RemoveDirectDevice`), `session.apply(connected prefs)`; failure → message
  `MSG_NOT_APPLIED` on the affected devices + `TouchEvent::Status`; success → save (if any entry) and clear their messages,
  start readers for applied entries when reading is on.
- `Block`: requires HidHide, a connected container and no saved collection for the key; message "Waiting for
  administrator approval…" + busy; instance ids resolved on the worker; `apply(connected prefs + new)`; then saved, readers
  started.
- `Allow`: requires a connected device with saved collections; `turn_cloak_off = cloak_enabled_by_app && these are all the
  saved collections`; `unhide`; forget, stop readers, remove preferences, save, `enumerate_devices()`.
- `SetReadWhileBlocked`: saved; readers started/stopped for applied connected collections.
- `RestoreForExit`: stops every reader, `session.restore(connected prefs)` (preferences kept), saves; on failure readers
  restart (unless `session_ending`) and the app must stay open. After success — or any session-end attempt — later
  changes are ignored (C# `_quitting` / `_sessionEnding`); `Resume` re-enables them and reapplies (used when a shutdown is
  cancelled).

**Session end.** Hidden top-level `WS_POPUP | WS_EX_TOOLWINDOW` window (never shown) on its own thread
(`session-end`). `WM_QUERYENDSESSION`: `ShutdownBlockReasonCreate("Restoring touch input…")`, handler runs synchronously
(`for_touch`: `restore_for_exit(true, timeout)`), `ShutdownBlockReasonDestroy`, returns TRUE (never vetoes).
`WM_ENDSESSION(TRUE)` without a prior query runs the handler first; then `on_end(true)` → the app quits.
`WM_ENDSESSION(FALSE)` → `Resume` + `on_end(false)`.

### Strings the Touch section must show (all exported constants / functions in `touch_service` / `hidden_reader`)

- Title: `Touch input from {name}`. Buttons: `Get HidHide` / `Allow touch again` / `Block touch from Windows`.
- Status: `STATUS_NEEDS_HIDHIDE`, `STATUS_NOT_BLOCKED`, `STATUS_SAVED_DISCONNECTED`, `STATUS_SAVED_NOT_APPLIED`,
  `status_blocked(reading)` = "Blocked while this app runs. Touch is restored on Quit. {reading}", where reading is the
  distinct reader statuses joined by a space or `STATUS_NOT_READING`. `TouchSnapshot::panel` assembles all of it, with
  the per-device message on the first line (`{message}\n{status}`).
- Messages: `MSG_WAITING_FOR_APPROVAL`, `MSG_NOT_APPLIED` (also a status toast), `MSG_NO_TOUCH_CHANNEL`,
  `MSG_DISCONNECTED`, `MSG_NOT_BLOCKED`, `MSG_STILL_BLOCKED`, `msg_change_failed(e)`, `msg_refresh_failed(e)`,
  `msg_restore_failed(e)` (status toast).
- Reader: `Starting…`, `Reading touch directly — Windows doesn't see it`, `Waiting for the device (asleep or
  disconnected)…` (errors 2/3), the access-denied text (5), the sharing-violation text (32), `Can't open the device (error
  N)`, `Can't read the device's HID descriptor`, `Reading stopped: {message}`.
- Quit failure dialog: `QUIT_FAILED_TITLE` / `QUIT_FAILED_TEXT`.

### Verified

- `cargo fmt --check` (in `rust/`), `cargo clippy -p idi-platform --all-targets -- -D warnings` and
  `cargo test -p idi-platform -p idi-core` (68 core + 53 platform tests) all pass on the shared tree with Phase 4's final
  files; the platform tests were run 3 times in a row.
- **Unit (fake `TouchDriver`, no UAC):** block (hide + cloak on, saved, reader started), allow of the last device turns
  the cloak off; allow with another device still blocked, or with a cloak the app didn't turn on, leaves it on; declined
  block / allow messages; no-collection message; disconnected devices ignored; reconnect reapplies (repeat notifications
  don't), disconnect stops the reader without a driver call; startup apply from a saved file + failure message + status
  event + retry; restore-for-exit success (preferences kept, cloak ownership released, later changes ignored, second
  restore no-op, `Resume` reapplies), failure (stays applied, readers restarted, retry works), failure while the session
  ends (no restart); read-while-blocked toggle (readers stop/start, saved, no reader on reconnect or block while off);
  shutdown doesn't restore. Panel strings for every branch. PowerShell quoting, argument and script building, UTF-16LE
  base64 (checked against `[Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes(…))`), `--dev-list` parsing,
  status mapping for errors 2/3/5/32/other.
- **Session end:** a test sends `WM_QUERYENDSESSION` / `WM_ENDSESSION` to the watcher's window (it is a real top-level
  window: parent = desktop): query → handler → TRUE; cancelled end; unannounced end runs the handler once; and through
  `for_touch` with a fake-driver service: query → unhide, cancelled end → `Resume` → hide again.
- **Live, read-only:** `cargo run -p idi-platform --example touch` — HidHide found, cloak state `Some(true)`, the 2
  hidden devices listed (both are this machine's ring collections, hidden by the C# app); fake-driver scenario output
  matches the C# flows. Direct reads (`--read`): a visible vendor HID collection opened read/write, preparsed caps read,
  status "Reading touch directly — Windows doesn't see it", the pending overlapped read was cancelled and the thread
  stopped in 0 ms; a keyboard collection gave the access-denied status (both opens refused); the 2 hidden ring
  collections gave "Waiting for the device (asleep or disconnected)…" (devices not connected).
- **Not run (by instruction):** `hide` / `unhide` (UAC, `pnputil` restarts), `ShellExecuteExW` "runas", reading reports
  from a real hidden touch collection, a real logoff/shutdown. These are compiled and unit-tested only.

### Deviations from C#

- Reader statuses are reported only when they change.
- Per-device messages instead of one global `_touchMessage`; a reconnect failure is attached to every device whose
  collections were being applied.
- `Block` for a key that already has saved collections is ignored (C# toggled to Allow from the same button).
- `Resume` after a cancelled shutdown (C# stayed in "session ending" mode until restarted).
- Timeouts: `restore_for_exit` returns false on timeout while the worker keeps going.

### Notes for Phase 7 (UI)

- Spawn `TouchService::spawn(TouchServiceOptions::hidhide(Store::new(data_dir), Arc::new(input_thread.commands()),
  Some(waker)))` and `SessionEndWatcher::for_touch(service.handle(), DEFAULT_RESTORE_TIMEOUT, on_end)` (on_end(true) →
  exit without the Quit flow).
- Send `connection_changed(&bluetooth_list)` on every `BluetoothMsg`. On `TouchEvent::Changed` re-read the snapshot and
  render `snapshot.panel(&bt, n)` with `n` = Raw Input entries of the container whose kind `is_touch_kind` and that are
  not direct ids; hide Raw Input entries whose path is in `hidden_paths()` (C# `RemoveDevicesWithPath`); direct devices
  arrive as `InputMsg::DeviceArrived` with a direct id. `TouchEvent::Status` → toast.
- Button: `GetHidHide` → open `hidhide::DOWNLOAD_URL`; `Block` → `handle.block(&bt, visible touch paths)`; `Allow` →
  `handle.allow(&bt.device_key())`. Switch → `set_read_while_blocked`.
- Quit: send `RestoreForExit { session_ending: false, reply }` with your own channel (don't block the UI thread), show
  busy; `true` → exit; `false` → restore the window and show the `QUIT_FAILED_*` dialog. Close-to-tray must not
  restore.
- The UAC prompt has no owner window (as C#), so it can open behind the app; consider passing the main HWND later
  (`SHELLEXECUTEINFOW::hwnd`).


## Phase 0 - Rune spikes

Pinned Rune `dev` rev `8443f64e549f34a5e6b8787babc0dd9cb9f90ef4` (`rune`, `rune-kit` with `default-features = false`), with the
five `[patch.crates-io]` entries (wgpu-hal, naga, winit, sctk-adwaita, parley_engine) at the same rev, copied from Rune's root
`Cargo.toml`. `rust/app` is now the spike app (`main.rs`, `spike.rs`, `theme.rs`, `tray.rs`); spike-only modes are
`--spike login-item|table-bench`, plus `--spike-quit-after <s>` and `--spike-ambient-fps <hz>`. `main` is the starting skeleton for Phase 7.
`cargo fmt --check`, `clippy -D warnings`, `test` and `build --release` are green for the whole workspace.

### Findings per goal

1. **Window + rune-kit on a custom Kit - works.** `Kit::from_palette(PaletteSeed { bg, fg, accent })` with the Signal seeds
   (`theme.rs`; status colours kept beside the Kit). Badge, Button, Switch, Table, Cell used.
2. **Tray - works.** `Tray::new(TraySpec::new(id, title, TrayIcon).menu(..), handler)` on its own thread; `TrayEvent::Activate`
   on every primary click (WM_LBUTTONUP, so a double click fires twice; `open` is idempotent) and `TrayEvent::Menu(id)`.
   `TrayIcon::from_png(..).with_representation(..)` takes the PNG images of `App.ico` (`tray.rs` parses the .ico). `menu_on_primary_click`
   defaults to false, so a click activates. Verified: sending the tray callback message (`WM_APP+1`, wParam 1, lParam `WM_LBUTTONUP`) to
   the `RuneTray` window re-shows a hidden window. **Not verified:** the Open/Quit menu items and the real icon in the notification area
   (the menu is a modal `TrackPopupMenu`; not driven).
3. **Close to tray - works, no subclassing.** `App::on_close_request(|s, tx| CloseResponse)`: call `AppHandle::hide()` and return
   `CloseResponse::Defer`; `tx.quit()` + `Close` to really exit. `App::keep_running()` is set. Verified with `WM_CLOSE`: the window is
   hidden, the process stays alive, and `--spike-quit-after` (AppHandle::quit) exits with code 0.
4. **Single instance - works.** `rune::single_instance(APP_ID)` returns false in the second process (which then exits 0);
   `App::on_reopen` in the first calls `handle.open()`. Verified: with the first window hidden, a second launch shows it again.
5. **Wake from a plain thread - works.** `AppHandle::wake()` (Clone + Send) from any thread; `AppSpec::poll: fn(&mut S, f64, &mut Tx) -> bool`
   runs on wake and drains the crossbeam channel (returns true to rebuild the view); poll also runs while the window is hidden.
   For Phase 3: `waker = move || handle.wake()`. The spike coalesces wakes (an `AtomicBool` pending flag, cleared before draining, plus a 4 ms minimum interval)
   because one wake per event at 1 kHz is wasteful; a real input thread must also flush the last event of a burst. Measured: 1000-1030 events/s
   delivered, 0 dropped, send-to-drain lag p-max 5-12 ms (steady), ~215 polls/s.
6. **Table 2000 rows, 50 inserts/s at the top - works.** Headless (`--spike table-bench`, release, no GPU): view+layout+paint lists
   per frame p50 2.4 ms, p95 3.1 ms, p99 3.5 ms, max 4.8 ms (1200 frames at 1.5x scale). API: `Table::new(state_ref, state_mut, len, row_id)`
   with `TableColumn::new(id, title).width/flex/min/align`, `.cell(|s,i,col| Cell::text(..).mono().muted())`, `.on_select(|s,id,_|)`
   (row click, gives the stable row id), `.zebra`, `.scroll_bar`, `.name`, `TableState::new().key(..)`. It is virtualised; row ids must stay unique, so
   keys are sequence numbers (not indexes). Limits: I did not find a sticky-header toggle (the header stays visible in the snapshots, not
   confirmed to be configurable); mono is per cell via `Cell::mono()`; multi-select and detail drawer are not part of the table (Phase 7).
7. **`rune::login_item` - works with an argument.** `LoginItemOptions::new().app_id(id).arg("--startup")` with `enable_with`,
   `disable_with`, `status_with`. Windows mechanism: a value under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` named `<app_id>`
   containing `"<exe path>" --startup`; no StartupApproved entry is written. Verified by `reg query` after enable and after disable (removed).
   So `winreg` is not needed (the C# value name is different: migrate/clean up in Phase 8). The spike removed its entry; none is left.
8. **Manifest - compatible.** Neither Rune nor winit embeds a manifest (no .rc/.manifest in the checkout); the exe has exactly one, ours
   (Common-Controls 6, PerMonitorV2, long paths) embedded by `embed-resource` in `build.rs`. Also in `build.rs`: `/STACK:8388608` for the exe, because debug-build
   view/layout frames overflow the default 1 MB main-thread stack under `--snap`.
9. **Fonts - API found, files wait for Phase 7.** `AppSpec::fonts: &'static [&'static [u8]]` (TTF/OTF/WOFF2, `include_bytes!`) and
   `AppSpec::families: (&'static str, &'static str)` = (sans, mono) family names for the two slots (`Family::Sans/Mono`); `Family::Named("..")`
   picks a registered or installed family; `Family::SystemMono` = Cascadia/Consolas. Bundle Inter (variable) and JetBrains Mono, set
   `families: ("Inter", "JetBrains Mono")`.
10. **Headless snapshots - works.** `--snap out.png` (debug build, with `--scheme`/Rune's options) saved as `docs/rust-spikes/spike-dark.png` and
   `spike-light.png`.

### Performance (release, Windows 11, Intel UHD 630, 2000 rows, 1 kHz feed, 50 rows/s)

| Setup | Frames/s | CPU (share of one core) |
|---|---|---|
| Window hidden behind other windows (Rune stops drawing when occluded) | 0-1 | 4.7 % |
| Visible, default pacing | 120 | 53 % |
| Visible, `App::ambient_fps(60.0)` | 60 | 28 % |
| Visible, `App::ambient_fps(30.0)` | 30 | 15 % |

Working set 91-93 MB. No lag at any setting (send-to-drain 8-30 ms worst case, bounded by the frame period; the counter itself is updated on every poll).
Caveat: frames_per_s was counted with `on_frame_presented`; the process CPU includes GPU command submission.

### Risks / notes for Phase 7

- Uncapped, a streaming table runs at the display rate (120 Hz here) and costs ~half a core. Set `ambient_fps(30..60)` and keep the
  window's "stream" update coalesced; updates still flow while the window is hidden because `poll` is independent of drawing.
- An occluded or hidden window draws nothing, so a hidden-to-tray app is nearly free; do not rely on frame callbacks for logic.
- Tray menu clicks are modal on the tray thread; the handler must only forward to `AppHandle` (it does).
- The wake pending flag must be cleared before draining (done), otherwise an event sent during a drain can be left until the next wake.
- Rune is pre-release: keep the pinned rev; bump by re-copying `[patch.crates-io]` from the new rev.
- Interactive checks used window messages (`WM_CLOSE`, tray callback message) rather than real clicks; the real tray icon, menu and double-click are
  worth one manual pass in Phase 8.

### Phase 0 addendum (resumed run)

- Re-verified after resuming: fmt, clippy -D warnings and `cargo build --release` clean; `cargo test` green except one run where
  `idi_platform input_thread::tests::direct_devices_without_descriptor_round_trip` failed once and then passed 7 of 7 reruns (flaky, timing-dependent;
  Phase 3 code, untouched here - worth a look).
- Feed wake interval changed from 4 ms to 16 ms (`MIN_WAKE_INTERVAL`, ~60-90 wakes/s). Release, visible window, 1 kHz feed, 2000 rows, 50 rows/s:
  4.4 % of one core (was 27.7 % at 4 ms), 2.8 % hidden in the tray, worst send-to-drain lag ~27 ms, still 1000 events/s counted. Prefer this
  coalescing over (or with) `ambient_fps`.
- Driven with real window messages on the release exe: WM_CLOSE hides (process alive, window invisible); a second launch exits 0 and the first
  window becomes visible and foreground; `--spike-quit-after` quit cleanly, no leftover process. `--spike login-item`: Run key value
  `"<exe>" --startup` under HKCU\...\Run, removed again (checked, nothing left behind). Headless `table-bench`: p50 2.5 ms, p99 3.7 ms per frame.
- Not verified: real mouse clicks on the tray icon / menu / double-click.

## Phase 7 — Theme and UI

### Done

`rust/app` is now the real app (the Phase 0 spike is deleted; its findings stand). Layout of `app/src`: `main.rs` (flags `--startup/--demo/--gallery/--quit-after`, App setup, tray, close-to-tray, single instance, poll, scenes), `theme.rs` (Signal: `Kit::from_palette` dark/light + surfaces, radii 8/14/20, Inter 12/13/15/20/28 + JetBrains Mono, frosted popups, status colours, snappy spring), `state.rs` (devices, Bluetooth, 2000-row stream with 400 ms movement merge, selection, filters, rules + undo, touch view, toasts, pulses), `backend.rs` (InputThread with hook, BluetoothWatcher, TouchService, SessionEndWatcher, container-lookup worker, coalescing wake pump ≤ 1 wake/16 ms that never drops the last token), `flow.rs` (Quit, touch actions, login item, recorders), `keymap.rs` (shortcut text ↔ VK), `demo.rs`, `tray.rs`, `views/{sidebar,signal_card,stream,mappings,touch,settings,gallery,common,icons}.rs`.

- Sidebar (rune_kit `Sidebar`): Bluetooth rows (dot, event badge, accent pulse ring via keyed enter/exit transition, expand to collections), "Other inputs", Mappings master switch, Settings.
- Workspace: header with connection/transport/VID:PID pills; signal card (keycap tile springs in per input, "It is / Windows / Mapping" lines, Mapped/Blocked/Default-still-runs chips, **Remap this** / "Edit mapping", timestamp, empty states "Choose a device" / "Waiting for input…"); SegmentedControl tabs Stream / Mappings (count) / Touch (only when the panel exists).
- Stream: Table (mono time/code/details), chips Applied / Releases & repeats / Movement (= record movement), search, Pause, Copy (C# TSV: header + `\n`, rows `\r\n` like `AppendLine`), Clear (resets counters), detail drawer on row click.
- Mappings: sentence rows with enable switch, operation Select, log-scale notch slider (0.1–100) or `ShortcutRecorder` (modifiers + key → VK), "Block Windows default" (disabled + core's why-text as tooltip), ⋯ menu Duplicate/Delete with Undo toast, "+ Add mapping" Combobox (core suggestions + triggers seen). Every change saves `mappings.json` and sends `SetRules`.
- Touch: Callout from `TouchSnapshot::panel` strings, one primary action (Block / Allow / Get HidHide → `hidhide::DOWNLOAD_URL`), spinner + "Waiting for administrator approval…", "Read touch for mappings" switch, reader statuses.
- Settings dialog (saved immediately): Start with Windows, Close to tray, Theme, Reduce motion, About (version, data folder, HidHide), Quit. Toasts for status; Quit restores touch on a worker thread (UAC never blocks the UI), then stops every backend thread (unhook) and exits; failure → modal `MessageDialog` and the app stays open. Tray: Open · Mappings (check) · Quit, click opens.
- Fonts: Inter and JetBrains Mono variable TTFs (from google/fonts, OFL licences next to them) in `app/assets/fonts`, via `AppSpec::fonts/families`. Icon: `tools/Generate-RustIcon.ps1` → `app/assets/App.ico` (graphite square, ring, mint pulse, 16–256 px).
- `--gallery` shows every component light and dark side by side. Keys (automation ids) on the main controls; icon buttons have labels.

### Verified

- `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` (68 core, 53 platform, 24 app; no flaky failure this run), `cargo build --release` all pass.
- **Headless** (`--snap --scene … --theme … --scale …`, demo state): all screens reviewed by eye in dark, light and 1.5×; fixed Time column truncation, add-mapping combobox overflow, settings dialog padding. PNGs in `docs/ui-screens/`.
- **Live release exe** (real backend, `--quit-after 22`): window opens titled correctly and responds; WM_CLOSE hides it with the process alive; a second launch exits 0 and the first window becomes visible again; the Quit flow (restore touch → stop threads) exits with code 0, no leftover process; injected keys/mouse did not leave the keyboard stuck.
- Unit tests: stream filters, merge, 2000 cap, counters, TSV, remap/undo/block rules, toast expiry, direct devices vs hidden paths, signal chips/outcome, notch slider mapping, keymap.

### Deviations / not verified

- **Not verified live:** that real events appear in the stream (my screenshot of the live window captured the wrong surface and was discarded); the real tray icon/menu/double-click; hide/unhide, UAC and the quit-failure dialog (by instruction); the shortcut recorder with real key presses; pulse/springs under real time (only static frames rendered).
- Drawer is an inline right panel, not an overlay. Pause stops adding rows but the signal card and counters keep updating. Movement chip also gates recording (as C#).
- Start with Windows uses `rune::login_item` with app id `InputDeviceInterceptor` = the C# Run value name and the same `"<exe>" --startup` command, so both apps share one entry (no migration needed). It writes no StartupApproved entry.
- Rune's `MessageDialog` is called from the quit worker thread; shortcut recorder cannot express keys without a physical name (media keys, numpad): such rules show their text with "Recorded in an earlier version" until re-recorded.
- Release builds have no console, so logs are lost there (still true from Phase 1).

### Open for Phase 8

- Manual pass: real tray menu, a real ring (events, pulse, Remap this, touch block/allow with UAC), Quit with touch blocked, `--startup`.
- Release build takes ~2.5–4.5 min (thin LTO).
- `ambient_fps(60)` is set; measure idle CPU with the real window visible.
## Phase 8 — Switchover

### Done

- Removed the C# app (WPF sources, csproj, slnx, `Assets/`) and the old PowerShell tests. Everything remains in git history.
- `tools/Build.ps1` builds the Rust release exe and copies it to `publish/InputDeviceInterceptor.exe` (same path as before, so the HidHide allowed-app entry and the startup Run value keep working).
- Rewrote `AGENTS.md` and the README build, settings and feature wording for the Rust app and the new UI (Stream, Remap this, sidebar Mappings switch).
- `tools/Test-App.ps1` is now a smoke check of the built exe (tray start, close to tray, single instance, Quit); logic tests are in `cargo test`.

### Not done / not verified

- **No release build into `publish/` was made yet** (requested: build only after all work is finished). `publish/` still holds the old C# exe until `./tools/Build.ps1` runs.
- fmt, clippy and tests were not re-run in this step (no Rust code changed).
- Manual parity pass still needed with the real ring: events in the stream, pulse, Remap this, touch block/allow with UAC, Quit with touch blocked, `--startup`, real tray menu, shortcut recorder.
