//! Touch blocking service: one worker thread that serializes every touch operation (it replaces the C#
//! `_touchGate`), owns the saved preferences ([`TouchBlockState`], `touch-block.json`), the
//! [`TouchBlockSession`] over a [`TouchDriver`] (HidHide in the app, a fake in tests), the hidden-collection
//! readers and the PnP instance-id lookups. Port of the touch part of `MainWindow.xaml.cs`
//! (`TouchConnectionChanged`, `BlockTouchAsync`, `AllowTouchAsync`, `ReadTouch_Changed`, `RestoreTouchOnExitAsync`,
//! `StartReader`, `ConnectedTouchPreferences`, `UpdateTouchPanel`).
//!
//! The UI sends [`TouchCommand`]s through a [`TouchHandle`] and receives [`TouchEvent`]s (plus a waker call). On
//! [`TouchEvent::Changed`] it reads [`TouchHandle::snapshot`] and renders [`TouchSnapshot::panel`].

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use idi_core::model::{BluetoothDevice, Guid};
use idi_core::touch::BlockedCollection;

/// Called after events were sent (from the worker or a reader thread; keep it cheap).
pub type Waker = Arc<dyn Fn() + Send + Sync>;

// ------------------------------------------------------------------ texts (exactly the C# strings)

/// Per-device message while a Block/Allow waits for the UAC prompt.
pub const MSG_WAITING_FOR_APPROVAL: &str = "Waiting for administrator approval…";
/// Per-device message (and status) when a reconnect could not reapply the saved blocking.
pub const MSG_NOT_APPLIED: &str = "Saved touch blocking was not applied. Administrator approval was declined or \
                                   HidHide failed. Reconnect the device to retry.";
/// Block found no touch collection to hide.
pub const MSG_NO_TOUCH_CHANNEL: &str =
    "The device's touch channel isn't connected right now — wake the ring and try again.";
/// The device disconnected during Block.
pub const MSG_DISCONNECTED: &str = "The device disconnected. Reconnect it and try again.";
/// Block declined / failed.
pub const MSG_NOT_BLOCKED: &str =
    "Not blocked: administrator approval was declined, or HidHide didn't accept the change.";
/// Allow declined / failed.
pub const MSG_STILL_BLOCKED: &str =
    "Still blocked: administrator approval was declined, or HidHide didn't accept the change.";

/// Title of the modal shown when Quit could not restore touch (the app stays open).
pub const QUIT_FAILED_TITLE: &str = "Could not restore touch";
/// Text of that modal.
pub const QUIT_FAILED_TEXT: &str =
    "Touch could not be restored. The app is still running. Approve the administrator prompt when you try Quit again.";

/// Panel status without HidHide.
pub const STATUS_NEEDS_HIDHIDE: &str =
    "Blocking touch needs HidHide, a free driver that hides a device from Windows but not from this app.";
/// Panel status: blocked, device not connected.
pub const STATUS_SAVED_DISCONNECTED: &str = "Touch blocking is saved. It will be applied when this device connects.";
/// Panel status: blocked, connected, not (yet) applied in this session.
pub const STATUS_SAVED_NOT_APPLIED: &str = "Touch blocking is saved but has not been applied in this session.";
/// Reading part of the blocked status when "Read touch for mappings" is off.
pub const STATUS_NOT_READING: &str = "The app isn't reading touch, so touch mappings are paused.";
/// Panel status: not blocked.
pub const STATUS_NOT_BLOCKED: &str = "Windows acts on this device's touch: swipes scroll whatever is under the fake \
                                      finger, on top of your mappings. Blocking hides the touch channel while this \
                                      app runs. Applying and restoring it needs administrator approval.";

/// "Could not refresh touch blocking: {error}" (saving after a reconnect failed).
pub fn msg_refresh_failed(error: &dyn std::fmt::Display) -> String {
    format!("Could not refresh touch blocking: {error}")
}

/// "Could not change touch blocking: {error}" (saving after Block/Allow failed).
pub fn msg_change_failed(error: &dyn std::fmt::Display) -> String {
    format!("Could not change touch blocking: {error}")
}

/// "Could not restore touch: {error}" (saving after the exit restore failed; Quit is cancelled).
pub fn msg_restore_failed(error: &dyn std::fmt::Display) -> String {
    format!("Could not restore touch: {error}")
}

/// Panel status when blocked and applied: `"Blocked while this app runs. Touch is restored on Quit. {reading}"`.
pub fn status_blocked(reading: &str) -> String {
    format!("Blocked while this app runs. Touch is restored on Quit. {reading}")
}

/// Whether a collection kind is a touch surface (C# `Kind.StartsWith("Touch Screen")`).
pub fn is_touch_kind(kind: &str) -> bool {
    kind.starts_with("Touch Screen")
}

// ------------------------------------------------------------------ snapshot and panel

/// One saved collection and its session state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CollectionStatus {
    pub entry: BlockedCollection,
    /// Hidden by this session (so Windows doesn't see it now).
    pub applied: bool,
    /// The reader's status when a reader runs for this path (`None` = not being read).
    pub reader_status: Option<String>,
}

/// Everything the UI needs to render touch blocking.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TouchSnapshot {
    pub hidhide_installed: bool,
    /// An operation runs (possibly waiting for UAC): disable the button and the switch, show a spinner.
    pub busy: bool,
    /// Restoring for exit.
    pub exit_pending: bool,
    /// Touch was restored for exit (or the session is ending): further changes are ignored.
    pub exited: bool,
    pub read_while_blocked: bool,
    /// Every saved preference, in file order.
    pub collections: Vec<CollectionStatus>,
    /// Per-device message (`device_key` → text) shown above the panel status.
    pub messages: HashMap<String, String>,
    /// Containers of connected Bluetooth devices (as last told by the UI).
    pub connected: HashSet<Guid>,
}

/// The panel's primary action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchAction {
    /// Open [`crate::hidhide::DOWNLOAD_URL`].
    GetHidHide,
    /// Send [`TouchCommand::Allow`].
    Allow,
    /// Send [`TouchCommand::Block`] with the visible touch collections.
    Block,
}

impl TouchAction {
    pub fn label(self) -> &'static str {
        match self {
            TouchAction::GetHidHide => "Get HidHide",
            TouchAction::Allow => "Allow touch again",
            TouchAction::Block => "Block touch from Windows",
        }
    }
}

/// The Touch section of a Bluetooth device (C# `UpdateTouchPanel`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TouchPanel {
    /// `"Touch input from {name}"`.
    pub title: String,
    /// Message (if any) + `\n` + status, as C#.
    pub status: String,
    pub action: TouchAction,
    pub action_enabled: bool,
    /// Show a spinner (an operation is running).
    pub busy: bool,
    /// "Read touch for mappings while blocked" switch.
    pub read_switch_visible: bool,
    pub read_switch_checked: bool,
    pub read_switch_enabled: bool,
}

impl TouchSnapshot {
    /// Saved collections of a device (`bt:{container}` key).
    pub fn blocked_for(&self, device_key: &str) -> Vec<&CollectionStatus> {
        self.collections
            .iter()
            .filter(|c| c.entry.device_key == device_key)
            .collect()
    }

    /// Paths hidden from Windows right now: the UI drops Raw Input (non-direct) entries with these paths.
    pub fn hidden_paths(&self) -> Vec<&str> {
        self.collections
            .iter()
            .filter(|c| c.applied)
            .map(|c| c.entry.interface_path.as_str())
            .collect()
    }

    /// Whether a reader runs for this path (case-insensitive).
    pub fn is_read_directly(&self, path: &str) -> bool {
        self.collections
            .iter()
            .any(|c| c.reader_status.is_some() && c.entry.interface_path.eq_ignore_ascii_case(path))
    }

    /// The Touch section for `bt`, or `None` when it has no touch: `visible_touch_collections` = Raw Input
    /// collections of this container whose kind [`is_touch_kind`] and that aren't read directly.
    pub fn panel(&self, bt: &BluetoothDevice, visible_touch_collections: usize) -> Option<TouchPanel> {
        let key = bt.device_key();
        let blocked = self.blocked_for(&key);
        if blocked.is_empty() && visible_touch_collections == 0 {
            return None;
        }
        let idle = !self.exit_pending && !self.busy;
        let (status, action) = if !self.hidhide_installed {
            (STATUS_NEEDS_HIDHIDE.to_owned(), TouchAction::GetHidHide)
        } else if !blocked.is_empty() {
            let status = if !bt.is_connected {
                STATUS_SAVED_DISCONNECTED.to_owned()
            } else if blocked.iter().all(|c| c.applied) {
                let reading = if self.read_while_blocked {
                    let mut distinct: Vec<&str> = Vec::new();
                    for s in blocked.iter().filter_map(|c| c.reader_status.as_deref()) {
                        if !distinct.contains(&s) {
                            distinct.push(s);
                        }
                    }
                    distinct.join(" ")
                } else {
                    STATUS_NOT_READING.to_owned()
                };
                status_blocked(&reading)
            } else {
                STATUS_SAVED_NOT_APPLIED.to_owned()
            };
            (status, TouchAction::Allow)
        } else {
            (STATUS_NOT_BLOCKED.to_owned(), TouchAction::Block)
        };
        let status = match self.messages.get(&key) {
            Some(message) => format!("{message}\n{status}"),
            None => status,
        };
        Some(TouchPanel {
            title: format!("Touch input from {}", bt.name),
            status,
            action,
            action_enabled: idle && (!self.hidhide_installed || bt.is_connected),
            busy: self.busy,
            read_switch_visible: !blocked.is_empty(),
            read_switch_checked: self.read_while_blocked,
            read_switch_enabled: idle,
        })
    }
}

/// Containers of the connected devices in a Bluetooth list.
pub fn connected_containers(devices: &[BluetoothDevice]) -> HashSet<Guid> {
    devices
        .iter()
        .filter(|d| d.is_connected)
        .map(|d| d.container_id)
        .collect()
}

// ------------------------------------------------------------------ commands and events

/// What the worker can be asked to do. Processed one at a time, in order.
pub enum TouchCommand {
    /// The set of connected Bluetooth containers changed: stop readers of disconnected devices, reapply saved
    /// blocking for connected ones (UAC prompt if something must be hidden), start their readers. Ignored when
    /// the set is unchanged.
    ConnectionChanged { connected: HashSet<Guid> },
    /// Block touch of a connected device: hide `collections` (interface paths of its visible touch collections),
    /// save the preference, start readers. No-op if HidHide is missing, the device isn't connected or already
    /// has saved collections.
    Block {
        device_key: String,
        device_name: String,
        container: Guid,
        collections: Vec<String>,
    },
    /// Allow touch of a connected device again: unhide its collections (turning global hiding off if the app
    /// turned it on and these are the last saved collections), forget the preference, re-enumerate devices.
    Allow { device_key: String },
    /// "Read touch for mappings while blocked": saved, readers started/stopped for applied collections.
    SetReadWhileBlocked(bool),
    /// Quit / session end: stop the readers and unhide connected collections, keeping the saved preferences.
    /// Replies true when touch was restored (or nothing had to be). On failure readers restart (unless the
    /// session is ending) and the app must stay open. After success (or any session-end restore) further
    /// changes are ignored until [`TouchCommand::Resume`].
    RestoreForExit {
        session_ending: bool,
        reply: crossbeam_channel::Sender<bool>,
    },
    /// The session end was cancelled: accept changes again and reapply blocking for connected devices.
    Resume,
    /// Replies once every earlier command was processed.
    Flush(crossbeam_channel::Sender<()>),
    /// Stops the worker and the readers **without** restoring touch.
    Shutdown,
}

/// What the worker reports.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TouchEvent {
    /// The snapshot changed: read [`TouchHandle::snapshot`].
    Changed,
    /// A status-bar message (C# `Status.Text`), e.g. [`MSG_NOT_APPLIED`]: show it as a toast.
    Status(String),
}

#[cfg(windows)]
pub use imp::*;

#[cfg(windows)]
mod imp {
    use std::collections::{HashMap, HashSet};
    use std::io;
    use std::sync::{Arc, Mutex, PoisonError};
    use std::thread::JoinHandle;
    use std::time::Duration;

    use crossbeam_channel::{Receiver, Sender, bounded, unbounded};
    use idi_core::model::{BluetoothDevice, Guid};
    use idi_core::store::Store;
    use idi_core::touch::{BlockedCollection, TouchBlockSession, TouchBlockState, TouchDriver};

    use super::{
        CollectionStatus, MSG_DISCONNECTED, MSG_NO_TOUCH_CHANNEL, MSG_NOT_APPLIED, MSG_NOT_BLOCKED, MSG_STILL_BLOCKED,
        MSG_WAITING_FOR_APPROVAL, TouchCommand, TouchEvent, TouchSnapshot, Waker, connected_containers,
        msg_change_failed, msg_refresh_failed, msg_restore_failed,
    };
    use crate::hidden_reader::{DirectSink, HiddenReader, ReaderStatus, StatusCallback};

    /// Dependencies of the worker. [`TouchServiceOptions::hidhide`] gives the real ones.
    pub struct TouchServiceOptions {
        /// Where `touch-block.json` lives (loaded at start, saved after each change).
        pub store: Store,
        /// HidHide, or a fake in tests.
        pub driver: Box<dyn TouchDriver + Send>,
        /// Whether HidHide is installed (queried on each change, as C# did).
        pub hidhide_installed: Box<dyn Fn() -> bool + Send>,
        /// Interface path → PnP instance id (blocking lookup, runs on the worker).
        pub resolve_instance_id: Box<dyn Fn(&str) -> String + Send>,
        /// The input thread (direct devices and reports), or a fake.
        pub sink: Arc<dyn DirectSink>,
        /// Called after events were sent.
        pub waker: Option<Waker>,
    }

    impl TouchServiceOptions {
        /// Real HidHide, real instance-id lookups (`bluetooth::instance_id_for_interface`).
        pub fn hidhide(store: Store, sink: Arc<dyn DirectSink>, waker: Option<Waker>) -> TouchServiceOptions {
            TouchServiceOptions {
                store,
                driver: Box::new(crate::hidhide::HidHideDriver),
                hidhide_installed: Box::new(crate::hidhide::is_installed),
                resolve_instance_id: Box::new(crate::bluetooth::instance_id_for_interface),
                sink,
                waker,
            }
        }
    }

    /// Cloneable access to the worker (usable from any thread, e.g. the session-end window).
    #[derive(Clone)]
    pub struct TouchHandle {
        tx: Sender<TouchCommand>,
        shared: Arc<Mutex<TouchSnapshot>>,
    }

    impl TouchHandle {
        /// Queues a command. False if the worker is gone.
        pub fn send(&self, command: TouchCommand) -> bool {
            self.tx.send(command).is_ok()
        }

        /// The latest state.
        pub fn snapshot(&self) -> TouchSnapshot {
            self.shared.lock().unwrap_or_else(PoisonError::into_inner).clone()
        }

        /// [`TouchCommand::ConnectionChanged`] from the full Bluetooth device list.
        pub fn connection_changed(&self, devices: &[BluetoothDevice]) -> bool {
            self.send(TouchCommand::ConnectionChanged {
                connected: connected_containers(devices),
            })
        }

        /// [`TouchCommand::Block`] for a Bluetooth device and its visible touch collection paths.
        pub fn block(&self, device: &BluetoothDevice, collections: Vec<String>) -> bool {
            self.send(TouchCommand::Block {
                device_key: device.device_key(),
                device_name: device.name.clone(),
                container: device.container_id,
                collections,
            })
        }

        /// [`TouchCommand::Allow`].
        pub fn allow(&self, device_key: &str) -> bool {
            self.send(TouchCommand::Allow {
                device_key: device_key.to_owned(),
            })
        }

        /// [`TouchCommand::SetReadWhileBlocked`].
        pub fn set_read_while_blocked(&self, read: bool) -> bool {
            self.send(TouchCommand::SetReadWhileBlocked(read))
        }

        /// [`TouchCommand::RestoreForExit`], waiting for the reply. False on failure, on timeout (the worker
        /// keeps going) or if the worker is gone. **Blocks**: from the UI thread, prefer sending the command
        /// with your own reply channel.
        pub fn restore_for_exit(&self, session_ending: bool, timeout: Duration) -> bool {
            let (reply, rx) = bounded(1);
            self.send(TouchCommand::RestoreForExit { session_ending, reply }) && rx.recv_timeout(timeout) == Ok(true)
        }

        /// Waits until every earlier command was processed. False on timeout or if the worker is gone.
        pub fn flush(&self, timeout: Duration) -> bool {
            let (reply, rx) = bounded(1);
            self.send(TouchCommand::Flush(reply)) && rx.recv_timeout(timeout).is_ok()
        }
    }

    /// The running worker. Dropping it stops the worker and the readers without restoring touch (call
    /// [`TouchHandle::restore_for_exit`] first).
    pub struct TouchService {
        handle: TouchHandle,
        join: Option<JoinHandle<()>>,
    }

    impl std::ops::Deref for TouchService {
        type Target = TouchHandle;
        fn deref(&self) -> &TouchHandle {
            &self.handle
        }
    }

    impl TouchService {
        /// Loads `touch-block.json` and starts the worker. Nothing is applied until the first
        /// [`TouchCommand::ConnectionChanged`].
        pub fn spawn(options: TouchServiceOptions) -> io::Result<(TouchService, Receiver<TouchEvent>)> {
            let (tx, rx) = unbounded();
            let (event_tx, event_rx) = unbounded();
            let state = options.store.load_touch_block();
            let shared = Arc::new(Mutex::new(TouchSnapshot::default()));
            let mut worker = Worker {
                state,
                session: TouchBlockSession::new(),
                readers: HashMap::new(),
                connected: None,
                messages: HashMap::new(),
                busy: false,
                exit_pending: false,
                exited: false,
                shared: shared.clone(),
                events: event_tx,
                options,
            };
            worker.publish();
            let join = std::thread::Builder::new()
                .name("touch".into())
                .spawn(move || worker.run(rx))?;
            Ok((
                TouchService {
                    handle: TouchHandle { tx, shared },
                    join: Some(join),
                },
                event_rx,
            ))
        }

        /// A cloneable handle.
        pub fn handle(&self) -> TouchHandle {
            self.handle.clone()
        }

        /// Stops the worker (after the commands already queued) and its readers, without restoring touch.
        pub fn shutdown(mut self) {
            self.stop();
        }

        fn stop(&mut self) {
            if let Some(join) = self.join.take() {
                self.handle.send(TouchCommand::Shutdown);
                let _ = join.join();
            }
        }
    }

    impl Drop for TouchService {
        fn drop(&mut self) {
            self.stop();
        }
    }

    struct Worker {
        options: TouchServiceOptions,
        state: TouchBlockState,
        session: TouchBlockSession,
        /// Upper-cased interface path → reader.
        readers: HashMap<String, HiddenReader>,
        connected: Option<HashSet<Guid>>,
        messages: HashMap<String, String>,
        busy: bool,
        exit_pending: bool,
        exited: bool,
        shared: Arc<Mutex<TouchSnapshot>>,
        events: Sender<TouchEvent>,
    }

    fn path_key(path: &str) -> String {
        path.to_uppercase()
    }

    impl Worker {
        fn run(mut self, rx: Receiver<TouchCommand>) {
            for command in rx.iter() {
                match command {
                    TouchCommand::ConnectionChanged { connected } => self.connection_changed(connected),
                    TouchCommand::Block {
                        device_key,
                        device_name,
                        container,
                        collections,
                    } => self.block(device_key, device_name, container, collections),
                    TouchCommand::Allow { device_key } => self.allow(&device_key),
                    TouchCommand::SetReadWhileBlocked(read) => self.set_read_while_blocked(read),
                    TouchCommand::RestoreForExit { session_ending, reply } => {
                        let restored = self.restore_for_exit(session_ending);
                        let _ = reply.send(restored);
                    }
                    TouchCommand::Resume => self.resume(),
                    TouchCommand::Flush(reply) => {
                        let _ = reply.send(());
                    }
                    TouchCommand::Shutdown => break,
                }
            }
            // Stop the readers before leaving (each removes its direct device).
            self.readers.clear();
        }

        // ---------------------------------------------------------------- state helpers

        fn is_connected(&self, container: Guid) -> bool {
            self.connected.as_ref().is_some_and(|c| c.contains(&container))
        }

        /// C# `ConnectedTouchPreferences`.
        fn connected_prefs(&self) -> Vec<BlockedCollection> {
            self.state
                .collections
                .iter()
                .filter(|e| e.container_id.is_some_and(|c| self.is_connected(c)))
                .cloned()
                .collect()
        }

        fn save(&self) -> io::Result<()> {
            self.options.store.save_touch_block(&self.state)
        }

        fn notify(&self, event: TouchEvent) {
            if self.events.send(event).is_ok()
                && let Some(w) = &self.options.waker
            {
                w();
            }
        }

        fn status(&self, text: &str) {
            self.notify(TouchEvent::Status(text.to_owned()));
        }

        /// Rebuilds the shared snapshot (reader statuses read under the snapshot lock, see `reader_callback`).
        fn publish(&mut self) {
            {
                let mut snapshot = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
                *snapshot = TouchSnapshot {
                    hidhide_installed: (self.options.hidhide_installed)(),
                    busy: self.busy,
                    exit_pending: self.exit_pending,
                    exited: self.exited,
                    read_while_blocked: self.state.read_while_blocked,
                    collections: self
                        .state
                        .collections
                        .iter()
                        .map(|entry| CollectionStatus {
                            applied: self.session.is_applied(entry),
                            reader_status: self.readers.get(&path_key(&entry.interface_path)).map(|r| r.status()),
                            entry: entry.clone(),
                        })
                        .collect(),
                    messages: self.messages.clone(),
                    connected: self.connected.clone().unwrap_or_default(),
                };
            }
            self.notify(TouchEvent::Changed);
        }

        fn set_message(&mut self, device_key: &str, message: Option<String>) {
            match message {
                Some(m) => self.messages.insert(device_key.to_owned(), m),
                None => self.messages.remove(device_key),
            };
        }

        fn reader_callback(&self) -> StatusCallback {
            let shared = self.shared.clone();
            let events = self.events.clone();
            let waker = self.options.waker.clone();
            Arc::new(move |status: ReaderStatus| {
                {
                    // The reader released its own lock before calling us: no lock-order inversion with `publish`.
                    let mut snapshot = shared.lock().unwrap_or_else(PoisonError::into_inner);
                    for c in snapshot
                        .collections
                        .iter_mut()
                        .filter(|c| c.entry.interface_path.eq_ignore_ascii_case(&status.path))
                    {
                        c.reader_status = Some(status.status.clone());
                    }
                }
                if events.send(TouchEvent::Changed).is_ok()
                    && let Some(w) = &waker
                {
                    w();
                }
            })
        }

        /// C# `StartReader` (no-op if one already runs for the path).
        fn start_reader(&mut self, entry: &BlockedCollection) {
            let key = path_key(&entry.interface_path);
            if self.readers.contains_key(&key) {
                return;
            }
            match HiddenReader::start(
                &entry.interface_path,
                &entry.device_name,
                entry.container_id,
                self.options.sink.clone(),
                self.reader_callback(),
            ) {
                Ok(reader) => {
                    self.readers.insert(key, reader);
                }
                Err(e) => tracing::warn!("could not start the reader of {}: {e}", entry.interface_path),
            }
        }

        fn stop_reader(&mut self, path: &str) {
            if let Some(reader) = self.readers.remove(&path_key(path)) {
                reader.stop();
            }
        }

        fn start_applied_readers(&mut self) {
            for entry in self.connected_prefs() {
                if self.session.is_applied(&entry) {
                    self.start_reader(&entry);
                }
            }
        }

        // ---------------------------------------------------------------- flows

        /// C# `TouchConnectionChanged`.
        fn connection_changed(&mut self, connected: HashSet<Guid>) {
            if self.connected.as_ref() == Some(&connected) {
                return;
            }
            self.connected = Some(connected);
            if self.exit_pending || self.exited {
                self.publish();
                return;
            }
            self.refresh();
        }

        fn refresh(&mut self) {
            let entries = self.connected_prefs();
            let paths: HashSet<String> = entries.iter().map(|e| path_key(&e.interface_path)).collect();
            let stale: Vec<String> = self.readers.keys().filter(|k| !paths.contains(*k)).cloned().collect();
            for key in stale {
                if let Some(reader) = self.readers.remove(&key) {
                    reader.stop();
                }
            }
            self.busy = true;
            self.publish();
            let keys: Vec<String> = entries.iter().map(|e| e.device_key.clone()).collect();
            if !self
                .session
                .apply(&mut self.state, self.options.driver.as_mut(), &entries)
            {
                for key in &keys {
                    self.set_message(key, Some(MSG_NOT_APPLIED.to_owned()));
                }
                self.status(MSG_NOT_APPLIED);
            } else {
                let saved = if entries.is_empty() { Ok(()) } else { self.save() };
                match saved {
                    Ok(()) => {
                        if !entries.is_empty() {
                            for key in &keys {
                                self.set_message(key, None);
                            }
                        }
                        if self.state.read_while_blocked {
                            self.start_applied_readers();
                        }
                    }
                    Err(e) => {
                        let message = msg_refresh_failed(&e);
                        for key in &keys {
                            self.set_message(key, Some(message.clone()));
                        }
                        self.status(&message);
                    }
                }
            }
            self.busy = false;
            self.publish();
        }

        /// C# `TouchBlock_Click` + `BlockTouchAsync`.
        fn block(&mut self, device_key: String, device_name: String, container: Guid, collections: Vec<String>) {
            if !(self.options.hidhide_installed)() || self.exit_pending || self.exited || !self.is_connected(container)
            {
                return;
            }
            if self.state.collections.iter().any(|c| c.device_key == device_key) {
                return; // already blocked: the UI offers Allow
            }
            self.set_message(&device_key, Some(MSG_WAITING_FOR_APPROVAL.to_owned()));
            self.busy = true;
            self.publish();
            let entries: Vec<BlockedCollection> = collections
                .iter()
                .map(|path| BlockedCollection {
                    device_key: device_key.clone(),
                    device_name: device_name.clone(),
                    interface_path: path.clone(),
                    instance_id: (self.options.resolve_instance_id)(path),
                    container_id: Some(container),
                })
                .collect();
            let message = self.block_entries(container, entries);
            self.set_message(&device_key, message);
            self.busy = false;
            self.publish();
        }

        fn block_entries(&mut self, container: Guid, entries: Vec<BlockedCollection>) -> Option<String> {
            if entries.is_empty() {
                return Some(MSG_NO_TOUCH_CHANNEL.to_owned());
            }
            if !self.is_connected(container) {
                return Some(MSG_DISCONNECTED.to_owned());
            }
            let mut all = self.connected_prefs();
            all.extend(entries.iter().cloned());
            if !self.session.apply(&mut self.state, self.options.driver.as_mut(), &all) {
                return Some(MSG_NOT_BLOCKED.to_owned());
            }
            self.state.collections.extend(entries.iter().cloned());
            if let Err(e) = self.save() {
                return Some(msg_change_failed(&e));
            }
            if self.state.read_while_blocked && self.is_connected(container) {
                for entry in &entries {
                    self.start_reader(entry);
                }
            }
            None
        }

        /// C# `TouchBlock_Click` + `AllowTouchAsync`.
        fn allow(&mut self, device_key: &str) {
            if !(self.options.hidhide_installed)() || self.exit_pending || self.exited {
                return;
            }
            let blocked: Vec<BlockedCollection> = self
                .state
                .collections
                .iter()
                .filter(|c| c.device_key == device_key)
                .cloned()
                .collect();
            let connected = blocked
                .iter()
                .any(|c| c.container_id.is_some_and(|g| self.is_connected(g)));
            if blocked.is_empty() || !connected {
                return;
            }
            self.set_message(device_key, Some(MSG_WAITING_FOR_APPROVAL.to_owned()));
            self.busy = true;
            self.publish();
            let message = self.allow_entries(&blocked);
            self.set_message(device_key, message);
            self.busy = false;
            self.publish();
        }

        fn allow_entries(&mut self, blocked: &[BlockedCollection]) -> Option<String> {
            let turn_cloak_off = self.state.cloak_enabled_by_app && self.state.collections.len() == blocked.len();
            let ids: Vec<String> = blocked.iter().map(|c| c.instance_id.clone()).collect();
            if !self.options.driver.unhide(&ids, turn_cloak_off) {
                return Some(MSG_STILL_BLOCKED.to_owned());
            }
            self.session.forget(blocked);
            for entry in blocked {
                self.stop_reader(&entry.interface_path);
                if let Some(i) = self.state.collections.iter().position(|c| c == entry) {
                    self.state.collections.remove(i);
                }
            }
            if turn_cloak_off {
                self.state.cloak_enabled_by_app = false;
            }
            if let Err(e) = self.save() {
                return Some(msg_change_failed(&e));
            }
            // The restarted collections come back through Raw Input.
            self.options.sink.enumerate_devices();
            None
        }

        /// C# `ReadTouch_Changed`.
        fn set_read_while_blocked(&mut self, read: bool) {
            if self.exit_pending || self.exited || read == self.state.read_while_blocked {
                return;
            }
            self.state.read_while_blocked = read;
            if let Err(e) = self.save() {
                self.status(&msg_change_failed(&e));
            }
            for entry in self.connected_prefs() {
                if !self.session.is_applied(&entry) {
                    continue;
                }
                if read {
                    self.start_reader(&entry);
                } else {
                    self.stop_reader(&entry.interface_path);
                }
            }
            self.publish();
        }

        /// C# `RestoreTouchOnExitAsync` (+ the `_quitting` / `_sessionEnding` flags).
        fn restore_for_exit(&mut self, session_ending: bool) -> bool {
            if self.exited {
                return true;
            }
            self.exit_pending = true;
            self.busy = true;
            self.publish();
            self.readers.clear(); // each reader stops and removes its direct device
            let entries = self.connected_prefs();
            let mut restored = self
                .session
                .restore(&mut self.state, self.options.driver.as_mut(), &entries);
            if restored
                && !self.state.collections.is_empty()
                && let Err(e) = self.save()
            {
                self.status(&msg_restore_failed(&e));
                restored = false;
            }
            if !restored && !session_ending && self.state.read_while_blocked {
                self.start_applied_readers();
            }
            self.exited = restored || session_ending;
            self.exit_pending = false;
            self.busy = false;
            self.publish();
            restored
        }

        fn resume(&mut self) {
            if !self.exited {
                return;
            }
            self.exited = false;
            self.refresh();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bt(name: &str, connected: bool) -> BluetoothDevice {
        BluetoothDevice {
            container_id: Guid(7),
            name: name.into(),
            is_connected: connected,
            ..Default::default()
        }
    }

    fn collection(key: &str, path: &str, applied: bool, reader: Option<&str>) -> CollectionStatus {
        CollectionStatus {
            entry: BlockedCollection {
                device_key: key.into(),
                device_name: "Ring".into(),
                interface_path: path.into(),
                instance_id: format!("ID-{path}"),
                container_id: Some(Guid(7)),
            },
            applied,
            reader_status: reader.map(str::to_owned),
        }
    }

    #[test]
    fn panel_strings_follow_update_touch_panel() {
        let ring = bt("Ring", true);
        let key = ring.device_key();
        let mut s = TouchSnapshot {
            hidhide_installed: true,
            read_while_blocked: true,
            ..Default::default()
        };
        // No touch at all → no panel.
        assert_eq!(s.panel(&ring, 0), None);

        // Not blocked.
        let p = s.panel(&ring, 1).unwrap();
        assert_eq!(p.title, "Touch input from Ring");
        assert_eq!(p.status, STATUS_NOT_BLOCKED);
        assert_eq!(
            (p.action, p.action.label()),
            (TouchAction::Block, "Block touch from Windows")
        );
        assert!(p.action_enabled && !p.read_switch_visible && p.read_switch_enabled);

        // Blocked and applied, reading: distinct reader statuses joined with a space.
        s.collections = vec![
            collection(
                &key,
                "p1",
                true,
                Some("Reading touch directly — Windows doesn't see it"),
            ),
            collection(
                &key,
                "p2",
                true,
                Some("Reading touch directly — Windows doesn't see it"),
            ),
            collection("bt:other", "p3", true, Some("other")),
        ];
        let p = s.panel(&ring, 0).unwrap();
        assert_eq!(
            p.status,
            "Blocked while this app runs. Touch is restored on Quit. Reading touch directly — Windows doesn't see it"
        );
        assert_eq!((p.action, p.action.label()), (TouchAction::Allow, "Allow touch again"));
        assert!(p.read_switch_visible && p.read_switch_checked);

        // Not reading.
        s.read_while_blocked = false;
        assert_eq!(
            s.panel(&ring, 0).unwrap().status,
            "Blocked while this app runs. Touch is restored on Quit. The app isn't reading touch, so touch mappings are paused."
        );
        assert!(!s.panel(&ring, 0).unwrap().read_switch_checked);

        // Not all applied.
        s.collections[1].applied = false;
        assert_eq!(s.panel(&ring, 0).unwrap().status, STATUS_SAVED_NOT_APPLIED);

        // Disconnected: saved; button disabled.
        let off = bt("Ring", false);
        let p = s.panel(&off, 0).unwrap();
        assert_eq!(p.status, STATUS_SAVED_DISCONNECTED);
        assert!(!p.action_enabled && p.read_switch_enabled);

        // Message first, then status.
        s.messages.insert(key.clone(), MSG_WAITING_FOR_APPROVAL.into());
        s.busy = true;
        let p = s.panel(&ring, 0).unwrap();
        assert_eq!(
            p.status,
            format!("{MSG_WAITING_FOR_APPROVAL}\n{STATUS_SAVED_NOT_APPLIED}")
        );
        assert!(p.busy && !p.action_enabled && !p.read_switch_enabled);

        // No HidHide: Get HidHide, enabled even when disconnected.
        let s = TouchSnapshot {
            hidhide_installed: false,
            ..Default::default()
        };
        let p = s.panel(&off, 2).unwrap();
        assert_eq!(p.status, STATUS_NEEDS_HIDHIDE);
        assert_eq!((p.action, p.action.label()), (TouchAction::GetHidHide, "Get HidHide"));
        assert!(p.action_enabled);

        // Exit pending disables everything.
        let s = TouchSnapshot {
            hidhide_installed: true,
            exit_pending: true,
            ..Default::default()
        };
        let p = s.panel(&ring, 1).unwrap();
        assert!(!p.action_enabled && !p.read_switch_enabled);
    }

    #[test]
    fn snapshot_helpers() {
        let s = TouchSnapshot {
            collections: vec![
                collection("k", r"\\?\HID#A", true, Some("x")),
                collection("k", r"\\?\HID#B", false, None),
            ],
            ..Default::default()
        };
        assert_eq!(s.hidden_paths(), [r"\\?\HID#A"]);
        assert!(s.is_read_directly(r"\\?\hid#a") && !s.is_read_directly(r"\\?\HID#B"));
        assert_eq!(s.blocked_for("k").len(), 2);
        assert!(
            is_touch_kind("Touch Screen") && is_touch_kind("Touch Screen (digitizer)") && !is_touch_kind("Touch Pad")
        );
        let devices = [
            bt("a", true),
            BluetoothDevice {
                container_id: Guid(8),
                ..bt("b", false)
            },
        ];
        assert_eq!(connected_containers(&devices), HashSet::from([Guid(7)]));
        assert_eq!(msg_restore_failed(&"disk full"), "Could not restore touch: disk full");
        assert_eq!(msg_change_failed(&"x"), "Could not change touch blocking: x");
        assert_eq!(msg_refresh_failed(&"x"), "Could not refresh touch blocking: x");
    }

    #[cfg(windows)]
    mod service {
        use std::path::PathBuf;
        use std::sync::{Arc, Mutex};
        use std::time::Duration;

        use idi_core::store::Store;
        use idi_core::touch::{TouchBlockState, TouchDriver};

        use super::super::*;
        use crate::hid::PreparsedData;
        use crate::hidden_reader::{DirectSink, STATUS_STARTING, STATUS_WAITING};

        const T: Duration = Duration::from_secs(10);
        const RING: Guid = Guid(0x1111);
        const BAND: Guid = Guid(0x2222);

        #[derive(Debug, Clone, PartialEq)]
        struct Call {
            op: &'static str,
            ids: Vec<String>,
            cloak: bool,
        }

        #[derive(Default)]
        struct FakeState {
            calls: Vec<Call>,
            fail: bool,
            cloak: bool,
        }

        #[derive(Clone, Default)]
        struct FakeDriver(Arc<Mutex<FakeState>>);

        impl FakeDriver {
            fn calls(&self) -> Vec<Call> {
                self.0.lock().unwrap().calls.clone()
            }
            fn set_fail(&self, fail: bool) {
                self.0.lock().unwrap().fail = fail;
            }
            fn cloak(&self) -> bool {
                self.0.lock().unwrap().cloak
            }
            fn change(&mut self, op: &'static str, ids: &[String], cloak: bool) -> bool {
                let mut s = self.0.lock().unwrap();
                s.calls.push(Call {
                    op,
                    ids: ids.to_vec(),
                    cloak,
                });
                if !s.fail && cloak {
                    s.cloak = op == "hide";
                }
                !s.fail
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
                Some(self.0.lock().unwrap().cloak)
            }
        }

        #[derive(Default)]
        struct Sink {
            removed: Mutex<Vec<String>>,
            enumerations: Mutex<u32>,
        }

        impl DirectSink for Sink {
            fn add(&self, _: &str, _: &str, _: Option<Guid>, _: PreparsedData) -> bool {
                true
            }
            fn report(&self, _: &str, _: Vec<u8>) {}
            fn remove(&self, path: &str) {
                self.removed.lock().unwrap().push(path.to_owned());
            }
            fn enumerate_devices(&self) {
                *self.enumerations.lock().unwrap() += 1;
            }
        }

        struct TempDir(PathBuf);
        impl Drop for TempDir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        struct Fixture {
            service: TouchService,
            events: crossbeam_channel::Receiver<TouchEvent>,
            driver: FakeDriver,
            sink: Arc<Sink>,
            store: Store,
            _dir: TempDir,
        }

        fn path(n: u32) -> String {
            format!(r"\\?\HID#VID_0000&PID_0000&COL0{n}#0&fake&0&000{n}#{{4d1e55b2-f16f-11cf-88cb-001111000030}}")
        }

        fn fixture(initial: Option<TouchBlockState>) -> Fixture {
            let dir = std::env::temp_dir().join(format!("idi-touch-test-{}", Guid::new_v4()));
            let store = Store::new(&dir);
            if let Some(state) = initial {
                store.save_touch_block(&state).unwrap();
            }
            let driver = FakeDriver::default();
            let sink = Arc::new(Sink::default());
            let (service, events) = TouchService::spawn(TouchServiceOptions {
                store: store.clone(),
                driver: Box::new(driver.clone()),
                hidhide_installed: Box::new(|| true),
                resolve_instance_id: Box::new(|p: &str| format!("ID-{p}")),
                sink: sink.clone(),
                waker: None,
            })
            .unwrap();
            Fixture {
                service,
                events,
                driver,
                sink,
                store,
                _dir: TempDir(dir),
            }
        }

        impl Fixture {
            fn connect(&self, containers: &[Guid]) {
                self.service.send(TouchCommand::ConnectionChanged {
                    connected: containers.iter().copied().collect(),
                });
                assert!(self.service.flush(T));
            }
            fn block(&self, container: Guid, name: &str, paths: &[String]) {
                self.service.send(TouchCommand::Block {
                    device_key: idi_core::mapping::device_key_bt(container),
                    device_name: name.into(),
                    container,
                    collections: paths.to_vec(),
                });
                assert!(self.service.flush(T));
            }
            fn allow(&self, container: Guid) {
                self.service.allow(&idi_core::mapping::device_key_bt(container));
                assert!(self.service.flush(T));
            }
            fn snap(&self) -> TouchSnapshot {
                self.service.snapshot()
            }
            fn statuses(&self) -> Vec<String> {
                self.events
                    .try_iter()
                    .filter_map(|e| match e {
                        TouchEvent::Status(s) => Some(s),
                        _ => None,
                    })
                    .collect()
            }
        }

        fn wait_reader_status(f: &Fixture, expected: &str) {
            let deadline = std::time::Instant::now() + T;
            while std::time::Instant::now() < deadline {
                if f.snap()
                    .collections
                    .iter()
                    .all(|c| c.reader_status.as_deref() == Some(expected))
                {
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            panic!("reader status never became {expected}: {:?}", f.snap().collections);
        }

        #[test]
        fn block_then_allow_last_device_releases_cloak() {
            let f = fixture(None);
            f.connect(&[RING]);
            assert!(f.driver.calls().is_empty());
            f.block(RING, "Ring", &[path(1)]);
            let calls = f.driver.calls();
            assert_eq!(calls.len(), 1);
            assert_eq!((calls[0].op, calls[0].cloak), ("hide", true));
            let s = f.snap();
            assert_eq!(s.collections.len(), 1);
            assert!(s.collections[0].applied && !s.busy);
            assert_eq!(s.collections[0].entry.device_name, "Ring");
            assert_eq!(s.collections[0].entry.container_id, Some(RING));
            assert!(matches!(
                s.collections[0].reader_status.as_deref(),
                Some(STATUS_STARTING | STATUS_WAITING)
            ));
            assert!(s.messages.is_empty());
            let saved = f.store.load_touch_block();
            assert!(saved.cloak_enabled_by_app && saved.collections.len() == 1);
            wait_reader_status(&f, STATUS_WAITING);

            f.allow(RING);
            let last = f.driver.calls().last().cloned().unwrap();
            assert_eq!((last.op, last.cloak), ("unhide", true));
            assert!(!f.driver.cloak());
            let s = f.snap();
            assert!(s.collections.is_empty() && s.messages.is_empty());
            assert_eq!(*f.sink.removed.lock().unwrap(), [path(1)]);
            assert_eq!(*f.sink.enumerations.lock().unwrap(), 1);
            let saved = f.store.load_touch_block();
            assert!(!saved.cloak_enabled_by_app && saved.collections.is_empty());
        }

        #[test]
        fn allow_keeps_cloak_while_other_devices_are_blocked_or_cloak_was_not_ours() {
            let f = fixture(None);
            f.connect(&[RING, BAND]);
            f.block(RING, "Ring", &[path(1)]);
            f.block(BAND, "Band", &[path(2)]);
            let calls = f.driver.calls();
            // The second block keeps the first applied and doesn't touch the (now on) cloak.
            assert_eq!(calls.len(), 2);
            assert!(calls[0].cloak && !calls[1].cloak);
            f.allow(RING);
            let last = f.driver.calls().last().cloned().unwrap();
            assert_eq!((last.op, last.cloak), ("unhide", false));
            assert!(f.driver.cloak() && f.store.load_touch_block().cloak_enabled_by_app);
            f.allow(BAND);
            let last = f.driver.calls().last().cloned().unwrap();
            assert_eq!((last.op, last.cloak), ("unhide", true));

            // Cloak already on (another app): never turned off by us.
            let f = fixture(None);
            f.driver.0.lock().unwrap().cloak = true;
            f.connect(&[RING]);
            f.block(RING, "Ring", &[path(1)]);
            assert!(!f.driver.calls()[0].cloak);
            f.allow(RING);
            assert!(!f.driver.calls()[1].cloak && f.driver.cloak());
        }

        #[test]
        fn declined_block_and_allow_report_messages() {
            let f = fixture(None);
            f.connect(&[RING]);
            let key = idi_core::mapping::device_key_bt(RING);
            f.block(RING, "Ring", &[]);
            assert_eq!(f.snap().messages[&key], MSG_NO_TOUCH_CHANNEL);
            assert!(f.driver.calls().is_empty());
            f.driver.set_fail(true);
            f.block(RING, "Ring", &[path(1)]);
            let s = f.snap();
            assert_eq!(s.messages[&key], MSG_NOT_BLOCKED);
            assert!(s.collections.is_empty() && !s.busy);
            f.driver.set_fail(false);
            f.block(RING, "Ring", &[path(1)]);
            assert!(f.snap().messages.is_empty());
            f.driver.set_fail(true);
            f.allow(RING);
            let s = f.snap();
            assert_eq!(s.messages[&key], MSG_STILL_BLOCKED);
            assert_eq!(s.collections.len(), 1);
            assert!(s.collections[0].applied);
            // Disconnected devices can't be blocked or allowed.
            f.driver.set_fail(false);
            let count = f.driver.calls().len();
            f.block(BAND, "Band", &[path(2)]);
            f.allow(BAND);
            assert_eq!(f.driver.calls().len(), count);
        }

        #[test]
        fn reconnect_reapplies_saved_preference() {
            let f = fixture(None);
            f.connect(&[RING]);
            f.block(RING, "Ring", &[path(1)]);
            let count = f.driver.calls().len();
            // Same set again: nothing happens.
            f.connect(&[RING]);
            assert_eq!(f.driver.calls().len(), count);
            // Disconnect: reader stopped, session forgets, no driver call.
            f.connect(&[]);
            let s = f.snap();
            assert_eq!(f.driver.calls().len(), count);
            assert!(!s.collections[0].applied && s.collections[0].reader_status.is_none());
            assert_eq!(*f.sink.removed.lock().unwrap(), [path(1)]);
            assert_eq!(
                s.panel(
                    &BluetoothDevice {
                        container_id: RING,
                        ..Default::default()
                    },
                    0
                )
                .unwrap()
                .status,
                STATUS_SAVED_DISCONNECTED
            );
            // Reconnect: hidden again, reader restarted.
            f.connect(&[RING]);
            assert_eq!(f.driver.calls().len(), count + 1);
            assert_eq!(f.driver.calls().last().unwrap().op, "hide");
            let s = f.snap();
            assert!(s.collections[0].applied && s.collections[0].reader_status.is_some());
        }

        #[test]
        fn startup_applies_saved_preferences_and_reports_failures() {
            let entry = BlockedCollection {
                device_key: idi_core::mapping::device_key_bt(RING),
                device_name: "Ring".into(),
                interface_path: path(1),
                instance_id: "HID\\RING&COL02\\1".into(),
                container_id: Some(RING),
            };
            let state = TouchBlockState {
                collections: vec![entry.clone()],
                ..Default::default()
            };
            let f = fixture(Some(state.clone()));
            f.driver.set_fail(true);
            f.connect(&[RING]);
            assert_eq!(f.snap().messages[&entry.device_key], MSG_NOT_APPLIED);
            assert_eq!(f.statuses(), [MSG_NOT_APPLIED]);
            // Retry on the next connection change.
            f.driver.set_fail(false);
            f.connect(&[]);
            f.connect(&[RING]);
            let calls = f.driver.calls();
            assert_eq!(calls.last().unwrap().ids, ["HID\\RING&COL02\\1"]);
            assert!(f.snap().messages.is_empty() && f.snap().collections[0].applied);
        }

        #[test]
        fn restore_for_exit_success_keeps_preferences_and_ignores_later_changes() {
            let f = fixture(None);
            f.connect(&[RING]);
            f.block(RING, "Ring", &[path(1)]);
            assert!(f.service.restore_for_exit(false, T));
            let last = f.driver.calls().last().cloned().unwrap();
            assert_eq!((last.op, last.cloak), ("unhide", true));
            let s = f.snap();
            assert!(s.exited && !s.exit_pending && !s.collections[0].applied);
            assert!(s.collections[0].reader_status.is_none());
            let saved = f.store.load_touch_block();
            assert_eq!(saved.collections.len(), 1);
            assert!(!saved.cloak_enabled_by_app);
            // After the restore, reconnections no longer hide anything; a second restore is a no-op.
            let count = f.driver.calls().len();
            f.connect(&[]);
            f.connect(&[RING]);
            assert!(f.service.restore_for_exit(false, T));
            assert_eq!(f.driver.calls().len(), count);
            // Resume (cancelled session end) reapplies.
            f.service.send(TouchCommand::Resume);
            assert!(f.service.flush(T));
            assert_eq!(f.driver.calls().len(), count + 1);
            assert!(f.snap().collections[0].applied && !f.snap().exited);
        }

        #[test]
        fn restore_for_exit_failure_keeps_the_app_running() {
            let f = fixture(None);
            f.connect(&[RING]);
            f.block(RING, "Ring", &[path(1)]);
            f.driver.set_fail(true);
            assert!(!f.service.restore_for_exit(false, T));
            let s = f.snap();
            assert!(!s.exited && !s.exit_pending && s.collections[0].applied);
            // Readers restarted for the still-hidden collection.
            assert!(s.collections[0].reader_status.is_some());
            assert!(f.store.load_touch_block().cloak_enabled_by_app);
            // Retry succeeds.
            f.driver.set_fail(false);
            assert!(f.service.restore_for_exit(false, T));
            assert!(f.snap().exited);

            // Failure while the session ends: no reader restart, changes ignored afterwards.
            let f = fixture(None);
            f.connect(&[RING]);
            f.block(RING, "Ring", &[path(1)]);
            f.driver.set_fail(true);
            assert!(!f.service.restore_for_exit(true, T));
            let s = f.snap();
            assert!(s.exited && s.collections[0].reader_status.is_none());
        }

        #[test]
        fn read_while_blocked_toggle_starts_and_stops_readers() {
            let f = fixture(None);
            f.connect(&[RING]);
            f.block(RING, "Ring", &[path(1), path(2)]);
            assert!(f.snap().collections.iter().all(|c| c.reader_status.is_some()));
            f.service.set_read_while_blocked(false);
            assert!(f.service.flush(T));
            let s = f.snap();
            assert!(!s.read_while_blocked && s.collections.iter().all(|c| c.reader_status.is_none()));
            assert!(!f.store.load_touch_block().read_while_blocked);
            assert_eq!(f.sink.removed.lock().unwrap().len(), 2);
            // Reconnect while not reading: hidden, but no reader.
            f.connect(&[]);
            f.connect(&[RING]);
            assert!(
                f.snap()
                    .collections
                    .iter()
                    .all(|c| c.applied && c.reader_status.is_none())
            );
            f.service.set_read_while_blocked(true);
            assert!(f.service.flush(T));
            assert!(f.snap().collections.iter().all(|c| c.reader_status.is_some()));
            assert!(f.store.load_touch_block().read_while_blocked);
            wait_reader_status(&f, STATUS_WAITING);
            // Blocking without reading starts no reader.
            f.service.set_read_while_blocked(false);
            f.connect(&[RING, BAND]);
            f.block(BAND, "Band", &[path(3)]);
            let band = f
                .snap()
                .collections
                .into_iter()
                .find(|c| c.entry.container_id == Some(BAND))
                .unwrap();
            assert!(band.applied && band.reader_status.is_none());
        }

        #[test]
        fn shutdown_does_not_restore() {
            let f = fixture(None);
            f.connect(&[RING]);
            f.block(RING, "Ring", &[path(1)]);
            let Fixture {
                service, driver, sink, ..
            } = f;
            service.shutdown();
            assert_eq!(driver.calls().len(), 1);
            assert_eq!(*sink.removed.lock().unwrap(), [path(1)]);
        }
    }
}
