//! Raw Input: subscriptions, `WM_INPUT` parsing, device enumeration and naming (Win32 half of
//! `RawInputListener.cs`). The window and message loop live in [`crate::input_thread`].

use std::cmp::Ordering;

use idi_core::model::{DeviceId, DeviceInfo};

#[cfg(windows)]
pub use imp::*;

/// What we subscribe to: (usage page, usage, label). Usage 0 = every collection on that page
/// (`RIDEV_PAGEONLY`).
pub const SUBSCRIPTIONS: [(u16, u16, &str); 8] = [
    (0x01, 0x02, "Mouse"),
    (0x01, 0x06, "Keyboard"),
    (0x01, 0x04, "Joystick"),
    (0x01, 0x05, "Gamepad"),
    (0x01, 0x80, "System control"),
    (0x0B, 0x00, "Telephony"),
    (0x0C, 0x00, "Consumer / media keys"),
    (0x0D, 0x00, "Digitizers (touch, pen)"),
];

/// Device ids at or above this value are collections read directly (never Raw Input handles, which are
/// small kernel handle values).
pub const DIRECT_ID_BASE: u64 = 1 << 63;

/// The id of the `n`th directly read collection.
pub fn direct_device_id(n: u64) -> DeviceId {
    DeviceId(DIRECT_ID_BASE | n)
}

pub fn is_direct_id(id: DeviceId) -> bool {
    id.0 & DIRECT_ID_BASE != 0
}

/// Whether the UI should list this collection. Vendor-defined collections are never subscribed to, so they
/// would only add noise (C# `AddDevice`).
pub fn is_listed(info: &DeviceInfo) -> bool {
    !info.kind.starts_with("Vendor")
}

/// The device list order of the C# window: Bluetooth collections first, then by `display()` ignoring case.
pub fn display_order(a: &DeviceInfo, b: &DeviceInfo) -> Ordering {
    b.is_bluetooth
        .cmp(&a.is_bluetooth)
        .then_with(|| a.display().to_lowercase().cmp(&b.display().to_lowercase()))
}

/// A device's info plus the id events refer to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceEntry {
    pub id: DeviceId,
    pub info: DeviceInfo,
}

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::time::{Instant, SystemTime};

    use idi_core::decode::{HidLayout, KeyboardData, MouseData};
    use idi_core::model::naming::{
        fallback_name, is_bluetooth_path, to_hid_interface_path, vid_pid_from_path, vid_pid_text,
    };
    use idi_core::model::{DeviceId, DeviceInfo, EventTime};
    use idi_core::tables::UsageTable;
    use windows::Win32::Foundation::{HANDLE, HWND, LPARAM};
    use windows::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
    use windows::Win32::UI::Input::{
        GetRawInputData, GetRawInputDeviceInfoW, GetRawInputDeviceList, GetRegisteredRawInputDevices, HRAWINPUT,
        RAWINPUT, RAWINPUTDEVICE, RAWINPUTDEVICELIST, RAWINPUTHEADER, RID_DEVICE_INFO, RID_DEVICE_INFO_TYPE, RID_INPUT,
        RIDEV_DEVNOTIFY, RIDEV_INPUTSINK, RIDEV_PAGEONLY, RIDEV_REMOVE, RIDI_DEVICEINFO, RIDI_DEVICENAME, RIM_TYPEHID,
        RIM_TYPEKEYBOARD, RIM_TYPEMOUSE, RegisterRawInputDevices,
    };

    use super::SUBSCRIPTIONS;
    use crate::hid::{HidString, PreparsedData, hid_string};

    /// The [`DeviceId`] of a Raw Input device handle (0 = injected input).
    pub fn device_id(handle: HANDLE) -> DeviceId {
        DeviceId(handle.0 as usize as u64)
    }

    /// The Raw Input handle of a [`DeviceId`] (meaningless for direct ids).
    pub fn device_handle(id: DeviceId) -> HANDLE {
        HANDLE(id.0 as usize as *mut c_void)
    }

    // ------------------------------------------------------------------ subscriptions

    /// Registers the [`SUBSCRIPTIONS`] for `hwnd` with `RIDEV_INPUTSINK | RIDEV_DEVNOTIFY` (`| RIDEV_PAGEONLY`
    /// for usage 0). Returns the subscriptions Windows refused as `"{label} ({error})"`.
    pub fn register(hwnd: HWND) -> Vec<String> {
        let mut refused = Vec::new();
        for (page, usage, label) in SUBSCRIPTIONS {
            let mut flags = RIDEV_INPUTSINK | RIDEV_DEVNOTIFY;
            if usage == 0 {
                flags |= RIDEV_PAGEONLY;
            }
            let device = RAWINPUTDEVICE {
                usUsagePage: page,
                usUsage: usage,
                dwFlags: flags,
                hwndTarget: hwnd,
            };
            // SAFETY: one valid RAWINPUTDEVICE.
            if let Err(e) = unsafe { RegisterRawInputDevices(&[device], size_of::<RAWINPUTDEVICE>() as u32) } {
                refused.push(format!("{label} ({})", e.message()));
            }
        }
        refused
    }

    /// Re-registers the [`SUBSCRIPTIONS`] if any of them is no longer registered for `hwnd`.
    ///
    /// Raw Input registration is per process and per usage, and the UI toolkit (winit) registers and
    /// removes mouse and keyboard on its own window, which silently drops ours. Returns whether it
    /// had to register again.
    pub fn ensure_registered(hwnd: HWND) -> bool {
        let size = size_of::<RAWINPUTDEVICE>() as u32;
        let mut count = 0u32;
        // SAFETY: the documented size query (null buffer); fills `count`.
        unsafe { GetRegisteredRawInputDevices(None, &mut count, size) };
        let mut list = vec![RAWINPUTDEVICE::default(); count as usize];
        if count > 0 {
            // SAFETY: `list` has room for `count` entries.
            let n = unsafe { GetRegisteredRawInputDevices(Some(list.as_mut_ptr()), &mut count, size) };
            if n == u32::MAX {
                list.clear();
            } else {
                list.truncate(n as usize);
            }
        }
        let complete = SUBSCRIPTIONS.iter().all(|(page, usage, _)| {
            list.iter()
                .any(|d| d.usUsagePage == *page && (d.usUsage == *usage || *usage == 0) && d.hwndTarget == hwnd)
        });
        if complete {
            return false;
        }
        let _ = register(hwnd);
        true
    }

    /// Removes the [`SUBSCRIPTIONS`] of this process (`RIDEV_REMOVE`).
    pub fn unregister() {
        for (page, usage, _) in SUBSCRIPTIONS {
            let flags = if usage == 0 {
                RIDEV_REMOVE | RIDEV_PAGEONLY
            } else {
                RIDEV_REMOVE
            };
            let device = RAWINPUTDEVICE {
                usUsagePage: page,
                usUsage: usage,
                dwFlags: flags,
                hwndTarget: HWND::default(),
            };
            // SAFETY: one valid RAWINPUTDEVICE.
            let _ = unsafe { RegisterRawInputDevices(&[device], size_of::<RAWINPUTDEVICE>() as u32) };
        }
    }

    // ------------------------------------------------------------------ WM_INPUT

    /// One `WM_INPUT` read with `GetRawInputData`.
    #[derive(Debug, PartialEq, Eq)]
    pub enum RawInputData<'a> {
        Keyboard(DeviceId, KeyboardData),
        Mouse(DeviceId, MouseData),
        /// `RAWHID`: `count` reports of `size` bytes in `data`.
        Hid {
            device: DeviceId,
            size: usize,
            count: usize,
            data: &'a [u8],
        },
    }

    impl RawInputData<'_> {
        pub fn device(&self) -> DeviceId {
            match self {
                RawInputData::Keyboard(d, _) | RawInputData::Mouse(d, _) => *d,
                RawInputData::Hid { device, .. } => *device,
            }
        }
    }

    /// Reads `WM_INPUT` data into a reusable, 8-byte aligned buffer.
    #[derive(Default)]
    pub struct RawInputReader {
        buffer: Vec<u64>,
    }

    impl RawInputReader {
        pub fn new() -> RawInputReader {
            RawInputReader { buffer: vec![0; 64] }
        }

        /// Reads the input of a `WM_INPUT` message (its `lParam`). `None` if it can't be read.
        pub fn read(&mut self, lparam: LPARAM) -> Option<RawInputData<'_>> {
            let handle = HRAWINPUT(lparam.0 as *mut c_void);
            let header = size_of::<RAWINPUTHEADER>() as u32;
            let mut size = 0u32;
            // SAFETY: size query.
            unsafe { GetRawInputData(handle, RID_INPUT, None, &mut size, header) };
            if size == 0 {
                return None;
            }
            let needed = (size as usize).div_ceil(8).max(size_of::<RAWINPUT>().div_ceil(8));
            if self.buffer.len() < needed {
                self.buffer.resize(needed, 0);
            }
            // SAFETY: the buffer holds at least `size` bytes.
            let read = unsafe {
                GetRawInputData(
                    handle,
                    RID_INPUT,
                    Some(self.buffer.as_mut_ptr().cast::<c_void>()),
                    &mut size,
                    header,
                )
            };
            if read == u32::MAX || (read as usize) < size_of::<RAWINPUTHEADER>() {
                return None;
            }
            let total = read as usize;
            let raw = self.buffer.as_ptr().cast::<RAWINPUT>();
            // SAFETY: the buffer is aligned for RAWINPUT, at least size_of::<RAWINPUT>() long (zero-filled past
            // `total`), and GetRawInputData wrote a RAWINPUT whose header says which union member is valid.
            unsafe {
                let header = (*raw).header;
                let device = device_id(header.hDevice);
                match RID_DEVICE_INFO_TYPE(header.dwType) {
                    RIM_TYPEKEYBOARD => {
                        let k = (*raw).data.keyboard;
                        Some(RawInputData::Keyboard(
                            device,
                            KeyboardData {
                                make_code: k.MakeCode,
                                flags: k.Flags,
                                vk: k.VKey,
                            },
                        ))
                    }
                    RIM_TYPEMOUSE => {
                        let m = (*raw).data.mouse;
                        let b = m.Anonymous.Anonymous;
                        Some(RawInputData::Mouse(
                            device,
                            MouseData {
                                flags: m.usFlags.0,
                                buttons: b.usButtonFlags,
                                button_data: b.usButtonData,
                                x: m.lLastX,
                                y: m.lLastY,
                            },
                        ))
                    }
                    RIM_TYPEHID => {
                        let hid = std::ptr::addr_of!((*raw).data.hid);
                        let size = (*hid).dwSizeHid as usize;
                        let count = (*hid).dwCount as usize;
                        let start = std::ptr::addr_of!((*hid).bRawData) as usize - raw as usize;
                        let available = total.saturating_sub(start);
                        let len = size.saturating_mul(count).min(available);
                        let bytes = std::slice::from_raw_parts(self.buffer.as_ptr().cast::<u8>().add(start), len);
                        Some(RawInputData::Hid {
                            device,
                            size,
                            count,
                            data: bytes,
                        })
                    }
                    _ => None,
                }
            }
        }
    }

    // ------------------------------------------------------------------ enumeration and naming

    /// Every Raw Input device: (handle, type).
    pub fn device_list() -> Vec<(HANDLE, RID_DEVICE_INFO_TYPE)> {
        let item = size_of::<RAWINPUTDEVICELIST>() as u32;
        for _ in 0..4 {
            let mut count = 0u32;
            // SAFETY: count query.
            unsafe { GetRawInputDeviceList(None, &mut count, item) };
            if count == 0 {
                return Vec::new();
            }
            count += 4; // room for devices arriving in between
            let mut list = vec![RAWINPUTDEVICELIST::default(); count as usize];
            // SAFETY: the list holds `count` entries.
            let n = unsafe { GetRawInputDeviceList(Some(list.as_mut_ptr()), &mut count, item) };
            if n != u32::MAX {
                list.truncate(n as usize);
                return list.into_iter().map(|d| (d.hDevice, d.dwType)).collect();
            }
        }
        Vec::new()
    }

    /// The device interface path (`RIDI_DEVICENAME`).
    pub fn device_name(handle: HANDLE) -> Option<String> {
        let mut chars = 0u32;
        // SAFETY: size query (in characters).
        unsafe { GetRawInputDeviceInfoW(Some(handle), RIDI_DEVICENAME, None, &mut chars) };
        if chars == 0 || chars > 32 * 1024 {
            return None;
        }
        let mut buffer = vec![0u16; chars as usize];
        // SAFETY: the buffer holds `chars` UTF-16 units.
        let n = unsafe {
            GetRawInputDeviceInfoW(
                Some(handle),
                RIDI_DEVICENAME,
                Some(buffer.as_mut_ptr().cast::<c_void>()),
                &mut chars,
            )
        };
        if n == 0 || n == u32::MAX {
            return None;
        }
        let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
        Some(String::from_utf16_lossy(&buffer[..end]))
    }

    /// `RID_DEVICE_INFO` (`RIDI_DEVICEINFO`); zeroed (type mouse) on failure, as in C#.
    pub fn device_info(handle: HANDLE) -> RID_DEVICE_INFO {
        let mut info = RID_DEVICE_INFO {
            cbSize: size_of::<RID_DEVICE_INFO>() as u32,
            ..Default::default()
        };
        let mut size = size_of::<RID_DEVICE_INFO>() as u32;
        // SAFETY: `info` is a correctly sized RID_DEVICE_INFO.
        let n = unsafe {
            GetRawInputDeviceInfoW(
                Some(handle),
                RIDI_DEVICEINFO,
                Some((&mut info as *mut RID_DEVICE_INFO).cast::<c_void>()),
                &mut size,
            )
        };
        if n == 0 || n == u32::MAX {
            return RID_DEVICE_INFO::default();
        }
        info
    }

    /// `VID:PID` of a HID device from its `RID_DEVICE_INFO`.
    fn hid_vid_pid(info: &RID_DEVICE_INFO) -> Option<String> {
        if info.dwType != RIM_TYPEHID {
            return None;
        }
        // SAFETY: dwType says the `hid` member is valid.
        let hid = unsafe { info.Anonymous.hid };
        Some(vid_pid_text(hid.dwVendorId, hid.dwProductId))
    }

    /// A Raw Input device as created on first sight: its info and, for HID collections with preparsed data,
    /// the decoder layout and parser.
    pub struct RawDevice {
        pub id: DeviceId,
        pub info: DeviceInfo,
        pub hid: Option<(HidLayout, PreparsedData)>,
    }

    /// Builds a device exactly like C# `CreateDevice`: path, kind (HID collection name or Keyboard/Mouse),
    /// VID:PID (from the HID attributes or the path), Bluetooth detection, product name (own HID interface,
    /// else a sibling collection with the same VID:PID, else a fallback) and manufacturer.
    pub fn create_device(handle: HANDLE) -> RawDevice {
        let path = device_name(handle).unwrap_or_default();
        let info = device_info(handle);

        let kind;
        let vid_pid;
        let mut hid = None;
        if info.dwType == RIM_TYPEHID {
            // SAFETY: dwType says the `hid` member is valid.
            let h = unsafe { info.Anonymous.hid };
            vid_pid = hid_vid_pid(&info);
            kind = UsageTable::collection_name(h.usUsagePage, h.usUsage);
            hid = PreparsedData::from_raw_input(handle).map(|p| (p.layout(), p));
        } else {
            kind = if info.dwType == RIM_TYPEKEYBOARD {
                "Keyboard"
            } else {
                "Mouse"
            }
            .to_owned();
            vid_pid = vid_pid_from_path(&path);
        }

        let hid_path = to_hid_interface_path(&path);
        let is_bluetooth = is_bluetooth_path(&path);
        let product = hid_string(&hid_path, HidString::Product)
            .or_else(|| vid_pid.as_deref().and_then(|v| find_sibling_product_name(handle, v)));
        let name_is_fallback = product.is_none();
        let name = product.unwrap_or_else(|| fallback_name(&path, is_bluetooth, vid_pid.as_deref()));

        RawDevice {
            id: device_id(handle),
            info: DeviceInfo {
                path,
                name,
                name_is_fallback,
                manufacturer: hid_string(&hid_path, HidString::Manufacturer),
                kind,
                vid_pid,
                is_bluetooth,
                container_id: None,
            },
            hid,
        }
    }

    /// Mice/keyboards often refuse `HidD_GetProductString`, but another HID collection of the same physical
    /// device (same VID:PID) usually answers.
    pub fn find_sibling_product_name(own: HANDLE, vid_pid: &str) -> Option<String> {
        device_list()
            .into_iter()
            .filter(|&(h, t)| h != own && t == RIM_TYPEHID)
            .filter(|&(h, _)| hid_vid_pid(&device_info(h)).as_deref() == Some(vid_pid))
            .find_map(|(h, _)| device_name(h).and_then(|p| hid_string(&p, HidString::Product)))
    }

    // ------------------------------------------------------------------ time

    /// Local UTC offset in minutes, refreshed at most once a minute.
    pub struct LocalClock {
        offset_minutes: i32,
        checked: Option<Instant>,
    }

    impl Default for LocalClock {
        fn default() -> Self {
            Self::new()
        }
    }

    impl LocalClock {
        pub fn new() -> LocalClock {
            LocalClock {
                offset_minutes: 0,
                checked: None,
            }
        }

        /// The current time with the local offset.
        pub fn now(&mut self) -> EventTime {
            if self.checked.is_none_or(|t| t.elapsed().as_secs() >= 60) {
                self.offset_minutes = utc_offset_minutes();
                self.checked = Some(Instant::now());
            }
            EventTime::from_system_time(SystemTime::now(), self.offset_minutes)
        }
    }

    /// Current local offset from UTC in minutes (`-Bias - DaylightBias` in daylight time).
    pub fn utc_offset_minutes() -> i32 {
        let mut tz = TIME_ZONE_INFORMATION::default();
        // SAFETY: valid out pointer.
        let id = unsafe { GetTimeZoneInformation(&mut tz) };
        match id {
            u32::MAX => 0,
            2 => -(tz.Bias + tz.DaylightBias), // TIME_ZONE_ID_DAYLIGHT
            _ => -(tz.Bias + tz.StandardBias),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(name: &str, kind: &str, bt: bool) -> DeviceInfo {
        DeviceInfo {
            name: name.into(),
            kind: kind.into(),
            is_bluetooth: bt,
            ..Default::default()
        }
    }

    #[test]
    fn subscriptions_match_csharp() {
        assert_eq!(SUBSCRIPTIONS.len(), 8);
        assert_eq!(SUBSCRIPTIONS[0], (0x01, 0x02, "Mouse"));
        assert_eq!(SUBSCRIPTIONS[7], (0x0D, 0x00, "Digitizers (touch, pen)"));
        assert_eq!(SUBSCRIPTIONS.iter().filter(|s| s.1 == 0).count(), 3);
    }

    #[test]
    fn direct_ids() {
        let id = direct_device_id(3);
        assert!(is_direct_id(id));
        assert!(!is_direct_id(DeviceId(0x1234_5678)));
        assert!(!is_direct_id(DeviceId::INJECTED));
        assert_ne!(direct_device_id(1), direct_device_id(2));
    }

    #[test]
    fn listing_and_order() {
        assert!(!is_listed(&dev("x", "Vendor collection 0x01", false)));
        assert!(is_listed(&dev("x", "Mouse", false)));
        let mut list = [
            dev("b", "Mouse", false),
            dev("Z", "Mouse", true),
            dev("A", "Keyboard", false),
            dev("a", "Touch Screen", true),
        ];
        list.sort_by(display_order);
        let names: Vec<_> = list.iter().map(|d| d.display()).collect();
        assert_eq!(names, ["a · Touch Screen", "Z · Mouse", "A · Keyboard", "b · Mouse"]);
    }

    #[cfg(windows)]
    #[test]
    fn enumeration_names_every_device() {
        // Every machine running the tests has at least one keyboard or mouse (possibly virtual).
        for (handle, _) in device_list() {
            let d = create_device(handle);
            assert!(!d.info.name.is_empty());
            assert!(!d.info.kind.is_empty());
            assert_eq!(d.id, device_id(handle));
        }
    }
}
