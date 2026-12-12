//! The UI model: devices, the event stream, selection, filters, rules, the touch view,
//! settings and toasts. Pure data and logic (no drawing, no threads): the views read it, the
//! backend feeds it through [`State::apply_input`] and friends, and everything here is
//! unit-tested without a window.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use idi_core::mapping::{MappingOperation, MappingRule, device_key_bt, device_key_dev};
use idi_core::model::{BluetoothDevice, DeviceId, DeviceInfo, Guid, InputEvent, MAX_EVENTS};
use idi_core::store::{AppSettings, Store, Theme as ThemeSetting};
use idi_core::triggers;
use idi_core::volume::{VolumeDefaults, percent_text};
use idi_platform::audio::{AudioEndpoint, AudioMsg};
use idi_platform::bluetooth::BluetoothMsg;
use idi_platform::input_thread::InputMsg;
use idi_platform::raw_input::{DeviceEntry, display_order, is_direct_id, is_listed};
use idi_platform::touch_service::{TouchSnapshot, is_touch_kind};
use rune::{AppHandle, TextEdit};
use rune_kit::{ComboboxState, ShortcutRecorderState, TableState};

use crate::backend::Backend;
use crate::theme::Themes;

/// What the sidebar selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Selection {
    #[default]
    None,
    Bluetooth(Guid),
    Device(DeviceId),
}

/// The workspace sections of a selected device.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Section {
    #[default]
    Stream,
    Mappings,
    Touch,
    Sound,
}

/// Where a sidebar pulse is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PulseKey {
    Bluetooth(Guid),
    Device(DeviceId),
}

/// One input collection in the sidebar, with its event count.
#[derive(Clone, Debug)]
pub struct DeviceRow {
    pub id: DeviceId,
    pub info: Arc<DeviceInfo>,
    pub count: u64,
}

/// One row of the stream.
#[derive(Clone, Debug)]
pub struct StreamRow {
    pub seq: u64,
    pub event: InputEvent,
    pub device: Arc<DeviceInfo>,
}

/// The last input of the selected device, as the signal card shows it.
#[derive(Clone, Debug)]
pub struct Signal {
    pub seq: u64,
    pub event: InputEvent,
    pub device_line: String,
}

/// A trigger a "Remap this" can turn into a rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mappable {
    pub trigger_id: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Warning,
    Error,
}

/// What a toast's action button does.
#[derive(Clone, Debug)]
pub enum ToastAction {
    UndoDelete,
}

#[derive(Clone, Debug)]
pub struct ToastItem {
    pub id: u64,
    pub text: String,
    pub kind: ToastKind,
    /// Clock time after which the toast goes away.
    pub due: f64,
    pub action: Option<ToastAction>,
}

/// A deleted rule, kept for "Undo".
#[derive(Clone, Debug)]
pub struct Deleted {
    pub rule: MappingRule,
    pub index: usize,
}

pub const PULSE_SECS: f64 = 0.7;
pub const TOAST_SECS: f64 = 5.0;
pub const UNDO_SECS: f64 = 8.0;

pub struct State {
    pub themes: Themes,
    pub handle: Option<AppHandle<State>>,
    pub store: Option<Store>,
    pub backend: Option<Backend>,
    /// Seconds on the window clock, as of the last poll or handler.
    pub clock: f64,

    // settings
    pub settings: AppSettings,
    pub settings_open: bool,
    pub start_with_windows: bool,
    pub login_note: Option<String>,
    pub hidhide_installed: bool,
    pub data_folder: String,
    pub quitting: bool,
    /// Hardware GPUs Windows reports, for the "Graphics card" setting.
    pub gpu_adapters: Vec<String>,
    /// The GPU choice the app started with (a different saved one applies after a restart).
    pub gpu_started: idi_core::store::GpuChoice,
    pub gpu_select_open: bool,

    // devices
    pub devices: Vec<DeviceRow>,
    pub bluetooth: Vec<BluetoothDevice>,
    pub selection: Selection,
    pub section: Section,
    pub expanded: HashSet<Guid>,
    pub pulses: HashMap<PulseKey, (u64, f64)>,
    pub pulse_seq: u64,

    // stream
    pub events: VecDeque<StreamRow>,
    pub next_seq: u64,
    pub visible: Vec<usize>,
    pub table: TableState,
    pub detail: Option<u64>,
    pub applied_only: bool,
    pub show_releases: bool,
    pub record_movement: bool,
    pub paused: bool,
    pub search: TextEdit,
    pub last: Option<Signal>,
    pub last_mappable: Option<Mappable>,

    // mappings
    pub rules: Vec<MappingRule>,
    pub mappings_enabled: bool,
    pub add_open: bool,
    pub rule_menu: Option<Guid>,
    pub op_select: Option<Guid>,
    pub recorders: HashMap<Guid, ShortcutRecorderState>,
    /// The "Pick a key" list of each keyboard rule (media keys can't be recorded).
    pub key_pickers: HashMap<Guid, ComboboxState>,
    pub deleted: Option<Deleted>,

    // touch
    pub touch: Option<TouchSnapshot>,
    hidden_paths: HashSet<String>,

    // sound
    pub volumes: VolumeDefaults,
    pub audio: Vec<AudioEndpoint>,
    pub volumes_dirty: bool,

    /// The sidebar's "Hidden" section is open.
    pub show_hidden: bool,

    // toasts
    pub toasts: Vec<ToastItem>,
    toast_seq: u64,

    // wiring
    pub rules_dirty: bool,
    pub gallery: bool,
    pub tray: Option<Arc<rune::Tray>>,
    tray_synced: Option<bool>,
    pub focus_rule: Option<Guid>,
}

impl State {
    pub fn new() -> Self {
        let mut table = TableState::new();
        table = table.key("stream");
        Self {
            themes: Themes::new(),
            handle: None,
            store: None,
            backend: None,
            clock: 0.0,
            settings: AppSettings::default(),
            settings_open: false,
            start_with_windows: false,
            login_note: None,
            hidhide_installed: false,
            data_folder: String::new(),
            quitting: false,
            gpu_adapters: Vec::new(),
            gpu_started: idi_core::store::GpuChoice::Auto,
            gpu_select_open: false,
            devices: Vec::new(),
            bluetooth: Vec::new(),
            selection: Selection::None,
            section: Section::Stream,
            expanded: HashSet::new(),
            pulses: HashMap::new(),
            pulse_seq: 0,
            events: VecDeque::new(),
            next_seq: 1,
            visible: Vec::new(),
            table,
            detail: None,
            applied_only: false,
            show_releases: false,
            record_movement: false,
            paused: false,
            search: TextEdit::new(""),
            last: None,
            last_mappable: None,
            rules: Vec::new(),
            mappings_enabled: true,
            add_open: false,
            rule_menu: None,
            op_select: None,
            recorders: HashMap::new(),
            key_pickers: HashMap::new(),
            deleted: None,
            touch: None,
            hidden_paths: HashSet::new(),
            volumes: VolumeDefaults::default(),
            audio: Vec::new(),
            volumes_dirty: false,
            show_hidden: false,
            toasts: Vec::new(),
            toast_seq: 0,
            rules_dirty: false,
            gallery: false,
            tray: None,
            tray_synced: None,
            focus_rule: None,
        }
    }

    /// Keeps the tray's Mappings check item in step with the master switch.
    pub fn sync_tray(&mut self) {
        if self.tray_synced != Some(self.mappings_enabled) {
            if let Some(t) = &self.tray {
                t.set_menu(crate::tray::menu(self.mappings_enabled));
            }
            self.tray_synced = Some(self.mappings_enabled);
        }
    }

    // ------------------------------------------------------------------ settings

    /// Whether the window is dark under the chosen theme (`system_dark` is the OS preference).
    pub fn is_dark(&self, system_dark: bool) -> bool {
        match self.settings.theme {
            ThemeSetting::System => system_dark,
            ThemeSetting::Light => false,
            ThemeSetting::Dark => true,
        }
    }

    pub fn save_settings(&mut self) {
        if let Some(store) = &self.store
            && let Err(e) = store.save_settings(&self.settings)
        {
            tracing::warn!("could not save settings: {e}");
            self.toast(format!("Could not save settings: {e}"), ToastKind::Error);
        }
    }

    // ------------------------------------------------------------------ toasts

    pub fn toast(&mut self, text: impl Into<String>, kind: ToastKind) -> u64 {
        self.toast_with(text, kind, None, TOAST_SECS)
    }

    pub fn toast_with(
        &mut self,
        text: impl Into<String>,
        kind: ToastKind,
        action: Option<ToastAction>,
        secs: f64,
    ) -> u64 {
        let text = text.into();
        // The same message twice in a row is one toast (a failing retry loop would stack them).
        if let Some(t) = self
            .toasts
            .iter_mut()
            .find(|t| t.text == text && t.action.is_none() && action.is_none())
        {
            t.due = self.clock + secs;
            return t.id;
        }
        self.toast_seq += 1;
        self.toasts.push(ToastItem {
            id: self.toast_seq,
            text,
            kind,
            due: self.clock + secs,
            action,
        });
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
        self.toast_seq
    }

    pub fn dismiss_toast(&mut self, id: u64) {
        self.toasts.retain(|t| t.id != id);
    }

    /// Drops expired toasts and pulses; returns the next clock time something expires, if any.
    pub fn expire(&mut self, now: f64) -> (bool, Option<f64>) {
        self.clock = now;
        let (t0, p0) = (self.toasts.len(), self.pulses.len());
        self.toasts.retain(|t| t.due > now);
        self.pulses.retain(|_, (_, due)| *due > now);
        if self.deleted.is_some()
            && !self
                .toasts
                .iter()
                .any(|t| matches!(t.action, Some(ToastAction::UndoDelete)))
        {
            self.deleted = None;
        }
        let next = self
            .toasts
            .iter()
            .map(|t| t.due)
            .chain(self.pulses.values().map(|(_, due)| *due))
            .fold(None, |acc: Option<f64>, d| Some(acc.map_or(d, |a| a.min(d))));
        (self.toasts.len() != t0 || self.pulses.len() != p0, next)
    }

    // ------------------------------------------------------------------ devices

    pub fn device(&self, id: DeviceId) -> Option<&DeviceRow> {
        self.devices.iter().find(|d| d.id == id)
    }

    pub fn bt_by_container(&self, container: Guid) -> Option<&BluetoothDevice> {
        self.bluetooth.iter().find(|b| b.container_id == container)
    }

    /// The paired Bluetooth device a collection belongs to.
    pub fn owner_of(&self, info: &DeviceInfo) -> Option<&BluetoothDevice> {
        info.container_id.and_then(|c| self.bt_by_container(c))
    }

    /// Collections of a Bluetooth device, as shown under it.
    pub fn collections_of(&self, container: Guid) -> Vec<&DeviceRow> {
        self.devices
            .iter()
            .filter(|d| d.info.container_id == Some(container) && self.is_shown(d))
            .collect()
    }

    /// Collections that belong to no paired Bluetooth device ("Other inputs").
    pub fn other_inputs(&self) -> Vec<&DeviceRow> {
        let mut rows: Vec<&DeviceRow> = self
            .devices
            .iter()
            .filter(|d| self.is_shown(d) && self.owner_of(&d.info).is_none())
            .collect();
        rows.sort_by(|a, b| display_order(&a.info, &b.info));
        rows
    }

    /// Raw Input entries whose path HidHide hides are dropped (the app reads them directly).
    fn is_shown(&self, d: &DeviceRow) -> bool {
        is_direct_id(d.id) || d.id == DeviceId::INJECTED || !self.hidden_paths.contains(&d.info.path.to_uppercase())
    }

    pub fn set_hidden_paths(&mut self, paths: impl IntoIterator<Item = String>) {
        self.hidden_paths = paths.into_iter().map(|p| p.to_uppercase()).collect();
        self.reselect_if_gone();
    }

    /// The name a collection is listed under: BLE collections rarely report a product string, so a
    /// Bluetooth owner's name stands in for a fallback one.
    pub fn display_name(&self, info: &DeviceInfo) -> String {
        match (info.name_is_fallback, self.owner_of(info)) {
            (true, Some(bt)) => bt.name.clone(),
            _ => info.name.clone(),
        }
    }

    pub fn upsert_device(&mut self, entry: DeviceEntry) -> bool {
        if !is_listed(&entry.info) {
            return false;
        }
        if is_direct_id(entry.id) {
            // The app reads this collection itself: drop the Raw Input entry with the same path.
            let path = entry.info.path.to_uppercase();
            self.devices
                .retain(|d| is_direct_id(d.id) || d.info.path.to_uppercase() != path);
        }
        match self.devices.iter_mut().find(|d| d.id == entry.id) {
            Some(row) => row.info = Arc::new(entry.info),
            None => self.devices.push(DeviceRow {
                id: entry.id,
                info: Arc::new(entry.info),
                count: 0,
            }),
        }
        true
    }

    pub fn remove_device(&mut self, id: DeviceId) {
        self.devices.retain(|d| d.id != id);
        self.reselect_if_gone();
    }

    fn reselect_if_gone(&mut self) {
        if let Selection::Device(id) = self.selection
            && !self.devices.iter().any(|d| d.id == id)
        {
            self.select(Selection::None);
        }
    }

    /// Recomputes every Bluetooth device's "Input: …" summary from the collections it owns.
    pub fn update_input_summaries(&mut self) {
        let kinds: Vec<(Guid, Vec<String>)> = self
            .bluetooth
            .iter()
            .map(|b| {
                let kinds = self
                    .devices
                    .iter()
                    .filter(|d| d.info.container_id == Some(b.container_id) && self.is_shown(d))
                    .map(|d| d.info.kind.clone())
                    .collect();
                (b.container_id, kinds)
            })
            .collect();
        for b in &mut self.bluetooth {
            if let Some((_, kinds)) = kinds.iter().find(|(c, _)| *c == b.container_id) {
                b.input_summary = BluetoothDevice::input_summary_text(kinds, b.is_connected);
            }
        }
    }

    /// Devices (path, id) whose container id still has to be resolved.
    pub fn unresolved(&self) -> Vec<(DeviceId, String)> {
        self.devices
            .iter()
            .filter(|d| d.info.container_id.is_none() && !d.info.path.is_empty() && !is_direct_id(d.id))
            .map(|d| (d.id, d.info.path.clone()))
            .collect()
    }

    // ------------------------------------------------------------------ messages from the backend

    /// Applies one message from the input thread. Returns the devices whose container must be looked up.
    pub fn apply_input(&mut self, msg: InputMsg) -> Vec<(DeviceId, String)> {
        let mut lookups = Vec::new();
        match msg {
            InputMsg::SubscriptionsRefused(list) => {
                self.toast(
                    format!("Could not subscribe to: {}", list.join(", ")),
                    ToastKind::Warning,
                );
            }
            InputMsg::HookFailed(e) => {
                self.toast(
                    format!("Key blocking is unavailable ({e}). Mappings still run, but Windows' default for keys can't be blocked."),
                    ToastKind::Warning,
                );
            }
            InputMsg::Devices(list) => {
                let ids: HashSet<DeviceId> = list.iter().map(|e| e.id).collect();
                self.devices.retain(|d| ids.contains(&d.id));
                for e in list {
                    self.upsert_device(e);
                }
                self.sort_devices();
                lookups = self.unresolved();
                self.update_input_summaries();
                self.reselect_if_gone();
            }
            InputMsg::DeviceArrived(e) => {
                let (id, needs) = (e.id, e.info.container_id.is_none() && !is_direct_id(e.id));
                let path = e.info.path.clone();
                if self.upsert_device(e) {
                    self.sort_devices();
                    if needs && !path.is_empty() {
                        lookups.push((id, path));
                    }
                    self.update_input_summaries();
                }
            }
            InputMsg::DeviceRemoved(e) => {
                self.remove_device(e.id);
                self.update_input_summaries();
            }
            InputMsg::DeviceChanged(e) => {
                self.upsert_device(e);
                self.update_input_summaries();
            }
            InputMsg::Event(ev) => self.on_input(ev),
            _ => {}
        }
        lookups
    }

    fn sort_devices(&mut self) {
        self.devices.sort_by(|a, b| display_order(&a.info, &b.info));
    }

    /// Applies one message from the Bluetooth watcher.
    pub fn apply_bluetooth(&mut self, msg: BluetoothMsg) {
        match msg {
            BluetoothMsg::Added(d) | BluetoothMsg::Changed(d) => {
                let was = self.bt_by_container(d.container_id).is_some_and(|b| b.is_connected);
                if d.is_connected && !was {
                    self.device_connected(d.container_id);
                }
                match self.bluetooth.iter_mut().find(|b| b.container_id == d.container_id) {
                    Some(b) => {
                        b.name = d.name;
                        b.is_connected = d.is_connected;
                        b.transport = d.transport;
                    }
                    None => self.bluetooth.push(d),
                }
            }
            BluetoothMsg::Removed(d) => self.bluetooth.retain(|b| b.container_id != d.container_id),
        }
        self.update_input_summaries();
        if let Selection::Bluetooth(c) = self.selection
            && self.bt_by_container(c).is_none()
        {
            self.select(Selection::None);
        }
    }

    // ------------------------------------------------------------------ input events

    fn container_of(&self, id: DeviceId, fallback: &DeviceInfo) -> Option<Guid> {
        self.device(id)
            .and_then(|d| d.info.container_id)
            .or(fallback.container_id)
    }

    /// Whether an input belongs to what the sidebar selected.
    pub fn in_selection(&self, device: DeviceId, info: &DeviceInfo) -> bool {
        match self.selection {
            Selection::None => false,
            Selection::Bluetooth(c) => self.container_of(device, info) == Some(c),
            Selection::Device(id) => id == device,
        }
    }

    fn device_info(&mut self, id: DeviceId) -> Arc<DeviceInfo> {
        if let Some(d) = self.device(id) {
            return d.info.clone();
        }
        // Input from a device the list does not know (injected input, or a handle that raced
        // its arrival message): list it, as the C# window did for injected input.
        let info = if id == DeviceId::INJECTED {
            DeviceInfo::injected()
        } else {
            DeviceInfo {
                name: "Unknown device".into(),
                kind: "Input".into(),
                ..DeviceInfo::default()
            }
        };
        let info = Arc::new(info);
        self.devices.push(DeviceRow {
            id,
            info: info.clone(),
            count: 0,
        });
        self.sort_devices();
        info
    }

    pub fn on_input(&mut self, ev: InputEvent) {
        let info = self.device_info(ev.device);
        let selected = self.in_selection(ev.device, &info);
        // `RUST_LOG=idi::events=debug` shows every event reaching the UI (debug builds' console).
        tracing::debug!(
            target: "idi::events",
            device = %info.display(),
            action = %ev.action,
            name = %ev.name,
            code = %ev.code,
            selected,
            "event"
        );

        // Only the selected device is monitored here (stream, counters, pulses, signal card).
        // Mappings and key blocking run on the input thread and are not affected.
        if !selected {
            return;
        }

        if let Some(trigger) = &ev.trigger_id {
            self.last_mappable = Some(Mappable {
                trigger_id: trigger.clone(),
            });
        }

        if ev.is_movement {
            if !self.record_movement {
                return;
            }
            if !self.paused
                && let Some(newest) = self.events.front_mut()
                && newest.event.can_merge(&ev)
            {
                newest.event = newest.event.merge_with(&ev);
                self.refresh_visible();
                return;
            }
        } else {
            self.count_input(ev.device, &info);
        }

        let seq = self.next_seq;
        self.next_seq += 1;
        if !ev.is_movement && !ev.is_minor && (!self.applied_only || ev.is_applied) && selected {
            self.last = Some(Signal {
                seq,
                device_line: match self.owner_of(&info) {
                    Some(owner) => info.device_line(Some(owner)),
                    None => info.device_line(None),
                },
                event: ev.clone(),
            });
        }
        if self.paused {
            return;
        }
        self.events.push_front(StreamRow {
            seq,
            event: ev,
            device: info,
        });
        if self.events.len() > MAX_EVENTS {
            self.events.pop_back();
        }
        self.refresh_visible();
    }

    fn count_input(&mut self, id: DeviceId, info: &DeviceInfo) {
        if let Some(row) = self.devices.iter_mut().find(|d| d.id == id) {
            row.count += 1;
        }
        let key = match self
            .container_of(id, info)
            .filter(|c| self.bt_by_container(*c).is_some())
        {
            Some(c) => {
                if let Some(b) = self.bluetooth.iter_mut().find(|b| b.container_id == c) {
                    b.event_count += 1;
                }
                PulseKey::Bluetooth(c)
            }
            None => PulseKey::Device(id),
        };
        self.pulse_seq += 1;
        self.pulses.insert(key, (self.pulse_seq, self.clock + PULSE_SECS));
        // Collections pulse too (their rows are visible while a Bluetooth device is expanded).
        self.pulses
            .insert(PulseKey::Device(id), (self.pulse_seq, self.clock + PULSE_SECS));
    }

    // ------------------------------------------------------------------ stream view

    pub fn search_text(&self) -> String {
        self.search.text.trim().to_lowercase()
    }

    pub fn passes_filter(&self, row: &StreamRow) -> bool {
        let e = &row.event;
        if !(self.show_releases || !e.is_minor) || !(!self.applied_only || e.is_applied) {
            return false;
        }
        if !self.in_selection(e.device, &row.device) {
            return false;
        }
        let q = self.search_text();
        q.is_empty()
            || [&e.name, &e.action, &e.code, &e.behavior, &e.details]
                .iter()
                .any(|f| f.to_lowercase().contains(&q))
    }

    pub fn refresh_visible(&mut self) {
        let visible: Vec<usize> = self
            .events
            .iter()
            .enumerate()
            .filter(|(_, r)| self.passes_filter(r))
            .map(|(i, _)| i)
            .collect();
        self.visible = visible;
    }

    pub fn visible_rows(&self) -> impl Iterator<Item = &StreamRow> {
        self.visible.iter().filter_map(|&i| self.events.get(i))
    }

    pub fn row_by_seq(&self, seq: u64) -> Option<&StreamRow> {
        self.events.iter().find(|r| r.seq == seq)
    }

    /// The text "Copy" puts on the clipboard: the C# header and one tab-separated line per visible row.
    pub fn tsv(&self) -> String {
        let mut out = String::from("Time\tAction\tButton\tCode\tDefault behavior\tDevice\tVID:PID\tDetails\n");
        for row in self.visible_rows() {
            out.push_str(&row.event.tsv_row(&row.device));
            // C# `AppendLine` ends rows with the platform newline.
            out.push_str("\r\n");
        }
        out
    }

    pub fn clear_events(&mut self) {
        self.events.clear();
        self.visible.clear();
        self.detail = None;
        self.table.clear_selection();
        for d in &mut self.devices {
            d.count = 0;
        }
        for b in &mut self.bluetooth {
            b.event_count = 0;
        }
        self.last = None;
    }

    // ------------------------------------------------------------------ selection

    pub fn select(&mut self, selection: Selection) {
        if self.selection == selection {
            return;
        }
        self.selection = selection;
        self.last = None;
        self.last_mappable = None;
        self.detail = None;
        self.table.clear_selection();
        self.rule_menu = None;
        self.op_select = None;
        self.add_open = false;
        if !self.section_available(self.section) {
            self.section = Section::Stream;
        }
        self.refresh_visible();
    }

    pub fn selected_bluetooth(&self) -> Option<&BluetoothDevice> {
        match self.selection {
            Selection::Bluetooth(c) => self.bt_by_container(c),
            Selection::Device(id) => self.device(id).and_then(|d| self.owner_of(&d.info)),
            Selection::None => None,
        }
    }

    pub fn selected_device_key(&self) -> Option<String> {
        match self.selection {
            Selection::None => None,
            Selection::Bluetooth(c) => Some(device_key_bt(c)),
            Selection::Device(id) => self.device(id).map(|d| device_key_dev(&d.info.path)),
        }
    }

    pub fn selected_name(&self) -> String {
        match self.selection {
            Selection::None => String::new(),
            Selection::Bluetooth(c) => self.bt_by_container(c).map(|b| b.name.clone()).unwrap_or_default(),
            Selection::Device(id) => self.device(id).map(|d| d.info.display()).unwrap_or_default(),
        }
    }

    /// The input collections behind the selection.
    pub fn selected_collections(&self) -> Vec<&DeviceRow> {
        match self.selection {
            Selection::None => Vec::new(),
            Selection::Bluetooth(c) => self.devices.iter().filter(|d| d.info.container_id == Some(c)).collect(),
            Selection::Device(id) => self.device(id).into_iter().collect(),
        }
    }

    pub fn section_available(&self, section: Section) -> bool {
        match section {
            Section::Stream | Section::Mappings => self.selection != Selection::None,
            Section::Touch => self.touch_panel().is_some(),
            Section::Sound => self.selected_audio().is_some(),
        }
    }

    // ------------------------------------------------------------------ mappings

    pub fn selected_rules(&self) -> Vec<&MappingRule> {
        match self.selected_device_key() {
            Some(key) => self.rules.iter().filter(|r| r.device_key == key).collect(),
            None => Vec::new(),
        }
    }

    /// Triggers offered by "+ Add mapping": the usual ones for this kind of device plus any seen from it.
    pub fn trigger_options(&self) -> Vec<(String, String)> {
        let kinds: Vec<&str> = self
            .selected_collections()
            .iter()
            .map(|d| d.info.kind.as_str())
            .collect();
        let mut ids = triggers::suggested(&kinds);
        for row in &self.events {
            if let Some(t) = &row.event.trigger_id
                && self.in_selection(row.event.device, &row.device)
                && !ids.contains(t)
            {
                ids.push(t.clone());
            }
        }
        let mut seen = HashSet::new();
        ids.retain(|id| seen.insert(id.clone()));
        ids.into_iter()
            .map(|id| (id.clone(), triggers::describe(&id)))
            .collect()
    }

    pub fn add_rule(&mut self, trigger_id: &str) -> Option<Guid> {
        let key = self.selected_device_key()?;
        let mut rule = MappingRule::new(key, self.selected_name(), trigger_id);
        rule.block_default = triggers::can_block(trigger_id);
        let id = rule.id;
        self.rules.push(rule);
        self.rules_changed();
        Some(id)
    }

    /// "Remap this": opens the rule of the last mappable trigger, or creates it.
    pub fn remap_last(&mut self) -> Option<Guid> {
        let trigger = self.last_mappable.clone()?.trigger_id;
        let existing = self
            .selected_rules()
            .into_iter()
            .find(|r| r.trigger_id == trigger)
            .map(|r| r.id);
        let id = match existing {
            Some(id) => Some(id),
            None => self.add_rule(&trigger),
        };
        if id.is_some() {
            self.section = Section::Mappings;
        }
        id
    }

    pub fn rule_mut(&mut self, id: Guid) -> Option<&mut MappingRule> {
        self.rules.iter_mut().find(|r| r.id == id)
    }

    /// Persists the rules and tells the input thread. Called after every edit.
    pub fn rules_changed(&mut self) {
        self.rules_dirty = true;
        self.flush_rules();
    }

    pub fn flush_rules(&mut self) {
        self.sync_recorders();
        if !self.rules_dirty {
            return;
        }
        self.rules_dirty = false;
        if let Some(b) = &self.backend {
            b.set_rules(self.rules.clone());
        }
        if let Some(store) = &self.store
            && let Err(e) = store.save_mappings(&self.rules)
        {
            tracing::warn!("could not save mappings: {e}");
            self.toast(format!("Could not save mappings: {e}"), ToastKind::Error);
        }
    }

    pub fn duplicate_rule(&mut self, id: Guid) {
        if let Some(i) = self.rules.iter().position(|r| r.id == id) {
            let mut copy = self.rules[i].clone();
            copy.id = Guid::new_v4();
            self.rules.insert(i + 1, copy);
            self.rules_changed();
        }
    }

    pub fn delete_rule(&mut self, id: Guid) {
        if let Some(i) = self.rules.iter().position(|r| r.id == id) {
            let rule = self.rules.remove(i);
            self.recorders.remove(&id);
            let label = rule.trigger_label();
            self.deleted = Some(Deleted { rule, index: i });
            self.rules_changed();
            self.toast_with(
                format!("Deleted mapping for {label}"),
                ToastKind::Info,
                Some(ToastAction::UndoDelete),
                UNDO_SECS,
            );
        }
    }

    pub fn undo_delete(&mut self) {
        if let Some(d) = self.deleted.take() {
            let at = d.index.min(self.rules.len());
            self.rules.insert(at, d.rule);
            self.toasts
                .retain(|t| !matches!(t.action, Some(ToastAction::UndoDelete)));
            self.rules_changed();
        }
    }

    pub fn set_operation(&mut self, id: Guid, op: MappingOperation) {
        if let Some(r) = self.rule_mut(id) {
            r.operation = op;
            self.rules_changed();
        }
    }

    pub fn set_scroll_amount(&mut self, id: Guid, notches: f64, commit: bool) {
        if let Some(r) = self.rule_mut(id) {
            r.scroll_amount = notches.clamp(0.1, 100.0);
            // Slider drags update the engine live but save once, on release.
            self.rules_dirty = true;
            if commit {
                self.flush_rules();
            } else if let Some(b) = &self.backend {
                b.set_rules(self.rules.clone());
            }
        }
    }

    pub fn set_shortcut(&mut self, id: Guid, mods: (bool, bool, bool, bool), vk: u16) {
        if let Some(r) = self.rule_mut(id) {
            (r.ctrl, r.alt, r.shift, r.win) = mods;
            r.key_vk = vk;
            self.rules_changed();
        }
    }

    pub fn toggle_enabled(&mut self, id: Guid) {
        if let Some(r) = self.rule_mut(id) {
            r.enabled = !r.enabled;
            self.rules_changed();
        }
    }

    pub fn toggle_block(&mut self, id: Guid) {
        if let Some(r) = self.rule_mut(id)
            && r.can_block()
        {
            r.block_default = !r.block_default;
            self.rules_changed();
        }
    }

    pub fn set_mappings_enabled(&mut self, on: bool) {
        self.mappings_enabled = on;
        if let Some(b) = &self.backend {
            b.set_mappings_enabled(on);
        }
    }

    // ------------------------------------------------------------------ touch

    /// Raw Input collections of the selected Bluetooth device that are touch and visible.
    pub fn visible_touch_collections(&self, bt: &BluetoothDevice) -> Vec<String> {
        let snap = self.touch.as_ref();
        self.devices
            .iter()
            .filter(|d| {
                d.info.container_id == Some(bt.container_id)
                    && is_touch_kind(&d.info.kind)
                    && !is_direct_id(d.id)
                    && self.is_shown(d)
                    && !snap.is_some_and(|s| s.is_read_directly(&d.info.path))
            })
            .map(|d| d.info.path.clone())
            .collect()
    }

    pub fn touch_panel(&self) -> Option<idi_platform::touch_service::TouchPanel> {
        let bt = self.selected_bluetooth()?;
        let snap = self.touch.as_ref()?;
        snap.panel(bt, self.visible_touch_collections(bt).len())
    }

    // ------------------------------------------------------------------ sound

    /// The selected Bluetooth device's container and its audio outputs, when it has any.
    pub fn selected_audio(&self) -> Option<(Guid, Vec<&AudioEndpoint>)> {
        let c = self.selected_bluetooth()?.container_id;
        let eps: Vec<&AudioEndpoint> = self.audio.iter().filter(|e| e.container == c).collect();
        (!eps.is_empty()).then_some((c, eps))
    }

    /// Current volume of a device: its first active output that reports one.
    pub fn current_volume(&self, container: Guid) -> Option<f32> {
        self.audio
            .iter()
            .filter(|e| e.container == container && e.active)
            .find_map(|e| e.volume)
    }

    fn send_audio(&self, cmd: idi_platform::audio::AudioCommand) {
        if let Some(b) = &self.backend {
            b.audio(cmd);
        }
    }

    /// A Bluetooth device just connected: set its saved default volume once its output is ready.
    fn device_connected(&mut self, container: Guid) {
        if let Some(level) = self.volumes.level_to_apply(container) {
            self.send_audio(idi_platform::audio::AudioCommand::Apply {
                container,
                level,
                wait: true,
            });
        }
    }

    /// At start: every device with an enabled default gets it as soon as its output is active.
    pub fn apply_saved_volumes(&self) {
        for d in self.volumes.devices.iter().filter(|d| d.enabled) {
            self.send_audio(idi_platform::audio::AudioCommand::Apply {
                container: d.container_id,
                level: idi_core::volume::clamp_level(d.level),
                wait: true,
            });
        }
    }

    pub fn apply_audio(&mut self, msg: AudioMsg) {
        match msg {
            AudioMsg::Endpoints(eps) => {
                self.audio = eps;
                if self.section == Section::Sound && !self.section_available(Section::Sound) {
                    self.section = Section::Stream;
                }
            }
            AudioMsg::Applied { container, level, .. } => {
                tracing::info!("default volume {} set on {container}", percent_text(level));
            }
            AudioMsg::NotApplied { container } => {
                tracing::info!("{container}: no active audio output; default volume not set");
            }
        }
    }

    fn device_name(&self, container: Guid) -> String {
        self.bt_by_container(container)
            .map(|b| b.name.clone())
            .unwrap_or_default()
    }

    /// Turns the default volume of a device on or off. Turning it on starts from the current volume.
    pub fn toggle_default_volume(&mut self, container: Guid) {
        let name = self.device_name(container);
        let current = self.current_volume(container).unwrap_or(0.5);
        let existed = self.volumes.get(container).is_some();
        let d = self.volumes.entry(container, &name, current);
        if existed {
            d.enabled = !d.enabled;
        }
        let (enabled, level) = (d.enabled, d.level);
        self.save_volumes();
        if enabled {
            self.send_audio(idi_platform::audio::AudioCommand::Apply {
                container,
                level,
                wait: false,
            });
        }
    }

    /// Slider: sets the default (and the live volume, so it can be heard). Saves on release.
    pub fn set_default_volume(&mut self, container: Guid, level: f32, commit: bool) {
        let name = self.device_name(container);
        let d = self.volumes.entry(container, &name, level);
        d.level = idi_core::volume::clamp_level(level);
        let (enabled, level) = (d.enabled, d.level);
        self.volumes_dirty = true;
        if enabled {
            self.send_audio(idi_platform::audio::AudioCommand::Apply {
                container,
                level,
                wait: false,
            });
        }
        if commit {
            self.save_volumes();
        }
    }

    /// Saves the device's current volume as its default.
    pub fn use_current_volume(&mut self, container: Guid) {
        if let Some(v) = self.current_volume(container) {
            let name = self.device_name(container);
            self.volumes.entry(container, &name, v).level = v;
            self.save_volumes();
            self.toast(format!("Default volume set to {}", percent_text(v)), ToastKind::Info);
        }
    }

    pub fn apply_default_now(&mut self, container: Guid) {
        if let Some(level) = self.volumes.get(container).map(|d| d.level) {
            self.send_audio(idi_platform::audio::AudioCommand::Apply {
                container,
                level,
                wait: false,
            });
        }
    }

    pub fn save_volumes(&mut self) {
        self.volumes_dirty = false;
        if let Some(store) = &self.store
            && let Err(e) = store.save_volumes(&self.volumes)
        {
            tracing::error!("could not save volumes: {e}");
            self.toast(format!("Could not save the default volume: {e}"), ToastKind::Error);
        }
    }

    // ------------------------------------------------------------------ hidden devices

    pub fn is_key_hidden(&self, key: &str) -> bool {
        self.settings.hidden_devices.iter().any(|k| k == key)
    }

    pub fn is_bt_hidden(&self, c: Guid) -> bool {
        self.is_key_hidden(&device_key_bt(c))
    }

    pub fn is_dev_hidden(&self, d: &DeviceRow) -> bool {
        self.is_key_hidden(&device_key_dev(&d.info.path))
    }

    /// Whether the selected device is hidden.
    pub fn selection_hidden(&self) -> bool {
        self.selected_device_key().is_some_and(|k| self.is_key_hidden(&k))
    }

    /// Hides or unhides a device (saved in settings). Its rules and audio defaults keep working.
    pub fn set_hidden(&mut self, key: String, hidden: bool) {
        self.settings.hidden_devices.retain(|k| *k != key);
        if hidden {
            self.settings.hidden_devices.push(key);
        }
        self.save_settings();
    }

    pub fn apply_touch_snapshot(&mut self, snap: TouchSnapshot) {
        let hidden: Vec<String> = snap.hidden_paths().into_iter().map(str::to_owned).collect();
        self.hidhide_installed = snap.hidhide_installed;
        self.touch = Some(snap);
        self.set_hidden_paths(hidden);
        self.update_input_summaries();
        if self.section == Section::Touch && !self.section_available(Section::Touch) {
            self.section = Section::Stream;
        }
    }
}

impl Default for State {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use idi_core::model::EventTime;

    fn event(device: DeviceId, name: &str, minor: bool, movement: bool, t: i64) -> InputEvent {
        InputEvent {
            time: EventTime::new(t, 0),
            device,
            action: if minor { "Released".into() } else { "Pressed".into() },
            name: name.into(),
            code: "0x01".into(),
            behavior: "Windows does nothing".into(),
            details: String::new(),
            is_minor: minor,
            is_movement: movement,
            is_relative: movement,
            dx: 1,
            dy: 1,
            reports: 1,
            is_applied: false,
            trigger_id: (!movement && !minor).then(|| "mouse:0001".to_owned()),
        }
    }

    fn state_with_mouse() -> (State, DeviceId) {
        let mut s = State::new();
        let id = DeviceId(7);
        s.upsert_device(DeviceEntry {
            id,
            info: DeviceInfo {
                path: r"\\?\HID#VID_1&PID_2#a".into(),
                name: "Mouse".into(),
                kind: "Mouse".into(),
                ..DeviceInfo::default()
            },
        });
        s.select(Selection::Device(id));
        (s, id)
    }

    #[test]
    fn minor_events_and_other_devices_are_filtered_out_of_the_stream() {
        let (mut s, id) = state_with_mouse();
        s.on_input(event(id, "Left button", false, false, 0));
        s.on_input(event(id, "Left button", true, false, 10));
        s.on_input(event(DeviceId(9), "Elsewhere", false, false, 20));
        assert_eq!(s.visible_rows().count(), 1);
        s.show_releases = true;
        s.refresh_visible();
        assert_eq!(s.visible_rows().count(), 2);
        s.search = TextEdit::new("nothing like this");
        s.refresh_visible();
        assert_eq!(s.visible_rows().count(), 0);
    }

    #[test]
    fn hiding_a_device_is_saved_in_settings_and_undone() {
        let c = Guid(9);
        let mut s = State::new();
        s.apply_bluetooth(BluetoothMsg::Added(BluetoothDevice {
            container_id: c,
            ..BluetoothDevice::default()
        }));
        s.select(Selection::Bluetooth(c));
        assert!(!s.selection_hidden());
        s.set_hidden(device_key_bt(c), true);
        s.set_hidden(device_key_bt(c), true);
        assert!(s.is_bt_hidden(c) && s.selection_hidden());
        assert_eq!(s.settings.hidden_devices.len(), 1, "no duplicates");
        s.set_hidden(device_key_bt(c), false);
        assert!(!s.is_bt_hidden(c));
    }

    #[test]
    fn sound_tab_and_default_volume_follow_the_audio_outputs() {
        let c = Guid(5);
        let mut s = State::new();
        s.apply_bluetooth(BluetoothMsg::Added(BluetoothDevice {
            container_id: c,
            name: "Buds".into(),
            is_connected: true,
            ..BluetoothDevice::default()
        }));
        s.select(Selection::Bluetooth(c));
        assert!(!s.section_available(Section::Sound), "no audio output yet");
        s.apply_audio(AudioMsg::Endpoints(vec![AudioEndpoint {
            id: "ep".into(),
            container: c,
            name: "Headphones".into(),
            active: true,
            volume: Some(0.8),
            muted: false,
        }]));
        assert!(s.section_available(Section::Sound));
        s.section = Section::Sound;

        s.toggle_default_volume(c);
        assert_eq!(s.volumes.level_to_apply(c), Some(0.8), "starts from the current volume");
        s.set_default_volume(c, 0.3, true);
        assert_eq!(s.volumes.level_to_apply(c), Some(0.3));
        s.toggle_default_volume(c);
        assert_eq!(s.volumes.level_to_apply(c), None);
        assert_eq!(s.volumes.get(c).unwrap().level, 0.3, "kept while off");

        s.apply_audio(AudioMsg::Endpoints(Vec::new()));
        assert_eq!(s.section, Section::Stream, "the tab goes away with the outputs");
    }

    #[test]
    fn movement_is_recorded_only_when_asked_and_merges_within_400_ms() {
        let (mut s, id) = state_with_mouse();
        s.on_input(event(id, "Move", false, true, 0));
        assert!(s.events.is_empty(), "movement chip off: nothing recorded");
        s.record_movement = true;
        s.on_input(event(id, "Move", false, true, 1000));
        s.on_input(event(id, "Move", false, true, 1300));
        assert_eq!(s.events.len(), 1, "merged within 400 ms");
        assert_eq!(s.events[0].event.reports, 2);
        s.on_input(event(id, "Move", false, true, 1800));
        assert_eq!(s.events.len(), 2, "400 ms gap starts a new row");
    }

    #[test]
    fn the_stream_keeps_2000_rows_and_counts_only_non_movement_inputs() {
        let (mut s, id) = state_with_mouse();
        for i in 0..(MAX_EVENTS as i64 + 25) {
            s.on_input(event(id, "Left button", false, false, i * 1000));
        }
        assert_eq!(s.events.len(), MAX_EVENTS);
        assert_eq!(s.events[0].seq, MAX_EVENTS as u64 + 25, "newest first");
        assert_eq!(s.device(id).unwrap().count, MAX_EVENTS as u64 + 25);
        s.clear_events();
        assert!(s.events.is_empty() && s.visible.is_empty());
        assert_eq!(s.device(id).unwrap().count, 0, "Clear resets the counters");
    }

    #[test]
    fn paused_stream_still_updates_the_signal_card_and_counts() {
        let (mut s, id) = state_with_mouse();
        s.paused = true;
        s.on_input(event(id, "Left button", false, false, 0));
        assert!(s.events.is_empty());
        assert_eq!(s.last.as_ref().unwrap().event.name, "Left button");
        assert_eq!(s.device(id).unwrap().count, 1);
    }

    #[test]
    fn copy_uses_the_csharp_header_and_row_columns() {
        let (mut s, id) = state_with_mouse();
        s.on_input(event(id, "Left button", false, false, 0));
        let tsv = s.tsv();
        let mut lines = tsv.split('\n');
        assert_eq!(
            lines.next().unwrap(),
            "Time\tAction\tButton\tCode\tDefault behavior\tDevice\tVID:PID\tDetails"
        );
        let row = lines.next().unwrap().trim_end_matches('\r');
        let cols: Vec<&str> = row.split('\t').collect();
        assert_eq!(cols.len(), 8);
        assert_eq!(cols[1], "Pressed");
        assert_eq!(cols[2], "Left button");
        assert_eq!(cols[5], "Mouse · Mouse");
    }

    #[test]
    fn remap_creates_a_rule_once_and_opens_the_mappings_section() {
        let (mut s, id) = state_with_mouse();
        s.on_input(event(id, "Left button", false, false, 0));
        let first = s.remap_last().expect("a mappable trigger was seen");
        assert_eq!(s.section, Section::Mappings);
        let again = s.remap_last().unwrap();
        assert_eq!(first, again, "second press opens the same rule");
        assert_eq!(s.rules.len(), 1);
        assert_eq!(s.rules[0].trigger_id, "mouse:0001");
        assert!(!s.rules_dirty, "saved and sent");
    }

    #[test]
    fn delete_duplicate_and_undo() {
        let (mut s, _) = state_with_mouse();
        let a = s.add_rule("mouse:0001").unwrap();
        s.add_rule("wheel:up").unwrap();
        s.duplicate_rule(a);
        assert_eq!(s.rules.len(), 3);
        assert_ne!(s.rules[0].id, s.rules[1].id);
        s.delete_rule(a);
        assert_eq!(s.rules.len(), 2);
        assert!(
            s.toasts
                .iter()
                .any(|t| matches!(t.action, Some(ToastAction::UndoDelete)))
        );
        s.undo_delete();
        assert_eq!(s.rules.len(), 3);
        assert_eq!(s.rules[0].id, a, "restored where it was");
        assert!(s.toasts.is_empty());
    }

    #[test]
    fn blocking_toggles_only_where_the_trigger_can_be_blocked() {
        let (mut s, _) = state_with_mouse();
        let mouse = s.add_rule("mouse:0001").unwrap();
        let key = s.add_rule("key:AF").unwrap();
        assert!(!s.rules.iter().find(|r| r.id == mouse).unwrap().block_default);
        s.toggle_block(mouse);
        assert!(
            !s.rules.iter().find(|r| r.id == mouse).unwrap().block_default,
            "mouse can't be blocked"
        );
        assert!(
            s.rules.iter().find(|r| r.id == key).unwrap().block_default,
            "keys default to blocking"
        );
        s.toggle_block(key);
        assert!(!s.rules.iter().find(|r| r.id == key).unwrap().block_default);
    }

    #[test]
    fn toasts_expire_and_repeat_messages_do_not_stack() {
        let mut s = State::new();
        s.toast("hello", ToastKind::Info);
        s.toast("hello", ToastKind::Info);
        assert_eq!(s.toasts.len(), 1);
        let (changed, next) = s.expire(1.0);
        assert!(!changed);
        assert_eq!(next, Some(TOAST_SECS));
        let (changed, next) = s.expire(TOAST_SECS + 1.0);
        assert!(changed && next.is_none());
    }

    #[test]
    fn direct_devices_replace_their_raw_input_entry_and_hidden_paths_are_dropped() {
        let (mut s, id) = state_with_mouse();
        let path = s.device(id).unwrap().info.path.clone();
        s.set_hidden_paths([path.to_lowercase()]);
        assert!(s.other_inputs().is_empty(), "hidden by HidHide");
        s.set_hidden_paths([]);
        assert_eq!(s.other_inputs().len(), 1);
        s.upsert_device(DeviceEntry {
            id: idi_platform::raw_input::direct_device_id(1),
            info: DeviceInfo {
                path: path.clone(),
                name: "Mouse".into(),
                kind: "Touch Screen (hidden from Windows)".into(),
                ..DeviceInfo::default()
            },
        });
        assert!(s.device(id).is_none(), "raw entry with the same path removed");
    }

    #[test]
    fn bluetooth_events_count_on_the_owner_and_pulse() {
        let mut s = State::new();
        let c = Guid(5);
        s.apply_bluetooth(BluetoothMsg::Added(BluetoothDevice {
            container_id: c,
            name: "Ring".into(),
            is_connected: true,
            transport: "Bluetooth LE".into(),
            ..BluetoothDevice::default()
        }));
        let id = DeviceId(3);
        s.upsert_device(DeviceEntry {
            id,
            info: DeviceInfo {
                path: "p".into(),
                name: "x".into(),
                name_is_fallback: true,
                kind: "Mouse".into(),
                container_id: Some(c),
                is_bluetooth: true,
                ..DeviceInfo::default()
            },
        });
        s.update_input_summaries();
        assert_eq!(s.bluetooth[0].input_summary, "· Input: Mouse");
        s.select(Selection::Bluetooth(c));
        s.on_input(event(id, "Left button", false, false, 0));
        assert_eq!(s.bluetooth[0].event_count, 1);
        assert!(s.pulses.contains_key(&PulseKey::Bluetooth(c)));
        assert_eq!(
            s.display_name(&s.devices[0].info),
            "Ring",
            "BT name stands in for a fallback name"
        );
        assert_eq!(s.visible_rows().count(), 1);
    }
}
