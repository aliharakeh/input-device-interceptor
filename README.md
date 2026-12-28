# Input Device Interceptor

A Windows app for seeing what an input device sends, and changing what it does. It was built for a Bluetooth
scroller ring (a small ring with buttons and a touch surface), but it works with any keyboard, mouse, media-key,
touch, gamepad or telephony HID device.

The app in `rust/` is the one to use. A rewrite in Blood that also runs on Linux is in `blood/` and still being tested:
see [Blood version](#blood-version-linux-and-windows-in-progress).

## Features

### Device list

- Lists paired Bluetooth devices first (Classic and LE entries of the same device are merged), with their
  connection state, followed by every input collection Windows reports.
- The sidebar shows each device with an event counter. If you don't know which entry is your device, press one of
  its buttons: its row pulses and its counter goes up.
- The eye button at the top right of a device moves it to the **Hidden** section at the bottom of the list. **Unhide**
  there brings it back.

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
- **Mappings** in the sidebar turns every mapping off at once without deleting them. It is on again after a restart.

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

### Default volume

Bluetooth devices with an audio output have a **Sound** tab, which shows their outputs and current volume.

- **Set volume when connected** saves a volume for the device. The app sets it when it starts and every time the
  device connects.
- **Apply now** sets it at once. **Use current volume** saves the volume the device has now.

## Requirements

- Windows 10 (version 2004) or later
- The [Microsoft Visual C++ runtime](https://aka.ms/vs/17/release/vc_redist.x64.exe), which most PCs already have
- [Rust](https://rustup.rs) (stable, MSVC toolchain) to build
- [HidHide](https://github.com/nefarius/HidHide/releases/latest), only for touch blocking

## Build and run

Build from the repository root on Windows. The runnable app always goes in `publish/`:

```powershell
./tools/Build.ps1
.\publish\InputDeviceInterceptor.exe
```

The exe is the only file (fonts and icon are embedded). Use `publish/InputDeviceInterceptor.exe` for shortcuts
and startup registration. Quit the running app through its **Quit** button or tray menu before rebuilding if the
executable is locked. A release build takes a few minutes.

Checks (from `rust/`): `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`.

## Blood version: Linux and Windows (in progress)

The rewrite in [Blood](https://github.com/anomalyco/blood) has the same screens and uses the same settings files. It
hasn't been tried with real devices yet; [`docs/blood-rewrite-progress.md`](docs/blood-rewrite-progress.md) says what is
verified and what is missing.

**Ready-made builds** are in the runs of the ["Blood builds" workflow](.github/workflows/blood.yml), under Artifacts
(sign in to GitHub to download them):

- Linux: unpack the `.tar.gz` and start `input-device-interceptor`. It needs a Vulkan driver, and a distribution at
  least as new as Ubuntu 24.04.
- Windows: unzip and start `InputDeviceInterceptor.exe`. Keep `vcruntime140.dll` beside it. Quit the Rust app first,
  because both use the same settings.

Add `--demo` to look around with made-up devices, without touching real ones.

### Build it

On Debian or Ubuntu, install Blood 0.0.25, download `wgpu-linux-x86_64-release.zip` of
[wgpu-native v29](https://github.com/gfx-rs/wgpu-native/releases), and run:

```sh
sudo apt install clang-19 lld-19 libwayland-dev libxkbcommon-dev libxcb1-dev libxcb-randr0-dev \
    libfreetype-dev libharfbuzz-dev libfontconfig-dev libdbus-1-dev
sudo unzip wgpu-linux-x86_64-release.zip 'include/*' 'lib/*' -d /usr/local
tools/build-blood.sh
```

The result is the folder `blood/target/linux/`.

On Windows, install Blood 0.0.25, LLVM and the Visual Studio C++ Build Tools with a Windows SDK, and run
`./tools/Build-Blood.ps1`. The result is the folder `blood/target/windows/`.

### Access to input devices on Linux

Linux doesn't let programs read or create input devices by default. Install the rule, then sign out and in again:

```sh
sudo cp packaging/linux/70-input-device-interceptor.rules /etc/udev/rules.d/
echo uinput | sudo tee /etc/modules-load.d/uinput.conf
sudo modprobe uinput
sudo udevadm control --reload && sudo udevadm trigger
```

The rule applies to every program you run: any of them can then read the keyboard.

Bluetooth names need `bluetoothctl` (BlueZ), and volumes need `pactl` (PulseAudio or PipeWire). There is no tray icon:
closing the window keeps the app running, and starting it again shows the window. Blocking touch needs neither HidHide nor
administrator approval.

## Settings

Open **Settings** at the bottom of the sidebar:

- **Start with Windows** launches the app in the system tray when you sign in to your Windows account.
  This uses the current executable location; after moving the app, switch this off and on again.
- **Close to tray** is on by default: closing the window keeps the app and its mappings running. Click the tray icon,
  or right-click it and choose **Open**, to return. With it off, closing the window quits.
- **Start minimized** opens the app hidden in the tray every time, not only when you sign in.
- **Graphics card** chooses the GPU that draws the window, after a restart. The Blood version doesn't have it.
- **Theme** follows the system or is always light or dark. **Reduce motion** turns animations off.
- **Sharper text (ClearType)**, only in the Blood version on Windows, is off by default because it takes about 50 MB more
  memory while the window is open. The window reopens in place when you switch it.
- **Quit**, here or in the tray menu, exits completely and stops mappings. Touch is restored on exit; each device's
  blocking preference is kept for next time.

On Linux, **Start when you sign in** and **Keep running when closed** take the place of the first two.

Preferences save immediately, in `%AppData%\InputDeviceInterceptor\` on Windows and `~/.config/InputDeviceInterceptor/`
(or `$XDG_CONFIG_HOME/InputDeviceInterceptor/`) on Linux:

- `mappings.json`: your mapping rules
- `touch-block.json`: which touch collections are blocked
- `volumes.json`: the default volume of each device
- `settings.json`: everything else, including hidden devices

Starting at sign-in is stored in your Windows account's registry Run key, or in
`~/.config/autostart/input-device-interceptor.desktop` on Linux.

The app icon is `rust/app/assets/App.ico`; regenerate it with `./tools/Generate-Icon.ps1`.
Run `./tools/Test-App.ps1` after a build for a smoke check of tray start, close to tray, single instance and
Quit (requires an interactive Windows desktop; it uses a temporary settings folder). Touch-session logic is
covered by `cargo test`. Headless UI screenshots: `docs/ui-screens/`.
