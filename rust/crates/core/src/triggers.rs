//! A trigger identifies an input that can be mapped, as a stable string id:
//! `key:AF`, `hid:000C:00E9`, `mouse:0001`, `wheel:up`, `touch:up`, `drag:left`…

use crate::tables::{KeyTable, UsageTable};

/// Consumer usages that Windows turns into virtual-key presses (and that a keyboard hook can therefore block).
pub const CONSUMER_TO_VK: &[(u16, u16)] = &[
    (0xE9, 0xAF), // Volume Up
    (0xEA, 0xAE), // Volume Down
    (0xE2, 0xAD), // Mute
    (0xCD, 0xB3), // Play/Pause
    (0xB5, 0xB0), // Next Track
    (0xB6, 0xB1), // Previous Track
    (0xB7, 0xB2), // Stop
];

/// Mappable mouse buttons (`RI_MOUSE_*_DOWN` flag, name), in the order they are suggested.
pub const MOUSE_BUTTON_NAMES: &[(u16, &str)] = &[
    (0x0001, "Left click"),
    (0x0004, "Right click"),
    (0x0010, "Middle click"),
    (0x0040, "Back button (X1)"),
    (0x0100, "Forward button (X2)"),
];

/// The virtual key Windows synthesizes for a consumer usage, if any.
pub fn consumer_to_vk(usage: u16) -> Option<u16> {
    CONSUMER_TO_VK.iter().find(|c| c.0 == usage).map(|c| c.1)
}

/// `key:{vk:X2}`.
pub fn key(vk: u16) -> String {
    format!("key:{vk:02X}")
}

/// `hid:{page:X4}:{usage:X4}`.
pub fn hid(page: u16, usage: u16) -> String {
    format!("hid:{page:04X}:{usage:04X}")
}

/// `mouse:{flag:X4}` for a button-down flag.
pub fn mouse(button_flag: u16) -> String {
    format!("mouse:{button_flag:04X}")
}

/// `wheel:up`, `wheel:down`, `hwheel:right`, `hwheel:left`.
pub fn wheel(horizontal: bool, positive: bool) -> String {
    match (horizontal, positive) {
        (true, true) => "hwheel:right",
        (true, false) => "hwheel:left",
        (false, true) => "wheel:up",
        (false, false) => "wheel:down",
    }
    .to_owned()
}

/// `touch:{gesture}` or `drag:{gesture}`; `gesture` is tap, up, down, left or right.
pub fn gesture(touch: bool, gesture: &str) -> String {
    format!("{}:{gesture}", if touch { "touch" } else { "drag" })
}

/// Like .NET `Convert.ToUInt16(s, 16)` (optional `0x` prefix, case-insensitive), but `None` instead of throwing.
fn hex16(s: &str) -> Option<u16> {
    let s = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")).unwrap_or(s);
    if s.is_empty() {
        return None;
    }
    u16::from_str_radix(s, 16).ok()
}

/// Human label of a trigger (`Key: Volume Up`, `Volume Up (Consumer)`, `Touch: swipe up`...). Malformed ids
/// are returned unchanged (the C# app would have thrown).
pub fn describe(id: &str) -> String {
    let parts: Vec<&str> = id.split(':').collect();
    let part = |i: usize| parts.get(i).copied();
    match parts[0] {
        "key" => match part(1).and_then(hex16) {
            Some(vk) => format!("Key: {}", KeyTable::describe(vk).0),
            None => id.to_owned(),
        },
        "hid" => match (part(1).and_then(hex16), part(2).and_then(hex16)) {
            (Some(page), Some(usage)) => {
                format!(
                    "{} ({})",
                    UsageTable::describe(page, usage).0,
                    UsageTable::page_name(page)
                )
            }
            _ => id.to_owned(),
        },
        "mouse" => part(1)
            .and_then(hex16)
            .and_then(|f| MOUSE_BUTTON_NAMES.iter().find(|m| m.0 == f))
            .map(|m| m.1.to_owned())
            .unwrap_or_else(|| id.to_owned()),
        "wheel" | "hwheel" => match part(1) {
            Some(dir) => format!("Mouse wheel {dir}"),
            None => id.to_owned(),
        },
        "touch" => match part(1) {
            Some("tap") => "Touch: tap".to_owned(),
            Some(dir) => format!("Touch: swipe {dir}"),
            None => id.to_owned(),
        },
        "drag" => match part(1) {
            Some(dir) => format!("Mouse: drag {dir}"),
            None => id.to_owned(),
        },
        _ => id.to_owned(),
    }
}

/// The virtual key whose default action a keyboard hook can suppress for this trigger, if any.
pub fn blockable_vk(id: &str) -> Option<u16> {
    let mut parts = id.split(':');
    match parts.next()? {
        "key" => hex16(parts.next()?),
        "hid" => {
            let page = hex16(parts.next()?)?;
            let usage = hex16(parts.next()?)?;
            if page == 0x0C { consumer_to_vk(usage) } else { None }
        }
        _ => None,
    }
}

/// Whether a "block Windows default" option makes sense for this trigger.
pub fn can_block(id: &str) -> bool {
    blockable_vk(id).is_some()
}

/// Why a trigger's default action can't be blocked (shown as a hint next to the disabled option).
pub fn why_cant_block(id: &str) -> String {
    let parts: Vec<&str> = id.split(':').collect();
    match parts[0] {
        "touch" => "Touch is blocked for the whole device — use \"Block touch from Windows\" above".to_owned(),
        "hid" => {
            let page = parts.get(1).copied().and_then(hex16);
            let usage = parts.get(2).copied().and_then(hex16);
            match (page, usage) {
                (Some(p), Some(u)) if UsageTable::has_default_action(p, u) => {
                    "Windows handles this input internally; apps can't block it".to_owned()
                }
                _ => "Windows does nothing with this input, so there's nothing to block".to_owned(),
            }
        }
        _ => "Blocking mouse input isn't supported yet".to_owned(),
    }
}

/// Triggers worth offering for a device, based on the kinds of collections it exposes.
pub fn suggested<S: AsRef<str>>(collection_kinds: &[S]) -> Vec<String> {
    let mut out = Vec::new();
    if collection_kinds.iter().any(|k| k.as_ref().starts_with("Touch Screen")) {
        for g in ["up", "down", "left", "right", "tap"] {
            out.push(gesture(true, g));
        }
    }
    if collection_kinds.iter().any(|k| k.as_ref().starts_with("Consumer")) {
        for usage in [0xE9, 0xEA, 0xE2, 0xCD, 0xB5, 0xB6] {
            out.push(hid(0x0C, usage));
        }
    }
    if collection_kinds.iter().any(|k| k.as_ref() == "Mouse") {
        out.push(wheel(false, true));
        out.push(wheel(false, false));
        for &(flag, _) in MOUSE_BUTTON_NAMES {
            out.push(mouse(flag));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids() {
        assert_eq!(key(0xAF), "key:AF");
        assert_eq!(key(0x5), "key:05");
        assert_eq!(key(0x1AF), "key:1AF");
        assert_eq!(hid(0x0C, 0xE9), "hid:000C:00E9");
        assert_eq!(mouse(1), "mouse:0001");
        assert_eq!(wheel(false, true), "wheel:up");
        assert_eq!(wheel(false, false), "wheel:down");
        assert_eq!(wheel(true, true), "hwheel:right");
        assert_eq!(wheel(true, false), "hwheel:left");
        assert_eq!(gesture(true, "up"), "touch:up");
        assert_eq!(gesture(false, "left"), "drag:left");
    }

    #[test]
    fn describe_ids() {
        assert_eq!(describe("key:AF"), "Key: Volume Up");
        assert_eq!(describe("key:41"), "Key: A");
        assert_eq!(describe("hid:000C:00E9"), "Volume Up (Consumer)");
        assert_eq!(describe("hid:0009:0002"), "Button 2 (Button)");
        assert_eq!(describe("mouse:0001"), "Left click");
        assert_eq!(describe("mouse:0100"), "Forward button (X2)");
        assert_eq!(describe("mouse:0002"), "mouse:0002");
        assert_eq!(describe("wheel:up"), "Mouse wheel up");
        assert_eq!(describe("hwheel:left"), "Mouse wheel left");
        assert_eq!(describe("touch:tap"), "Touch: tap");
        assert_eq!(describe("touch:up"), "Touch: swipe up");
        assert_eq!(describe("drag:right"), "Mouse: drag right");
        assert_eq!(describe("other:x"), "other:x");
        assert_eq!(describe("key:zz"), "key:zz");
        assert_eq!(describe("hid:000C"), "hid:000C");
        assert_eq!(describe(""), "");
    }

    #[test]
    fn blocking() {
        assert_eq!(blockable_vk("key:AF"), Some(0xAF));
        assert_eq!(blockable_vk("hid:000C:00E9"), Some(0xAF));
        assert_eq!(blockable_vk("hid:000C:00B7"), Some(0xB2));
        assert_eq!(blockable_vk("hid:000C:0065"), None);
        assert_eq!(blockable_vk("hid:0007:00E9"), None);
        assert_eq!(blockable_vk("touch:up"), None);
        assert_eq!(blockable_vk("mouse:0001"), None);
        assert!(can_block("key:20"));
        assert!(!can_block("wheel:up"));
        assert_eq!(
            why_cant_block("touch:up"),
            "Touch is blocked for the whole device — use \"Block touch from Windows\" above"
        );
        assert_eq!(
            why_cant_block("hid:000C:006F"),
            "Windows handles this input internally; apps can't block it"
        );
        assert_eq!(
            why_cant_block("hid:000C:0065"),
            "Windows does nothing with this input, so there's nothing to block"
        );
        assert_eq!(
            why_cant_block("hid:0009:0001"),
            "Windows does nothing with this input, so there's nothing to block"
        );
        assert_eq!(why_cant_block("mouse:0001"), "Blocking mouse input isn't supported yet");
        assert_eq!(why_cant_block("drag:up"), "Blocking mouse input isn't supported yet");
        assert_eq!(consumer_to_vk(0xCD), Some(0xB3));
        assert_eq!(consumer_to_vk(0x65), None);
    }

    #[test]
    fn suggestions() {
        assert!(suggested::<&str>(&[]).is_empty());
        assert_eq!(
            suggested(&["Touch Screen (hidden from Windows)"]),
            ["touch:up", "touch:down", "touch:left", "touch:right", "touch:tap"]
        );
        assert_eq!(
            suggested(&["Consumer Control (media keys)", "Mouse"]),
            [
                "hid:000C:00E9",
                "hid:000C:00EA",
                "hid:000C:00E2",
                "hid:000C:00CD",
                "hid:000C:00B5",
                "hid:000C:00B6",
                "wheel:up",
                "wheel:down",
                "mouse:0001",
                "mouse:0004",
                "mouse:0010",
                "mouse:0040",
                "mouse:0100",
            ]
        );
        // "Mouse" must match exactly.
        assert!(suggested(&["Mouse (hidden from Windows)"]).is_empty());
    }
}
