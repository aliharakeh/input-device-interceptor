# Input Device Interceptor

A Windows app for seeing what an input device sends, and changing what it does. It was built for a Bluetooth
scroller ring (a small ring with buttons and a touch surface), but it works with any keyboard, mouse, media-key,
touch, gamepad or telephony HID device.

## Features

### Device list

- Lists paired Bluetooth devices first (Classic and LE entries of the same device are merged), with their
  connection state, followed by every input collection Windows reports.
- The sidebar shows each device with an event counter. If you don't know which entry is your device, press one of
  its buttons: its row pulses and its counter goes up.

### Live input inspector

- The signal card shows the last input and what Windows does with it by default (for example "Volume up" or
  "Scroll"), plus the mapping result if one ran.
- The **Stream** tab lists every event from the selected device: time, action, button name, HID code, default
  Windows behavior, which collection sent it, and the raw report bytes. Click a row for its details.
- Filter chips:
  - **Applied** keeps only the inputs that make Windows do something (volume, media, scroll, swipe, tap…).
  - **Releases & repeats** includes key-up and auto-repeat events.
  - **Movement** logs mouse and touch movement.
- **Pause** freezes the view while input keeps being counted. **Copy** copies the visible rows as tab-separated
  text, so you can paste them into a spreadsheet.

### Mappings

A mapping says "when this device sends this input, do this instead". Mappings run in the background, even when the
window isn't focused.

- **Triggers:** keys, media keys and other HID usages, mouse buttons, the mouse wheel (vertical and horizontal),
  touch taps and swipes (up, down, left, right), and mouse drags.
- **Actions:**
  - **Scroll up / down** by a chosen number of notches (1 notch ≈ 3 lines). Scrolling goes to the window under the
    mouse pointer.
  - **Keyboard shortcut**: any key with Ctrl, Alt, Shift and Win modifiers. It goes to the focused app.
  - **Block only**: do nothing, just stop the default action.
- **Block default:** stops the input's normal Windows action for keys and media keys (volume, play/pause…). Only
  the mapped device is blocked; the same key from your normal keyboard still works.
- A mapping can target a whole Bluetooth device or a single input collection.
- **Remap this** (on the signal card) creates a mapping for whatever you just pressed or swiped. **Add mapping**
  creates one from a searchable list of triggers. Shortcuts are recorded by pressing the combination.
- **Mappings** in the sidebar turns every mapping off at once without deleting them.

### Touch blocking

Windows acts on a touch surface directly, so key blocking can't stop it. Instead the app can hide the device's touch
channel from Windows with [HidHide](https://github.com/nefarius/HidHide), a free filter driver.

- **Block touch from Windows** saves that device's preference, hides its touch collection, and allows this app to
  keep reading it. Applying and restoring blocking asks for administrator approval.
- **Read touch for mappings while blocked** keeps touch mappings working after blocking. Untick it to block touch
  without the app reading the touch channel at all.
- Unblocking restores the device. If the app turned HidHide's global hiding on, it turns it back off.
- Quitting restores touch for connected devices without clearing their saved blocking preference. Opening the app
  or reconnecting a device reapplies its preference. Disconnected devices are left alone; closing to the tray keeps
  blocking active. If restoration fails or approval is declined, Quit keeps the app open so you can retry.
- Forced process termination, a crash, or Windows forcing shutdown can prevent restoration. Reopen the app and
  use **Allow touch again** or Quit with the device connected to restore it.
- If HidHide isn't installed, the button links to its download page.

## Requirements

- Windows 10 (version 2004) or later
- [Rust](https://rustup.rs) (stable, MSVC toolchain) to build; no other runtime is needed to run
- [HidHide](https://github.com/nefarius/HidHide/releases/latest), only for touch blocking

## Build and run

Build from the repository root on Windows. The runnable app always goes in `publish/`:

```powershell
./tools/Build.ps1
.\publish\InputDeviceInterceptor.exe
```

The exe is self-contained (fonts and icon are embedded). Use `publish/InputDeviceInterceptor.exe` for shortcuts
and startup registration. Quit the running app through its **Quit** button or tray menu before rebuilding if the
executable is locked. A release build takes a few minutes.

Checks (from `rust/`): `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`.

## Linux (in progress)

A rewrite in [Blood](https://github.com/anomalyco/blood) runs on Linux too. It has not been tried with many devices yet;
[`docs/blood-rewrite-progress.md`](docs/blood-rewrite-progress.md) says what is verified.

To build it on Debian or Ubuntu, install Blood 0.0.25, download
`wgpu-linux-x86_64-release.zip` of [wgpu-native v29](https://github.com/gfx-rs/wgpu-native/releases), and run:

```sh
sudo apt install clang-19 lld-19 libwayland-dev libxkbcommon-dev libxcb1-dev libxcb-randr0-dev \
    libfreetype-dev libharfbuzz-dev libfontconfig-dev libdbus-1-dev
sudo unzip wgpu-linux-x86_64-release.zip 'include/*' 'lib/*' -d /usr/local
tools/build-blood.sh
```

The result is the folder `blood/target/linux/`. Or take it from a run of the
["Blood builds" workflow](.github/workflows/blood.yml), under Artifacts. It needs a Vulkan driver,
and a distribution at least as new as the one it was built on. Try it without touching any device: `blood/target/linux/input-device-interceptor --demo`.

### Access to input devices

Linux doesn't let programs read or create input devices by default. Install the rule, then sign out and in again:

```sh
sudo cp packaging/linux/70-input-device-interceptor.rules /etc/udev/rules.d/
echo uinput | sudo tee /etc/modules-load.d/uinput.conf
sudo modprobe uinput
sudo udevadm control --reload && sudo udevadm trigger
```

The rule applies to every program you run: any of them can then read the keyboard.

Bluetooth names need `bluetoothctl` (BlueZ), and volumes need `pactl` (PulseAudio or PipeWire). There is no tray icon:
closing the window keeps the app running, and starting it again shows the window.

## Settings

Open **Settings** at the bottom of the sidebar to change application behavior (the theme can follow the system
or be set to light or dark):

- **Start with Windows** launches the app in the system tray when you sign in to your Windows account.
  This uses the current executable location; after moving the app, switch this off and on again.
- **Keep running in the tray when I close the window** is on by default. Closing the window keeps input
  mappings running. Double-click the tray icon, or right-click it and choose **Open**, to return.
- **Quit** in the header or the tray menu exits completely and stops mappings. With close-to-tray off,
  closing the window also exits. Touch is restored on exit; each device's blocking preference is retained for next time.

Preferences save immediately. Startup registration is stored in your Windows account's registry Run key.

Settings are saved in `%AppData%\InputDeviceInterceptor\`:

- `mappings.json`: your mapping rules
- `touch-block.json`: which touch collections are blocked
- `settings.json`: close-to-tray, theme and reduce-motion preferences

The app icon is `rust/app/assets/App.ico`; regenerate it with `./tools/Generate-Icon.ps1`.
Run `./tools/Test-App.ps1` after a build for a smoke check of tray start, close to tray, single instance and
Quit (requires an interactive Windows desktop; it uses a temporary settings folder). Touch-session logic is
covered by `cargo test`. Headless UI screenshots: `docs/ui-screens/`.
