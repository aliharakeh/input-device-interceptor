//! Device and input data: [`Guid`], [`DeviceId`], [`DeviceInfo`], [`InputEvent`], [`BluetoothDevice`], plus the
//! pure device-naming helpers used when a Raw Input device is enumerated.

use std::fmt;
use std::str::FromStr;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::tables::UsageTable;
use crate::text;

// ------------------------------------------------------------------ Guid

/// A GUID, formatted like .NET's default `"D"` format (`xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx`, lower case).
///
/// The value is stored in its textual order (the first hex digit is the most significant nibble), so it is
/// *not* the mixed-endian byte layout of a Win32 `GUID`; use [`Guid::from_fields`] / [`Guid::to_fields`] for that.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Guid(pub u128);

impl Guid {
    /// The all-zero GUID.
    pub const NIL: Guid = Guid(0);

    /// Builds a GUID from the fields of a Win32 `GUID` (`Data1`, `Data2`, `Data3`, `Data4`).
    pub fn from_fields(d1: u32, d2: u16, d3: u16, d4: [u8; 8]) -> Guid {
        Guid(
            (u128::from(d1) << 96)
                | (u128::from(d2) << 80)
                | (u128::from(d3) << 64)
                | u128::from(u64::from_be_bytes(d4)),
        )
    }

    /// The fields of a Win32 `GUID` (`Data1`, `Data2`, `Data3`, `Data4`).
    pub fn to_fields(self) -> (u32, u16, u16, [u8; 8]) {
        let v = self.0;
        (
            (v >> 96) as u32,
            (v >> 80) as u16,
            (v >> 64) as u16,
            (v as u64).to_be_bytes(),
        )
    }

    /// A random (version 4) GUID, like .NET `Guid.NewGuid()`. Not cryptographically strong.
    pub fn new_v4() -> Guid {
        use std::collections::hash_map::RandomState;
        use std::hash::{BuildHasher, Hasher};
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let count = COUNTER.fetch_add(1, Ordering::Relaxed);
        let mut halves = [0u64; 2];
        for (i, half) in halves.iter_mut().enumerate() {
            let mut h = RandomState::new().build_hasher();
            h.write_u128(nanos);
            h.write_u64(count);
            h.write_usize(i);
            *half = h.finish();
        }
        let mut v = (u128::from(halves[0]) << 64) | u128::from(halves[1]);
        v = (v & !(0xF << 76)) | (0x4 << 76); // version 4
        v = (v & !(0x3 << 62)) | (0x2 << 62); // RFC 4122 variant
        Guid(v)
    }
}

/// Error returned when a string is not a GUID.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("not a GUID: {0:?}")]
pub struct ParseGuidError(pub String);

impl FromStr for Guid {
    type Err = ParseGuidError;

    /// Accepts the `D` format (`xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx`), optionally in braces (`B`) or
    /// parentheses (`P`), and the `N` format (32 hex digits). Case-insensitive.
    fn from_str(s: &str) -> Result<Guid, ParseGuidError> {
        let err = || ParseGuidError(s.to_owned());
        let t = s.trim();
        let t = if (t.starts_with('{') && t.ends_with('}')) || (t.starts_with('(') && t.ends_with(')')) {
            &t[1..t.len() - 1]
        } else {
            t
        };
        let hex: String = match t.len() {
            32 => t.to_owned(),
            36 => {
                let b = t.as_bytes();
                if b[8] != b'-' || b[13] != b'-' || b[18] != b'-' || b[23] != b'-' {
                    return Err(err());
                }
                t.chars().filter(|&c| c != '-').collect()
            }
            _ => return Err(err()),
        };
        if hex.len() != 32 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(err());
        }
        u128::from_str_radix(&hex, 16).map(Guid).map_err(|_| err())
    }
}

impl fmt::Display for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let v = self.0;
        write!(
            f,
            "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
            (v >> 96) as u32,
            (v >> 80) as u16,
            (v >> 64) as u16,
            (v >> 48) as u16,
            v & 0xFFFF_FFFF_FFFF
        )
    }
}

impl fmt::Debug for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Guid({self})")
    }
}

impl Serialize for Guid {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Guid {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Guid, D::Error> {
        let s = String::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

// ------------------------------------------------------------------ time

/// When an input happened: UTC milliseconds plus the local UTC offset at that time (so the core can format
/// local wall-clock text without a time-zone database).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct EventTime {
    /// Milliseconds since the Unix epoch (UTC).
    pub unix_ms: i64,
    /// Local offset from UTC in minutes (e.g. 60 for UTC+1).
    pub utc_offset_minutes: i32,
}

impl EventTime {
    pub fn new(unix_ms: i64, utc_offset_minutes: i32) -> EventTime {
        EventTime {
            unix_ms,
            utc_offset_minutes,
        }
    }

    /// Converts a `SystemTime`, with the local offset supplied by the caller (the platform knows it).
    pub fn from_system_time(time: SystemTime, utc_offset_minutes: i32) -> EventTime {
        let unix_ms = match time.duration_since(UNIX_EPOCH) {
            Ok(d) => d.as_millis() as i64,
            Err(e) => -(e.duration().as_millis() as i64),
        };
        EventTime {
            unix_ms,
            utc_offset_minutes,
        }
    }

    /// Local time of day as `HH:mm:ss.fff` (the C# `TimeText`).
    pub fn time_text(&self) -> String {
        let local = self.unix_ms + i64::from(self.utc_offset_minutes) * 60_000;
        let ms = local.rem_euclid(86_400_000);
        format!(
            "{:02}:{:02}:{:02}.{:03}",
            ms / 3_600_000,
            ms / 60_000 % 60,
            ms / 1000 % 60,
            ms % 1000
        )
    }

    /// Milliseconds from `earlier` to `self`.
    pub fn millis_since(&self, earlier: &EventTime) -> i64 {
        self.unix_ms - earlier.unix_ms
    }
}

// ------------------------------------------------------------------ devices

/// Identifies one input collection for the lifetime of the app (the platform uses the Raw Input handle value;
/// devices read directly need ids that cannot collide with handles). `DeviceId::INJECTED` (0) is input without
/// a device handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct DeviceId(pub u64);

impl DeviceId {
    /// Input that has no device handle (SendInput, remote desktop, virtual drivers).
    pub const INJECTED: DeviceId = DeviceId(0);

    pub fn is_injected(self) -> bool {
        self == DeviceId::INJECTED
    }
}

/// One Raw Input device (a HID top-level collection) without its handle or parsing state.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct DeviceInfo {
    /// Device interface path (`\\?\HID#...`), empty for the injected pseudo-device.
    pub path: String,
    pub name: String,
    /// True when the device gave no product string and `name` is a placeholder.
    pub name_is_fallback: bool,
    pub manufacturer: Option<String>,
    /// What the collection is: Keyboard, Mouse, Consumer Control, Touch Screen...
    pub kind: String,
    /// `VID:PID` in upper-case hex, e.g. `046D:C52B`.
    pub vid_pid: Option<String>,
    pub is_bluetooth: bool,
    /// PnP container (physical device); shared by all collections of the same Bluetooth device.
    pub container_id: Option<Guid>,
}

impl DeviceInfo {
    /// The pseudo-device for input without a device handle.
    pub fn injected() -> DeviceInfo {
        DeviceInfo {
            name: "Injected input".to_owned(),
            kind: "No device handle (SendInput / remote desktop / virtual)".to_owned(),
            ..DeviceInfo::default()
        }
    }

    /// Entry for a collection the app reads itself because it is hidden from Windows (HidHide).
    pub fn direct(path: &str, name: &str, container_id: Option<Guid>, usage_page: u16, usage: u16) -> DeviceInfo {
        DeviceInfo {
            path: path.to_owned(),
            name: name.to_owned(),
            kind: format!(
                "{} (hidden from Windows)",
                UsageTable::collection_name(usage_page, usage)
            ),
            is_bluetooth: true,
            container_id,
            ..DeviceInfo::default()
        }
    }

    /// `"{name} · {kind}"`.
    pub fn display(&self) -> String {
        format!("{} · {}", self.name, self.kind)
    }

    /// Multi-line tooltip: name, kind, manufacturer, VID/PID, path.
    pub fn tooltip(&self) -> String {
        format!(
            "{}\n{}\nManufacturer: {}\nVID/PID: {}\n{}",
            self.name,
            self.kind,
            self.manufacturer.as_deref().unwrap_or("?"),
            self.vid_pid.as_deref().unwrap_or("?"),
            self.path
        )
    }

    /// The "device" line of the last-input card: the Bluetooth owner if known, else the collection.
    pub fn device_line(&self, owner: Option<&BluetoothDevice>) -> String {
        match owner {
            Some(owner) => format!("{} (Bluetooth) · {}", owner.name, self.kind),
            None => format!(
                "{}{}",
                self.display(),
                if self.is_bluetooth { " · Bluetooth" } else { "" }
            ),
        }
    }
}

/// Pure helpers for naming devices from their interface path (used by the platform during enumeration).
pub mod naming {
    const HID_INTERFACE_GUID: &str = "{4d1e55b2-f16f-11cf-88cb-001111000030}";
    const KEYBOARD_MOUSE_INTERFACE_GUIDS: [&str; 2] = [
        "{884b96c3-56ef-11d1-bc8c-00a0c91405dd}",
        "{378de44c-56ef-11d1-bc8c-00a0c91405dd}",
    ];

    /// Keyboards/mice report their keyboard/mouse interface path; `HidD_*` needs the HID interface.
    pub fn to_hid_interface_path(path: &str) -> String {
        if !starts_with_ignore_case(path, r"\\?\HID#") {
            return path.to_owned();
        }
        let upper = path.to_ascii_uppercase();
        for guid in KEYBOARD_MOUSE_INTERFACE_GUIDS {
            if let Some(i) = upper.find(&guid.to_ascii_uppercase()) {
                return format!("{}{}", &path[..i], HID_INTERFACE_GUID);
            }
        }
        path.to_owned()
    }

    /// Bluetooth Classic HID, Bluetooth LE HID (HOGP), or a BTHENUM/BTHLE enumerated path.
    pub fn is_bluetooth_path(path: &str) -> bool {
        let upper = path.to_uppercase();
        upper.contains("00001124-0000-1000-8000-00805F9B34FB")
            || upper.contains("00001812-0000-1000-8000-00805F9B34FB")
            || upper.contains("BTHENUM")
            || upper.contains("BTHLE")
    }

    /// `VID:PID` from a HID device's attributes, e.g. `046D:C52B`.
    pub fn vid_pid_text(vendor: u32, product: u32) -> String {
        format!("{vendor:04X}:{product:04X}")
    }

    /// `VID:PID` parsed from a keyboard/mouse path (`VID_046D&PID_C52B`, or `VID&02046d_PID&b023` for BLE).
    pub fn vid_pid_from_path(path: &str) -> Option<String> {
        let vid = find_hex_after(path, "VID", 4, 6)?;
        let pid = find_hex_after(path, "PID", 4, 4)?;
        Some(format!(
            "{}:{}",
            vid[vid.len() - 4..].to_ascii_uppercase(),
            pid.to_ascii_uppercase()
        ))
    }

    /// Name used when the device has no product string: `Bluetooth device (VID:PID)`, `Virtual device`, ...
    pub fn fallback_name(path: &str, is_bluetooth: bool, vid_pid: Option<&str>) -> String {
        let base = if is_bluetooth {
            "Bluetooth device"
        } else if path.to_uppercase().contains(r"\\?\ROOT#") {
            "Virtual device"
        } else {
            "Unnamed device"
        };
        match vid_pid {
            Some(v) => format!("{base} ({v})"),
            None => base.to_owned(),
        }
    }

    /// Regex `{prefix}[_&]([0-9A-F]{min,max})`, case-insensitive, first match.
    fn find_hex_after<'a>(s: &'a str, prefix: &str, min: usize, max: usize) -> Option<&'a str> {
        let b = s.as_bytes();
        let p = prefix.as_bytes();
        let mut i = 0;
        while i + p.len() < b.len() {
            if b[i..i + p.len()].eq_ignore_ascii_case(p) && matches!(b[i + p.len()], b'_' | b'&') {
                let start = i + p.len() + 1;
                let mut end = start;
                while end < b.len() && end - start < max && b[end].is_ascii_hexdigit() {
                    end += 1;
                }
                if end - start >= min {
                    return Some(&s[start..end]);
                }
            }
            i += 1;
        }
        None
    }

    fn starts_with_ignore_case(s: &str, prefix: &str) -> bool {
        s.len() >= prefix.len() && s.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
    }
}

// ------------------------------------------------------------------ Bluetooth

/// A paired Bluetooth device (Classic and LE endpoints of the same device are merged by container).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct BluetoothDevice {
    pub container_id: Guid,
    pub name: String,
    pub is_connected: bool,
    /// "Bluetooth", "Bluetooth LE" or "Bluetooth + LE" (set by the watcher).
    pub transport: String,
    pub input_summary: String,
    pub event_count: u64,
}

impl BluetoothDevice {
    /// `"Connected · {transport}"` / `"Not connected · {transport}"`.
    pub fn status(&self) -> String {
        format!(
            "{} · {}",
            if self.is_connected {
                "Connected"
            } else {
                "Not connected"
            },
            self.transport
        )
    }

    /// `· Input: Mouse, Touch Screen` from the distinct kinds of its collections, or a hint when it has none.
    pub fn input_summary_text(kinds: &[String], is_connected: bool) -> String {
        let mut distinct: Vec<&str> = Vec::new();
        for k in kinds {
            if !distinct.contains(&k.as_str()) {
                distinct.push(k);
            }
        }
        if !distinct.is_empty() {
            format!("· Input: {}", distinct.join(", "))
        } else if is_connected {
            "· No input interface".to_owned()
        } else {
            "· Connect it to see its inputs".to_owned()
        }
    }

    /// The mapping scope key of this device (`bt:{container}`).
    pub fn device_key(&self) -> String {
        crate::mapping::device_key_bt(self.container_id)
    }
}

// ------------------------------------------------------------------ events

/// One decoded input: a button press/release, a scroll, a key, or movement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputEvent {
    pub time: EventTime,
    pub device: DeviceId,
    pub action: String,
    pub name: String,
    pub code: String,
    pub behavior: String,
    pub details: String,
    /// Releases and key repeats — hidden unless "Show releases" is on.
    pub is_minor: bool,
    /// Pointer/touch/axis movement — only recorded when "Show movement" is on.
    pub is_movement: bool,
    pub is_relative: bool,
    pub dx: i32,
    pub dy: i32,
    /// Number of reports merged into this row.
    pub reports: u32,
    /// Windows performs an action for it by default (kept by "Applied actions only").
    pub is_applied: bool,
    /// Identifies the input for mappings (see [`crate::triggers`]); `None` if it can't be mapped.
    pub trigger_id: Option<String>,
}

/// How close movement reports must be to be merged into one stream row.
pub const MOVEMENT_MERGE_WINDOW_MS: i64 = 400;
/// Maximum rows kept in the stream.
pub const MAX_EVENTS: usize = 2000;

impl InputEvent {
    /// Local time as `HH:mm:ss.fff`.
    pub fn time_text(&self) -> String {
        self.time.time_text()
    }

    /// Whether `next` should be merged into `self` (the newest stream row): both movement, same device and
    /// name, less than [`MOVEMENT_MERGE_WINDOW_MS`] apart.
    pub fn can_merge(&self, next: &InputEvent) -> bool {
        self.is_movement
            && next.is_movement
            && self.device == next.device
            && self.name == next.name
            && next.time.millis_since(&self.time) < MOVEMENT_MERGE_WINDOW_MS
    }

    /// Collapses a stream of movement reports into a single row (C# `MergeWith`).
    pub fn merge_with(&self, next: &InputEvent) -> InputEvent {
        let reports = self.reports + 1;
        let mut merged = next.clone();
        merged.reports = reports;
        if self.is_relative && next.is_relative {
            merged.dx = self.dx.wrapping_add(next.dx);
            merged.dy = self.dy.wrapping_add(next.dy);
            merged.code = format!(
                "Δ {}, {}",
                text::signed(merged.dx.into()),
                text::signed(merged.dy.into())
            );
            merged.details = format!("{reports} reports");
        } else {
            merged.details = format!("{} · {reports} reports", next.details);
        }
        merged
    }

    /// One tab-separated line for "Copy": time, action, name, code, behavior, device, VID:PID, details.
    pub fn tsv_row(&self, device: &DeviceInfo) -> String {
        [
            self.time_text().as_str(),
            &self.action,
            &self.name,
            &self.code,
            &self.behavior,
            &device.display(),
            device.vid_pid.as_deref().unwrap_or(""),
            &self.details,
        ]
        .join("\t")
    }
}

#[cfg(test)]
mod tests {
    use super::naming::*;
    use super::*;

    #[test]
    fn guid_format_and_parse() {
        let g: Guid = "3F2504E0-4F89-11D3-9A0C-0305E82C3301".parse().unwrap();
        assert_eq!(g.to_string(), "3f2504e0-4f89-11d3-9a0c-0305e82c3301");
        assert_eq!("{3f2504e0-4f89-11d3-9a0c-0305e82c3301}".parse::<Guid>().unwrap(), g);
        assert_eq!("3f2504e04f8911d39a0c0305e82c3301".parse::<Guid>().unwrap(), g);
        assert!("3f2504e0-4f89-11d3-9a0c-0305e82c330".parse::<Guid>().is_err());
        assert!("3f2504e0x4f89-11d3-9a0c-0305e82c3301".parse::<Guid>().is_err());
        assert!("3f2504e0-4f89-11d3-9a0c-0305e82c330g".parse::<Guid>().is_err());
        assert!("+f2504e0-4f89-11d3-9a0c-0305e82c3301".parse::<Guid>().is_err());
        assert_eq!(Guid::NIL.to_string(), "00000000-0000-0000-0000-000000000000");
        let (d1, d2, d3, d4) = g.to_fields();
        assert_eq!((d1, d2, d3), (0x3f2504e0, 0x4f89, 0x11d3));
        assert_eq!(d4, [0x9a, 0x0c, 0x03, 0x05, 0xe8, 0x2c, 0x33, 0x01]);
        assert_eq!(Guid::from_fields(d1, d2, d3, d4), g);
    }

    #[test]
    fn guid_serde_and_random() {
        let g: Guid = "0a1b2c3d-4e5f-6071-8293-a4b5c6d7e8f9".parse().unwrap();
        assert_eq!(
            serde_json::to_string(&g).unwrap(),
            "\"0a1b2c3d-4e5f-6071-8293-a4b5c6d7e8f9\""
        );
        assert_eq!(
            serde_json::from_str::<Guid>("\"0A1B2C3D-4E5F-6071-8293-A4B5C6D7E8F9\"").unwrap(),
            g
        );
        let a = Guid::new_v4();
        let b = Guid::new_v4();
        assert_ne!(a, b);
        let s = a.to_string();
        assert_eq!(&s[14..15], "4");
        assert!(matches!(&s[19..20], "8" | "9" | "a" | "b"));
    }

    #[test]
    fn time_text() {
        // 2026-12-11 13:05:09.042 UTC
        let t = EventTime::new(1_797_080_709_042, 0);
        assert_eq!(t.time_text(), "13:05:09.042");
        assert_eq!(EventTime::new(1_797_080_709_042, 60).time_text(), "14:05:09.042");
        assert_eq!(EventTime::new(1_797_080_709_042, -14 * 60).time_text(), "23:05:09.042");
        assert_eq!(EventTime::new(0, 0).time_text(), "00:00:00.000");
    }

    #[test]
    fn device_texts() {
        let inj = DeviceInfo::injected();
        assert_eq!(
            inj.display(),
            "Injected input · No device handle (SendInput / remote desktop / virtual)"
        );
        let d = DeviceInfo {
            path: "p".into(),
            name: "Ring".into(),
            kind: "Mouse".into(),
            vid_pid: Some("046D:C52B".into()),
            is_bluetooth: true,
            ..Default::default()
        };
        assert_eq!(d.tooltip(), "Ring\nMouse\nManufacturer: ?\nVID/PID: 046D:C52B\np");
        assert_eq!(d.device_line(None), "Ring · Mouse · Bluetooth");
        let owner = BluetoothDevice {
            name: "R02".into(),
            ..Default::default()
        };
        assert_eq!(d.device_line(Some(&owner)), "R02 (Bluetooth) · Mouse");
        let direct = DeviceInfo::direct("p", "Ring", None, 0x0D, 0x04);
        assert_eq!(direct.kind, "Touch Screen (hidden from Windows)");
        assert!(direct.is_bluetooth);
    }

    #[test]
    fn bluetooth_texts() {
        let mut bt = BluetoothDevice {
            transport: "Bluetooth LE".into(),
            ..Default::default()
        };
        assert_eq!(bt.status(), "Not connected · Bluetooth LE");
        bt.is_connected = true;
        assert_eq!(bt.status(), "Connected · Bluetooth LE");
        let kinds = vec!["Mouse".to_owned(), "Touch Screen".to_owned(), "Mouse".to_owned()];
        assert_eq!(
            BluetoothDevice::input_summary_text(&kinds, true),
            "· Input: Mouse, Touch Screen"
        );
        assert_eq!(BluetoothDevice::input_summary_text(&[], true), "· No input interface");
        assert_eq!(
            BluetoothDevice::input_summary_text(&[], false),
            "· Connect it to see its inputs"
        );
        assert_eq!(bt.device_key(), "bt:00000000-0000-0000-0000-000000000000");
    }

    #[test]
    fn hid_interface_path() {
        let kb = r"\\?\HID#VID_046D&PID_C52B&MI_00#8&1#{884b96c3-56ef-11d1-bc8c-00a0c91405dd}";
        assert_eq!(
            to_hid_interface_path(kb),
            r"\\?\HID#VID_046D&PID_C52B&MI_00#8&1#{4d1e55b2-f16f-11cf-88cb-001111000030}"
        );
        let mouse = r"\\?\hid#vid_1&pid_2#x#{378DE44C-56EF-11D1-BC8C-00A0C91405DD}";
        assert_eq!(
            to_hid_interface_path(mouse),
            r"\\?\hid#vid_1&pid_2#x#{4d1e55b2-f16f-11cf-88cb-001111000030}"
        );
        let acpi = r"\\?\ACPI#PNP0303#4&1#{884b96c3-56ef-11d1-bc8c-00a0c91405dd}";
        assert_eq!(to_hid_interface_path(acpi), acpi);
        assert_eq!(to_hid_interface_path(""), "");
    }

    #[test]
    fn bluetooth_detection_and_vid_pid() {
        assert!(is_bluetooth_path(
            r"\\?\HID#{00001124-0000-1000-8000-00805f9b34fb}_VID&0002"
        ));
        assert!(is_bluetooth_path(r"\\?\HID#{00001812-0000-1000-8000-00805f9b34fb}_Dev"));
        assert!(is_bluetooth_path(r"\\?\BTHENUM#x"));
        assert!(is_bluetooth_path(r"\\?\hid#bthle#x"));
        assert!(!is_bluetooth_path(r"\\?\HID#VID_046D&PID_C52B"));
        assert_eq!(
            vid_pid_from_path(r"\\?\HID#VID_046d&PID_c52b&MI_00").as_deref(),
            Some("046D:C52B")
        );
        assert_eq!(
            vid_pid_from_path(r"\\?\HID#{00001812}_Dev_VID&02046d_PID&b023&Col03").as_deref(),
            Some("046D:B023")
        );
        assert_eq!(
            vid_pid_from_path(r"\\?\HID#VID_04&VID_1234&PID_ABCD").as_deref(),
            Some("1234:ABCD")
        );
        assert_eq!(vid_pid_from_path(r"\\?\ACPI#PNP0303"), None);
        assert_eq!(vid_pid_from_path(r"VID_1234"), None);
        assert_eq!(vid_pid_text(0x46d, 0xc52b), "046D:C52B");
        assert_eq!(vid_pid_text(0x1_0000, 1), "10000:0001");
        assert_eq!(
            fallback_name("x", true, Some("046D:B023")),
            "Bluetooth device (046D:B023)"
        );
        assert_eq!(fallback_name(r"\\?\Root#x", false, None), "Virtual device");
        assert_eq!(fallback_name("x", false, None), "Unnamed device");
    }

    fn movement(dx: i32, dy: i32, relative: bool, ms: i64) -> InputEvent {
        InputEvent {
            time: EventTime::new(ms, 0),
            device: DeviceId(7),
            action: "Move".into(),
            name: "Mouse move".into(),
            code: format!("Δ {}, {}", text::signed(dx.into()), text::signed(dy.into())),
            behavior: "Moves the cursor".into(),
            details: "raw".into(),
            is_minor: false,
            is_movement: true,
            is_relative: relative,
            dx,
            dy,
            reports: 1,
            is_applied: false,
            trigger_id: None,
        }
    }

    #[test]
    fn merge_relative_and_absolute() {
        let a = movement(3, -2, true, 1000);
        let b = movement(-3, -1, true, 1100);
        assert!(a.can_merge(&b));
        let m = a.merge_with(&b);
        assert_eq!((m.dx, m.dy, m.reports), (0, -3, 2));
        assert_eq!(m.code, "Δ 0, -3");
        assert_eq!(m.details, "2 reports");
        assert_eq!(m.time, b.time);
        let m3 = m.merge_with(&movement(5, 0, true, 1200));
        assert_eq!(
            (m3.code.as_str(), m3.details.as_str(), m3.reports),
            ("Δ +5, -3", "3 reports", 3)
        );

        let abs = movement(0, 0, false, 1000);
        let m = abs.merge_with(&movement(0, 0, false, 1100));
        assert_eq!(m.details, "raw · 2 reports");
        assert!(!a.can_merge(&movement(1, 1, true, 1400)));
        let mut other = movement(1, 1, true, 1100);
        other.name = "X".into();
        assert!(!a.can_merge(&other));
    }

    #[test]
    fn tsv_row() {
        let e = movement(1, 2, true, 0);
        let d = DeviceInfo {
            name: "M".into(),
            kind: "Mouse".into(),
            ..Default::default()
        };
        assert_eq!(
            e.tsv_row(&d),
            "00:00:00.000\tMove\tMouse move\tΔ +1, +2\tMoves the cursor\tM · Mouse\t\traw"
        );
    }
}
