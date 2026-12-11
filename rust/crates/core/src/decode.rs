//! Keyboard / mouse / HID decoding (port of the decoding half of `RawInputListener.cs`).
//!
//! The [`Decoder`] owns one entry per input collection (its [`DeviceInfo`], HID layout, a [`HidParser`] and the
//! per-device decode state) and turns raw data into [`InputEvent`]s plus [`RawKey`] notifications for the
//! key blocker. HID report parsing goes through the [`HidParser`] trait: the platform implements it with
//! `HidP_GetUsagesEx` / `HidP_GetUsageValue`, tests fake it.

use std::collections::{HashMap, HashSet};

use crate::model::{DeviceId, DeviceInfo, EventTime, InputEvent};
use crate::tables::{KeyTable, UsageTable};
use crate::text::{fixed, hex_bytes, signed, signed_no_zero};
use crate::triggers;

/// `RI_KEY_BREAK`: key up.
pub const RI_KEY_BREAK: u16 = 0x01;
/// `RI_KEY_E0`: extended scan code.
pub const RI_KEY_E0: u16 = 0x02;
/// `MOUSE_MOVE_ABSOLUTE`.
pub const MOUSE_MOVE_ABSOLUTE: u16 = 0x01;
/// `RI_MOUSE_WHEEL`.
pub const RI_MOUSE_WHEEL: u16 = 0x0400;
/// `RI_MOUSE_HWHEEL`.
pub const RI_MOUSE_HWHEEL: u16 = 0x0800;

/// Drag distance (relative mouse units) below which a left press/release is a click.
pub const DRAG_THRESHOLD_RELATIVE: i32 = 15;
/// Drag distance (absolute 0..65535 units) below which an absolute press/release is a tap.
pub const DRAG_THRESHOLD_ABSOLUTE: i32 = 600;

/// `RAWKEYBOARD` fields the decoder needs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyboardData {
    pub make_code: u16,
    pub flags: u16,
    pub vk: u16,
}

/// `RAWMOUSE` fields the decoder needs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MouseData {
    /// `usFlags`.
    pub flags: u16,
    /// `usButtonFlags`.
    pub buttons: u16,
    /// `usButtonData` (wheel delta, reinterpreted as signed).
    pub button_data: u16,
    /// `lLastX`.
    pub x: i32,
    /// `lLastY`.
    pub y: i32,
}

/// One input value capability (`HIDP_VALUE_CAPS`, only the fields the decoder uses).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ValueCap {
    pub report_id: u8,
    pub usage_page: u16,
    pub link_collection: u16,
    pub is_range: bool,
    /// `NotRange.Usage` or `Range.UsageMin`.
    pub usage_min: u16,
    /// `Range.UsageMax` (ignored unless `is_range`).
    pub usage_max: u16,
    pub logical_min: i32,
    pub logical_max: i32,
    pub bit_size: u16,
    pub report_count: u16,
    pub is_absolute: bool,
}

/// What the decoder needs to know about a collection's reports, read once from its preparsed data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HidLayout {
    /// Top-level collection page / usage (`HIDP_CAPS`).
    pub usage_page: u16,
    pub usage: u16,
    /// `HidP_MaxUsageListLength` (the platform caps it at 512); 0 = no buttons.
    pub max_usages: u32,
    pub value_caps: Vec<ValueCap>,
    /// Logical range of the X axis (for the swipe threshold), 1000 when unknown.
    pub touch_range: i32,
}

impl Default for HidLayout {
    fn default() -> Self {
        HidLayout {
            usage_page: 0,
            usage: 0,
            max_usages: 0,
            value_caps: Vec::new(),
            touch_range: 1000,
        }
    }
}

impl HidLayout {
    /// Builds a layout and derives `touch_range` from the first Generic Desktop X cap (`max - min` when
    /// its logical max is positive, else 1000), like the C# `ReadLayout`.
    pub fn new(usage_page: u16, usage: u16, max_usages: u32, value_caps: Vec<ValueCap>) -> HidLayout {
        let touch_range = value_caps
            .iter()
            .find(|c| c.usage_page == 0x01 && c.usage_min == 0x30)
            .filter(|c| c.logical_max > 0)
            .map(|c| c.logical_max.wrapping_sub(c.logical_min))
            .unwrap_or(1000);
        HidLayout {
            usage_page,
            usage,
            max_usages,
            value_caps,
            touch_range,
        }
    }
}

/// Parses input reports of one collection (`HidP_*` on its preparsed data).
pub trait HidParser: Send {
    /// Appends the buttons (page, usage) currently pressed in `report` (`HidP_GetUsagesEx` with at most
    /// `max_usages` entries). Returns false if the report could not be parsed.
    fn usages(&self, report: &[u8], max_usages: u32, out: &mut Vec<(u16, u16)>) -> bool;

    /// The raw (unsigned) value of `usage` described by `cap` (`HidP_GetUsageValue` with the cap's page and
    /// link collection), or `None` if it is not in this report.
    fn usage_value(&self, cap: &ValueCap, usage: u16, report: &[u8]) -> Option<u32>;
}

/// A device produced a virtual-key down/up (keyboards, and media keys Windows maps to keys). Feed these to
/// the key blocker's `note_raw` before running mappings on the events of the same call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawKey {
    pub device: DeviceId,
    pub vk: u16,
    pub down: bool,
}

/// What one decoder call produced. Reuse it between calls (`clear` keeps the allocations).
#[derive(Clone, Debug, Default)]
pub struct DecodeOutput {
    pub events: Vec<InputEvent>,
    pub raw_keys: Vec<RawKey>,
}

impl DecodeOutput {
    pub fn clear(&mut self) {
        self.events.clear();
        self.raw_keys.clear();
    }
}

/// A recognised drag/swipe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gesture {
    /// tap, up, down, left or right (see [`triggers::gesture`]).
    pub id: &'static str,
    pub name: String,
    pub behavior: String,
    /// `Δ {dx}, {dy}`.
    pub delta: String,
    pub is_tap: bool,
}

/// Classifies a movement: a tap/click below `threshold` on both axes, else the dominant direction (vertical
/// wins ties). `touch`: finger on a touch screen (or touch emulated with absolute pointer moves) vs. a mouse drag.
pub fn describe_gesture(dx: i32, dy: i32, threshold: i32, touch: bool) -> Gesture {
    let delta = format!("Δ {dx}, {dy}");
    let (ax, ay) = (i64::from(dx).abs(), i64::from(dy).abs());
    let t = i64::from(threshold);
    if ax < t && ay < t {
        return Gesture {
            id: "tap",
            name: if touch { "Tap" } else { "Click" }.to_owned(),
            behavior: if touch {
                "Taps the screen where the finger touched — acts like a left click there"
            } else {
                "Left click"
            }
            .to_owned(),
            delta,
            is_tap: true,
        };
    }
    let dir = if ay >= ax {
        if dy < 0 { "up" } else { "down" }
    } else if dx < 0 {
        "left"
    } else {
        "right"
    };
    if !touch {
        return Gesture {
            id: dir,
            name: format!("Drag {dir}"),
            behavior: format!("Left-button drag {dir}: moves or selects whatever is under the cursor"),
            delta,
            is_tap: false,
        };
    }
    let behavior = match dir {
        "up" => "Finger swiped up: scrolls the content down (next item/video in feeds)",
        "down" => "Finger swiped down: scrolls the content up (previous item/video)",
        "left" => "Finger swiped left: scrolls right / next page or photo",
        _ => "Finger swiped right: scrolls left / previous page or photo",
    };
    Gesture {
        id: dir,
        name: format!("Swipe {dir}"),
        behavior: behavior.to_owned(),
        delta,
        is_tap: false,
    }
}

/// Sign-extends a raw HID value when the cap's logical minimum is negative (C# `ToSigned`).
pub fn to_signed(raw: u32, logical_min: i32, bit_size: u16) -> i32 {
    if logical_min < 0 && bit_size > 0 && bit_size < 32 && raw & (1u32 << (bit_size - 1)) != 0 {
        (raw | (!0u32 << bit_size)) as i32
    } else {
        raw as i32
    }
}

/// Mouse button flags: (flag, name, is release, behavior).
pub const MOUSE_BUTTONS: &[(u16, &str, bool, &str)] = &[
    (
        0x0001,
        "Left button",
        false,
        "Primary click (select / activate); held + moved = drag",
    ),
    (0x0002, "Left button", true, "Ends the click / drag"),
    (0x0004, "Right button", false, "Opens the context menu (on release)"),
    (0x0008, "Right button", true, "Opens the context menu"),
    (
        0x0010,
        "Middle button",
        false,
        "Opens links in a new tab; auto-scroll in browsers",
    ),
    (0x0020, "Middle button", true, "Ends the middle click"),
    (
        0x0040,
        "X1 (Back) button",
        false,
        "Navigates back (browsers, File Explorer)",
    ),
    (0x0080, "X1 (Back) button", true, "Ends the back click"),
    (
        0x0100,
        "X2 (Forward) button",
        false,
        "Navigates forward (browsers, File Explorer)",
    ),
    (0x0200, "X2 (Forward) button", true, "Ends the forward click"),
];

/// Per-device decode state.
#[derive(Clone, Debug, Default)]
pub struct DecodeState {
    /// Virtual keys currently down (to recognise auto-repeat).
    pub pressed_keys: HashSet<u16>,
    /// Buttons (`page << 16 | usage`) pressed in the last report of each report id, in report order.
    pub pressed_by_report: HashMap<u8, Vec<u32>>,
    /// Last value of each (report id, page, usage, link collection).
    pub last_values: HashMap<(u8, u16, u16, u16), i32>,
    pub touch_x: i32,
    pub touch_y: i32,
    pub touch_start_x: i32,
    pub touch_start_y: i32,
    pub touch_range: i32,
    pub dragging: bool,
    pub drag_dx: i32,
    pub drag_dy: i32,
    pub abs_x: i32,
    pub abs_y: i32,
    pub drag_start_abs_x: i32,
    pub drag_start_abs_y: i32,
    /// Non-movement events emitted for this device.
    pub event_count: u64,
}

struct HidDevice {
    layout: HidLayout,
    parser: Box<dyn HidParser>,
}

struct Entry {
    info: DeviceInfo,
    hid: Option<HidDevice>,
    state: DecodeState,
}

impl Entry {
    fn new(info: DeviceInfo, hid: Option<HidDevice>) -> Entry {
        let touch_range = hid.as_ref().map_or(1000, |h| h.layout.touch_range);
        Entry {
            info,
            hid,
            state: DecodeState {
                touch_range,
                ..DecodeState::default()
            },
        }
    }
}

/// One event before it is stamped with time and device.
struct Ev {
    action: String,
    name: String,
    code: String,
    behavior: String,
    details: String,
    minor: bool,
    movement: bool,
    relative: bool,
    dx: i32,
    dy: i32,
    applied: bool,
    trigger: Option<String>,
}

impl Ev {
    fn new(
        action: impl Into<String>,
        name: impl Into<String>,
        code: String,
        behavior: impl Into<String>,
        details: String,
    ) -> Ev {
        Ev {
            action: action.into(),
            name: name.into(),
            code,
            behavior: behavior.into(),
            details,
            minor: false,
            movement: false,
            relative: false,
            dx: 0,
            dy: 0,
            applied: false,
            trigger: None,
        }
    }
}

struct Sink<'a> {
    id: DeviceId,
    now: EventTime,
    out: &'a mut DecodeOutput,
}

impl Sink<'_> {
    fn emit(&mut self, state: &mut DecodeState, e: Ev) {
        if !e.movement {
            state.event_count += 1;
        }
        self.out.events.push(InputEvent {
            time: self.now,
            device: self.id,
            action: e.action,
            name: e.name,
            code: e.code,
            behavior: e.behavior,
            details: e.details,
            is_minor: e.minor,
            is_movement: e.movement,
            is_relative: e.relative,
            dx: e.dx,
            dy: e.dy,
            reports: 1,
            is_applied: e.applied,
            trigger_id: e.trigger,
        });
    }

    fn raw_key(&mut self, vk: u16, down: bool) {
        self.out.raw_keys.push(RawKey {
            device: self.id,
            vk,
            down,
        });
    }
}

/// Decodes raw input into events, owning the per-device state. The injected pseudo-device
/// ([`DeviceId::INJECTED`]) is always present.
pub struct Decoder {
    devices: HashMap<DeviceId, Entry>,
    /// Upper-cased paths of collections read directly; raw HID input for them is ignored.
    direct_paths: HashSet<String>,
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Decoder {
    pub fn new() -> Decoder {
        let mut devices = HashMap::new();
        devices.insert(DeviceId::INJECTED, Entry::new(DeviceInfo::injected(), None));
        Decoder {
            devices,
            direct_paths: HashSet::new(),
        }
    }

    /// Registers (or replaces) a device. `hid` is its layout and parser when preparsed data is available.
    pub fn add_device(&mut self, id: DeviceId, info: DeviceInfo, hid: Option<(HidLayout, Box<dyn HidParser>)>) {
        let hid = hid.map(|(layout, parser)| HidDevice { layout, parser });
        self.devices.insert(id, Entry::new(info, hid));
    }

    /// Forgets a device and its state; returns its info. The injected device cannot be removed.
    pub fn remove_device(&mut self, id: DeviceId) -> Option<DeviceInfo> {
        if id.is_injected() {
            return None;
        }
        self.devices.remove(&id).map(|e| e.info)
    }

    pub fn contains(&self, id: DeviceId) -> bool {
        self.devices.contains_key(&id)
    }

    pub fn device(&self, id: DeviceId) -> Option<&DeviceInfo> {
        self.devices.get(&id).map(|e| &e.info)
    }

    /// Mutable access, e.g. to set `container_id` or replace a fallback name.
    pub fn device_mut(&mut self, id: DeviceId) -> Option<&mut DeviceInfo> {
        self.devices.get_mut(&id).map(|e| &mut e.info)
    }

    pub fn devices(&self) -> impl Iterator<Item = (DeviceId, &DeviceInfo)> {
        self.devices.iter().map(|(id, e)| (*id, &e.info))
    }

    /// The HID layout of a device, if it has one.
    pub fn layout(&self, id: DeviceId) -> Option<&HidLayout> {
        self.devices.get(&id).and_then(|e| e.hid.as_ref()).map(|h| &h.layout)
    }

    pub fn state(&self, id: DeviceId) -> Option<&DecodeState> {
        self.devices.get(&id).map(|e| &e.state)
    }

    /// Non-movement events emitted for a device since it was added or counts were reset.
    pub fn event_count(&self, id: DeviceId) -> u64 {
        self.devices.get(&id).map_or(0, |e| e.state.event_count)
    }

    pub fn reset_event_counts(&mut self) {
        for e in self.devices.values_mut() {
            e.state.event_count = 0;
        }
    }

    /// From now on, raw HID input ([`Decoder::hid_input`]) from this path is ignored because the app reads
    /// the collection directly (case-insensitive path match).
    pub fn set_direct_path(&mut self, path: &str) {
        self.direct_paths.insert(path.to_uppercase());
    }

    pub fn clear_direct_path(&mut self, path: &str) {
        self.direct_paths.remove(&path.to_uppercase());
    }

    pub fn is_direct_path(&self, path: &str) -> bool {
        self.direct_paths.contains(&path.to_uppercase())
    }

    // ------------------------------------------------------------------ keyboard

    /// Decodes a `RAWKEYBOARD`. Unknown devices are ignored.
    pub fn keyboard(&mut self, id: DeviceId, now: EventTime, data: KeyboardData, out: &mut DecodeOutput) {
        let Some(entry) = self.devices.get_mut(&id) else { return };
        let mut sink = Sink { id, now, out };
        let KeyboardData { make_code, flags, vk } = data;
        if vk == 0xFF {
            return; // fake key that is part of an escaped scan-code sequence
        }
        let d = &mut entry.state;
        let up = flags & RI_KEY_BREAK != 0;
        let mut repeat = false;
        if up {
            d.pressed_keys.remove(&vk);
        } else {
            repeat = !d.pressed_keys.insert(vk);
        }
        sink.raw_key(vk, !up);

        let (name, behavior) = KeyTable::describe(vk);
        let scan = if flags & RI_KEY_E0 != 0 {
            format!("E0 {make_code:02X}")
        } else {
            format!("{make_code:02X}")
        };
        let action = if up {
            "Released"
        } else if repeat {
            "Held (auto-repeat)"
        } else {
            "Pressed"
        };
        let mut e = Ev::new(
            action,
            name,
            format!("VK 0x{vk:02X} · scan {scan}"),
            behavior,
            format!("flags=0x{flags:X}"),
        );
        e.minor = up || repeat;
        e.applied = !up && !matches!(vk, 0x10..=0x12 | 0xA0..=0xA5);
        e.trigger = if up || repeat { None } else { Some(triggers::key(vk)) };
        sink.emit(d, e);
    }

    // ------------------------------------------------------------------ mouse

    /// Decodes a `RAWMOUSE`. Unknown devices are ignored.
    pub fn mouse(&mut self, id: DeviceId, now: EventTime, data: MouseData, out: &mut DecodeOutput) {
        let Some(entry) = self.devices.get_mut(&id) else { return };
        let mut sink = Sink { id, now, out };
        let d = &mut entry.state;
        let MouseData {
            flags,
            buttons,
            button_data,
            x,
            y,
        } = data;
        let wheel = button_data as i16;
        let absolute = flags & MOUSE_MOVE_ABSOLUTE != 0;
        let raw_text = format!("flags=0x{flags:X} buttons=0x{buttons:04X} x={x} y={y}");

        if absolute {
            d.abs_x = x;
            d.abs_y = y;
        } else if d.dragging {
            d.drag_dx = d.drag_dx.wrapping_add(x);
            d.drag_dy = d.drag_dy.wrapping_add(y);
        }

        if x != 0 || y != 0 {
            let mut e = if absolute {
                Ev::new(
                    "Move",
                    "Pointer position (absolute)",
                    format!("ABS {x}, {y}"),
                    "Moves the cursor to an exact point — typical of touch/tablet emulation",
                    raw_text.clone(),
                )
            } else {
                let mut e = Ev::new(
                    "Move",
                    "Mouse move",
                    format!("Δ {}, {}", signed(x.into()), signed(y.into())),
                    "Moves the cursor",
                    raw_text.clone(),
                );
                e.relative = true;
                e.dx = x;
                e.dy = y;
                e
            };
            e.movement = true;
            sink.emit(d, e);
        }

        for &(flag, name, up, behavior) in MOUSE_BUTTONS {
            if buttons & flag == 0 {
                continue;
            }
            let mut action = if up { "Released" } else { "Pressed" }.to_owned();
            if flag == 0x0001 {
                d.dragging = true;
                d.drag_dx = 0;
                d.drag_dy = 0;
                d.drag_start_abs_x = d.abs_x;
                d.drag_start_abs_y = d.abs_y;
            } else if flag == 0x0002 && d.dragging {
                d.dragging = false;
                let gesture = if absolute {
                    describe_gesture(
                        d.abs_x.wrapping_sub(d.drag_start_abs_x),
                        d.abs_y.wrapping_sub(d.drag_start_abs_y),
                        DRAG_THRESHOLD_ABSOLUTE,
                        true,
                    )
                } else {
                    describe_gesture(d.drag_dx, d.drag_dy, DRAG_THRESHOLD_RELATIVE, false)
                };
                if !gesture.is_tap {
                    let mut e = Ev::new(
                        "Drag gesture",
                        gesture.name,
                        format!("RI_MOUSE 0x{flag:04X}"),
                        gesture.behavior,
                        format!("{} · {raw_text}", gesture.delta),
                    );
                    e.applied = true;
                    e.trigger = Some(triggers::gesture(absolute, gesture.id));
                    sink.emit(d, e);
                    continue;
                }
                action.push_str(" — click");
            }
            let mut e = Ev::new(
                action,
                name,
                format!("RI_MOUSE 0x{flag:04X}"),
                behavior,
                raw_text.clone(),
            );
            e.minor = up;
            e.applied = !up;
            e.trigger = if up { None } else { Some(triggers::mouse(flag)) };
            sink.emit(d, e);
        }

        let notch_text = fixed(f64::from(wheel.unsigned_abs()) / 120.0, 2);
        if buttons & RI_MOUSE_WHEEL != 0 {
            let positive = wheel > 0;
            let mut e = Ev::new(
                if positive { "Scroll up" } else { "Scroll down" },
                "Mouse wheel",
                format!("WHEEL {}", signed_no_zero(wheel.into())),
                format!(
                    "Scrolls the content under the cursor {} ({notch_text} notch; 1 notch ≈ 3 lines)",
                    if positive { "up" } else { "down" }
                ),
                raw_text.clone(),
            );
            e.applied = true;
            e.trigger = Some(triggers::wheel(false, positive));
            sink.emit(d, e);
        }

        if buttons & RI_MOUSE_HWHEEL != 0 {
            let positive = wheel > 0;
            let mut e = Ev::new(
                if positive { "Scroll right" } else { "Scroll left" },
                "Horizontal wheel",
                format!("HWHEEL {}", signed_no_zero(wheel.into())),
                format!(
                    "Scrolls the content under the cursor {}",
                    if positive { "right" } else { "left" }
                ),
                raw_text,
            );
            e.applied = true;
            e.trigger = Some(triggers::wheel(true, positive));
            sink.emit(d, e);
        }
    }

    // ------------------------------------------------------------------ HID

    /// Decodes a `RAWHID` block from Raw Input: `dwSizeHid` (u32 LE), `dwCount` (u32 LE), then the reports.
    /// Ignored when the device is read directly (see [`Decoder::set_direct_path`]) or unknown.
    pub fn hid_input(&mut self, id: DeviceId, now: EventTime, data: &[u8], out: &mut DecodeOutput) {
        if data.len() < 8 {
            return;
        }
        let size = u32::from_le_bytes([data[0], data[1], data[2], data[3]]) as usize;
        let count = u32::from_le_bytes([data[4], data[5], data[6], data[7]]) as usize;
        self.hid_reports(id, now, size, count, &data[8..], out);
    }

    /// Decodes `count` reports of `size` bytes each from `raw` (`RAWHID.bRawData`). Ignored when the device
    /// is read directly or unknown.
    pub fn hid_reports(
        &mut self,
        id: DeviceId,
        now: EventTime,
        size: usize,
        count: usize,
        raw: &[u8],
        out: &mut DecodeOutput,
    ) {
        let Some(entry) = self.devices.get(&id) else { return };
        if self.is_direct_path(&entry.info.path) {
            return; // already read directly; don't decode it twice
        }
        if size == 0 {
            return;
        }
        for i in 0..count {
            let offset = i * size;
            if offset + size > raw.len() {
                break;
            }
            self.hid_report(id, now, &raw[offset..offset + size], out);
        }
    }

    /// Decodes one input report (also used for reports read directly from a hidden collection).
    pub fn hid_report(&mut self, id: DeviceId, now: EventTime, report: &[u8], out: &mut DecodeOutput) {
        let Some(entry) = self.devices.get_mut(&id) else { return };
        let mut sink = Sink { id, now, out };
        let hex = hex_bytes(report);
        let report_id = report.first().copied().unwrap_or(0);
        let d = &mut entry.state;

        let hid = match &entry.hid {
            Some(hid) if !report.is_empty() => hid,
            _ => {
                sink.emit(
                    d,
                    Ev::new(
                        "Report",
                        "Raw HID report",
                        format!("Report ID {report_id}"),
                        "Unknown — no HID descriptor available",
                        hex,
                    ),
                );
                return;
            }
        };

        // Buttons pressed in this report, in parser order, without duplicates.
        let mut usages = Vec::new();
        let mut parsed = hid.layout.max_usages == 0 || hid.parser.usages(report, hid.layout.max_usages, &mut usages);
        let mut pressed: Vec<u32> = Vec::new();
        if parsed {
            for (page, usage) in usages {
                let u = (u32::from(page) << 16) | u32::from(usage);
                if !pressed.contains(&u) {
                    pressed.push(u);
                }
            }
        }

        struct Value {
            page: u16,
            usage: u16,
            value: i32,
            changed: bool,
            absolute: bool,
        }
        let mut values: Vec<Value> = Vec::new();
        for cap in &hid.layout.value_caps {
            if cap.report_id != report_id || cap.report_count != 1 {
                continue;
            }
            let last = if cap.is_range { cap.usage_max } else { cap.usage_min };
            for usage in cap.usage_min..=last {
                let Some(raw) = hid.parser.usage_value(cap, usage, report) else {
                    continue;
                };
                parsed = true;
                let value = to_signed(raw, cap.logical_min, cap.bit_size);
                let key = (report_id, cap.usage_page, usage, cap.link_collection);
                let changed = d.last_values.get(&key) != Some(&value);
                d.last_values.insert(key, value);
                values.push(Value {
                    page: cap.usage_page,
                    usage,
                    value,
                    changed,
                    absolute: cap.is_absolute,
                });
            }
        }

        if !parsed {
            sink.emit(
                d,
                Ev::new(
                    "Report",
                    "Unparsed HID report",
                    format!("Report ID {report_id}"),
                    "Not described by the device's HID descriptor — Windows ignores it",
                    hex,
                ),
            );
            return;
        }

        // Track the first touch contact's position for swipe detection.
        if let Some(v) = values.iter().find(|v| v.page == 0x01 && v.usage == 0x30) {
            d.touch_x = v.value;
        }
        if let Some(v) = values.iter().find(|v| v.page == 0x01 && v.usage == 0x31) {
            d.touch_y = v.value;
        }

        let value_text = values
            .iter()
            .map(|v| format!("{}={}", UsageTable::describe(v.page, v.usage).0, v.value))
            .collect::<Vec<_>>()
            .join("  ");
        let details = if value_text.is_empty() {
            hex.clone()
        } else {
            format!("{hex}  |  {value_text}")
        };
        let mut emitted = false;

        // Buttons: diff against the previous report with the same report ID.
        let previous = d.pressed_by_report.remove(&report_id).unwrap_or_default();
        for &u in pressed.iter().filter(|u| !previous.contains(u)) {
            let (page, usage) = ((u >> 16) as u16, u as u16);
            let is_touch_down = page == 0x0D && usage == 0x42;
            if is_touch_down {
                d.touch_start_x = d.touch_x;
                d.touch_start_y = d.touch_y;
            }
            if page == 0x0C
                && let Some(vk) = triggers::consumer_to_vk(usage)
            {
                sink.raw_key(vk, true);
            }
            // Touch-down only starts a gesture; the gesture itself is reported (and mappable) on lift-off.
            let trigger = if page == 0x0D {
                None
            } else {
                Some(triggers::hid(page, usage))
            };
            emit_usage(
                &mut sink,
                d,
                "Pressed",
                page,
                usage,
                &details,
                false,
                UsageTable::has_default_action(page, usage),
                trigger,
            );
            emitted = true;
        }
        for &u in previous.iter().filter(|u| !pressed.contains(u)) {
            let (page, usage) = ((u >> 16) as u16, u as u16);
            if page == 0x0C
                && let Some(vk) = triggers::consumer_to_vk(usage)
            {
                sink.raw_key(vk, false);
            }
            if page == 0x0D && usage == 0x42 {
                let threshold = (d.touch_range / 20).max(10);
                let gesture = describe_gesture(
                    d.touch_x.wrapping_sub(d.touch_start_x),
                    d.touch_y.wrapping_sub(d.touch_start_y),
                    threshold,
                    true,
                );
                let mut e = Ev::new(
                    "Touch gesture",
                    gesture.name,
                    "Digitizer 0x42 (finger lifted)".to_owned(),
                    gesture.behavior,
                    format!("{} · {details}", gesture.delta),
                );
                e.applied = true;
                e.trigger = Some(triggers::gesture(true, gesture.id));
                sink.emit(d, e);
            } else {
                emit_usage(&mut sink, d, "Released", page, usage, &details, true, false, None);
            }
            emitted = true;
        }
        d.pressed_by_report.insert(report_id, pressed);

        // Values: relative ones matter when non-zero, absolute ones when they change.
        for v in &values {
            if UsageTable::is_movement(v.page, v.usage) || !(if v.absolute { v.changed } else { v.value != 0 }) {
                continue;
            }
            let (name, behavior) = UsageTable::describe(v.page, v.usage);
            let mut e = Ev::new(
                if v.absolute { "Value changed" } else { "Value" },
                name,
                format!("{} 0x{:02X} = {}", UsageTable::page_name(v.page), v.usage, v.value),
                behavior,
                details.clone(),
            );
            e.applied = UsageTable::has_default_action(v.page, v.usage);
            sink.emit(d, e);
            emitted = true;
        }

        if !emitted
            && values
                .iter()
                .any(|v| v.changed && UsageTable::is_movement(v.page, v.usage))
        {
            let mut e = Ev::new(
                "Move",
                format!("{} movement", entry.info.kind),
                value_text,
                "Position/axis update",
                hex,
            );
            e.movement = true;
            sink.emit(d, e);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_usage(
    sink: &mut Sink<'_>,
    d: &mut DecodeState,
    action: &str,
    page: u16,
    usage: u16,
    details: &str,
    minor: bool,
    applied: bool,
    trigger: Option<String>,
) {
    let (name, behavior) = UsageTable::describe(page, usage);
    let mut e = Ev::new(
        action,
        name,
        format!("{} 0x{usage:02X}", UsageTable::page_name(page)),
        behavior,
        details.to_owned(),
    );
    e.minor = minor;
    e.applied = applied;
    e.trigger = trigger;
    sink.emit(d, e);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::sync::{Arc, Mutex};

    // ---------------------------------------------------------------- fake HID parser

    /// What the fake parser answers, keyed by the exact report bytes. A report without a `usages` entry
    /// parses with no buttons pressed; `Some(None)` makes `usages` fail.
    #[derive(Default)]
    struct Script {
        usages: HashMap<Vec<u8>, Option<Vec<(u16, u16)>>>,
        values: HashMap<(Vec<u8>, u16, u16), u32>,
    }

    struct FakeParser(Arc<Mutex<Script>>);

    impl HidParser for FakeParser {
        fn usages(&self, report: &[u8], _max: u32, out: &mut Vec<(u16, u16)>) -> bool {
            match self.0.lock().unwrap().usages.get(report) {
                Some(Some(u)) => {
                    out.extend_from_slice(u);
                    true
                }
                Some(None) => false,
                None => true,
            }
        }

        fn usage_value(&self, cap: &ValueCap, usage: u16, report: &[u8]) -> Option<u32> {
            self.0
                .lock()
                .unwrap()
                .values
                .get(&(report.to_vec(), cap.usage_page, usage))
                .copied()
        }
    }

    thread_local! {
        static CLOCK: RefCell<i64> = const { RefCell::new(0) };
    }

    fn now() -> EventTime {
        CLOCK.with(|c| {
            *c.borrow_mut() += 1;
            EventTime::new(*c.borrow(), 0)
        })
    }

    const DEV: DeviceId = DeviceId(42);

    fn info(kind: &str) -> DeviceInfo {
        DeviceInfo {
            path: r"\\?\HID#VID_1&PID_2#x".into(),
            name: "Dev".into(),
            kind: kind.into(),
            ..Default::default()
        }
    }

    fn cap(page: u16, usage: u16, report_id: u8, min: i32, max: i32, bits: u16, absolute: bool) -> ValueCap {
        ValueCap {
            report_id,
            usage_page: page,
            link_collection: 0,
            is_range: false,
            usage_min: usage,
            usage_max: usage,
            logical_min: min,
            logical_max: max,
            bit_size: bits,
            report_count: 1,
            is_absolute: absolute,
        }
    }

    fn hid_decoder(kind: &str, caps: Vec<ValueCap>, max_usages: u32) -> (Decoder, Arc<Mutex<Script>>) {
        let script = Arc::new(Mutex::new(Script::default()));
        let mut dec = Decoder::new();
        dec.add_device(
            DEV,
            info(kind),
            Some((
                HidLayout::new(0x0D, 0x04, max_usages, caps),
                Box::new(FakeParser(script.clone())),
            )),
        );
        (dec, script)
    }

    fn key(dec: &mut Decoder, vk: u16, flags: u16, make: u16) -> DecodeOutput {
        let mut out = DecodeOutput::default();
        dec.keyboard(
            DEV,
            now(),
            KeyboardData {
                make_code: make,
                flags,
                vk,
            },
            &mut out,
        );
        out
    }

    fn mouse(dec: &mut Decoder, flags: u16, buttons: u16, wheel: i16, x: i32, y: i32) -> DecodeOutput {
        let mut out = DecodeOutput::default();
        dec.mouse(
            DEV,
            now(),
            MouseData {
                flags,
                buttons,
                button_data: wheel as u16,
                x,
                y,
            },
            &mut out,
        );
        out
    }

    fn report(dec: &mut Decoder, bytes: &[u8]) -> DecodeOutput {
        let mut out = DecodeOutput::default();
        dec.hid_report(DEV, now(), bytes, &mut out);
        out
    }

    fn plain_decoder(kind: &str) -> Decoder {
        let mut dec = Decoder::new();
        dec.add_device(DEV, info(kind), None);
        dec
    }

    // ---------------------------------------------------------------- pure helpers

    #[test]
    fn to_signed_edges() {
        assert_eq!(to_signed(0xFF, -128, 8), -1);
        assert_eq!(to_signed(0x80, -128, 8), -128);
        assert_eq!(to_signed(0x7F, -128, 8), 127);
        assert_eq!(to_signed(0xFF, 0, 8), 255); // unsigned cap
        assert_eq!(to_signed(0x800, -2048, 12), -2048);
        assert_eq!(to_signed(0xFFF, -2048, 12), -1);
        assert_eq!(to_signed(0x8000_0000, -1, 32), i32::MIN); // 32-bit: plain reinterpretation
        assert_eq!(to_signed(0x1, -1, 1), -1);
        assert_eq!(to_signed(0x1, -1, 0), 1); // bit size 0: untouched
        assert_eq!(to_signed(0xFFFF, -1, 16), -1);
    }

    #[test]
    fn gestures_all_directions() {
        let g = describe_gesture(3, -4, 15, false);
        assert!(g.is_tap);
        assert_eq!(
            (g.id, g.name.as_str(), g.behavior.as_str(), g.delta.as_str()),
            ("tap", "Click", "Left click", "Δ 3, -4")
        );
        let g = describe_gesture(0, 0, 10, true);
        assert_eq!((g.id, g.name.as_str()), ("tap", "Tap"));
        assert_eq!(
            g.behavior,
            "Taps the screen where the finger touched — acts like a left click there"
        );
        // Exactly the threshold is no longer a tap.
        assert!(!describe_gesture(15, 0, 15, false).is_tap);
        assert!(describe_gesture(14, -14, 15, false).is_tap);

        let cases = [
            (
                (0, -20),
                "up",
                "Finger swiped up: scrolls the content down (next item/video in feeds)",
            ),
            (
                (0, 20),
                "down",
                "Finger swiped down: scrolls the content up (previous item/video)",
            ),
            (
                (-20, 5),
                "left",
                "Finger swiped left: scrolls right / next page or photo",
            ),
            (
                (20, 5),
                "right",
                "Finger swiped right: scrolls left / previous page or photo",
            ),
        ];
        for ((dx, dy), dir, behavior) in cases {
            let g = describe_gesture(dx, dy, 10, true);
            assert_eq!(
                (g.id, g.name.clone(), g.behavior.as_str()),
                (dir, format!("Swipe {dir}"), behavior)
            );
            let m = describe_gesture(dx, dy, 10, false);
            assert_eq!(m.name, format!("Drag {dir}"));
            assert_eq!(
                m.behavior,
                format!("Left-button drag {dir}: moves or selects whatever is under the cursor")
            );
        }
        // Ties go vertical.
        assert_eq!(describe_gesture(30, 30, 10, true).id, "down");
        assert_eq!(describe_gesture(-30, -30, 10, true).id, "up");
        // No overflow on extreme values.
        assert_eq!(describe_gesture(i32::MIN, 0, 10, true).id, "left");
    }

    #[test]
    fn layout_touch_range() {
        assert_eq!(HidLayout::new(0, 0, 0, vec![]).touch_range, 1000);
        assert_eq!(
            HidLayout::new(0, 0, 0, vec![cap(0x01, 0x30, 1, 0, 4095, 12, true)]).touch_range,
            4095
        );
        assert_eq!(
            HidLayout::new(0, 0, 0, vec![cap(0x01, 0x30, 1, -100, 100, 8, true)]).touch_range,
            200
        );
        assert_eq!(
            HidLayout::new(0, 0, 0, vec![cap(0x01, 0x30, 1, -100, 0, 8, true)]).touch_range,
            1000
        );
        assert_eq!(
            HidLayout::new(0, 0, 0, vec![cap(0x01, 0x31, 1, 0, 50, 8, true)]).touch_range,
            1000
        );
    }

    // ---------------------------------------------------------------- keyboard

    #[test]
    fn keyboard_press_repeat_release() {
        let mut dec = plain_decoder("Keyboard");
        let out = key(&mut dec, 0xAF, 0x00, 0x30);
        assert_eq!(
            out.raw_keys,
            [RawKey {
                device: DEV,
                vk: 0xAF,
                down: true
            }]
        );
        let e = &out.events[0];
        assert_eq!(e.action, "Pressed");
        assert_eq!(e.name, "Volume Up");
        assert_eq!(e.code, "VK 0xAF · scan 30");
        assert_eq!(e.details, "flags=0x0");
        assert!(e.is_applied && !e.is_minor && !e.is_movement);
        assert_eq!(e.trigger_id.as_deref(), Some("key:AF"));
        assert_eq!(e.device, DEV);

        let out = key(&mut dec, 0xAF, 0x00, 0x30);
        let e = &out.events[0];
        assert_eq!(e.action, "Held (auto-repeat)");
        assert!(e.is_minor && e.is_applied && e.trigger_id.is_none());
        assert!(out.raw_keys[0].down);

        let out = key(&mut dec, 0xAF, RI_KEY_BREAK | RI_KEY_E0, 0x30);
        let e = &out.events[0];
        assert_eq!(e.action, "Released");
        assert_eq!(e.code, "VK 0xAF · scan E0 30");
        assert_eq!(e.details, "flags=0x3");
        assert!(e.is_minor && !e.is_applied && e.trigger_id.is_none());
        assert_eq!(
            out.raw_keys,
            [RawKey {
                device: DEV,
                vk: 0xAF,
                down: false
            }]
        );

        // Pressing again after release is a fresh press.
        assert_eq!(key(&mut dec, 0xAF, 0, 0x30).events[0].action, "Pressed");
        assert_eq!(dec.event_count(DEV), 4);
    }

    #[test]
    fn keyboard_modifiers_and_fake_keys() {
        let mut dec = plain_decoder("Keyboard");
        for vk in [0x10, 0x11, 0x12, 0xA0, 0xA5] {
            let out = key(&mut dec, vk, 0, 0x2A);
            assert!(!out.events[0].is_applied, "vk {vk:X}");
            assert!(out.events[0].trigger_id.is_some());
        }
        assert!(key(&mut dec, 0x41, 0, 0x1E).events[0].is_applied);
        let out = key(&mut dec, 0xFF, 0, 0x00);
        assert!(out.events.is_empty() && out.raw_keys.is_empty());
        // Scan code wider than 2 digits.
        assert_eq!(key(&mut dec, 0x42, 0, 0x130).events[0].code, "VK 0x42 · scan 130");
    }

    #[test]
    fn injected_and_unknown_devices() {
        let mut dec = Decoder::new();
        let mut out = DecodeOutput::default();
        dec.keyboard(
            DeviceId::INJECTED,
            now(),
            KeyboardData {
                make_code: 0x39,
                flags: 0,
                vk: 0x20,
            },
            &mut out,
        );
        assert_eq!(out.events.len(), 1);
        assert_eq!(out.events[0].device, DeviceId::INJECTED);
        assert!(dec.remove_device(DeviceId::INJECTED).is_none());
        out.clear();
        dec.keyboard(
            DeviceId(99),
            now(),
            KeyboardData {
                make_code: 0x39,
                flags: 0,
                vk: 0x20,
            },
            &mut out,
        );
        assert!(out.events.is_empty());
    }

    // ---------------------------------------------------------------- mouse

    #[test]
    fn mouse_move_and_click() {
        let mut dec = plain_decoder("Mouse");
        let out = mouse(&mut dec, 0, 0, 0, 5, -3);
        let e = &out.events[0];
        assert_eq!(
            (e.action.as_str(), e.name.as_str(), e.code.as_str()),
            ("Move", "Mouse move", "Δ +5, -3")
        );
        assert_eq!(e.details, "flags=0x0 buttons=0x0000 x=5 y=-3");
        assert!(e.is_movement && e.is_relative && (e.dx, e.dy) == (5, -3));
        assert_eq!(dec.event_count(DEV), 0);

        let out = mouse(&mut dec, 0, 0x0001, 0, 0, 0);
        assert_eq!(out.events.len(), 1);
        let e = &out.events[0];
        assert_eq!(
            (e.action.as_str(), e.name.as_str(), e.code.as_str()),
            ("Pressed", "Left button", "RI_MOUSE 0x0001")
        );
        assert_eq!(e.trigger_id.as_deref(), Some("mouse:0001"));
        assert!(e.is_applied && !e.is_minor);
        mouse(&mut dec, 0, 0, 0, 4, 4);
        let out = mouse(&mut dec, 0, 0x0002, 0, 0, 0);
        let e = &out.events[0];
        assert_eq!(e.action, "Released — click");
        assert_eq!(e.behavior, "Ends the click / drag");
        assert!(e.is_minor && !e.is_applied && e.trigger_id.is_none());
    }

    #[test]
    fn mouse_relative_drag() {
        let mut dec = plain_decoder("Mouse");
        mouse(&mut dec, 0, 0x0001, 0, 0, 0);
        mouse(&mut dec, 0, 0, 0, -10, 2);
        mouse(&mut dec, 0, 0, 0, -10, 2);
        let out = mouse(&mut dec, 0, 0x0002, 0, 0, 0);
        assert_eq!(out.events.len(), 1);
        let e = &out.events[0];
        assert_eq!((e.action.as_str(), e.name.as_str()), ("Drag gesture", "Drag left"));
        assert_eq!(e.code, "RI_MOUSE 0x0002");
        assert_eq!(e.details, "Δ -20, 4 · flags=0x0 buttons=0x0002 x=0 y=0");
        assert_eq!(e.trigger_id.as_deref(), Some("drag:left"));
        assert!(e.is_applied && !e.is_minor);
        // A release without a press is a plain release.
        let e = &mouse(&mut dec, 0, 0x0002, 0, 0, 0).events[0];
        assert_eq!(e.action, "Released");
    }

    #[test]
    fn mouse_absolute_swipe_and_tap() {
        let mut dec = plain_decoder("Mouse");
        // Press at (30000, 30000) in the same report as the position.
        let out = mouse(&mut dec, MOUSE_MOVE_ABSOLUTE, 0x0001, 0, 30000, 30000);
        assert_eq!(out.events[0].name, "Pointer position (absolute)");
        assert_eq!(out.events[0].code, "ABS 30000, 30000");
        assert!(out.events[0].is_movement && !out.events[0].is_relative);
        mouse(&mut dec, MOUSE_MOVE_ABSOLUTE, 0, 0, 30000, 20000);
        let out = mouse(&mut dec, MOUSE_MOVE_ABSOLUTE, 0x0002, 0, 30100, 20000);
        let e = out.events.iter().find(|e| e.action == "Drag gesture").unwrap();
        assert_eq!(e.name, "Swipe up");
        assert_eq!(e.trigger_id.as_deref(), Some("touch:up"));
        assert!(e.details.starts_with("Δ 100, -10000 · "));

        mouse(&mut dec, MOUSE_MOVE_ABSOLUTE, 0x0001, 0, 100, 100);
        let out = mouse(&mut dec, MOUSE_MOVE_ABSOLUTE, 0x0002, 0, 650, 100);
        assert_eq!(out.events.last().unwrap().action, "Released — click");
    }

    #[test]
    fn mouse_other_buttons_and_wheels() {
        let mut dec = plain_decoder("Mouse");
        let out = mouse(&mut dec, 0, 0x0004 | 0x0040, 0, 0, 0);
        assert_eq!(out.events.len(), 2);
        assert_eq!(out.events[0].name, "Right button");
        assert_eq!(out.events[1].name, "X1 (Back) button");
        assert_eq!(out.events[1].trigger_id.as_deref(), Some("mouse:0040"));
        let out = mouse(&mut dec, 0, 0x0200, 0, 0, 0);
        assert_eq!(out.events[0].behavior, "Ends the forward click");

        let out = mouse(&mut dec, 0, RI_MOUSE_WHEEL, 120, 0, 0);
        let e = &out.events[0];
        assert_eq!(
            (e.action.as_str(), e.name.as_str(), e.code.as_str()),
            ("Scroll up", "Mouse wheel", "WHEEL +120")
        );
        assert_eq!(
            e.behavior,
            "Scrolls the content under the cursor up (1 notch; 1 notch ≈ 3 lines)"
        );
        assert_eq!(e.details, "flags=0x0 buttons=0x0400 x=0 y=0");
        assert_eq!(e.trigger_id.as_deref(), Some("wheel:up"));
        assert!(e.is_applied);
        let e = &mouse(&mut dec, 0, RI_MOUSE_WHEEL, -60, 0, 0).events[0];
        assert_eq!((e.action.as_str(), e.code.as_str()), ("Scroll down", "WHEEL -60"));
        assert_eq!(
            e.behavior,
            "Scrolls the content under the cursor down (0.5 notch; 1 notch ≈ 3 lines)"
        );
        assert_eq!(e.trigger_id.as_deref(), Some("wheel:down"));
        let e = &mouse(&mut dec, 0, RI_MOUSE_WHEEL, 40, 0, 0).events[0];
        assert!(e.behavior.contains("(0.33 notch;"));
        let e = &mouse(&mut dec, 0, RI_MOUSE_HWHEEL, 120, 0, 0).events[0];
        assert_eq!(
            (e.action.as_str(), e.name.as_str(), e.code.as_str()),
            ("Scroll right", "Horizontal wheel", "HWHEEL +120")
        );
        assert_eq!(e.behavior, "Scrolls the content under the cursor right");
        assert_eq!(e.trigger_id.as_deref(), Some("hwheel:right"));
        let e = &mouse(&mut dec, 0, RI_MOUSE_HWHEEL, -120, 0, 0).events[0];
        assert_eq!(
            (e.action.as_str(), e.trigger_id.as_deref()),
            ("Scroll left", Some("hwheel:left"))
        );
    }

    // ---------------------------------------------------------------- HID

    #[test]
    fn hid_without_descriptor() {
        let mut dec = plain_decoder("Consumer Control (media keys)");
        let out = report(&mut dec, &[0x02, 0xE9, 0x00]);
        let e = &out.events[0];
        assert_eq!(
            (e.action.as_str(), e.name.as_str(), e.code.as_str()),
            ("Report", "Raw HID report", "Report ID 2")
        );
        assert_eq!(e.behavior, "Unknown — no HID descriptor available");
        assert_eq!(e.details, "02 E9 00");
        // Empty report with a descriptor: same raw event.
        let (mut dec, _) = hid_decoder("X", vec![], 4);
        let e = &report(&mut dec, &[]).events[0];
        assert_eq!(
            (e.name.as_str(), e.code.as_str(), e.details.as_str()),
            ("Raw HID report", "Report ID 0", "")
        );
    }

    #[test]
    fn hid_unparsed() {
        let (mut dec, script) = hid_decoder("X", vec![], 4);
        script.lock().unwrap().usages.insert(vec![0x05, 0x01], None);
        let e = &report(&mut dec, &[0x05, 0x01]).events[0];
        assert_eq!(
            (e.name.as_str(), e.code.as_str()),
            ("Unparsed HID report", "Report ID 5")
        );
        assert_eq!(
            e.behavior,
            "Not described by the device's HID descriptor — Windows ignores it"
        );
    }

    #[test]
    fn hid_consumer_buttons_diff() {
        let (mut dec, script) = hid_decoder("Consumer Control (media keys)", vec![], 4);
        {
            let mut s = script.lock().unwrap();
            s.usages.insert(vec![0x02, 0xE9], Some(vec![(0x0C, 0xE9)]));
            s.usages.insert(
                vec![0x02, 0xE9, 0x65],
                Some(vec![(0x0C, 0xE9), (0x0C, 0x65), (0x0C, 0x65)]),
            );
            s.usages.insert(vec![0x02, 0x00], Some(vec![]));
        }
        let out = report(&mut dec, &[0x02, 0xE9]);
        assert_eq!(
            out.raw_keys,
            [RawKey {
                device: DEV,
                vk: 0xAF,
                down: true
            }]
        );
        assert_eq!(out.events.len(), 1);
        let e = &out.events[0];
        assert_eq!(
            (e.action.as_str(), e.name.as_str(), e.code.as_str()),
            ("Pressed", "Volume Up", "Consumer 0xE9")
        );
        assert_eq!(e.details, "02 E9");
        assert_eq!(e.trigger_id.as_deref(), Some("hid:000C:00E9"));
        assert!(e.is_applied && !e.is_minor);

        // Same report again: nothing new pressed, nothing emitted.
        let out = report(&mut dec, &[0x02, 0xE9]);
        assert!(out.events.is_empty() && out.raw_keys.is_empty());

        // A second button joins (duplicates collapse); camera shutter has no default action and no VK.
        let out = report(&mut dec, &[0x02, 0xE9, 0x65]);
        assert_eq!(out.events.len(), 1);
        assert_eq!(out.events[0].name, "Camera Shutter (Snapshot)");
        assert!(!out.events[0].is_applied);
        assert!(out.raw_keys.is_empty());

        // Both released, in the order they were pressed.
        let out = report(&mut dec, &[0x02, 0x00]);
        assert_eq!(out.events.len(), 2);
        assert_eq!(out.events[0].name, "Volume Up");
        assert_eq!(out.events[1].name, "Camera Shutter (Snapshot)");
        for e in &out.events {
            assert_eq!(e.action, "Released");
            assert!(e.is_minor && !e.is_applied && e.trigger_id.is_none());
        }
        assert_eq!(
            out.raw_keys,
            [RawKey {
                device: DEV,
                vk: 0xAF,
                down: false
            }]
        );
    }

    #[test]
    fn hid_report_ids_are_tracked_separately() {
        let (mut dec, script) = hid_decoder("Gamepad", vec![], 4);
        {
            let mut s = script.lock().unwrap();
            s.usages.insert(vec![0x01, 0x01], Some(vec![(0x09, 1)]));
            s.usages.insert(vec![0x03, 0x01], Some(vec![(0x09, 1)]));
            s.usages.insert(vec![0x03, 0x00], Some(vec![]));
        }
        assert_eq!(report(&mut dec, &[0x01, 0x01]).events[0].action, "Pressed");
        assert_eq!(report(&mut dec, &[0x03, 0x01]).events[0].action, "Pressed");
        let out = report(&mut dec, &[0x03, 0x00]);
        assert_eq!(out.events.len(), 1);
        assert_eq!(out.events[0].action, "Released");
        assert_eq!(out.events[0].name, "Button 1");
        assert_eq!(out.events[0].code, "Button 0x01");
        assert_eq!(dec.state(DEV).unwrap().pressed_by_report[&1], vec![0x0009_0001]);
    }

    #[test]
    fn hid_values_rules() {
        let caps = vec![
            cap(0x0C, 0xE0, 1, -1, 1, 2, false),     // relative volume
            cap(0x01, 0x39, 1, 0, 7, 4, true),       // hat switch (absolute)
            cap(0x01, 0x38, 2, -127, 127, 8, false), // other report id: ignored for report 1
        ];
        let (mut dec, script) = hid_decoder("Consumer Control (media keys)", caps, 0);
        {
            let mut s = script.lock().unwrap();
            s.values.insert((vec![1, 0], 0x0C, 0xE0), 0);
            s.values.insert((vec![1, 0], 0x01, 0x39), 3);
            s.values.insert((vec![1, 1], 0x0C, 0xE0), 3); // 2-bit -1
            s.values.insert((vec![1, 1], 0x01, 0x39), 3);
        }
        // First report: hat value is "changed" (no previous); volume 0 is silent.
        let out = report(&mut dec, &[1, 0]);
        assert_eq!(out.events.len(), 1);
        let e = &out.events[0];
        assert_eq!((e.action.as_str(), e.name.as_str()), ("Value changed", "Hat switch"));
        assert_eq!(e.code, "Generic Desktop 0x39 = 3");
        assert_eq!(e.details, "01 00  |  Volume (relative)=0  Hat switch=3");
        assert!(!e.is_applied && e.trigger_id.is_none());
        // Second: hat unchanged (silent); relative volume -1 is reported.
        let out = report(&mut dec, &[1, 1]);
        assert_eq!(out.events.len(), 1);
        let e = &out.events[0];
        assert_eq!(
            (e.action.as_str(), e.name.as_str(), e.code.as_str()),
            ("Value", "Volume (relative)", "Consumer 0xE0 = -1")
        );
        assert!(e.is_applied);
    }

    #[test]
    fn hid_movement_only_report() {
        let caps = vec![
            cap(0x01, 0x30, 1, 0, 1000, 16, true),
            cap(0x01, 0x31, 1, 0, 1000, 16, true),
        ];
        let (mut dec, script) = hid_decoder("Touch Pad", caps, 0);
        {
            let mut s = script.lock().unwrap();
            s.values.insert((vec![1, 0], 0x01, 0x30), 10);
            s.values.insert((vec![1, 0], 0x01, 0x31), 20);
            s.values.insert((vec![1, 1], 0x01, 0x30), 10);
            s.values.insert((vec![1, 1], 0x01, 0x31), 20);
        }
        let out = report(&mut dec, &[1, 0]);
        assert_eq!(out.events.len(), 1);
        let e = &out.events[0];
        assert_eq!((e.action.as_str(), e.name.as_str()), ("Move", "Touch Pad movement"));
        assert_eq!(e.code, "X axis=10  Y axis=20");
        assert_eq!(e.behavior, "Position/axis update");
        assert_eq!(e.details, "01 00");
        assert!(e.is_movement);
        assert_eq!(dec.event_count(DEV), 0);
        // Unchanged values: nothing at all.
        assert!(report(&mut dec, &[1, 1]).events.is_empty());
    }

    fn touch_decoder() -> (Decoder, Arc<Mutex<Script>>) {
        // X/Y logical range 0..4095 → swipe threshold max(10, 4095/20) = 204.
        let caps = vec![
            cap(0x01, 0x30, 1, 0, 4095, 12, true),
            cap(0x01, 0x31, 1, 0, 4095, 12, true),
        ];
        hid_decoder("Touch Screen", caps, 8)
    }

    /// Report bytes: [1, n] where n distinguishes the script entries.
    fn touch_frame(script: &Arc<Mutex<Script>>, n: u8, down: bool, x: u32, y: u32) -> Vec<u8> {
        let bytes = vec![1, n];
        let mut s = script.lock().unwrap();
        s.usages.insert(
            bytes.clone(),
            Some(if down { vec![(0x0D, 0x42), (0x0D, 0x47)] } else { vec![] }),
        );
        s.values.insert((bytes.clone(), 0x01, 0x30), x);
        s.values.insert((bytes.clone(), 0x01, 0x31), y);
        bytes
    }

    #[test]
    fn touch_swipe_up() {
        let (mut dec, script) = touch_decoder();
        assert_eq!(dec.state(DEV).unwrap().touch_range, 4095);
        let f1 = touch_frame(&script, 1, true, 2000, 3000);
        let out = report(&mut dec, &f1);
        // Touch-down and confidence are reported but not mappable.
        assert_eq!(out.events.len(), 2);
        assert_eq!(out.events[0].name, "Tip Switch (touch)");
        assert!(
            out.events
                .iter()
                .all(|e| e.trigger_id.is_none() && e.action == "Pressed")
        );
        assert!(!out.events[0].is_applied);
        assert_eq!(out.events[0].details, "01 01  |  X axis=2000  Y axis=3000");

        let f2 = touch_frame(&script, 2, true, 2050, 2000);
        let out = report(&mut dec, &f2);
        assert_eq!(out.events.len(), 1);
        assert!(out.events[0].is_movement);

        let f3 = touch_frame(&script, 3, false, 2050, 1500);
        let out = report(&mut dec, &f3);
        assert_eq!(out.events.len(), 2);
        let g = &out.events[0];
        assert_eq!((g.action.as_str(), g.name.as_str()), ("Touch gesture", "Swipe up"));
        assert_eq!(g.code, "Digitizer 0x42 (finger lifted)");
        assert_eq!(g.details, "Δ 50, -1500 · 01 03  |  X axis=2050  Y axis=1500");
        assert_eq!(g.trigger_id.as_deref(), Some("touch:up"));
        assert!(g.is_applied && !g.is_minor);
        assert_eq!(out.events[1].action, "Released");
        assert_eq!(out.events[1].name, "Confidence");
    }

    #[test]
    fn touch_tap_and_other_directions() {
        for (end, expected) in [
            ((2100, 2100), "Tap"),
            ((2000, 2500), "Swipe down"),
            ((1500, 2000), "Swipe left"),
            ((2500, 2000), "Swipe right"),
        ] {
            let (mut dec, script) = touch_decoder();
            let f1 = touch_frame(&script, 1, true, 2000, 2000);
            report(&mut dec, &f1);
            let f2 = touch_frame(&script, 2, false, end.0, end.1);
            let out = report(&mut dec, &f2);
            assert_eq!(out.events[0].name, expected);
        }
        // Small ranges use the minimum threshold of 10.
        let caps = vec![cap(0x01, 0x30, 1, 0, 100, 8, true), cap(0x01, 0x31, 1, 0, 100, 8, true)];
        let (mut dec, script) = hid_decoder("Touch Screen", caps, 8);
        let f1 = touch_frame(&script, 1, true, 50, 50);
        report(&mut dec, &f1);
        let f2 = touch_frame(&script, 2, false, 50, 40);
        assert_eq!(report(&mut dec, &f2).events[0].name, "Swipe up");
        let f3 = touch_frame(&script, 3, true, 50, 50);
        report(&mut dec, &f3);
        let f4 = touch_frame(&script, 4, false, 50, 41);
        let e = &report(&mut dec, &f4).events[0];
        assert_eq!((e.name.as_str(), e.trigger_id.as_deref()), ("Tap", Some("touch:tap")));
    }

    #[test]
    fn hid_input_blocks_and_direct_paths() {
        let (mut dec, script) = hid_decoder("Consumer Control (media keys)", vec![], 4);
        {
            let mut s = script.lock().unwrap();
            s.usages.insert(vec![0x02, 0xE9], Some(vec![(0x0C, 0xE9)]));
            s.usages.insert(vec![0x02, 0x00], Some(vec![]));
        }
        // Two reports of 2 bytes in one RAWHID block, plus a truncated third.
        let mut data = vec![2, 0, 0, 0, 3, 0, 0, 0];
        data.extend_from_slice(&[0x02, 0xE9, 0x02, 0x00, 0x02]);
        let mut out = DecodeOutput::default();
        dec.hid_input(DEV, now(), &data, &mut out);
        assert_eq!(out.events.len(), 2);
        assert_eq!(out.events[0].action, "Pressed");
        assert_eq!(out.events[1].action, "Released");

        dec.set_direct_path(&dec.device(DEV).unwrap().path.to_lowercase());
        out.clear();
        dec.hid_input(DEV, now(), &data, &mut out);
        assert!(out.events.is_empty());
        // Direct reports still decode.
        dec.hid_report(DEV, now(), &[0x02, 0xE9], &mut out);
        assert_eq!(out.events.len(), 1);
        dec.clear_direct_path(r"\\?\HID#VID_1&PID_2#x");
        out.clear();
        dec.hid_input(DEV, now(), &data, &mut out);
        assert_eq!(out.events.len(), 1); // the 0xE9 report repeats (no change), then the release
        assert_eq!(out.events[0].action, "Released");
    }

    #[test]
    fn device_registry() {
        let mut dec = plain_decoder("Mouse");
        assert!(dec.contains(DEV));
        assert_eq!(dec.devices().count(), 2);
        dec.device_mut(DEV).unwrap().container_id = Some(crate::model::Guid(5));
        assert_eq!(dec.device(DEV).unwrap().container_id, Some(crate::model::Guid(5)));
        mouse(&mut dec, 0, 0x0004, 0, 0, 0);
        assert_eq!(dec.event_count(DEV), 1);
        dec.reset_event_counts();
        assert_eq!(dec.event_count(DEV), 0);
        assert_eq!(dec.remove_device(DEV).unwrap().kind, "Mouse");
        assert!(dec.layout(DEV).is_none());
    }
}
