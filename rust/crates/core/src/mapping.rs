//! Mapping rules ("when this device sends this trigger, do that") and the [`MappingEngine`] that matches them.
//! Actions are returned as data ([`Action`]); the platform performs them with `SendInput`.

use std::collections::HashSet;
use std::fmt;
use std::sync::OnceLock;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::key_block::BlockPolicy;
use crate::model::{DeviceInfo, Guid, InputEvent};
use crate::tables::KeyTable;
use crate::text;
use crate::triggers;

/// What a rule does (serialized as its name, like .NET's `JsonStringEnumConverter`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum MappingOperation {
    BlockOnly,
    ScrollUp,
    #[default]
    ScrollDown,
    Keyboard,
}

impl MappingOperation {
    pub const ALL: [MappingOperation; 4] = [
        MappingOperation::BlockOnly,
        MappingOperation::ScrollUp,
        MappingOperation::ScrollDown,
        MappingOperation::Keyboard,
    ];

    /// The JSON name (`BlockOnly`, `ScrollUp`, `ScrollDown`, `Keyboard`).
    pub fn as_str(self) -> &'static str {
        match self {
            MappingOperation::BlockOnly => "BlockOnly",
            MappingOperation::ScrollUp => "ScrollUp",
            MappingOperation::ScrollDown => "ScrollDown",
            MappingOperation::Keyboard => "Keyboard",
        }
    }

    /// The UI label (`Scroll down`, `Keyboard shortcut`...).
    pub fn label(self) -> &'static str {
        MappingOptions::OPERATIONS
            .iter()
            .find(|o| o.1 == self)
            .map(|o| o.0)
            .unwrap_or("")
    }
}

impl fmt::Display for MappingOperation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl Serialize for MappingOperation {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for MappingOperation {
    /// Accepts the name (case-insensitive) or the numeric value, like `JsonStringEnumConverter`.
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<MappingOperation, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Name(String),
            Number(i64),
        }
        match Raw::deserialize(d)? {
            Raw::Name(name) => MappingOperation::ALL
                .into_iter()
                .find(|o| o.as_str().eq_ignore_ascii_case(name.trim()))
                .ok_or_else(|| serde::de::Error::custom(format!("unknown MappingOperation {name:?}"))),
            Raw::Number(n) => usize::try_from(n)
                .ok()
                .and_then(|i| MappingOperation::ALL.get(i).copied())
                .ok_or_else(|| serde::de::Error::custom(format!("unknown MappingOperation {n}"))),
        }
    }
}

fn null_as_empty<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(Option::<String>::deserialize(d)?.unwrap_or_default())
}

/// "When this device sends `trigger_id`, do `operation`." Serialized exactly like the C# `MappingRule`
/// (PascalCase, same property order). Missing properties take the C# defaults.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct MappingRule {
    pub id: Guid,
    /// `bt:{containerId}` for a Bluetooth device, `dev:{path}` for a single input collection.
    #[serde(deserialize_with = "null_as_empty")]
    pub device_key: String,
    #[serde(deserialize_with = "null_as_empty")]
    pub device_name: String,
    #[serde(deserialize_with = "null_as_empty")]
    pub trigger_id: String,
    pub enabled: bool,
    pub block_default: bool,
    /// Notches for scroll operations.
    pub scroll_amount: f64,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    pub key_vk: u16,
    pub operation: MappingOperation,
}

impl Default for MappingRule {
    fn default() -> Self {
        MappingRule {
            id: Guid::new_v4(),
            device_key: String::new(),
            device_name: String::new(),
            trigger_id: String::new(),
            enabled: true,
            block_default: false,
            scroll_amount: 3.0,
            ctrl: false,
            alt: false,
            shift: false,
            win: false,
            key_vk: 0x20,
            operation: MappingOperation::ScrollDown,
        }
    }
}

impl MappingRule {
    /// A new rule with a fresh id and the C# defaults (scroll down 3, Space for shortcuts).
    pub fn new(device_key: impl Into<String>, device_name: impl Into<String>, trigger_id: impl Into<String>) -> Self {
        MappingRule {
            device_key: device_key.into(),
            device_name: device_name.into(),
            trigger_id: trigger_id.into(),
            ..MappingRule::default()
        }
    }

    pub fn is_scroll(&self) -> bool {
        matches!(
            self.operation,
            MappingOperation::ScrollUp | MappingOperation::ScrollDown
        )
    }

    pub fn is_keyboard(&self) -> bool {
        self.operation == MappingOperation::Keyboard
    }

    /// Human label of the trigger.
    pub fn trigger_label(&self) -> String {
        triggers::describe(&self.trigger_id)
    }

    /// Whether "block Windows default" is possible for this trigger.
    pub fn can_block(&self) -> bool {
        triggers::can_block(&self.trigger_id)
    }

    /// Tooltip of the "block Windows default" option.
    pub fn block_hint(&self) -> String {
        if self.can_block() {
            "Stop Windows' default action for this input (only for this device)".to_owned()
        } else {
            triggers::why_cant_block(&self.trigger_id)
        }
    }

    /// `Scroll up 2.5`, `Scroll down 3`, `Ctrl+Shift+A` or `Nothing`.
    pub fn summary(&self) -> String {
        match self.operation {
            MappingOperation::ScrollUp => format!("Scroll up {}", text::fixed(self.scroll_amount, 2)),
            MappingOperation::ScrollDown => format!("Scroll down {}", text::fixed(self.scroll_amount, 2)),
            MappingOperation::Keyboard => self.key_combo_text(),
            MappingOperation::BlockOnly => "Nothing".to_owned(),
        }
    }

    /// `Ctrl+Alt+Shift+Win+Key` with only the modifiers that are set.
    pub fn key_combo_text(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        for (on, name) in [
            (self.ctrl, "Ctrl"),
            (self.alt, "Alt"),
            (self.shift, "Shift"),
            (self.win, "Win"),
        ] {
            if on {
                parts.push(name.to_owned());
            }
        }
        parts.push(MappingOptions::key_name(self.key_vk));
        parts.join("+")
    }

    /// The action this rule performs, if any (`BlockOnly` performs none). Scroll amounts are clamped to
    /// 0.1..=100 notches; negative is down.
    pub fn action(&self) -> Option<Action> {
        match self.operation {
            MappingOperation::ScrollUp => Some(Action::Scroll {
                notches: self.scroll_amount.clamp(0.1, 100.0),
            }),
            MappingOperation::ScrollDown => Some(Action::Scroll {
                notches: -self.scroll_amount.clamp(0.1, 100.0),
            }),
            MappingOperation::Keyboard => Some(Action::KeyCombo {
                ctrl: self.ctrl,
                alt: self.alt,
                shift: self.shift,
                win: self.win,
                vk: self.key_vk,
            }),
            MappingOperation::BlockOnly => None,
        }
    }
}

/// Something the platform must do with `SendInput`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    /// Wheel notches (positive up, negative down); one notch = 120 wheel units ≈ 3 lines.
    Scroll { notches: f64 },
    /// Press the modifiers, tap `vk`, release everything in reverse order.
    KeyCombo {
        ctrl: bool,
        alt: bool,
        shift: bool,
        win: bool,
        vk: u16,
    },
}

/// A rule that matched an input, with the action to perform.
#[derive(Clone, Debug, PartialEq)]
pub struct FiredRule {
    pub rule: MappingRule,
    pub action: Option<Action>,
}

/// Rewrites an event's texts after rules fired (the C# main window did this): `Pressed → Scroll down 3`,
/// behavior says whether Windows' default was blocked, and the event counts as applied.
pub fn apply_fired(event: &mut InputEvent, fired: &[FiredRule]) {
    if fired.is_empty() {
        return;
    }
    let summary = fired.iter().map(|f| f.rule.summary()).collect::<Vec<_>>().join(", ");
    let blocked = fired.iter().any(|f| f.rule.block_default && f.rule.can_block());
    event.action = format!("{} → {summary}", event.action);
    event.behavior = if blocked {
        format!("Mapped to {summary}; Windows default blocked ({})", event.behavior)
    } else {
        format!("Mapped to {summary}; Windows default still runs: {}", event.behavior)
    };
    event.is_applied = true;
}

/// Choices offered by the mapping editor.
pub struct MappingOptions;

impl MappingOptions {
    /// Operation labels, in menu order.
    pub const OPERATIONS: [(&'static str, MappingOperation); 4] = [
        ("Scroll down", MappingOperation::ScrollDown),
        ("Scroll up", MappingOperation::ScrollUp),
        ("Keyboard shortcut", MappingOperation::Keyboard),
        ("Nothing (just block default)", MappingOperation::BlockOnly),
    ];

    /// Keys offered for shortcuts: (name, VK), in menu order.
    pub fn keys() -> &'static [(String, u16)] {
        static KEYS: OnceLock<Vec<(String, u16)>> = OnceLock::new();
        KEYS.get_or_init(|| {
            let mut keys: Vec<(String, u16)> = [
                ("Space", 0x20),
                ("Enter", 0x0D),
                ("Escape", 0x1B),
                ("Tab", 0x09),
                ("Backspace", 0x08),
                ("Delete", 0x2E),
                ("Insert", 0x2D),
                ("Up arrow", 0x26),
                ("Down arrow", 0x28),
                ("Left arrow", 0x25),
                ("Right arrow", 0x27),
                ("Page Up", 0x21),
                ("Page Down", 0x22),
                ("Home", 0x24),
                ("End", 0x23),
            ]
            .into_iter()
            .map(|(n, vk)| (n.to_owned(), vk))
            .collect();
            keys.extend((b'A'..=b'Z').map(|c| ((c as char).to_string(), u16::from(c))));
            keys.extend((b'0'..=b'9').map(|c| ((c as char).to_string(), u16::from(c))));
            keys.extend((1..=12u16).map(|f| (format!("F{f}"), 0x6F + f)));
            keys.extend(
                [
                    ("Volume Up", 0xAF),
                    ("Volume Down", 0xAE),
                    ("Volume Mute", 0xAD),
                    ("Play/Pause", 0xB3),
                    ("Next Track", 0xB0),
                    ("Previous Track", 0xB1),
                    ("Browser Back", 0xA6),
                    ("Browser Forward", 0xA7),
                    ("Print Screen", 0x2C),
                ]
                .into_iter()
                .map(|(n, vk)| (n.to_owned(), vk)),
            );
            keys
        })
    }

    /// Name of a key in the shortcut list, else its [`KeyTable`] name.
    pub fn key_name(vk: u16) -> String {
        Self::keys()
            .iter()
            .find(|k| k.1 == vk)
            .map(|k| k.0.clone())
            .unwrap_or_else(|| KeyTable::name(vk))
    }
}

/// `bt:{container}`: rule scope covering every collection of a Bluetooth device.
pub fn device_key_bt(container_id: Guid) -> String {
    format!("bt:{container_id}")
}

/// `dev:{path}`: rule scope covering a single input collection.
pub fn device_key_dev(path: &str) -> String {
    format!("dev:{path}")
}

/// Rule scopes an input collection belongs to: itself, and its Bluetooth device if it has one.
pub fn in_scope(rule: &MappingRule, device: &DeviceInfo) -> bool {
    let key = rule.device_key.as_str();
    key.strip_prefix("dev:") == Some(device.path.as_str())
        || device
            .container_id
            .is_some_and(|c| key.strip_prefix("bt:").is_some_and(|k| k == c.to_string()))
}

/// Holds the mapping rules, matches inputs against them and tells the key blocker what to block.
#[derive(Clone, Debug)]
pub struct MappingEngine {
    rules: Vec<MappingRule>,
    enabled: bool,
    blockable_vks: HashSet<u16>,
}

impl Default for MappingEngine {
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

impl MappingEngine {
    /// An enabled engine with these rules.
    pub fn new(rules: Vec<MappingRule>) -> MappingEngine {
        let mut engine = MappingEngine {
            rules,
            enabled: true,
            blockable_vks: HashSet::new(),
        };
        engine.recompute();
        engine
    }

    pub fn rules(&self) -> &[MappingRule] {
        &self.rules
    }

    pub fn set_rules(&mut self, rules: Vec<MappingRule>) {
        self.rules = rules;
        self.recompute();
    }

    /// Edits the rules in place, then recomputes the blockable keys.
    pub fn edit<R>(&mut self, f: impl FnOnce(&mut Vec<MappingRule>) -> R) -> R {
        let r = f(&mut self.rules);
        self.recompute();
        r
    }

    /// Rules saved for a device key (`bt:...` / `dev:...`).
    pub fn rules_for<'a>(&'a self, device_key: &'a str) -> impl Iterator<Item = &'a MappingRule> + 'a {
        self.rules.iter().filter(move |r| r.device_key == device_key)
    }

    /// Master switch: when off nothing fires and nothing is blocked.
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        self.recompute();
    }

    /// Every enabled rule matching this input (from `device`), with its action. Injected input and inputs
    /// without a trigger never match.
    pub fn execute(&self, event: &InputEvent, device: &DeviceInfo) -> Vec<FiredRule> {
        let Some(trigger) = event.trigger_id.as_deref() else {
            return Vec::new();
        };
        if !self.enabled || event.device.is_injected() {
            return Vec::new();
        }
        self.rules
            .iter()
            .filter(|r| r.enabled && r.trigger_id == trigger && in_scope(r, device))
            .map(|r| FiredRule {
                rule: r.clone(),
                action: r.action(),
            })
            .collect()
    }

    /// Whether any enabled blocking rule exists for this virtual key (hot path for the keyboard hook).
    pub fn is_block_candidate(&self, vk: u16) -> bool {
        self.blockable_vks.contains(&vk)
    }

    /// Whether this device's press of `vk` must be swallowed.
    pub fn should_block(&self, device: &DeviceInfo, vk: u16) -> bool {
        self.enabled
            && self.rules.iter().any(|r| {
                r.enabled && r.block_default && triggers::blockable_vk(&r.trigger_id) == Some(vk) && in_scope(r, device)
            })
    }

    fn recompute(&mut self) {
        self.blockable_vks = if self.enabled {
            self.rules
                .iter()
                .filter(|r| r.enabled && r.block_default)
                .filter_map(|r| triggers::blockable_vk(&r.trigger_id))
                .collect()
        } else {
            HashSet::new()
        };
    }
}

impl BlockPolicy for MappingEngine {
    fn is_candidate(&self, vk: u16) -> bool {
        self.is_block_candidate(vk)
    }

    fn should_block(&self, device: &DeviceInfo, vk: u16) -> bool {
        MappingEngine::should_block(self, device, vk)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{DeviceId, EventTime};

    const CONTAINER: Guid = Guid(0x0a1b2c3d_4e5f_6071_8293_a4b5c6d7e8f9);

    fn ring_touch() -> DeviceInfo {
        DeviceInfo {
            path: r"\\?\HID#ring&col03".into(),
            name: "Ring".into(),
            kind: "Touch Screen".into(),
            container_id: Some(CONTAINER),
            ..Default::default()
        }
    }

    fn ring_consumer() -> DeviceInfo {
        DeviceInfo {
            path: r"\\?\HID#ring&col02".into(),
            kind: "Consumer Control (media keys)".into(),
            ..ring_touch()
        }
    }

    fn other_keyboard() -> DeviceInfo {
        DeviceInfo {
            path: r"\\?\HID#kbd".into(),
            name: "Keyboard".into(),
            kind: "Keyboard".into(),
            ..Default::default()
        }
    }

    fn event(device: DeviceId, trigger: Option<&str>) -> InputEvent {
        InputEvent {
            time: EventTime::default(),
            device,
            action: "Pressed".into(),
            name: "Volume Up".into(),
            code: String::new(),
            behavior: "Raises system volume".into(),
            details: String::new(),
            is_minor: false,
            is_movement: false,
            is_relative: false,
            dx: 0,
            dy: 0,
            reports: 1,
            is_applied: true,
            trigger_id: trigger.map(str::to_owned),
        }
    }

    #[test]
    fn rule_texts() {
        let mut r = MappingRule::new("bt:x", "Ring", "hid:000C:00E9");
        assert_eq!(r.summary(), "Scroll down 3");
        r.operation = MappingOperation::ScrollUp;
        r.scroll_amount = 2.5;
        assert_eq!(r.summary(), "Scroll up 2.5");
        r.scroll_amount = 1.0 / 3.0;
        assert_eq!(r.summary(), "Scroll up 0.33");
        r.operation = MappingOperation::Keyboard;
        assert_eq!(r.summary(), "Space");
        r.ctrl = true;
        r.win = true;
        r.shift = true;
        r.alt = true;
        r.key_vk = 0x41;
        assert_eq!(r.key_combo_text(), "Ctrl+Alt+Shift+Win+A");
        r.key_vk = 0x6B; // not in the list → KeyTable name
        r.alt = false;
        r.win = false;
        assert_eq!(r.summary(), "Ctrl+Shift+Add");
        r.operation = MappingOperation::BlockOnly;
        assert_eq!(r.summary(), "Nothing");
        assert_eq!(r.trigger_label(), "Volume Up (Consumer)");
        assert!(r.can_block());
        assert_eq!(
            r.block_hint(),
            "Stop Windows' default action for this input (only for this device)"
        );
        r.trigger_id = "touch:up".into();
        assert!(!r.can_block());
        assert_eq!(
            r.block_hint(),
            "Touch is blocked for the whole device — use \"Block touch from Windows\" above"
        );
        assert!(!r.is_scroll() && !r.is_keyboard());
    }

    #[test]
    fn options() {
        let keys = MappingOptions::keys();
        assert_eq!(keys.len(), 15 + 26 + 10 + 12 + 9);
        assert_eq!(keys[0], ("Space".to_owned(), 0x20));
        assert_eq!(keys[15], ("A".to_owned(), 0x41));
        assert_eq!(keys[41], ("0".to_owned(), 0x30));
        assert_eq!(keys[51], ("F1".to_owned(), 0x70));
        assert_eq!(keys.last().unwrap(), &("Print Screen".to_owned(), 0x2C));
        assert_eq!(MappingOptions::key_name(0xB3), "Play/Pause");
        assert_eq!(MappingOptions::key_name(0xB2), "Media Stop");
        assert_eq!(MappingOperation::Keyboard.label(), "Keyboard shortcut");
        assert_eq!(MappingOptions::OPERATIONS[0].1, MappingOperation::ScrollDown);
    }

    #[test]
    fn actions_are_clamped() {
        let mut r = MappingRule::new("", "", "wheel:up");
        r.scroll_amount = 500.0;
        assert_eq!(r.action(), Some(Action::Scroll { notches: -100.0 }));
        r.operation = MappingOperation::ScrollUp;
        r.scroll_amount = 0.0;
        assert_eq!(r.action(), Some(Action::Scroll { notches: 0.1 }));
        r.scroll_amount = -5.0;
        assert_eq!(r.action(), Some(Action::Scroll { notches: 0.1 }));
        r.operation = MappingOperation::Keyboard;
        r.ctrl = true;
        assert_eq!(
            r.action(),
            Some(Action::KeyCombo {
                ctrl: true,
                alt: false,
                shift: false,
                win: false,
                vk: 0x20
            })
        );
        r.operation = MappingOperation::BlockOnly;
        assert_eq!(r.action(), None);
    }

    #[test]
    fn device_keys_and_scope() {
        assert_eq!(device_key_bt(CONTAINER), "bt:0a1b2c3d-4e5f-6071-8293-a4b5c6d7e8f9");
        assert_eq!(device_key_dev("p"), "dev:p");
        let bt_rule = MappingRule::new(device_key_bt(CONTAINER), "Ring", "touch:up");
        let dev_rule = MappingRule::new(device_key_dev(r"\\?\HID#ring&col03"), "Ring", "touch:up");
        assert!(in_scope(&bt_rule, &ring_touch()));
        assert!(in_scope(&bt_rule, &ring_consumer()));
        assert!(!in_scope(&bt_rule, &other_keyboard()));
        assert!(in_scope(&dev_rule, &ring_touch()));
        assert!(!in_scope(&dev_rule, &ring_consumer()));
        // No container yet: only `dev:` rules match.
        let mut unresolved = ring_touch();
        unresolved.container_id = None;
        assert!(!in_scope(&bt_rule, &unresolved));
        assert!(in_scope(&dev_rule, &unresolved));
        // Key comparison is exact (case-sensitive), like C#.
        let upper = MappingRule::new("bt:0A1B2C3D-4E5F-6071-8293-A4B5C6D7E8F9", "", "touch:up");
        assert!(!in_scope(&upper, &ring_touch()));
    }

    #[test]
    fn execute_matches_scope_trigger_and_enabled() {
        let mut scroll = MappingRule::new(device_key_bt(CONTAINER), "Ring", "touch:up");
        scroll.scroll_amount = 2.0;
        let mut disabled = MappingRule::new(device_key_bt(CONTAINER), "Ring", "touch:up");
        disabled.enabled = false;
        let mut combo = MappingRule::new(device_key_dev(r"\\?\HID#ring&col03"), "Ring", "touch:up");
        combo.operation = MappingOperation::Keyboard;
        let other = MappingRule::new(device_key_bt(CONTAINER), "Ring", "touch:down");
        let mut engine = MappingEngine::new(vec![scroll.clone(), disabled, combo.clone(), other]);

        let fired = engine.execute(&event(DeviceId(1), Some("touch:up")), &ring_touch());
        assert_eq!(fired.len(), 2);
        assert_eq!(fired[0].rule, scroll);
        assert_eq!(fired[0].action, Some(Action::Scroll { notches: -2.0 }));
        assert_eq!(fired[1].rule.id, combo.id);
        assert!(matches!(fired[1].action, Some(Action::KeyCombo { vk: 0x20, .. })));

        // Other collection of the same Bluetooth device: only the bt-scoped rule.
        assert_eq!(
            engine
                .execute(&event(DeviceId(2), Some("touch:up")), &ring_consumer())
                .len(),
            1
        );
        // Unrelated device, no trigger, injected input: nothing.
        assert!(
            engine
                .execute(&event(DeviceId(3), Some("touch:up")), &other_keyboard())
                .is_empty()
        );
        assert!(engine.execute(&event(DeviceId(1), None), &ring_touch()).is_empty());
        assert!(
            engine
                .execute(&event(DeviceId::INJECTED, Some("touch:up")), &ring_touch())
                .is_empty()
        );
        // Master switch.
        engine.set_enabled(false);
        assert!(
            engine
                .execute(&event(DeviceId(1), Some("touch:up")), &ring_touch())
                .is_empty()
        );
        engine.set_enabled(true);
        assert_eq!(
            engine
                .execute(&event(DeviceId(1), Some("touch:up")), &ring_touch())
                .len(),
            2
        );
        assert_eq!(engine.rules_for(&device_key_bt(CONTAINER)).count(), 3);
    }

    #[test]
    fn blocking_candidates_and_should_block() {
        let mut vol = MappingRule::new(device_key_bt(CONTAINER), "Ring", "hid:000C:00E9");
        vol.block_default = true;
        let mut key_rule = MappingRule::new(device_key_dev(r"\\?\HID#kbd"), "Keyboard", "key:20");
        key_rule.block_default = true;
        key_rule.enabled = false;
        let not_blocking = MappingRule::new(device_key_bt(CONTAINER), "Ring", "hid:000C:00EA");
        let mut touch = MappingRule::new(device_key_bt(CONTAINER), "Ring", "touch:up");
        touch.block_default = true; // not blockable: ignored
        let mut engine = MappingEngine::new(vec![vol, key_rule, not_blocking, touch]);

        assert!(engine.is_block_candidate(0xAF));
        assert!(!engine.is_block_candidate(0x20)); // rule disabled
        assert!(!engine.is_block_candidate(0xAE)); // no block_default
        assert!(engine.should_block(&ring_consumer(), 0xAF));
        assert!(!engine.should_block(&other_keyboard(), 0xAF));
        assert!(!engine.should_block(&ring_consumer(), 0xAE));

        engine.edit(|rules| rules[1].enabled = true);
        assert!(engine.is_block_candidate(0x20));
        assert!(engine.should_block(&other_keyboard(), 0x20));
        assert!(!engine.should_block(&ring_consumer(), 0x20));

        engine.set_enabled(false);
        assert!(!engine.is_block_candidate(0xAF));
        assert!(!engine.should_block(&ring_consumer(), 0xAF));
        engine.set_enabled(true);
        engine.set_rules(Vec::new());
        assert!(!engine.is_block_candidate(0xAF));
    }

    #[test]
    fn fired_rules_rewrite_the_event() {
        let mut blocked = MappingRule::new("", "", "hid:000C:00E9");
        blocked.block_default = true;
        blocked.operation = MappingOperation::ScrollUp;
        let mut e = event(DeviceId(1), Some("hid:000C:00E9"));
        e.is_applied = false;
        apply_fired(
            &mut e,
            &[FiredRule {
                action: blocked.action(),
                rule: blocked.clone(),
            }],
        );
        assert_eq!(e.action, "Pressed → Scroll up 3");
        assert_eq!(
            e.behavior,
            "Mapped to Scroll up 3; Windows default blocked (Raises system volume)"
        );
        assert!(e.is_applied);

        let plain = MappingRule::new("", "", "hid:000C:00E9");
        let mut e = event(DeviceId(1), Some("hid:000C:00E9"));
        apply_fired(
            &mut e,
            &[
                FiredRule {
                    action: plain.action(),
                    rule: plain.clone(),
                },
                FiredRule {
                    action: None,
                    rule: blocked.clone(),
                },
            ],
        );
        assert_eq!(e.action, "Pressed → Scroll down 3, Scroll up 3");
        assert_eq!(
            e.behavior,
            "Mapped to Scroll down 3, Scroll up 3; Windows default blocked (Raises system volume)"
        );

        let mut e = event(DeviceId(1), Some("hid:000C:00E9"));
        apply_fired(
            &mut e,
            &[FiredRule {
                action: plain.action(),
                rule: plain,
            }],
        );
        assert_eq!(
            e.behavior,
            "Mapped to Scroll down 3; Windows default still runs: Raises system volume"
        );
        let before = event(DeviceId(1), None);
        let mut after = before.clone();
        apply_fired(&mut after, &[]);
        assert_eq!(before, after);
    }

    #[test]
    fn operation_serde() {
        assert_eq!(
            serde_json::to_string(&MappingOperation::BlockOnly).unwrap(),
            "\"BlockOnly\""
        );
        assert_eq!(
            serde_json::from_str::<MappingOperation>("\"keyboard\"").unwrap(),
            MappingOperation::Keyboard
        );
        assert_eq!(
            serde_json::from_str::<MappingOperation>("1").unwrap(),
            MappingOperation::ScrollUp
        );
        assert!(serde_json::from_str::<MappingOperation>("\"Jump\"").is_err());
        assert!(serde_json::from_str::<MappingOperation>("7").is_err());
    }

    #[test]
    fn rule_defaults_when_properties_are_missing() {
        let r: MappingRule = serde_json::from_str(r#"{"TriggerId":"wheel:up","DeviceKey":null}"#).unwrap();
        assert_eq!(r.trigger_id, "wheel:up");
        assert_eq!(r.device_key, "");
        assert!(r.enabled);
        assert_eq!(r.scroll_amount, 3.0);
        assert_eq!(r.key_vk, 0x20);
        assert_eq!(r.operation, MappingOperation::ScrollDown);
        assert_ne!(r.id, Guid::NIL);
    }
}
