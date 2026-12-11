//! Names and default Windows behavior of virtual keys ([`KeyTable`]) and HID usages ([`UsageTable`]).

/// A name and what Windows does with it by default.
pub type Description = (String, String);

/// Names and default Windows behavior for keyboard virtual-key codes.
pub struct KeyTable;

const KEYS: &[(u16, &str, &str)] = &[
    (0x08, "Backspace", "Deletes the character before the cursor"),
    (0x09, "Tab", "Moves focus to the next control"),
    (0x0D, "Enter", "Activates the focused button / confirms / new line"),
    (0x10, "Shift", "Modifier — nothing on its own"),
    (0x11, "Ctrl", "Modifier — nothing on its own"),
    (0x12, "Alt", "Modifier — alone it focuses the app's menu bar"),
    (0x13, "Pause", "Pauses console output; rarely used"),
    (0x14, "Caps Lock", "Toggles capital letters"),
    (0x1B, "Escape", "Cancels / closes dialogs and menus, exits full screen"),
    (
        0x20,
        "Space",
        "Types a space; clicks the focused button; play/pause in most video players; page down in browsers",
    ),
    (0x21, "Page Up", "Scrolls up one page"),
    (0x22, "Page Down", "Scrolls down one page"),
    (0x23, "End", "Goes to the end of the line / page"),
    (0x24, "Home", "Goes to the start of the line / page"),
    (
        0x25,
        "Left arrow",
        "Moves the cursor/selection left; seeks back in many video players",
    ),
    (0x26, "Up arrow", "Moves the cursor/selection up; scrolls up a little"),
    (
        0x27,
        "Right arrow",
        "Moves the cursor/selection right; seeks forward in many video players",
    ),
    (
        0x28,
        "Down arrow",
        "Moves the cursor/selection down; scrolls down a little",
    ),
    (
        0x2C,
        "Print Screen",
        "Opens the Snipping Tool screen capture (Windows 11 default)",
    ),
    (0x2D, "Insert", "Toggles insert/overwrite mode"),
    (0x2E, "Delete", "Deletes the selection / next character"),
    (0x5B, "Left Windows", "Opens the Start menu"),
    (0x5C, "Right Windows", "Opens the Start menu"),
    (0x5D, "Menu (Apps)", "Opens the context menu"),
    (0x5F, "Sleep", "Puts the PC to sleep"),
    (0x90, "Num Lock", "Toggles the numeric keypad"),
    (0x91, "Scroll Lock", "Toggles scroll lock (mostly ignored)"),
    (0xA0, "Left Shift", "Modifier — nothing on its own"),
    (0xA1, "Right Shift", "Modifier — nothing on its own"),
    (0xA2, "Left Ctrl", "Modifier — nothing on its own"),
    (0xA3, "Right Ctrl", "Modifier — nothing on its own"),
    (0xA4, "Left Alt", "Modifier — alone it focuses the app's menu bar"),
    (0xA5, "Right Alt", "Modifier (AltGr on some layouts)"),
    (
        0xA6,
        "Browser Back",
        "Navigates back (browsers, File Explorer, Settings)",
    ),
    (0xA7, "Browser Forward", "Navigates forward"),
    (0xA8, "Browser Refresh", "Reloads the page"),
    (0xA9, "Browser Stop", "Stops loading the page"),
    (0xAA, "Browser Search", "Opens Windows Search"),
    (0xAB, "Browser Favorites", "Opens favorites/bookmarks in the browser"),
    (0xAC, "Browser Home", "Opens the default browser's home page"),
    (0xAD, "Volume Mute", "Toggles system mute and shows the volume flyout"),
    (
        0xAE,
        "Volume Down",
        "Lowers system volume (2% per press) and shows the volume flyout",
    ),
    (
        0xAF,
        "Volume Up",
        "Raises system volume (2% per press) and shows the volume flyout",
    ),
    (0xB0, "Next Track", "Skips to the next track in the active media app"),
    (
        0xB1,
        "Previous Track",
        "Goes to the previous track in the active media app",
    ),
    (0xB2, "Media Stop", "Stops playback in the active media app"),
    (
        0xB3,
        "Play/Pause",
        "Toggles play/pause in the active media app (Spotify, browser video, …)",
    ),
    (0xB4, "Launch Mail", "Opens the default mail app"),
    (0xB5, "Launch Media", "Opens the default media player"),
    (0xB6, "Launch App 1", "Opens File Explorer (This PC)"),
    (0xB7, "Launch App 2", "Opens Calculator"),
];

/// `System.Windows.Input.KeyInterop.KeyFromVirtualKey(vk).ToString()` for every VK that WPF knows, used as
/// the fallback name (generated from WPF on .NET 10).
const WPF_KEY_NAMES: &[(u16, &str)] = &[
    (0x03, "Cancel"),
    (0x08, "Back"),
    (0x09, "Tab"),
    (0x0C, "Clear"),
    (0x0D, "Return"),
    (0x10, "LeftShift"),
    (0x11, "LeftCtrl"),
    (0x12, "LeftAlt"),
    (0x13, "Pause"),
    (0x14, "Capital"),
    (0x15, "KanaMode"),
    (0x17, "JunjaMode"),
    (0x18, "FinalMode"),
    (0x19, "HanjaMode"),
    (0x1B, "Escape"),
    (0x1C, "ImeConvert"),
    (0x1D, "ImeNonConvert"),
    (0x1E, "ImeAccept"),
    (0x1F, "ImeModeChange"),
    (0x20, "Space"),
    (0x21, "PageUp"),
    (0x22, "Next"),
    (0x23, "End"),
    (0x24, "Home"),
    (0x25, "Left"),
    (0x26, "Up"),
    (0x27, "Right"),
    (0x28, "Down"),
    (0x29, "Select"),
    (0x2A, "Print"),
    (0x2B, "Execute"),
    (0x2C, "Snapshot"),
    (0x2D, "Insert"),
    (0x2E, "Delete"),
    (0x2F, "Help"),
    (0x5B, "LWin"),
    (0x5C, "RWin"),
    (0x5D, "Apps"),
    (0x5F, "Sleep"),
    (0x6A, "Multiply"),
    (0x6B, "Add"),
    (0x6C, "Separator"),
    (0x6D, "Subtract"),
    (0x6E, "Decimal"),
    (0x6F, "Divide"),
    (0x90, "NumLock"),
    (0x91, "Scroll"),
    (0xA0, "LeftShift"),
    (0xA1, "RightShift"),
    (0xA2, "LeftCtrl"),
    (0xA3, "RightCtrl"),
    (0xA4, "LeftAlt"),
    (0xA5, "RightAlt"),
    (0xA6, "BrowserBack"),
    (0xA7, "BrowserForward"),
    (0xA8, "BrowserRefresh"),
    (0xA9, "BrowserStop"),
    (0xAA, "BrowserSearch"),
    (0xAB, "BrowserFavorites"),
    (0xAC, "BrowserHome"),
    (0xAD, "VolumeMute"),
    (0xAE, "VolumeDown"),
    (0xAF, "VolumeUp"),
    (0xB0, "MediaNextTrack"),
    (0xB1, "MediaPreviousTrack"),
    (0xB2, "MediaStop"),
    (0xB3, "MediaPlayPause"),
    (0xB4, "LaunchMail"),
    (0xB5, "SelectMedia"),
    (0xB6, "LaunchApplication1"),
    (0xB7, "LaunchApplication2"),
    (0xBA, "Oem1"),
    (0xBB, "OemPlus"),
    (0xBC, "OemComma"),
    (0xBD, "OemMinus"),
    (0xBE, "OemPeriod"),
    (0xBF, "OemQuestion"),
    (0xC0, "Oem3"),
    (0xC1, "AbntC1"),
    (0xC2, "AbntC2"),
    (0xDB, "OemOpenBrackets"),
    (0xDC, "Oem5"),
    (0xDD, "Oem6"),
    (0xDE, "OemQuotes"),
    (0xDF, "Oem8"),
    (0xE2, "OemBackslash"),
    (0xE5, "ImeProcessed"),
    (0xF0, "OemAttn"),
    (0xF1, "OemFinish"),
    (0xF2, "OemCopy"),
    (0xF3, "DbeSbcsChar"),
    (0xF4, "OemEnlw"),
    (0xF5, "OemBackTab"),
    (0xF6, "DbeNoRoman"),
    (0xF7, "DbeEnterWordRegisterMode"),
    (0xF8, "DbeEnterImeConfigureMode"),
    (0xF9, "EraseEof"),
    (0xFA, "Play"),
    (0xFB, "DbeNoCodeInput"),
    (0xFC, "NoName"),
    (0xFD, "Pa1"),
    (0xFE, "OemClear"),
];

impl KeyTable {
    /// Name and default behavior of a virtual key.
    pub fn describe(vk: u16) -> Description {
        if let Some(&(_, name, behavior)) = KEYS.iter().find(|k| k.0 == vk) {
            return (name.to_owned(), behavior.to_owned());
        }
        if (0x30..=0x39).contains(&vk) || (0x41..=0x5A).contains(&vk) {
            let c = vk as u8 as char;
            return (
                c.to_string(),
                format!("Types '{c}' in the focused text field (may trigger app shortcuts)"),
            );
        }
        if (0x60..=0x69).contains(&vk) {
            let n = vk - 0x60;
            return (
                format!("Numpad {n}"),
                format!("Types '{n}' (or navigates when Num Lock is off)"),
            );
        }
        if (0x70..=0x87).contains(&vk) {
            return (
                format!("F{}", vk - 0x6F),
                "Function key — app specific (F1 help, F5 refresh, F11 full screen…)".to_owned(),
            );
        }
        let name = WPF_KEY_NAMES
            .iter()
            .find(|k| k.0 == vk)
            .map(|k| k.1.to_owned())
            .unwrap_or_else(|| format!("VK 0x{vk:02X}"));
        (name, "No well-known default — depends on the focused app".to_owned())
    }

    /// Just the name of a virtual key.
    pub fn name(vk: u16) -> String {
        Self::describe(vk).0
    }
}

/// Names and default Windows behavior for HID usages (see the USB HID Usage Tables spec).
pub struct UsageTable;

const APP_COMMAND: &str = " (sent to the focused app as WM_APPCOMMAND)";

/// (page, usage, name, behavior); behaviors ending in `+` get [`APP_COMMAND`] appended.
const USAGES: &[(u16, u16, &str, &str)] = &[
    // Generic Desktop (0x01)
    (0x01, 0x30, "X axis", "Horizontal position / movement"),
    (0x01, 0x31, "Y axis", "Vertical position / movement"),
    (0x01, 0x32, "Z axis", "Axis — used by games"),
    (0x01, 0x38, "Wheel", "Vertical scroll"),
    (0x01, 0x39, "Hat switch", "D-pad direction — used by games"),
    (
        0x01,
        0x81,
        "System Power Down",
        "Runs the power-button action (sleep / shut down, per power settings)",
    ),
    (0x01, 0x82, "System Sleep", "Puts the PC to sleep"),
    (0x01, 0x83, "System Wake Up", "Wakes the PC"),
    (0x01, 0x90, "D-pad Up", "Used by games"),
    (0x01, 0x91, "D-pad Down", "Used by games"),
    (0x01, 0x92, "D-pad Right", "Used by games"),
    (0x01, 0x93, "D-pad Left", "Used by games"),
    // Keyboard page (0x07), when a keyboard shows up as a raw HID collection
    (0x07, 0x28, "Enter", "Activates / confirms"),
    (0x07, 0x29, "Escape", "Cancels / closes"),
    (0x07, 0x2C, "Space", "Types a space / play-pause in video players"),
    (0x07, 0x4A, "Home", "Goes to the start"),
    (0x07, 0x4B, "Page Up", "Scrolls up one page"),
    (0x07, 0x4D, "End", "Goes to the end"),
    (0x07, 0x4E, "Page Down", "Scrolls down one page"),
    (0x07, 0x4F, "Right arrow", "Moves right"),
    (0x07, 0x50, "Left arrow", "Moves left"),
    (0x07, 0x51, "Down arrow", "Moves down"),
    (0x07, 0x52, "Up arrow", "Moves up"),
    (0x07, 0x7F, "Mute", "Toggles system mute"),
    (0x07, 0x80, "Volume Up", "Raises system volume"),
    (0x07, 0x81, "Volume Down", "Lowers system volume"),
    // Telephony (0x0B)
    (
        0x0B,
        0x20,
        "Hook Switch",
        "Answer / hang up — used by Teams/Zoom, ignored by Windows itself",
    ),
    (0x0B, 0x21, "Flash", "Call flash — used by calling apps"),
    (0x0B, 0x24, "Redial", "Used by calling apps"),
    (0x0B, 0x2F, "Phone Mute", "Mic mute — used by Teams/Zoom"),
    // Consumer (0x0C)
    (
        0x0C,
        0x30,
        "Power",
        "Runs the power-button action (sleep / shut down, per power settings)",
    ),
    (0x0C, 0x32, "Sleep", "Puts the PC to sleep"),
    (0x0C, 0x40, "Menu", "No default action on Windows"),
    (0x0C, 0x41, "Menu Pick", "No default action on Windows"),
    (0x0C, 0x42, "Menu Up", "No default action on Windows"),
    (0x0C, 0x43, "Menu Down", "No default action on Windows"),
    (0x0C, 0x44, "Menu Left", "No default action on Windows"),
    (0x0C, 0x45, "Menu Right", "No default action on Windows"),
    (0x0C, 0x46, "Menu Escape", "No default action on Windows"),
    (
        0x0C,
        0x65,
        "Camera Shutter (Snapshot)",
        "No default action on Windows (phones take a photo) — common on selfie remotes/rings",
    ),
    (
        0x0C,
        0x6F,
        "Brightness Up",
        "Increases display brightness (laptops / supported monitors)",
    ),
    (
        0x0C,
        0x70,
        "Brightness Down",
        "Decreases display brightness (laptops / supported monitors)",
    ),
    (0x0C, 0xB0, "Play", "Starts playback in the active media app"),
    (0x0C, 0xB1, "Pause", "Pauses playback in the active media app"),
    (0x0C, 0xB2, "Record", "Starts recording in apps that support it"),
    (0x0C, 0xB3, "Fast Forward", "Fast-forwards in the active media app"),
    (0x0C, 0xB4, "Rewind", "Rewinds in the active media app"),
    (
        0x0C,
        0xB5,
        "Next Track",
        "Skips to the next track in the active media app",
    ),
    (
        0x0C,
        0xB6,
        "Previous Track",
        "Goes to the previous track in the active media app",
    ),
    (0x0C, 0xB7, "Stop", "Stops playback in the active media app"),
    (0x0C, 0xB8, "Eject", "Ejects the optical drive"),
    (
        0x0C,
        0xCD,
        "Play/Pause",
        "Toggles play/pause in the active media app (Spotify, browser video, …)",
    ),
    (
        0x0C,
        0xCF,
        "Voice Command",
        "Starts voice input on some Windows versions; often ignored",
    ),
    (
        0x0C,
        0xE0,
        "Volume (relative)",
        "Changes system volume by the reported amount",
    ),
    (0x0C, 0xE2, "Mute", "Toggles system mute and shows the volume flyout"),
    (
        0x0C,
        0xE9,
        "Volume Up",
        "Raises system volume (2% per press) and shows the volume flyout",
    ),
    (
        0x0C,
        0xEA,
        "Volume Down",
        "Lowers system volume (2% per press) and shows the volume flyout",
    ),
    (0x0C, 0x183, "AL Media Player", "Opens the default media player"),
    (0x0C, 0x18A, "AL Email", "Opens the default mail app"),
    (0x0C, 0x192, "AL Calculator", "Opens Calculator"),
    (0x0C, 0x194, "AL File Explorer", "Opens File Explorer (This PC)"),
    (0x0C, 0x196, "AL Browser", "Opens the default web browser"),
    (0x0C, 0x19E, "AL Lock", "Locks the PC"),
    (0x0C, 0x201, "AC New", "New document+"),
    (0x0C, 0x202, "AC Open", "Open+"),
    (0x0C, 0x203, "AC Close", "Close+"),
    (0x0C, 0x207, "AC Save", "Save+"),
    (0x0C, 0x208, "AC Print", "Print+"),
    (0x0C, 0x21A, "AC Undo", "Undo+"),
    (0x0C, 0x21B, "AC Copy", "Copy+"),
    (0x0C, 0x21C, "AC Cut", "Cut+"),
    (0x0C, 0x21D, "AC Paste", "Paste+"),
    (0x0C, 0x221, "AC Search", "Opens Windows Search"),
    (0x0C, 0x223, "AC Home", "Opens the browser home page"),
    (0x0C, 0x224, "AC Back", "Navigates back+"),
    (0x0C, 0x225, "AC Forward", "Navigates forward+"),
    (0x0C, 0x226, "AC Stop", "Stops loading+"),
    (0x0C, 0x227, "AC Refresh", "Reloads+"),
    (0x0C, 0x22A, "AC Bookmarks", "Opens favorites+"),
    (0x0C, 0x22D, "AC Zoom In", "Usually ignored by Windows"),
    (0x0C, 0x22E, "AC Zoom Out", "Usually ignored by Windows"),
    (0x0C, 0x233, "AC Scroll Up", "Usually ignored by Windows"),
    (0x0C, 0x234, "AC Scroll Down", "Usually ignored by Windows"),
    (
        0x0C,
        0x238,
        "AC Pan",
        "Horizontal scroll (when part of a mouse); otherwise ignored",
    ),
    (0x0C, 0x279, "AC Redo", "Redo+"),
    // Digitizer (0x0D)
    (0x0D, 0x30, "Tip Pressure", "Pen pressure"),
    (0x0D, 0x32, "In Range", "Finger/pen is near the surface"),
    (0x0D, 0x33, "Touch", "Finger touching the surface"),
    (
        0x0D,
        0x42,
        "Tip Switch (touch)",
        "Finger/pen touching the surface — Windows treats it as a tap/drag on the screen",
    ),
    (0x0D, 0x44, "Barrel Switch", "Pen side button — right-click"),
    (0x0D, 0x45, "Eraser", "Pen eraser"),
    (0x0D, 0x47, "Confidence", "Contact is a real finger (not a palm)"),
    (0x0D, 0x48, "Contact Width", "Touch contact size"),
    (0x0D, 0x49, "Contact Height", "Touch contact size"),
    (0x0D, 0x51, "Contact ID", "Identifies each finger in multi-touch"),
    (0x0D, 0x54, "Contact Count", "Number of fingers in this report"),
    (0x0D, 0x56, "Scan Time", "Timestamp"),
];

/// Consumer usages we can name but that Windows does nothing with.
const CONSUMER_WITHOUT_ACTION: &[u16] = &[
    0x40, 0x41, 0x42, 0x43, 0x44, 0x45, 0x46, 0x65, 0xB2, 0xCF, 0x22D, 0x22E, 0x233, 0x234, 0x238,
];

fn known_usage(page: u16, usage: u16) -> Option<Description> {
    USAGES
        .iter()
        .find(|u| u.0 == page && u.1 == usage)
        .map(|&(_, _, name, behavior)| {
            let behavior = match behavior.strip_suffix('+') {
                Some(b) => format!("{b}{APP_COMMAND}"),
                None => behavior.to_owned(),
            };
            (name.to_owned(), behavior)
        })
}

impl UsageTable {
    /// Human name of a usage page (`Consumer`, `Vendor`, `Page 0x42`...).
    pub fn page_name(page: u16) -> String {
        match page {
            0x01 => "Generic Desktop".to_owned(),
            0x06 => "Generic Device".to_owned(),
            0x07 => "Keyboard".to_owned(),
            0x08 => "LED".to_owned(),
            0x09 => "Button".to_owned(),
            0x0B => "Telephony".to_owned(),
            0x0C => "Consumer".to_owned(),
            0x0D => "Digitizer".to_owned(),
            p if p >= 0xFF00 => "Vendor".to_owned(),
            p => format!("Page 0x{p:02X}"),
        }
    }

    /// Human name for a top-level collection, i.e. what kind of device it pretends to be.
    pub fn collection_name(page: u16, usage: u16) -> String {
        match (page, usage) {
            (0x01, 0x02) => "Mouse".to_owned(),
            (0x01, 0x04) => "Joystick".to_owned(),
            (0x01, 0x05) => "Gamepad".to_owned(),
            (0x01, 0x06) => "Keyboard".to_owned(),
            (0x01, 0x0C) => "Wireless Radio Controls (airplane mode key)".to_owned(),
            (0x01, 0x80) => "System Control".to_owned(),
            (0x0B, _) => "Telephony".to_owned(),
            (0x0C, 0x01) => "Consumer Control (media keys)".to_owned(),
            (0x0D, 0x02) => "Pen".to_owned(),
            (0x0D, 0x04) => "Touch Screen".to_owned(),
            (0x0D, 0x05) => "Touch Pad".to_owned(),
            _ => format!("{} collection 0x{usage:02X}", Self::page_name(page)),
        }
    }

    /// Name and default behavior of a usage.
    pub fn describe(page: u16, usage: u16) -> Description {
        if let Some(known) = known_usage(page, usage) {
            return known;
        }
        match page {
            0x09 => (
                format!("Button {usage}"),
                "Generic HID button — Windows has no default action (games/apps may read it)".to_owned(),
            ),
            0x07 if (0x04..=0x1D).contains(&usage) => {
                let c = (b'A' + (usage - 0x04) as u8) as char;
                (c.to_string(), format!("Types '{c}'"))
            }
            0x07 if (0x1E..=0x27).contains(&usage) => {
                let n = (usage - 0x1D) % 10;
                (n.to_string(), format!("Types '{n}'"))
            }
            p if p >= 0xFF00 => (
                format!("Vendor 0x{usage:02X}"),
                "Vendor-defined — only the manufacturer's app understands it; Windows ignores it".to_owned(),
            ),
            _ => (
                format!("{} 0x{usage:02X}", Self::page_name(page)),
                "No known default behavior on Windows".to_owned(),
            ),
        }
    }

    /// Whether Windows itself performs an action for this usage (volume, media, navigation, typing…).
    pub fn has_default_action(page: u16, usage: u16) -> bool {
        match page {
            0x01 => (0x81..=0x83).contains(&usage), // power / sleep / wake; axes and d-pads are for games
            0x07 => true,                           // keyboard keys always type or navigate
            0x0C => USAGES.iter().any(|u| u.0 == page && u.1 == usage) && !CONSUMER_WITHOUT_ACTION.contains(&usage),
            _ => false, // buttons, telephony, digitizer bookkeeping, vendor pages
        }
    }

    /// Usages that describe position/geometry rather than a deliberate button action.
    pub fn is_movement(page: u16, usage: u16) -> bool {
        page == 0x0D || (page == 0x01 && (0x30..=0x36).contains(&usage))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(vk: u16) -> String {
        KeyTable::describe(vk).0
    }

    #[test]
    fn key_table_known_and_ranges() {
        assert_eq!(KeyTable::describe(0xAF).0, "Volume Up");
        assert_eq!(
            KeyTable::describe(0xAF).1,
            "Raises system volume (2% per press) and shows the volume flyout"
        );
        assert_eq!(name(0x41), "A");
        assert_eq!(
            KeyTable::describe(0x5A).1,
            "Types 'Z' in the focused text field (may trigger app shortcuts)"
        );
        assert_eq!(name(0x30), "0");
        assert_eq!(
            KeyTable::describe(0x65),
            (
                "Numpad 5".into(),
                "Types '5' (or navigates when Num Lock is off)".into()
            )
        );
        assert_eq!(name(0x70), "F1");
        assert_eq!(name(0x87), "F24");
        assert_eq!(
            KeyTable::describe(0x7B).1,
            "Function key — app specific (F1 help, F5 refresh, F11 full screen…)"
        );
    }

    #[test]
    fn key_table_wpf_fallbacks() {
        assert_eq!(name(0x6B), "Add");
        assert_eq!(name(0xBA), "Oem1");
        assert_eq!(name(0xBB), "OemPlus");
        assert_eq!(name(0x0C), "Clear");
        assert_eq!(name(0x01), "VK 0x01");
        assert_eq!(name(0xFF), "VK 0xFF");
        assert_eq!(name(0x100), "VK 0x100");
        assert_eq!(
            KeyTable::describe(0x6B).1,
            "No well-known default — depends on the focused app"
        );
    }

    #[test]
    fn usage_table_names() {
        assert_eq!(UsageTable::describe(0x0C, 0xE9).0, "Volume Up");
        assert_eq!(
            UsageTable::describe(0x0C, 0x21B).1,
            "Copy (sent to the focused app as WM_APPCOMMAND)"
        );
        assert_eq!(
            UsageTable::describe(0x09, 3),
            (
                "Button 3".into(),
                "Generic HID button — Windows has no default action (games/apps may read it)".into()
            )
        );
        assert_eq!(UsageTable::describe(0x07, 0x04), ("A".into(), "Types 'A'".into()));
        assert_eq!(UsageTable::describe(0x07, 0x1D).0, "Z");
        assert_eq!(UsageTable::describe(0x07, 0x1E).0, "1");
        assert_eq!(UsageTable::describe(0x07, 0x27), ("0".into(), "Types '0'".into()));
        assert_eq!(UsageTable::describe(0xFF00, 0x01).0, "Vendor 0x01");
        assert_eq!(UsageTable::describe(0x0C, 0x123).0, "Consumer 0x123");
        assert_eq!(
            UsageTable::describe(0x42, 0x05),
            ("Page 0x42 0x05".into(), "No known default behavior on Windows".into())
        );
    }

    #[test]
    fn page_and_collection_names() {
        assert_eq!(UsageTable::page_name(0x0C), "Consumer");
        assert_eq!(UsageTable::page_name(0xFF42), "Vendor");
        assert_eq!(UsageTable::page_name(0x20), "Page 0x20");
        assert_eq!(UsageTable::collection_name(0x0D, 0x04), "Touch Screen");
        assert_eq!(UsageTable::collection_name(0x0B, 0x05), "Telephony");
        assert_eq!(UsageTable::collection_name(0x0C, 0x01), "Consumer Control (media keys)");
        assert_eq!(UsageTable::collection_name(0xFF00, 0x01), "Vendor collection 0x01");
        assert_eq!(
            UsageTable::collection_name(0x01, 0x07),
            "Generic Desktop collection 0x07"
        );
    }

    #[test]
    fn default_actions_and_movement() {
        assert!(UsageTable::has_default_action(0x0C, 0xE9));
        assert!(!UsageTable::has_default_action(0x0C, 0x65)); // camera shutter
        assert!(!UsageTable::has_default_action(0x0C, 0x123)); // unknown consumer
        assert!(UsageTable::has_default_action(0x07, 0x99));
        assert!(UsageTable::has_default_action(0x01, 0x82));
        assert!(!UsageTable::has_default_action(0x01, 0x30));
        assert!(!UsageTable::has_default_action(0x09, 1));
        assert!(!UsageTable::has_default_action(0x0D, 0x42));
        assert!(UsageTable::is_movement(0x0D, 0x42));
        assert!(UsageTable::is_movement(0x01, 0x30));
        assert!(UsageTable::is_movement(0x01, 0x36));
        assert!(!UsageTable::is_movement(0x01, 0x38));
        assert!(!UsageTable::is_movement(0x0C, 0xE0));
    }
}
