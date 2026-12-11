//! `SendInput` helpers: scroll, key combos and replay, tagged with the app's extra-info signature
//! (port of `Mapping/InputSender.cs`).
//!
//! Every input carries [`SIGNATURE`] in `dwExtraInfo`, so the app's own low-level keyboard hook recognises it
//! and never holds it back. Input built here is the input of a mapping action or of a key the hook held back;
//! it reaches Raw Input as injected input (no device handle), which the mapping engine ignores.

use idi_core::mapping::Action;

#[cfg(windows)]
pub use imp::*;

/// `dwExtraInfo` of every input the app sends: "RING".
pub const SIGNATURE: usize = 0x5249_4E47;

/// Wheel units per notch (`WHEEL_DELTA`).
pub const WHEEL_DELTA: f64 = 120.0;

/// Virtual keys sent with `KEYEVENTF_EXTENDEDKEY` (same set as C#).
#[rustfmt::skip]
pub const EXTENDED_KEYS: [u16; 34] = [
    0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x28, // Page Up/Down, End, Home, arrows
    0x2C, 0x2D, 0x2E,                               // Print Screen, Insert, Delete
    0x5B, 0x5C, 0x5D,                               // Windows keys, Menu
    0xA3, 0xA5,                                     // right Ctrl / Alt
    0xA6, 0xA7, 0xA8, 0xA9, 0xAA, 0xAB, 0xAC,       // browser keys
    0xAD, 0xAE, 0xAF, 0xB0, 0xB1, 0xB2, 0xB3,       // volume / media keys
    0xB4, 0xB5, 0xB6, 0xB7,                         // launch keys
];

/// Whether `vk` is sent as an extended key.
pub fn is_extended(vk: u16) -> bool {
    EXTENDED_KEYS.contains(&vk)
}

/// Wheel units for `notches` (positive up): `round(notches × 120)` with ties to even, like C#'s
/// `Math.Round(double)`. Non-finite → 0; saturates at the `i32` range.
pub fn wheel_delta(notches: f64) -> i32 {
    let units = notches * WHEEL_DELTA;
    if !units.is_finite() {
        return 0;
    }
    units.round_ties_even().clamp(i32::MIN as f64, i32::MAX as f64) as i32
}

/// The key events of a combo, in order: modifiers down (Ctrl, Alt, Shift, Win), key down, key up, modifiers
/// up in reverse order. `(vk, up)`.
pub fn combo_keys(ctrl: bool, alt: bool, shift: bool, win: bool, vk: u16) -> Vec<(u16, bool)> {
    let modifiers: Vec<u16> = [(ctrl, 0x11), (alt, 0x12), (shift, 0x10), (win, 0x5B)]
        .into_iter()
        .filter_map(|(on, m)| on.then_some(m))
        .collect();
    let mut keys = Vec::with_capacity(modifiers.len() * 2 + 2);
    keys.extend(modifiers.iter().map(|&m| (m, false)));
    keys.push((vk, false));
    keys.push((vk, true));
    keys.extend(modifiers.iter().rev().map(|&m| (m, true)));
    keys
}

/// What a mapping action sends, for tests and logs.
pub fn describe_action(action: &Action) -> String {
    match *action {
        Action::Scroll { notches } => format!("wheel {:+}", wheel_delta(notches)),
        Action::KeyCombo {
            ctrl,
            alt,
            shift,
            win,
            vk,
        } => combo_keys(ctrl, alt, shift, win, vk)
            .iter()
            .map(|(vk, up)| format!("{vk:02X}{}", if *up { "↑" } else { "↓" }))
            .collect::<Vec<_>>()
            .join(" "),
    }
}

#[cfg(windows)]
mod imp {
    use idi_core::mapping::Action;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
        KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, MOUSEEVENTF_WHEEL, MOUSEINPUT, MapVirtualKeyW, SendInput, VIRTUAL_KEY,
    };

    use super::{SIGNATURE, combo_keys, is_extended, wheel_delta};

    /// A keyboard `INPUT` with the signature.
    pub fn keyboard_input(vk: u16, scan: u16, up: bool, extended: bool) -> INPUT {
        let mut flags = KEYBD_EVENT_FLAGS(0);
        if up {
            flags |= KEYEVENTF_KEYUP;
        }
        if extended {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(vk),
                    wScan: scan,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: SIGNATURE,
                },
            },
        }
    }

    /// A wheel `INPUT` with the signature.
    pub fn wheel_input(notches: f64) -> INPUT {
        INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: 0,
                    dy: 0,
                    mouseData: wheel_delta(notches) as u32,
                    dwFlags: MOUSEEVENTF_WHEEL,
                    time: 0,
                    dwExtraInfo: SIGNATURE,
                },
            },
        }
    }

    /// The scan code of a virtual key (`MapVirtualKeyW(MAPVK_VK_TO_VSC)`; 0 if none).
    pub fn scan_code(vk: u16) -> u16 {
        // SAFETY: pure lookup in the current keyboard layout.
        unsafe { MapVirtualKeyW(u32::from(vk), MAPVK_VK_TO_VSC) as u16 }
    }

    /// The inputs of a combo (see [`combo_keys`]), with scan codes from `scan_of` and the extended flag from
    /// [`is_extended`].
    pub fn combo_inputs(
        ctrl: bool,
        alt: bool,
        shift: bool,
        win: bool,
        vk: u16,
        scan_of: impl Fn(u16) -> u16,
    ) -> Vec<INPUT> {
        combo_keys(ctrl, alt, shift, win, vk)
            .into_iter()
            .map(|(vk, up)| keyboard_input(vk, scan_of(vk), up, is_extended(vk)))
            .collect()
    }

    fn send(inputs: &[INPUT]) -> bool {
        if inputs.is_empty() {
            return true;
        }
        // SAFETY: a valid slice of fully initialized INPUT structures.
        let sent = unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
        if sent as usize != inputs.len() {
            tracing::warn!(
                "SendInput sent {sent} of {} inputs: {}",
                inputs.len(),
                windows::core::Error::from_thread()
            );
            return false;
        }
        true
    }

    /// Scrolls the wheel: positive up, negative down; one notch = 120 wheel units ≈ 3 lines.
    pub fn scroll(notches: f64) -> bool {
        send(&[wheel_input(notches)])
    }

    /// Presses the modifiers (Ctrl, Alt, Shift, Win), taps `vk`, then releases everything in reverse order, in
    /// one `SendInput` call.
    pub fn key_combo(ctrl: bool, alt: bool, shift: bool, win: bool, vk: u16) -> bool {
        send(&combo_inputs(ctrl, alt, shift, win, vk, scan_code))
    }

    /// Replays a key event the hook held back (its original scan code and extended flag).
    pub fn replay(vk: u16, scan: u16, up: bool, extended: bool) -> bool {
        send(&[keyboard_input(vk, scan, up, extended)])
    }

    /// Replays a [`idi_core::key_block::Replay`].
    pub fn replay_key(r: idi_core::key_block::Replay) -> bool {
        replay(r.vk, r.scan, r.up, r.extended)
    }

    /// Performs a mapping action.
    pub fn perform(action: &Action) -> bool {
        match *action {
            Action::Scroll { notches } => scroll(notches),
            Action::KeyCombo {
                ctrl,
                alt,
                shift,
                win,
                vk,
            } => key_combo(ctrl, alt, shift, win, vk),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_rounding() {
        assert_eq!(wheel_delta(1.0), 120);
        assert_eq!(wheel_delta(-3.0), -360);
        assert_eq!(wheel_delta(0.5), 60);
        assert_eq!(wheel_delta(0.1), 12);
        assert_eq!(wheel_delta(-0.1), -12);
        assert_eq!(wheel_delta(1.0 / 3.0), 40);
        assert_eq!(wheel_delta(2.5), 300);
        // Exact ties round to even like .NET Math.Round: 1/16 × 120 = 7.5 → 8, 3/16 × 120 = 22.5 → 22.
        assert_eq!(wheel_delta(0.0625), 8);
        assert_eq!(wheel_delta(0.1875), 22);
        assert_eq!(wheel_delta(-0.1875), -22);
        assert_eq!(wheel_delta(100.0), 12_000);
        assert_eq!(wheel_delta(f64::NAN), 0);
        assert_eq!(wheel_delta(1e300), i32::MAX);
    }

    #[test]
    fn combo_order() {
        assert_eq!(
            combo_keys(false, false, false, false, 0x20),
            [(0x20, false), (0x20, true)]
        );
        assert_eq!(
            combo_keys(true, true, true, true, 0x41),
            [
                (0x11, false),
                (0x12, false),
                (0x10, false),
                (0x5B, false),
                (0x41, false),
                (0x41, true),
                (0x5B, true),
                (0x10, true),
                (0x12, true),
                (0x11, true),
            ]
        );
        assert_eq!(
            combo_keys(true, false, true, false, 0x7C),
            [
                (0x11, false),
                (0x10, false),
                (0x7C, false),
                (0x7C, true),
                (0x10, true),
                (0x11, true)
            ]
        );
    }

    #[test]
    fn extended_keys_match_csharp() {
        let expected: Vec<u16> = [0x21..=0x28u16, 0x2C..=0x2E, 0x5B..=0x5D, 0xA6..=0xB7]
            .into_iter()
            .flatten()
            .chain([0xA3, 0xA5])
            .collect();
        for vk in 0..=0xFFu16 {
            assert_eq!(is_extended(vk), expected.contains(&vk), "vk {vk:#x}");
        }
    }

    #[test]
    fn signature_is_ring() {
        assert_eq!(SIGNATURE.to_be_bytes()[4..], *b"RING");
    }

    #[test]
    fn action_descriptions() {
        assert_eq!(describe_action(&Action::Scroll { notches: -3.0 }), "wheel -360");
        assert_eq!(
            describe_action(&Action::KeyCombo {
                ctrl: true,
                alt: false,
                shift: false,
                win: false,
                vk: 0x41
            }),
            "11↓ 41↓ 41↑ 11↑"
        );
    }

    #[cfg(windows)]
    #[test]
    fn inputs_carry_flags_and_signature() {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            INPUT_KEYBOARD, INPUT_MOUSE, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MOUSEEVENTF_WHEEL,
        };

        let inputs = combo_inputs(true, false, false, true, 0x26, |vk| vk + 1);
        assert_eq!(inputs.len(), 6);
        let keys: Vec<_> = inputs
            .iter()
            .map(|i| {
                assert_eq!(i.r#type, INPUT_KEYBOARD);
                // SAFETY: keyboard inputs use the `ki` member.
                let ki = unsafe { i.Anonymous.ki };
                assert_eq!(ki.dwExtraInfo, SIGNATURE);
                assert_eq!(ki.wScan, ki.wVk.0 + 1);
                (
                    ki.wVk.0,
                    ki.dwFlags.contains(KEYEVENTF_KEYUP),
                    ki.dwFlags.contains(KEYEVENTF_EXTENDEDKEY),
                )
            })
            .collect();
        assert_eq!(
            keys,
            [
                (0x11, false, false), // Ctrl
                (0x5B, false, true),  // Win (extended)
                (0x26, false, true),  // Up arrow (extended)
                (0x26, true, true),
                (0x5B, true, true),
                (0x11, true, false),
            ]
        );

        let replay = keyboard_input(0x41, 0x1E, true, true);
        // SAFETY: keyboard input.
        let ki = unsafe { replay.Anonymous.ki };
        assert!(ki.dwFlags.contains(KEYEVENTF_KEYUP) && ki.dwFlags.contains(KEYEVENTF_EXTENDEDKEY));
        assert_eq!(ki.wScan, 0x1E);
        let plain = keyboard_input(0x41, 0x1E, false, false);
        // SAFETY: keyboard input.
        assert_eq!(unsafe { plain.Anonymous.ki }.dwFlags.0, 0);

        let wheel = wheel_input(-0.5);
        assert_eq!(wheel.r#type, INPUT_MOUSE);
        // SAFETY: mouse input.
        let mi = unsafe { wheel.Anonymous.mi };
        assert_eq!(mi.mouseData as i32, -60);
        assert_eq!(mi.dwFlags, MOUSEEVENTF_WHEEL);
        assert_eq!(mi.dwExtraInfo, SIGNATURE);
    }

    #[cfg(windows)]
    #[test]
    fn scan_codes_come_from_the_layout() {
        assert_eq!(scan_code(0x1B), 0x01); // Escape
        assert_eq!(scan_code(0x20), 0x39); // Space
    }
}
