# Design and status

How the app is built, the rules for changing it, and what is tested and what is missing. The app replaced one in Rust, and that
one replaced one in C#; both are in the Git history.

## Layout

```
blood/
├─ workspace.blood, package.lock
├─ core/        idi.core      pure logic: decoding, gestures, mapping rules, key blocking, saved files
├─ platform/    idi.platform  input engine, Bluetooth, audio, touch and desktop of each system
│  └─ win/      idi.c         the Win32 calls and their test
└─ app/         idi.app       window, views, theme, start-up
```

- `idi.core` depends on neither the system nor the UI. `idi.platform` holds every system call. Only `idi.app` uses `ui`.
- In `idi.platform`, `linux_*` and `windows_*` files belong to one system; the rest is shared. Each system sits behind
  services, so both engines are tested with fakes on any machine. `app/main.blood` is the only place that chooses.
- C is allowed only where Blood can't express the call, in `blood/platform/win/idi.c`, which only carries data.
  Decisions stay in Blood.
- The saved JSON files keep the format of the earlier apps. A file that can't be read loads as defaults, the window says
  so, and the next save replaces it.
- Blood is pinned to 0.0.30. It is before 1.0, breaks compatibility between releases, and its Windows support is
  experimental, so upgrade it on purpose and in a commit of its own.

## How each system does it

| | Linux | Windows |
|---|---|---|
| Reading | `/dev/input/event*` | Raw Input |
| Stopping one device's input | takes the device (`EVIOCGRAB`) and passes the rest on through a virtual copy | keyboard hook holds keys back until Raw Input names the device, then swallows or sends them again |
| Sending | `/dev/uinput` | `SendInput` |
| Blocking touch | takes the touch device | HidHide, with approval; the app reads the hidden channel itself |
| Bluetooth | `bluetoothctl` | Plug and Play properties, every 3 seconds |
| Volume | `pactl` | Core Audio |
| Sign-in start | freedesktop autostart entry | Run key |
| In the background | no window; start the app again to show it | the same, and a tray icon |

- **Threads.** Mappings run on the input thread, so neither the window nor a slow lookup delays them. Bluetooth, volume
  and touch changes run on a second thread, so the approval prompt never delays input.
- **The Windows hook never waits for Blood.** It holds back only keys that some rule blocks, and lets everything pass when
  the app hasn't collected its input for a second. The release of a key that Windows saw go down always passes, so
  switching a rule on while its key is held can't leave the key stuck.
- **If the app crashes,** Linux gives the devices back by itself. On Windows, touch stays blocked until the app runs again.

## Memory

While the app is hidden it has no window: hiding closes it, which frees its graphics device and textures. Showing it opens
a new one with the same size, place and maximized state (on Linux the window manager chooses the place). What only the
window remembers, such as how far a list was scrolled, is lost.

Measured by `tools/Test-App.ps1` on Windows Server 2025 with software graphics, so a PC with a graphics card will differ:

| | In use | Reserved |
|---|---|---|
| Window open | 60 MB | 94 MB |
| Window open, with ClearType | 108 MB | 143 MB |
| Hidden | 5 MB | 36 MB (82 MB with ClearType) |
| Started hidden | 10 MB | 10 MB |

ClearType is off by default because Blood keeps three copies of a large glyph texture for it. Switching it reopens the
window, because the renderer frees them only then.

## Animation

Blood's `ui` moves things by itself: a style says that a node fades in, slides into place or blends to new colors, and
frames are drawn only until it rests, without running `draw` again. `arriving` and `passing` in `app/theme.blood` are the two styles for it.

- Sections, cards and rows only arrive. Fading out is for what floats over the rest (dialogs, menus, toasts), because Blood
  keeps a copy of such a node's content while it shows.
- The rows of the stream don't move: they come too often.
- Only the outermost new node moves, so what should arrive needs a parent that was there before.

## What is tested

- The unit tests cover the core, both engines, the touch worker, all parsers and the window's state, on both systems.
- GitHub Actions also starts the app on both. On Windows it tests the Win32 calls, the tray, a second start, the window's
  place and the memory.
- Under Wine 9 the whole Windows program was driven by hand: live input, a key blocked and turned into scrolling or a
  shortcut, mappings off, the sign-in entry, Quit. That needed stand-ins for two calls Wine lacks.

## Known gaps

- A shortcut is chosen with modifier buttons and a key list; the earlier app recorded it.
- The graphics card can't be chosen, because Blood's `ui` can't select one. A saved choice is kept but unused.
- The stream draws the newest 200 matching rows. Search and Copy cover all kept rows.
- Text uses the system's fonts.
- Linux has no tray icon.
- The Windows program isn't signed, so Windows may warn when it is first started.

## Working on Windows code from Linux

```sh
cd blood
blood build idi.app.main --emit-ir --target x86_64-pc-windows-msvc -o target/ir-win
../tools/check-windows-shim.sh   # compiles the Win32 calls with MinGW and runs their test under Wine
```

That checks types, code generation and the Win32 calls. Linking with Microsoft's tools happens in GitHub Actions.
