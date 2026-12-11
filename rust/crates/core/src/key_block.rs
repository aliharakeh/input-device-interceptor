//! The key-blocking state machine (port of `KeyBlocker.cs`) with an injected monotonic clock.
//!
//! A low-level keyboard hook sees every key but not which device sent it; Raw Input knows the device but
//! can't block. So the hook holds back candidate keys until the matching raw input arrives (or has already
//! arrived): keys from a blocked device are swallowed, everything else is replayed with `SendInput`. Raw input
//! normally arrives within a few milliseconds; if it never does, the key is replayed after
//! [`PENDING_TIMEOUT_MS`].
//!
//! The platform calls [`KeyBlocker::on_hook_key`] from the hook, [`KeyBlocker::note_raw`] for every
//! [`crate::decode::RawKey`], and [`KeyBlocker::expire`] from a ~30 ms timer, all on the same thread, and
//! performs the returned [`Replay`]s.

use std::collections::HashSet;

use crate::model::DeviceInfo;

/// A held-back key is replayed if raw input has not identified its device after this long.
pub const PENDING_TIMEOUT_MS: u64 = 150;
/// A raw-input note waiting for its hook event is forgotten after this long.
pub const RAW_NOTE_LIFETIME_MS: u64 = 300;
/// How often the platform should call [`KeyBlocker::expire`].
pub const EXPIRE_INTERVAL_MS: u64 = 30;

/// Which keys to block; implemented by [`crate::mapping::MappingEngine`].
pub trait BlockPolicy {
    /// Whether any blocking rule exists for this virtual key (hot path: keep it cheap).
    fn is_candidate(&self, vk: u16) -> bool;
    /// Whether this device's press of this key must be swallowed.
    fn should_block(&self, device: &DeviceInfo, vk: u16) -> bool;
}

/// One key event seen by the low-level keyboard hook (`KBDLLHOOKSTRUCT`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HookKey {
    pub vk: u16,
    /// Not `LLKHF_UP`.
    pub down: bool,
    pub scan: u16,
    /// `LLKHF_EXTENDED`.
    pub extended: bool,
    /// `dwExtraInfo` carries the app's own `SendInput` signature: never touch our own input.
    pub ours: bool,
}

/// What the hook must do with a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HookDecision {
    /// Call the next hook (Windows performs the key).
    Pass,
    /// Return 1 (the key is swallowed, or held back for a later [`Replay`]).
    Swallow,
}

/// A held-back key event to send again with `SendInput` (with the app's signature).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Replay {
    pub vk: u16,
    pub scan: u16,
    pub up: bool,
    pub extended: bool,
}

#[derive(Clone, Copy, Debug)]
struct RawNote {
    vk: u16,
    down: bool,
    block: bool,
    time: u64,
}

#[derive(Clone, Copy, Debug)]
struct PendingKey {
    vk: u16,
    down: bool,
    scan: u16,
    extended: bool,
    time: u64,
}

impl PendingKey {
    fn replay(&self) -> Replay {
        Replay {
            vk: self.vk,
            scan: self.scan,
            up: !self.down,
            extended: self.extended,
        }
    }
}

/// Suppresses key events (including media keys Windows synthesizes from HID consumer controls) but only
/// when they come from a device that has a "block default" mapping. Times are monotonic milliseconds.
#[derive(Debug, Default)]
pub struct KeyBlocker {
    raw_notes: Vec<RawNote>,
    pending: Vec<PendingKey>,
    held_blocked: HashSet<u16>,
}

impl KeyBlocker {
    pub fn new() -> KeyBlocker {
        KeyBlocker::default()
    }

    /// Called from Raw Input with the virtual key a device produced. Returns a key to replay when it
    /// resolves a held-back key from a device that must not be blocked.
    pub fn note_raw(
        &mut self,
        policy: &dyn BlockPolicy,
        device: &DeviceInfo,
        vk: u16,
        down: bool,
        now_ms: u64,
    ) -> Option<Replay> {
        if !policy.is_candidate(vk) {
            return None;
        }
        let block = policy.should_block(device, vk);
        if let Some(i) = self.pending.iter().position(|p| p.vk == vk && p.down == down) {
            let pending = self.pending.remove(i);
            self.track(vk, down, block);
            (!block).then(|| pending.replay())
        } else {
            self.raw_notes.push(RawNote {
                vk,
                down,
                block,
                time: now_ms,
            });
            None
        }
    }

    /// Decides what the low-level hook does with a key.
    pub fn on_hook_key(&mut self, policy: &dyn BlockPolicy, key: HookKey, now_ms: u64) -> HookDecision {
        if key.ours || !policy.is_candidate(key.vk) {
            return HookDecision::Pass;
        }
        if key.down && self.held_blocked.contains(&key.vk) {
            return HookDecision::Swallow; // auto-repeat of a key we're already blocking
        }
        if let Some(i) = self.raw_notes.iter().position(|n| n.vk == key.vk && n.down == key.down) {
            let note = self.raw_notes.remove(i);
            self.track(key.vk, key.down, note.block);
            return if note.block {
                HookDecision::Swallow
            } else {
                HookDecision::Pass
            };
        }
        // Raw input hasn't told us the device yet: hold the key back and decide when it does.
        self.pending.push(PendingKey {
            vk: key.vk,
            down: key.down,
            scan: key.scan,
            extended: key.extended,
            time: now_ms,
        });
        HookDecision::Swallow
    }

    /// Forgets stale raw notes and returns the held-back keys whose device never showed up, oldest first.
    pub fn expire(&mut self, now_ms: u64) -> Vec<Replay> {
        self.raw_notes
            .retain(|n| now_ms.saturating_sub(n.time) <= RAW_NOTE_LIFETIME_MS);
        let mut replays = Vec::new();
        self.pending.retain(|p| {
            if now_ms.saturating_sub(p.time) <= PENDING_TIMEOUT_MS {
                return true;
            }
            replays.push(p.replay());
            false
        });
        replays
    }

    /// Whether keys are waiting for raw input (the platform may skip the timer when idle).
    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty() || !self.raw_notes.is_empty()
    }

    /// Whether `vk` is currently held down by a blocked device.
    pub fn is_held_blocked(&self, vk: u16) -> bool {
        self.held_blocked.contains(&vk)
    }

    fn track(&mut self, vk: u16, down: bool, blocked: bool) {
        if blocked && down {
            self.held_blocked.insert(vk);
        } else if !down {
            self.held_blocked.remove(&vk);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VOL_UP: u16 = 0xAF;

    /// Blocks VOL_UP from the device named "ring"; VOL_UP is the only candidate.
    struct Policy;

    impl BlockPolicy for Policy {
        fn is_candidate(&self, vk: u16) -> bool {
            vk == VOL_UP
        }
        fn should_block(&self, device: &DeviceInfo, vk: u16) -> bool {
            vk == VOL_UP && device.name == "ring"
        }
    }

    fn dev(name: &str) -> DeviceInfo {
        DeviceInfo {
            name: name.into(),
            ..Default::default()
        }
    }

    fn hook(vk: u16, down: bool) -> HookKey {
        HookKey {
            vk,
            down,
            scan: 0x30,
            extended: true,
            ours: false,
        }
    }

    #[test]
    fn non_candidates_and_own_input_pass() {
        let mut kb = KeyBlocker::new();
        assert_eq!(kb.on_hook_key(&Policy, hook(0x41, true), 0), HookDecision::Pass);
        let ours = HookKey {
            ours: true,
            ..hook(VOL_UP, true)
        };
        assert_eq!(kb.on_hook_key(&Policy, ours, 0), HookDecision::Pass);
        assert_eq!(kb.note_raw(&Policy, &dev("ring"), 0x41, true, 0), None);
        assert!(!kb.has_pending());
    }

    #[test]
    fn raw_first_then_hook_blocked_device() {
        let mut kb = KeyBlocker::new();
        assert_eq!(kb.note_raw(&Policy, &dev("ring"), VOL_UP, true, 0), None);
        assert_eq!(kb.on_hook_key(&Policy, hook(VOL_UP, true), 2), HookDecision::Swallow);
        assert!(kb.is_held_blocked(VOL_UP));
        // Auto-repeat while held: swallowed without needing raw input.
        assert_eq!(kb.on_hook_key(&Policy, hook(VOL_UP, true), 300), HookDecision::Swallow);
        assert_eq!(kb.on_hook_key(&Policy, hook(VOL_UP, true), 330), HookDecision::Swallow);
        // Release.
        assert_eq!(kb.note_raw(&Policy, &dev("ring"), VOL_UP, false, 400), None);
        assert_eq!(kb.on_hook_key(&Policy, hook(VOL_UP, false), 401), HookDecision::Swallow);
        assert!(!kb.is_held_blocked(VOL_UP));
        assert!(!kb.has_pending());
        assert!(kb.expire(10_000).is_empty());
    }

    #[test]
    fn raw_first_then_hook_other_device() {
        let mut kb = KeyBlocker::new();
        assert_eq!(kb.note_raw(&Policy, &dev("keyboard"), VOL_UP, true, 0), None);
        assert_eq!(kb.on_hook_key(&Policy, hook(VOL_UP, true), 1), HookDecision::Pass);
        assert!(!kb.is_held_blocked(VOL_UP));
        // Without a note the next down is held back again (not an auto-repeat of a blocked key).
        assert_eq!(kb.on_hook_key(&Policy, hook(VOL_UP, true), 50), HookDecision::Swallow);
        assert!(kb.has_pending());
    }

    #[test]
    fn hook_first_then_raw_blocked_device() {
        let mut kb = KeyBlocker::new();
        assert_eq!(kb.on_hook_key(&Policy, hook(VOL_UP, true), 0), HookDecision::Swallow);
        assert_eq!(kb.note_raw(&Policy, &dev("ring"), VOL_UP, true, 3), None);
        assert!(kb.is_held_blocked(VOL_UP));
        assert!(kb.expire(1_000).is_empty()); // resolved: nothing replays
        assert_eq!(
            kb.on_hook_key(&Policy, hook(VOL_UP, false), 1_100),
            HookDecision::Swallow
        );
        assert_eq!(kb.note_raw(&Policy, &dev("ring"), VOL_UP, false, 1_101), None);
        assert!(!kb.is_held_blocked(VOL_UP));
        assert!(!kb.has_pending());
    }

    #[test]
    fn hook_first_then_raw_other_device_replays() {
        let mut kb = KeyBlocker::new();
        assert_eq!(kb.on_hook_key(&Policy, hook(VOL_UP, true), 0), HookDecision::Swallow);
        assert_eq!(
            kb.note_raw(&Policy, &dev("keyboard"), VOL_UP, true, 4),
            Some(Replay {
                vk: VOL_UP,
                scan: 0x30,
                up: false,
                extended: true
            })
        );
        assert_eq!(kb.on_hook_key(&Policy, hook(VOL_UP, false), 80), HookDecision::Swallow);
        assert_eq!(
            kb.note_raw(&Policy, &dev("keyboard"), VOL_UP, false, 81),
            Some(Replay {
                vk: VOL_UP,
                scan: 0x30,
                up: true,
                extended: true
            })
        );
        assert!(!kb.has_pending());
    }

    #[test]
    fn pending_key_times_out_and_replays_in_order() {
        let mut kb = KeyBlocker::new();
        assert_eq!(kb.on_hook_key(&Policy, hook(VOL_UP, true), 0), HookDecision::Swallow);
        assert_eq!(kb.on_hook_key(&Policy, hook(VOL_UP, false), 10), HookDecision::Swallow);
        assert!(kb.expire(150).is_empty()); // exactly the timeout: still waiting
        assert_eq!(
            kb.expire(151),
            [Replay {
                vk: VOL_UP,
                scan: 0x30,
                up: false,
                extended: true
            }]
        );
        assert_eq!(
            kb.expire(161),
            [Replay {
                vk: VOL_UP,
                scan: 0x30,
                up: true,
                extended: true
            }]
        );
        assert!(!kb.has_pending());

        // Both expiring in the same tick come out down first, then up.
        assert_eq!(
            kb.on_hook_key(&Policy, hook(VOL_UP, true), 1_000),
            HookDecision::Swallow
        );
        assert_eq!(
            kb.on_hook_key(&Policy, hook(VOL_UP, false), 1_005),
            HookDecision::Swallow
        );
        let replays = kb.expire(2_000);
        assert_eq!(replays.iter().map(|r| r.up).collect::<Vec<_>>(), [false, true]);
        // Late raw input for an expired key just leaves a note that expires.
        assert_eq!(kb.note_raw(&Policy, &dev("ring"), VOL_UP, true, 2_010), None);
        assert!(kb.has_pending());
        kb.expire(2_310);
        assert!(kb.has_pending()); // 300 ms: still kept
        kb.expire(2_311);
        assert!(!kb.has_pending());
    }

    #[test]
    fn stale_raw_note_does_not_decide_a_later_key() {
        let mut kb = KeyBlocker::new();
        kb.note_raw(&Policy, &dev("ring"), VOL_UP, true, 0);
        kb.expire(400);
        // The note is gone: the key is held back instead of swallowed for good.
        assert_eq!(kb.on_hook_key(&Policy, hook(VOL_UP, true), 401), HookDecision::Swallow);
        assert!(!kb.is_held_blocked(VOL_UP));
        assert_eq!(kb.expire(600).len(), 1);
    }

    #[test]
    fn notes_match_direction() {
        let mut kb = KeyBlocker::new();
        // An "up" note does not decide a "down" key.
        kb.note_raw(&Policy, &dev("ring"), VOL_UP, false, 0);
        assert_eq!(kb.on_hook_key(&Policy, hook(VOL_UP, true), 1), HookDecision::Swallow);
        assert_eq!(
            kb.note_raw(&Policy, &dev("keyboard"), VOL_UP, true, 2),
            Some(Replay {
                vk: VOL_UP,
                scan: 0x30,
                up: false,
                extended: true
            })
        );
        // The earlier "up" note from the ring still decides the release: swallowed.
        assert_eq!(kb.on_hook_key(&Policy, hook(VOL_UP, false), 3), HookDecision::Swallow);
        assert!(!kb.has_pending());
    }

    #[test]
    fn mapping_engine_is_a_policy() {
        use crate::mapping::{MappingEngine, MappingRule, device_key_dev};
        let mut rule = MappingRule::new(device_key_dev("ring-path"), "Ring", "key:AF");
        rule.block_default = true;
        let engine = MappingEngine::new(vec![rule]);
        let ring = DeviceInfo {
            path: "ring-path".into(),
            ..Default::default()
        };
        let mut kb = KeyBlocker::new();
        kb.note_raw(&engine, &ring, VOL_UP, true, 0);
        assert_eq!(kb.on_hook_key(&engine, hook(VOL_UP, true), 1), HookDecision::Swallow);
        assert_eq!(kb.on_hook_key(&engine, hook(0xAE, true), 1), HookDecision::Pass);
    }
}
