//! HID preparsed data (freed on drop), capabilities, usage/value queries and product strings.
//!
//! [`PreparsedData`] owns a collection's preparsed data, from Raw Input (`RIDI_PREPARSEDDATA`, copied into a
//! buffer) or from an open device handle (`HidD_GetPreparsedData`, freed with `HidD_FreePreparsedData`). It
//! implements [`idi_core::decode::HidParser`] with `HidP_GetUsagesEx` / `HidP_GetUsageValue`, so the decoder can
//! own it directly: `decoder.add_device(id, info, Some((data.layout(), Box::new(data))))`.

pub use idi_core::model::naming::to_hid_interface_path;

#[cfg(windows)]
pub use imp::*;

/// Most buttons the decoder asks `HidP_GetUsagesEx` for (C# capped `HidP_MaxUsageListLength` at 512 too).
pub const MAX_USAGES: u32 = 512;

/// Which `HidD_Get*String` to read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HidString {
    Product,
    Manufacturer,
}

/// Decodes a NUL-terminated UTF-16 buffer and trims it; `None` when empty or only whitespace (C# `GetHidString`).
pub fn wide_to_trimmed(buffer: &[u16]) -> Option<String> {
    let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    let s = String::from_utf16_lossy(&buffer[..end]);
    let t = s.trim();
    (!t.is_empty()).then(|| t.to_owned())
}

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::fmt;

    use idi_core::decode::{HidLayout, HidParser, ValueCap};
    use windows::Win32::Devices::HumanInterfaceDevice::{
        HIDP_CAPS, HIDP_STATUS_SUCCESS, HIDP_VALUE_CAPS, HidD_FreePreparsedData, HidD_GetManufacturerString,
        HidD_GetPreparsedData, HidD_GetProductString, HidP_GetCaps, HidP_GetUsageValue, HidP_GetUsagesEx,
        HidP_GetValueCaps, HidP_Input, HidP_MaxUsageListLength, PHIDP_PREPARSED_DATA, USAGE_AND_PAGE,
    };
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows::Win32::UI::Input::{GetRawInputDeviceInfoW, RIDI_PREPARSEDDATA};
    use windows::core::HSTRING;

    use super::{HidString, MAX_USAGES, wide_to_trimmed};

    /// Top-level collection capabilities (`HIDP_CAPS`, the fields we use).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct HidCaps {
        pub usage_page: u16,
        pub usage: u16,
        pub input_report_byte_length: u16,
        pub number_input_value_caps: u16,
    }

    enum Storage {
        /// Copied from Raw Input; `u64` elements keep it 8-byte aligned.
        Buffer(Vec<u64>),
        /// Returned by `HidD_GetPreparsedData`.
        Hid(PHIDP_PREPARSED_DATA),
    }

    /// A collection's preparsed data. Freed on drop.
    pub struct PreparsedData {
        storage: Storage,
    }

    // SAFETY: preparsed data is a plain, immutable memory block; the HidP_* functions only read it and may be
    // called from any thread. Ownership moves with the value.
    unsafe impl Send for PreparsedData {}

    impl fmt::Debug for PreparsedData {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            let kind = match self.storage {
                Storage::Buffer(_) => "raw input",
                Storage::Hid(_) => "HidD",
            };
            f.debug_struct("PreparsedData")
                .field("source", &kind)
                .field("ptr", &self.ptr().0)
                .finish()
        }
    }

    impl Drop for PreparsedData {
        fn drop(&mut self) {
            if let Storage::Hid(p) = self.storage {
                // SAFETY: `p` came from HidD_GetPreparsedData and is freed exactly once.
                unsafe {
                    HidD_FreePreparsedData(p);
                }
            }
        }
    }

    impl PreparsedData {
        /// Copies the preparsed data of a Raw Input HID device (`RIDI_PREPARSEDDATA`); `None` if unavailable.
        pub fn from_raw_input(device: HANDLE) -> Option<PreparsedData> {
            let mut size = 0u32;
            // SAFETY: size query with no buffer.
            unsafe { GetRawInputDeviceInfoW(Some(device), RIDI_PREPARSEDDATA, None, &mut size) };
            if size == 0 || size > 1 << 20 {
                return None;
            }
            let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
            // SAFETY: the buffer holds at least `size` bytes.
            let read = unsafe {
                GetRawInputDeviceInfoW(
                    Some(device),
                    RIDI_PREPARSEDDATA,
                    Some(buffer.as_mut_ptr().cast::<c_void>()),
                    &mut size,
                )
            };
            if read == 0 || read == u32::MAX {
                return None;
            }
            Some(PreparsedData {
                storage: Storage::Buffer(buffer),
            })
        }

        /// `HidD_GetPreparsedData` on an open HID device handle (any access rights); `None` on failure.
        pub fn from_handle(device: HANDLE) -> Option<PreparsedData> {
            let mut p = PHIDP_PREPARSED_DATA::default();
            // SAFETY: `p` is a valid out pointer; the caller owns `device`.
            let ok = unsafe { HidD_GetPreparsedData(device, &mut p) } != 0;
            (ok && p.0 != 0).then_some(PreparsedData {
                storage: Storage::Hid(p),
            })
        }

        /// Opens `path` with zero access rights and reads its preparsed data.
        pub fn from_path(path: &str) -> Option<PreparsedData> {
            let file = DeviceFile::open_query(path)?;
            PreparsedData::from_handle(file.0)
        }

        fn ptr(&self) -> PHIDP_PREPARSED_DATA {
            match &self.storage {
                Storage::Buffer(b) => PHIDP_PREPARSED_DATA(b.as_ptr() as isize),
                Storage::Hid(p) => *p,
            }
        }

        /// `HidP_GetCaps`.
        pub fn caps(&self) -> Option<HidCaps> {
            let mut caps = HIDP_CAPS::default();
            // SAFETY: valid preparsed data and out pointer.
            let status = unsafe { HidP_GetCaps(self.ptr(), &mut caps) };
            (status == HIDP_STATUS_SUCCESS).then_some(HidCaps {
                usage_page: caps.UsagePage,
                usage: caps.Usage,
                input_report_byte_length: caps.InputReportByteLength,
                number_input_value_caps: caps.NumberInputValueCaps,
            })
        }

        /// `HidP_MaxUsageListLength` for input reports, all pages.
        pub fn max_usage_list_length(&self) -> u32 {
            // SAFETY: valid preparsed data.
            unsafe { HidP_MaxUsageListLength(HidP_Input, None, self.ptr()) }
        }

        /// Input value capabilities (`HidP_GetValueCaps`), `count` = `HIDP_CAPS::NumberInputValueCaps`.
        pub fn value_caps(&self, count: u16) -> Vec<ValueCap> {
            if count == 0 {
                return Vec::new();
            }
            let mut caps = vec![HIDP_VALUE_CAPS::default(); usize::from(count)];
            let mut n = count;
            // SAFETY: `caps` has room for `n` entries.
            let status = unsafe { HidP_GetValueCaps(HidP_Input, caps.as_mut_ptr(), &mut n, self.ptr()) };
            if status != HIDP_STATUS_SUCCESS {
                return Vec::new();
            }
            caps.truncate(usize::from(n));
            caps.iter().map(to_value_cap).collect()
        }

        /// What the decoder needs (C# `ReadLayout`): max usage list length capped at [`MAX_USAGES`], the
        /// collection's page/usage and its input value caps.
        pub fn layout(&self) -> HidLayout {
            let max_usages = self.max_usage_list_length().min(MAX_USAGES);
            match self.caps() {
                Some(caps) => HidLayout::new(
                    caps.usage_page,
                    caps.usage,
                    max_usages,
                    self.value_caps(caps.number_input_value_caps),
                ),
                None => HidLayout::new(0, 0, max_usages, Vec::new()),
            }
        }
    }

    fn to_value_cap(c: &HIDP_VALUE_CAPS) -> ValueCap {
        let is_range = c.IsRange != 0;
        // SAFETY: both union variants are plain u16 fields; `IsRange` says which one is meaningful.
        let (usage_min, usage_max) = unsafe {
            if is_range {
                (c.Anonymous.Range.UsageMin, c.Anonymous.Range.UsageMax)
            } else {
                (c.Anonymous.NotRange.Usage, c.Anonymous.NotRange.Usage)
            }
        };
        ValueCap {
            report_id: c.ReportID,
            usage_page: c.UsagePage,
            link_collection: c.LinkCollection,
            is_range,
            usage_min,
            usage_max,
            logical_min: c.LogicalMin,
            logical_max: c.LogicalMax,
            bit_size: c.BitSize,
            report_count: c.ReportCount,
            is_absolute: c.IsAbsolute != 0,
        }
    }

    impl HidParser for PreparsedData {
        fn usages(&self, report: &[u8], max_usages: u32, out: &mut Vec<(u16, u16)>) -> bool {
            if report.is_empty() {
                return false;
            }
            let mut list = [USAGE_AND_PAGE::default(); MAX_USAGES as usize];
            let mut length = max_usages.clamp(1, MAX_USAGES);
            // SAFETY: `list` holds `length` entries; the report slice is only read.
            let status =
                unsafe { HidP_GetUsagesEx(HidP_Input, None, list.as_mut_ptr(), &mut length, self.ptr(), report) };
            if status != HIDP_STATUS_SUCCESS {
                return false;
            }
            out.extend(
                list[..(length as usize).min(list.len())]
                    .iter()
                    .map(|u| (u.UsagePage, u.Usage)),
            );
            true
        }

        fn usage_value(&self, cap: &ValueCap, usage: u16, report: &[u8]) -> Option<u32> {
            if report.is_empty() {
                return None;
            }
            let mut value = 0u32;
            // SAFETY: valid out pointer; the report slice is only read.
            let status = unsafe {
                HidP_GetUsageValue(
                    HidP_Input,
                    cap.usage_page,
                    Some(cap.link_collection),
                    usage,
                    &mut value,
                    self.ptr(),
                    report,
                )
            };
            (status == HIDP_STATUS_SUCCESS).then_some(value)
        }
    }

    /// A device handle opened with `CreateFileW`, closed on drop.
    pub struct DeviceFile(pub HANDLE);

    impl DeviceFile {
        /// Opens with zero access rights (enough for `HidD_Get*String` / `HidD_GetPreparsedData`, even on
        /// devices Windows holds exclusively), sharing read and write.
        pub fn open_query(path: &str) -> Option<DeviceFile> {
            if path.is_empty() {
                return None;
            }
            // SAFETY: plain CreateFileW call; the handle is owned by the returned value.
            let handle = unsafe {
                CreateFileW(
                    &HSTRING::from(path),
                    0,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    None,
                    OPEN_EXISTING,
                    FILE_FLAGS_AND_ATTRIBUTES(0),
                    None,
                )
            }
            .ok()?;
            (!handle.is_invalid()).then_some(DeviceFile(handle))
        }
    }

    impl Drop for DeviceFile {
        fn drop(&mut self) {
            // SAFETY: we own the handle.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    /// The product or manufacturer string of a HID interface path (`HidD_GetProductString` /
    /// `HidD_GetManufacturerString`), trimmed; `None` if the device refuses or the string is blank.
    pub fn hid_string(path: &str, which: HidString) -> Option<String> {
        let file = DeviceFile::open_query(path)?;
        let mut buffer = [0u16; 256]; // 512 bytes, as in C#
        let bytes = (buffer.len() * 2) as u32;
        let ptr = buffer.as_mut_ptr().cast::<c_void>();
        // SAFETY: the buffer holds `bytes` bytes.
        let ok = unsafe {
            match which {
                HidString::Product => HidD_GetProductString(file.0, ptr, bytes),
                HidString::Manufacturer => HidD_GetManufacturerString(file.0, ptr, bytes),
            }
        } != 0;
        if !ok {
            return None;
        }
        buffer[buffer.len() - 1] = 0;
        wide_to_trimmed(&buffer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    #[test]
    fn wide_strings() {
        let mut b = wide("  Ring Pro \t");
        b.push(0);
        b.extend(wide("garbage"));
        assert_eq!(wide_to_trimmed(&b).as_deref(), Some("Ring Pro"));
        assert_eq!(
            wide_to_trimmed(&wide("no terminator")).as_deref(),
            Some("no terminator")
        );
        assert_eq!(wide_to_trimmed(&[0, 65, 66]), None);
        assert_eq!(wide_to_trimmed(&wide("   ")), None);
        assert_eq!(wide_to_trimmed(&[]), None);
    }

    #[cfg(windows)]
    #[test]
    fn missing_device_has_no_strings() {
        assert_eq!(hid_string("", HidString::Product), None);
        assert_eq!(
            hid_string(
                r"\\?\HID#NOPE#0#{4d1e55b2-f16f-11cf-88cb-001111000030}",
                HidString::Product
            ),
            None
        );
        assert!(PreparsedData::from_path(r"\\?\HID#NOPE").is_none());
    }
}
