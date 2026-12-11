//! Shortcut text (as `rune::Shortcut` prints it, e.g. `ctrl+shift+a`) to and from the
//! virtual-key code and modifiers a [`MappingRule`] stores.
//!
//! `rune`'s recorder captures physical keys; the rule stores a Windows virtual key (the same
//! codes the C# app stored in `KeyVk`). Only keys that have an unambiguous virtual key are
//! supported; the recorder refuses the rest with a message.

use idi_core::mapping::MappingRule;

/// Key names `rune::Shortcut` prints, paired with their virtual-key code.
const NAMED: &[(&str, u16)] = &[
    ("space", 0x20),
    ("enter", 0x0D),
    ("tab", 0x09),
    ("escape", 0x1B),
    ("backspace", 0x08),
    ("delete", 0x2E),
    ("insert", 0x2D),
    ("home", 0x24),
    ("end", 0x23),
    ("pageup", 0x21),
    ("pagedown", 0x22),
    ("left", 0x25),
    ("up", 0x26),
    ("right", 0x27),
    ("down", 0x28),
    ("printscreen", 0x2C),
    ("semicolon", 0xBA),
    ("equal", 0xBB),
    ("comma", 0xBC),
    ("minus", 0xBD),
    ("period", 0xBE),
    ("slash", 0xBF),
    ("backquote", 0xC0),
    ("bracketleft", 0xDB),
    ("backslash", 0xDC),
    ("bracketright", 0xDD),
    ("quote", 0xDE),
];

/// Modifiers and virtual key of a shortcut text, or `None` when its key has no virtual key here.
pub fn parse(text: &str) -> Option<(bool, bool, bool, bool, u16)> {
    let (mut ctrl, mut alt, mut shift, mut win) = (false, false, false, false);
    let mut key = None;
    for part in text.split('+') {
        match part {
            "ctrl" => ctrl = true,
            "alt" => alt = true,
            "shift" => shift = true,
            "super" => win = true,
            name => key = Some(vk_of(name)?),
        }
    }
    Some((ctrl, alt, shift, win, key?))
}

/// The shortcut text for a rule's modifiers and key, in the form `rune::Shortcut` parses.
pub fn text_of(rule: &MappingRule) -> Option<String> {
    let name = name_of(rule.key_vk)?;
    let mut out = String::new();
    for (on, m) in [
        (rule.ctrl, "ctrl"),
        (rule.alt, "alt"),
        (rule.shift, "shift"),
        (rule.win, "super"),
    ] {
        if on {
            out.push_str(m);
            out.push('+');
        }
    }
    out.push_str(&name);
    Some(out)
}

fn vk_of(name: &str) -> Option<u16> {
    let b = name.as_bytes();
    if b.len() == 1 && b[0].is_ascii_lowercase() {
        return Some(u16::from(b[0].to_ascii_uppercase()));
    }
    if b.len() == 1 && b[0].is_ascii_digit() {
        return Some(u16::from(b[0]));
    }
    if let Some(n) = name.strip_prefix('f').and_then(|n| n.parse::<u16>().ok())
        && (1..=24).contains(&n)
    {
        return Some(0x6F + n);
    }
    NAMED.iter().find(|(n, _)| *n == name).map(|(_, vk)| *vk)
}

fn name_of(vk: u16) -> Option<String> {
    match vk {
        0x41..=0x5A => Some(char::from(vk as u8).to_ascii_lowercase().to_string()),
        0x30..=0x39 => Some(char::from(vk as u8).to_string()),
        0x70..=0x87 => Some(format!("f{}", vk - 0x6F)),
        _ => NAMED.iter().find(|(_, v)| *v == vk).map(|(n, _)| (*n).to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_digits_function_and_named_keys_round_trip() {
        for text in [
            "a",
            "ctrl+shift+z",
            "alt+5",
            "f12",
            "super+f24",
            "ctrl+alt+space",
            "pagedown",
            "shift+bracketleft",
        ] {
            let (ctrl, alt, shift, win, vk) = parse(text).unwrap();
            let mut rule = MappingRule::default();
            (rule.ctrl, rule.alt, rule.shift, rule.win, rule.key_vk) = (ctrl, alt, shift, win, vk);
            assert_eq!(text_of(&rule).as_deref(), Some(text), "{text}");
        }
    }

    #[test]
    fn known_codes_match_windows() {
        assert_eq!(parse("a").unwrap().4, 0x41);
        assert_eq!(parse("0").unwrap().4, 0x30);
        assert_eq!(parse("f1").unwrap().4, 0x70);
        assert_eq!(parse("f24").unwrap().4, 0x87);
        assert_eq!(parse("ctrl+super+enter").unwrap(), (true, false, false, true, 0x0D));
    }

    #[test]
    fn keys_without_a_virtual_key_are_refused() {
        assert!(parse("ctrl+numpad7").is_none());
        assert!(parse("ctrl").is_none());
        let rule = MappingRule {
            key_vk: 0xAF,
            ..MappingRule::default()
        };
        assert!(text_of(&rule).is_none(), "media keys have no recorder text");
    }
}
