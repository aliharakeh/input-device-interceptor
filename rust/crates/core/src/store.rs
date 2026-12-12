//! JSON files in `%AppData%\InputDeviceInterceptor\`: `mappings.json`, `touch-block.json`, `settings.json`.
//!
//! The format is the one System.Text.Json writes for the C# app (PascalCase names, indented, enums as
//! strings in `mappings.json`, Guids as `D` strings), so both apps read each other's files. An unreadable or
//! invalid file loads as defaults, like the C# app.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::mapping::MappingRule;
use crate::touch::TouchBlockState;
use crate::volume::VolumeDefaults;

/// Folder name under `%AppData%`.
pub const APP_FOLDER: &str = "InputDeviceInterceptor";
pub const MAPPINGS_FILE: &str = "mappings.json";
pub const TOUCH_BLOCK_FILE: &str = "touch-block.json";
pub const SETTINGS_FILE: &str = "settings.json";
pub const VOLUMES_FILE: &str = "volumes.json";

/// `{appdata}\InputDeviceInterceptor`.
pub fn data_dir(appdata: impl AsRef<Path>) -> PathBuf {
    appdata.as_ref().join(APP_FOLDER)
}

/// `%APPDATA%\InputDeviceInterceptor`, or `None` if `APPDATA` is not set.
pub fn data_dir_from_env() -> Option<PathBuf> {
    std::env::var_os("APPDATA").filter(|v| !v.is_empty()).map(data_dir)
}

/// UI theme choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Theme {
    /// Follow the Windows light/dark setting.
    #[default]
    System,
    Light,
    Dark,
}

impl Theme {
    pub const ALL: [Theme; 3] = [Theme::System, Theme::Light, Theme::Dark];

    pub fn as_str(self) -> &'static str {
        match self {
            Theme::System => "System",
            Theme::Light => "Light",
            Theme::Dark => "Dark",
        }
    }
}

impl Serialize for Theme {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for Theme {
    /// Case-insensitive name; anything else (unknown name, number, null) means `System`.
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Theme, D::Error> {
        let value = serde_json::Value::deserialize(d)?;
        Ok(value
            .as_str()
            .and_then(|s| {
                Theme::ALL
                    .into_iter()
                    .find(|t| t.as_str().eq_ignore_ascii_case(s.trim()))
            })
            .unwrap_or_default())
    }
}

/// Which GPU draws the window. Read at start; a change applies after a restart.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum GpuChoice {
    /// Rune's automatic choice (the GPU driving the display).
    #[default]
    Auto,
    /// The power-saving GPU (usually integrated).
    LowPower,
    /// The high-performance GPU (usually dedicated).
    HighPerformance,
    /// A specific adapter, by name as Windows reports it.
    Adapter(String),
}

impl GpuChoice {
    const ADAPTER_PREFIX: &'static str = "Adapter:";

    pub fn to_text(&self) -> String {
        match self {
            GpuChoice::Auto => "Auto".into(),
            GpuChoice::LowPower => "LowPower".into(),
            GpuChoice::HighPerformance => "HighPerformance".into(),
            GpuChoice::Adapter(name) => format!("{}{name}", Self::ADAPTER_PREFIX),
        }
    }

    /// Anything unknown or blank means `Auto`.
    pub fn from_text(s: &str) -> GpuChoice {
        let s = s.trim();
        if let Some(name) = s.strip_prefix(Self::ADAPTER_PREFIX) {
            let name = name.trim();
            return if name.is_empty() {
                GpuChoice::Auto
            } else {
                GpuChoice::Adapter(name.to_owned())
            };
        }
        match s.to_ascii_lowercase().as_str() {
            "lowpower" => GpuChoice::LowPower,
            "highperformance" => GpuChoice::HighPerformance,
            _ => GpuChoice::Auto,
        }
    }
}

impl Serialize for GpuChoice {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_text())
    }
}

impl<'de> Deserialize<'de> for GpuChoice {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<GpuChoice, D::Error> {
        let value = serde_json::Value::deserialize(d)?;
        Ok(value.as_str().map(GpuChoice::from_text).unwrap_or_default())
    }
}

/// `settings.json`. `CloseToTray` is shared with the C# app; `Theme` and `ReduceMotion` are new (the C# app
/// ignores them when reading, and drops them when it saves).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct AppSettings {
    pub close_to_tray: bool,
    pub theme: Theme,
    pub reduce_motion: bool,
    /// Device keys (`bt:{container}`, `dev:{path}`) moved to the sidebar's "Hidden" section.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hidden_devices: Vec<String>,
    /// Open hidden in the tray on every start, not only when started with Windows.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub start_minimized: bool,
    #[serde(skip_serializing_if = "is_auto")]
    pub gpu: GpuChoice,
}

fn is_auto(g: &GpuChoice) -> bool {
    *g == GpuChoice::Auto
}

impl Default for AppSettings {
    fn default() -> Self {
        AppSettings {
            close_to_tray: true,
            theme: Theme::System,
            reduce_motion: false,
            hidden_devices: Vec::new(),
            start_minimized: false,
            gpu: GpuChoice::Auto,
        }
    }
}

/// Serializes like System.Text.Json with `WriteIndented = true` (two-space indent).
pub fn to_json<T: Serialize + ?Sized>(value: &T) -> String {
    serde_json::to_string_pretty(value).unwrap_or_default()
}

/// Parses JSON written by either app (a UTF-8 BOM is accepted).
pub fn from_json<T: DeserializeOwned>(text: &str) -> serde_json::Result<T> {
    serde_json::from_str(text.strip_prefix('\u{feff}').unwrap_or(text))
}

/// Reads and parses a file; missing, unreadable or invalid → `T::default()`.
fn load_or_default<T: DeserializeOwned + Default>(path: &Path) -> T {
    match fs::read_to_string(path) {
        Ok(text) => match from_json::<Option<T>>(&text) {
            Ok(value) => value.unwrap_or_default(), // `null` → defaults, like C# `?? new()`
            Err(err) => {
                tracing::warn!("{}: invalid JSON, using defaults: {err}", path.display());
                T::default()
            }
        },
        Err(err) if err.kind() == io::ErrorKind::NotFound => T::default(),
        Err(err) => {
            tracing::warn!("{}: unreadable, using defaults: {err}", path.display());
            T::default()
        }
    }
}

/// Writes through a temporary file then renames it over the target, creating the folder if needed.
fn save_atomic(path: &Path, text: &str) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    fs::write(&tmp, text)?;
    fs::rename(&tmp, path).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

/// The app's data folder and its three files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Store {
    dir: PathBuf,
}

impl Store {
    /// A store in `dir` (normally [`data_dir_from_env`]).
    pub fn new(dir: impl Into<PathBuf>) -> Store {
        Store { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn mappings_path(&self) -> PathBuf {
        self.dir.join(MAPPINGS_FILE)
    }

    pub fn touch_block_path(&self) -> PathBuf {
        self.dir.join(TOUCH_BLOCK_FILE)
    }

    pub fn settings_path(&self) -> PathBuf {
        self.dir.join(SETTINGS_FILE)
    }

    /// Mapping rules; an unreadable file starts fresh rather than failing.
    pub fn load_mappings(&self) -> Vec<MappingRule> {
        load_or_default(&self.mappings_path())
    }

    pub fn save_mappings(&self, rules: &[MappingRule]) -> io::Result<()> {
        save_atomic(&self.mappings_path(), &to_json(rules))
    }

    pub fn load_touch_block(&self) -> TouchBlockState {
        load_or_default(&self.touch_block_path())
    }

    pub fn save_touch_block(&self, state: &TouchBlockState) -> io::Result<()> {
        save_atomic(&self.touch_block_path(), &to_json(state))
    }

    pub fn load_settings(&self) -> AppSettings {
        load_or_default(&self.settings_path())
    }

    pub fn save_settings(&self, settings: &AppSettings) -> io::Result<()> {
        save_atomic(&self.settings_path(), &to_json(settings))
    }

    pub fn volumes_path(&self) -> PathBuf {
        self.dir.join(VOLUMES_FILE)
    }

    pub fn load_volumes(&self) -> VolumeDefaults {
        load_or_default(&self.volumes_path())
    }

    pub fn save_volumes(&self, volumes: &VolumeDefaults) -> io::Result<()> {
        save_atomic(&self.volumes_path(), &to_json(volumes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mapping::MappingOperation;
    use crate::model::Guid;
    use crate::touch::BlockedCollection;

    /// Written by the C# app's options (System.Text.Json, WriteIndented, JsonStringEnumConverter).
    const CS_MAPPINGS: &str = r#"[
  {
    "Id": "3f2504e0-4f89-11d3-9a0c-0305e82c3301",
    "DeviceKey": "bt:0a1b2c3d-4e5f-6071-8293-a4b5c6d7e8f9",
    "DeviceName": "Ring",
    "TriggerId": "touch:up",
    "Enabled": true,
    "BlockDefault": false,
    "ScrollAmount": 2.5,
    "Ctrl": false,
    "Alt": false,
    "Shift": false,
    "Win": false,
    "KeyVk": 32,
    "Operation": "ScrollDown"
  },
  {
    "Id": "00000000-0000-0000-0000-000000000001",
    "DeviceKey": "dev:\\\\?\\HID#VID_046D\u0026PID_C52B\u0026MI_01\u0026Col02#8\u00262a\u00260\u00260001#{4d1e55b2-f16f-11cf-88cb-001111000030}",
    "DeviceName": "Mouse \u003Cx\u003E \u0027q\u0027",
    "TriggerId": "hid:000C:00E9",
    "Enabled": false,
    "BlockDefault": true,
    "ScrollAmount": 3,
    "Ctrl": true,
    "Alt": false,
    "Shift": true,
    "Win": false,
    "KeyVk": 65,
    "Operation": "Keyboard"
  }
]"#;

    const CS_TOUCH: &str = r#"{
  "Collections": [
    {
      "DeviceKey": "bt:0a1b2c3d-4e5f-6071-8293-a4b5c6d7e8f9",
      "DeviceName": "Ring",
      "InterfacePath": "\\\\?\\HID#{00001812-0000-1000-8000-00805f9b34fb}_Dev_VID\u002602046d_PID\u0026b023\u0026Col03#a\u00261\u00260\u00260002#{4d1e55b2-f16f-11cf-88cb-001111000030}",
      "InstanceId": "HID\\{00001812-0000-1000-8000-00805F9B34FB}_DEV_VID\u002602046D_PID\u0026B023\u0026COL03\\A\u00261\u00260\u00260002",
      "ContainerId": "0a1b2c3d-4e5f-6071-8293-a4b5c6d7e8f9"
    },
    {
      "DeviceKey": "dev:x",
      "DeviceName": "Other",
      "InterfacePath": "p",
      "InstanceId": "i",
      "ContainerId": null
    }
  ],
  "CloakEnabledByApp": true,
  "ReadWhileBlocked": false
}"#;

    const CS_SETTINGS: &str = "{\n  \"CloseToTray\": false\n}";

    const CONTAINER: &str = "0a1b2c3d-4e5f-6071-8293-a4b5c6d7e8f9";

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> TempDir {
            let dir = std::env::temp_dir().join(format!("idi-core-{name}-{}", Guid::new_v4()));
            TempDir(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn reads_csharp_mappings() {
        let rules: Vec<MappingRule> = from_json(CS_MAPPINGS).unwrap();
        assert_eq!(rules.len(), 2);
        let r = &rules[0];
        assert_eq!(r.id.to_string(), "3f2504e0-4f89-11d3-9a0c-0305e82c3301");
        assert_eq!(r.device_key, format!("bt:{CONTAINER}"));
        assert_eq!(
            (r.trigger_id.as_str(), r.scroll_amount, r.operation),
            ("touch:up", 2.5, MappingOperation::ScrollDown)
        );
        assert!(r.enabled && !r.block_default);
        let r = &rules[1];
        assert_eq!(
            r.device_key,
            r"dev:\\?\HID#VID_046D&PID_C52B&MI_01&Col02#8&2a&0&0001#{4d1e55b2-f16f-11cf-88cb-001111000030}"
        );
        assert_eq!(r.device_name, "Mouse <x> 'q'");
        assert!(!r.enabled && r.block_default && r.ctrl && r.shift && !r.alt && !r.win);
        assert_eq!(
            (r.key_vk, r.operation, r.scroll_amount),
            (0x41, MappingOperation::Keyboard, 3.0)
        );
        assert_eq!(r.summary(), "Ctrl+Shift+A");
    }

    #[test]
    fn writes_mappings_in_csharp_layout() {
        let rules: Vec<MappingRule> = from_json(CS_MAPPINGS).unwrap();
        let json = to_json(&rules);
        // Same property names and order, same indentation; only escaping and `3` vs `3.0` differ.
        let names = |s: &str| -> Vec<String> {
            s.lines()
                .filter_map(|l| {
                    l.trim()
                        .strip_prefix('"')
                        .and_then(|l| l.split('"').next())
                        .map(str::to_owned)
                })
                .collect()
        };
        assert_eq!(names(&json), names(CS_MAPPINGS));
        assert!(json.starts_with("[\n  {\n    \"Id\": \"3f2504e0-4f89-11d3-9a0c-0305e82c3301\",\n    \"DeviceKey\""));
        assert!(json.contains("\"Operation\": \"Keyboard\""));
        assert!(json.contains("\"ScrollAmount\": 2.5,"));
        // Round trip.
        let back: Vec<MappingRule> = from_json(&json).unwrap();
        assert_eq!(back, rules);
    }

    #[test]
    fn reads_and_writes_touch_block() {
        let state: TouchBlockState = from_json(CS_TOUCH).unwrap();
        assert!(state.cloak_enabled_by_app && !state.read_while_blocked);
        assert_eq!(state.collections.len(), 2);
        let c = &state.collections[0];
        assert_eq!(c.container_id, Some(CONTAINER.parse().unwrap()));
        assert_eq!(
            c.instance_id,
            r"HID\{00001812-0000-1000-8000-00805F9B34FB}_DEV_VID&02046D_PID&B023&COL03\A&1&0&0002"
        );
        assert_eq!(state.collections[1].container_id, None);
        let json = to_json(&state);
        assert!(json.contains("\"ContainerId\": null"));
        assert!(json.contains(&format!("\"ContainerId\": \"{CONTAINER}\"")));
        assert!(json.ends_with("  \"CloakEnabledByApp\": true,\n  \"ReadWhileBlocked\": false\n}"));
        assert_eq!(from_json::<TouchBlockState>(&json).unwrap(), state);
        // Missing properties take the C# defaults.
        let partial: TouchBlockState = from_json(r#"{"Collections":[{"InstanceId":"x"}]}"#).unwrap();
        assert!(partial.read_while_blocked && !partial.cloak_enabled_by_app);
        assert_eq!(
            partial.collections[0],
            BlockedCollection {
                instance_id: "x".into(),
                ..Default::default()
            }
        );
    }

    #[test]
    fn settings_compatibility() {
        let s: AppSettings = from_json(CS_SETTINGS).unwrap();
        assert_eq!(
            s,
            AppSettings {
                close_to_tray: false,
                ..AppSettings::default()
            }
        );
        assert_eq!(AppSettings::default().theme, Theme::System);
        assert!(AppSettings::default().close_to_tray && !AppSettings::default().reduce_motion);
        let s = AppSettings {
            close_to_tray: true,
            theme: Theme::Dark,
            reduce_motion: true,
            ..AppSettings::default()
        };
        assert_eq!(
            to_json(&s),
            "{\n  \"CloseToTray\": true,\n  \"Theme\": \"Dark\",\n  \"ReduceMotion\": true\n}"
        );
        assert_eq!(from_json::<AppSettings>(&to_json(&s)).unwrap(), s);
        let odd: AppSettings = from_json(r#"{"Theme":"light","Unknown":1}"#).unwrap();
        assert_eq!(odd.theme, Theme::Light);
        assert!(odd.close_to_tray);
        assert_eq!(
            from_json::<AppSettings>(r#"{"Theme":"Neon"}"#).unwrap().theme,
            Theme::System
        );
        assert_eq!(from_json::<AppSettings>(r#"{"Theme":2}"#).unwrap().theme, Theme::System);
        assert!(from_json::<AppSettings>("\u{feff}{\"CloseToTray\": false}").is_ok());
    }

    #[test]
    fn gpu_choice_and_start_minimized_round_trip() {
        for g in [
            GpuChoice::Auto,
            GpuChoice::LowPower,
            GpuChoice::HighPerformance,
            GpuChoice::Adapter("NVIDIA GeForce RTX 4070".into()),
        ] {
            assert_eq!(GpuChoice::from_text(&g.to_text()), g);
        }
        assert_eq!(GpuChoice::from_text("Adapter:  "), GpuChoice::Auto);
        assert_eq!(GpuChoice::from_text("nonsense"), GpuChoice::Auto);
        let s = AppSettings {
            start_minimized: true,
            gpu: GpuChoice::HighPerformance,
            ..AppSettings::default()
        };
        let json = to_json(&s);
        assert!(json.contains("\"StartMinimized\": true") && json.contains("\"Gpu\": \"HighPerformance\""));
        assert_eq!(from_json::<AppSettings>(&json).unwrap(), s);
        assert!(!to_json(&AppSettings::default()).contains("Gpu"));
        let odd: AppSettings = from_json(r#"{"Gpu":3}"#).unwrap();
        assert_eq!(odd.gpu, GpuChoice::Auto);
    }

    #[test]
    fn store_files_round_trip() {
        let tmp = TempDir::new("store");
        let store = Store::new(tmp.0.join("nested"));
        // Missing files: defaults.
        assert!(store.load_mappings().is_empty());
        assert_eq!(store.load_touch_block(), TouchBlockState::default());
        assert_eq!(store.load_settings(), AppSettings::default());

        let rules: Vec<MappingRule> = from_json(CS_MAPPINGS).unwrap();
        store.save_mappings(&rules).unwrap();
        assert_eq!(store.load_mappings(), rules);
        let state: TouchBlockState = from_json(CS_TOUCH).unwrap();
        store.save_touch_block(&state).unwrap();
        assert_eq!(store.load_touch_block(), state);
        let settings = AppSettings {
            close_to_tray: false,
            theme: Theme::Light,
            reduce_motion: true,
            ..AppSettings::default()
        };
        store.save_settings(&settings).unwrap();
        assert_eq!(store.load_settings(), settings);
        let hiding = AppSettings {
            hidden_devices: vec!["bt:0a1b2c3d-4e5f-6071-8293-a4b5c6d7e8f9".into()],
            ..AppSettings::default()
        };
        store.save_settings(&hiding).unwrap();
        assert_eq!(store.load_settings(), hiding);
        assert!(!store.dir().join("settings.json.tmp").exists());

        // Files written by the C# app.
        fs::write(store.mappings_path(), CS_MAPPINGS).unwrap();
        assert_eq!(store.load_mappings().len(), 2);
        fs::write(store.settings_path(), CS_SETTINGS).unwrap();
        assert!(!store.load_settings().close_to_tray);

        // Invalid or null content: defaults.
        fs::write(store.mappings_path(), "{ not json").unwrap();
        assert!(store.load_mappings().is_empty());
        fs::write(store.touch_block_path(), "null").unwrap();
        assert_eq!(store.load_touch_block(), TouchBlockState::default());
        fs::write(store.settings_path(), "").unwrap();
        assert_eq!(store.load_settings(), AppSettings::default());
    }

    #[test]
    fn data_dir_paths() {
        assert_eq!(
            data_dir(r"C:\Users\x\AppData\Roaming"),
            PathBuf::from(r"C:\Users\x\AppData\Roaming\InputDeviceInterceptor")
        );
        if let Some(dir) = data_dir_from_env() {
            assert!(dir.ends_with(APP_FOLDER));
        }
        let store = Store::new("d");
        assert_eq!(store.mappings_path(), Path::new("d").join("mappings.json"));
        assert_eq!(store.touch_block_path(), Path::new("d").join("touch-block.json"));
        assert_eq!(store.settings_path(), Path::new("d").join("settings.json"));
    }
}
