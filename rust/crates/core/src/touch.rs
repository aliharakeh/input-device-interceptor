//! Touch blocking preferences ([`TouchBlockState`], saved in `touch-block.json`) and the
//! [`TouchBlockSession`] that applies them to connected devices through a [`TouchDriver`] (HidHide).
//! Port of `TouchBlockStore.cs` / `TouchBlockSession.cs`.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::model::Guid;

/// A touch collection configured to be hidden while this app runs and its device is connected.
#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct BlockedCollection {
    pub device_key: String,
    pub device_name: String,
    pub interface_path: String,
    /// PnP device instance id (what HidHide hides).
    pub instance_id: String,
    pub container_id: Option<Guid>,
}

/// Saved touch-blocking preferences.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct TouchBlockState {
    pub collections: Vec<BlockedCollection>,
    /// True when HidHide's global hiding was off and this app turned it on (so it turns it back off).
    pub cloak_enabled_by_app: bool,
    /// Whether the app reads the hidden touch channel itself (needed for touch mappings).
    pub read_while_blocked: bool,
}

impl Default for TouchBlockState {
    fn default() -> Self {
        TouchBlockState {
            collections: Vec::new(),
            cloak_enabled_by_app: false,
            read_while_blocked: true,
        }
    }
}

/// Changes the HidHide driver state. Called synchronously; the platform runs the session on a worker.
pub trait TouchDriver {
    /// Hides these device instances (and turns global hiding on when `enable_cloak`). True on success.
    fn hide(&mut self, instance_ids: &[String], enable_cloak: bool) -> bool;
    /// Unhides these device instances (and turns global hiding off when `disable_cloak`). True on success.
    fn unhide(&mut self, instance_ids: &[String], disable_cloak: bool) -> bool;
    /// Whether global hiding is on; `None` if it can't be determined.
    fn cloak_state(&mut self) -> Option<bool>;
}

/// Applies saved preferences for connected devices without clearing them when the app exits. Callers
/// serialize driver changes with manual block/allow operations. Instance ids compare case-insensitively.
#[derive(Debug, Default)]
pub struct TouchBlockSession {
    /// Upper-cased instance ids currently hidden by this session.
    applied: HashSet<String>,
}

fn key(id: &str) -> String {
    id.to_uppercase()
}

/// Instance ids without case-insensitive duplicates, first spelling kept.
fn distinct_ids(entries: &[BlockedCollection]) -> Vec<String> {
    let mut seen = HashSet::new();
    entries
        .iter()
        .filter(|e| seen.insert(key(&e.instance_id)))
        .map(|e| e.instance_id.clone())
        .collect()
}

impl TouchBlockSession {
    pub fn new() -> TouchBlockSession {
        TouchBlockSession::default()
    }

    /// Whether this session has hidden the entry's collection.
    pub fn is_applied(&self, entry: &BlockedCollection) -> bool {
        self.applied.contains(&key(&entry.instance_id))
    }

    /// Forgets that these entries are applied (after the user allowed touch again).
    pub fn forget(&mut self, entries: &[BlockedCollection]) {
        for e in entries {
            self.applied.remove(&key(&e.instance_id));
        }
    }

    /// Hides every connected entry not hidden yet; entries no longer connected are forgotten without
    /// touching the driver. Turns global hiding on (and records that the app owns it) if it was off.
    /// Returns false when the driver state is unknown or hiding failed.
    pub fn apply(
        &mut self,
        state: &mut TouchBlockState,
        driver: &mut dyn TouchDriver,
        connected: &[BlockedCollection],
    ) -> bool {
        let connected_keys: HashSet<String> = connected.iter().map(|e| key(&e.instance_id)).collect();
        self.applied.retain(|k| connected_keys.contains(k));
        let pending: Vec<BlockedCollection> = connected.iter().filter(|e| !self.is_applied(e)).cloned().collect();
        let pending = distinct_ids(&pending);
        if pending.is_empty() {
            return true;
        }
        let Some(cloak_on) = driver.cloak_state() else {
            return false;
        };
        let enable_cloak = !cloak_on;
        if !driver.hide(&pending, enable_cloak) {
            return false;
        }
        state.cloak_enabled_by_app |= enable_cloak;
        self.applied.extend(pending.iter().map(|id| key(id)));
        true
    }

    /// Unhides the connected entries (on quit or when the user allows touch again) and releases global
    /// hiding if the app turned it on. On failure nothing is forgotten, so it can be retried.
    pub fn restore(
        &mut self,
        state: &mut TouchBlockState,
        driver: &mut dyn TouchDriver,
        connected: &[BlockedCollection],
    ) -> bool {
        if connected.is_empty() {
            return true;
        }
        if !driver.unhide(&distinct_ids(connected), state.cloak_enabled_by_app) {
            return false;
        }
        state.cloak_enabled_by_app = false;
        self.forget(connected);
        true
    }
}

#[cfg(test)]
mod tests {
    //! The scenarios of the former `tools/Test-TouchSession.ps1`, in order, plus a few more.
    use super::*;

    #[derive(Debug, Clone, PartialEq)]
    struct Call {
        operation: &'static str,
        ids: Vec<String>,
        cloak: bool,
    }

    #[derive(Default)]
    struct FakeDriver {
        calls: Vec<Call>,
        succeed: bool,
        cloak: bool,
        unknown: bool,
    }

    impl FakeDriver {
        fn new() -> FakeDriver {
            FakeDriver {
                succeed: true,
                ..Default::default()
            }
        }
        fn change(&mut self, operation: &'static str, ids: &[String], change_cloak: bool) -> bool {
            self.calls.push(Call {
                operation,
                ids: ids.to_vec(),
                cloak: change_cloak,
            });
            if self.succeed && change_cloak {
                self.cloak = operation == "hide";
            }
            self.succeed
        }
        fn last(&self) -> &Call {
            self.calls.last().unwrap()
        }
    }

    impl TouchDriver for FakeDriver {
        fn hide(&mut self, ids: &[String], enable_cloak: bool) -> bool {
            self.change("hide", ids, enable_cloak)
        }
        fn unhide(&mut self, ids: &[String], disable_cloak: bool) -> bool {
            self.change("unhide", ids, disable_cloak)
        }
        fn cloak_state(&mut self) -> Option<bool> {
            (!self.unknown).then_some(self.cloak)
        }
    }

    fn entry(key: &str, name: &str, path: &str, id: &str) -> BlockedCollection {
        BlockedCollection {
            device_key: key.into(),
            device_name: name.into(),
            interface_path: path.into(),
            instance_id: id.into(),
            container_id: Some(Guid::new_v4()),
        }
    }

    #[test]
    fn touch_session_scenarios() {
        let first = entry("first", "First device", "path1", "id1");
        let second = entry("second", "Second device", "path2", "id2");
        let mut state = TouchBlockState {
            collections: vec![first.clone(), second.clone()],
            ..Default::default()
        };
        let mut d = FakeDriver::new();
        let one = |e: &BlockedCollection| vec![e.clone()];

        let mut session = TouchBlockSession::new();
        // Disconnected devices cause no driver operations.
        assert!(session.apply(&mut state, &mut d, &[]) && session.restore(&mut state, &mut d, &[]));
        assert!(d.calls.is_empty());
        // Startup applies only connected device preferences.
        assert!(session.apply(&mut state, &mut d, &one(&first)));
        assert_eq!(d.last().ids, ["id1"]);
        assert!(d.last().cloak);
        // Applied state and global hiding ownership are tracked separately from saved preferences.
        assert!(state.cloak_enabled_by_app && session.is_applied(&first) && !session.is_applied(&second));
        // Repeated connection notifications do not reapply blocking.
        let count = d.calls.len();
        assert!(session.apply(&mut state, &mut d, &one(&first)) && d.calls.len() == count);
        // Disconnect clears session state without touching the driver.
        session.apply(&mut state, &mut d, &[]);
        assert!(!session.is_applied(&first) && d.calls.len() == count);
        // Reconnect reapplies the saved preference.
        assert!(session.apply(&mut state, &mut d, &one(&first)) && d.calls.len() == count + 1);
        // Quit restores only connected devices and releases global hiding owned by the app.
        assert!(session.restore(&mut state, &mut d, &one(&first)));
        assert_eq!(
            d.last(),
            &Call {
                operation: "unhide",
                ids: vec!["id1".into()],
                cloak: true
            }
        );
        // Quit preserves every device's saved blocking preference.
        assert_eq!(state.collections, [first.clone(), second.clone()]);
        assert!(!state.cloak_enabled_by_app);

        // Reopening reapplies the saved preference.
        let mut session = TouchBlockSession::new();
        assert!(session.apply(&mut state, &mut d, &one(&first)) && session.is_applied(&first));
        // Declined restoration reports failure and retains ownership for retry.
        d.succeed = false;
        assert!(!session.restore(&mut state, &mut d, &one(&first)));
        assert!(session.is_applied(&first) && state.cloak_enabled_by_app);
        // Restoration can be retried successfully.
        d.succeed = true;
        assert!(session.restore(&mut state, &mut d, &one(&first)));

        // Existing global hiding is not claimed by the app.
        d.cloak = true;
        let mut session = TouchBlockSession::new();
        assert!(session.apply(&mut state, &mut d, &one(&second)) && !d.last().cloak);
        // Quit leaves another application's global hiding enabled.
        assert!(session.restore(&mut state, &mut d, &one(&second)) && !d.last().cloak && d.cloak);

        // Failed blocking is never reported as applied.
        d.succeed = false;
        let mut session = TouchBlockSession::new();
        assert!(!session.apply(&mut state, &mut d, &one(&first)) && !session.is_applied(&first));
        // Failed blocking can be retried.
        d.succeed = true;
        assert!(session.apply(&mut state, &mut d, &one(&first)));
        // Explicitly allowing a device removes its preference from future refreshes.
        session.forget(&one(&first));
        state.collections.retain(|c| c != &first);
        let count = d.calls.len();
        assert!(session.apply(&mut state, &mut d, &[]) && d.calls.len() == count && !session.is_applied(&first));
    }

    #[test]
    fn unknown_driver_state_fails_without_changes() {
        let first = entry("first", "First", "p", "id1");
        let mut state = TouchBlockState::default();
        let mut d = FakeDriver {
            unknown: true,
            ..FakeDriver::new()
        };
        let mut session = TouchBlockSession::new();
        assert!(!session.apply(&mut state, &mut d, std::slice::from_ref(&first)));
        assert!(d.calls.is_empty() && !session.is_applied(&first) && !state.cloak_enabled_by_app);
    }

    #[test]
    fn instance_ids_are_case_insensitive_and_distinct() {
        let a = entry("k", "A", "p1", "HID\\Dev&Col03");
        let b = entry("k", "A", "p2", "hid\\dev&col03");
        let c = entry("k", "C", "p3", "other");
        let mut state = TouchBlockState::default();
        let mut d = FakeDriver::new();
        let mut session = TouchBlockSession::new();
        assert!(session.apply(&mut state, &mut d, &[a.clone(), b.clone(), c.clone()]));
        assert_eq!(d.last().ids, ["HID\\Dev&Col03", "other"]);
        assert!(session.is_applied(&b));
        // Only the not-yet-applied entry is hidden next time.
        let late = entry("k", "D", "p4", "late");
        assert!(session.apply(&mut state, &mut d, &[b.clone(), late.clone()]));
        assert_eq!(d.last().ids, ["late"]);
        assert!(!session.is_applied(&c)); // disconnected: forgotten
        assert!(session.restore(&mut state, &mut d, &[a, b.clone(), late]));
        assert_eq!(d.last().ids, ["HID\\Dev&Col03", "late"]);
        assert!(!session.is_applied(&b));
    }
}
