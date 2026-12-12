//! Default volume of audio devices (`volumes.json`): a level each device is set to when the app starts and
//! whenever the device connects.

use serde::{Deserialize, Serialize};

use crate::model::Guid;

/// The saved default volume of one audio device, keyed by its PnP container (a paired Bluetooth device).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct DeviceVolume {
    pub container_id: Guid,
    pub device_name: String,
    /// Apply [`Self::level`] on start and on connect.
    pub enabled: bool,
    /// 0.0 to 1.0 (Windows' master volume scalar).
    pub level: f32,
}

impl Default for DeviceVolume {
    fn default() -> Self {
        DeviceVolume {
            container_id: Guid::NIL,
            device_name: String::new(),
            enabled: true,
            level: 0.5,
        }
    }
}

/// Every saved default volume (`volumes.json`).
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct VolumeDefaults {
    pub devices: Vec<DeviceVolume>,
}

impl VolumeDefaults {
    pub fn get(&self, container: Guid) -> Option<&DeviceVolume> {
        self.devices.iter().find(|d| d.container_id == container)
    }

    /// The level to apply to this device now, if it has an enabled default.
    pub fn level_to_apply(&self, container: Guid) -> Option<f32> {
        self.get(container).filter(|d| d.enabled).map(|d| clamp_level(d.level))
    }

    /// The entry of `container`, created (enabled, at `initial`) if missing.
    pub fn entry(&mut self, container: Guid, name: &str, initial: f32) -> &mut DeviceVolume {
        let i = match self.devices.iter().position(|d| d.container_id == container) {
            Some(i) => i,
            None => {
                self.devices.push(DeviceVolume {
                    container_id: container,
                    device_name: name.to_owned(),
                    enabled: true,
                    level: clamp_level(initial),
                });
                self.devices.len() - 1
            }
        };
        let d = &mut self.devices[i];
        if !name.is_empty() {
            d.device_name = name.to_owned();
        }
        d
    }

    pub fn remove(&mut self, container: Guid) {
        self.devices.retain(|d| d.container_id != container);
    }
}

/// Clamps to 0..=1; NaN becomes 0.
pub fn clamp_level(level: f32) -> f32 {
    if level.is_nan() { 0.0 } else { level.clamp(0.0, 1.0) }
}

/// `"42%"`.
pub fn percent_text(level: f32) -> String {
    format!("{}%", (clamp_level(level) * 100.0).round() as i32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{from_json, to_json};

    #[test]
    fn entries_are_created_once_and_disabled_ones_do_not_apply() {
        let c = Guid(7);
        let mut v = VolumeDefaults::default();
        assert_eq!(v.level_to_apply(c), None);
        v.entry(c, "Buds", 0.3).level = 1.7;
        assert_eq!(v.devices.len(), 1);
        assert_eq!(v.level_to_apply(c), Some(1.0));
        v.entry(c, "", 0.9).enabled = false;
        assert_eq!(v.devices.len(), 1);
        assert_eq!(v.devices[0].device_name, "Buds");
        assert_eq!(v.level_to_apply(c), None);
        v.remove(c);
        assert!(v.devices.is_empty());
    }

    #[test]
    fn round_trips_and_tolerates_missing_fields() {
        let mut v = VolumeDefaults::default();
        v.entry(Guid(42), "Headset", 0.25);
        let back: VolumeDefaults = from_json(&to_json(&v)).unwrap();
        assert_eq!(back, v);
        let partial: VolumeDefaults =
            from_json(r#"{"Devices":[{"ContainerId":"00000000-0000-0000-0000-00000000002a"}]}"#).unwrap();
        assert_eq!(partial.devices[0].level, 0.5);
        assert!(partial.devices[0].enabled);
    }

    #[test]
    fn percent() {
        assert_eq!(percent_text(0.424), "42%");
        assert_eq!(percent_text(f32::NAN), "0%");
    }
}
