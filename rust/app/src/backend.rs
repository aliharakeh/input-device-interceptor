//! Everything that runs off the UI thread, wired to the UI through channels and one coalescing
//! waker: the input thread (Raw Input, keyboard hook, mappings), the Bluetooth watcher, the
//! touch service (HidHide, hidden readers), the session-end watcher and a lookup worker.
//!
//! Wakers never call `AppHandle::wake` directly: at 1 kHz a mouse would wake the UI 1000 times a
//! second. They drop a token into a one-slot channel; a pump thread turns tokens into wakes at
//! most every [`MIN_WAKE_INTERVAL`] and never loses the last one of a burst. `poll` drains the
//! channels in batches.

use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, bounded, unbounded};
use idi_core::mapping::MappingRule;
use idi_core::model::{DeviceId, Guid};
use idi_core::store::Store;
use idi_platform::audio::{AudioCommand, AudioMsg, AudioService};
use idi_platform::bluetooth::{self, BluetoothMsg, BluetoothWatcher};
use idi_platform::input_thread::{InputCommand, InputCommands, InputMsg, InputThread, InputThreadOptions};
use idi_platform::session_end::{DEFAULT_RESTORE_TIMEOUT, SessionEndWatcher};
use idi_platform::touch_service::{TouchEvent, TouchHandle, TouchService, TouchServiceOptions};
use rune::AppHandle;

use crate::state::State;

/// The UI is woken at most this often by backend traffic (about one wake per display frame).
pub const MIN_WAKE_INTERVAL: Duration = Duration::from_millis(16);
/// Messages drained per channel per poll; more rows ask for another poll.
pub const BATCH: usize = 2048;

/// Cloneable "something arrived" signal: cheap, non-blocking, coalescing.
#[derive(Clone)]
pub struct Wake(Sender<()>);

impl Wake {
    pub fn signal(&self) {
        let _ = self.0.try_send(());
    }
}

/// Starts the pump thread: one `AppHandle::wake` per token, at most every [`MIN_WAKE_INTERVAL`].
pub fn spawn_wake_pump(handle: AppHandle<State>) -> (Wake, JoinHandle<()>) {
    let (tx, rx) = bounded::<()>(1);
    let join = std::thread::Builder::new()
        .name("wake-pump".into())
        .spawn(move || {
            while rx.recv().is_ok() {
                handle.wake();
                std::thread::sleep(MIN_WAKE_INTERVAL);
            }
        })
        .expect("spawn the wake pump");
    (Wake(tx), join)
}

/// What one poll takes from the channels.
#[derive(Default)]
pub struct Drained {
    pub input: Vec<InputMsg>,
    pub bluetooth: Vec<BluetoothMsg>,
    pub touch: Vec<TouchEvent>,
    pub audio: Vec<AudioMsg>,
    /// A channel still had messages after the batch limit.
    pub more: bool,
}

pub struct Backend {
    input: Option<InputThread>,
    input_rx: Receiver<InputMsg>,
    bluetooth: Option<BluetoothWatcher>,
    bluetooth_rx: Receiver<BluetoothMsg>,
    touch: Option<TouchService>,
    touch_rx: Receiver<TouchEvent>,
    audio: Option<AudioService>,
    audio_rx: Receiver<AudioMsg>,
    session: Option<SessionEndWatcher>,
    lookups: Option<Sender<(DeviceId, String)>>,
    lookup_worker: Option<JoinHandle<()>>,
    pump: Option<(Wake, JoinHandle<()>)>,
}

impl Backend {
    /// Starts every backend thread. A part that cannot start is logged and left out, so the UI still opens.
    pub fn start(
        handle: AppHandle<State>,
        store: Store,
        rules: Vec<MappingRule>,
        mappings_enabled: bool,
    ) -> anyhow::Result<Backend> {
        let (wake, pump) = spawn_wake_pump(handle.clone());

        let w = wake.clone();
        let (input, input_rx) = InputThread::spawn(InputThreadOptions {
            waker: Some(Box::new(move || w.signal())),
            keyboard_hook: true,
            rules,
            mappings_enabled,
            ..InputThreadOptions::default()
        })?;
        let commands = input.commands();

        let (bt_tx, bluetooth_rx) = unbounded();
        let w = wake.clone();
        let bluetooth = match BluetoothWatcher::start(bt_tx, Some(Box::new(move || w.signal()))) {
            Ok(b) => Some(b),
            Err(e) => {
                tracing::warn!("Bluetooth watcher unavailable: {e}");
                None
            }
        };

        let w = wake.clone();
        let (touch, touch_rx) = match TouchService::spawn(TouchServiceOptions::hidhide(
            store,
            Arc::new(commands.clone()),
            Some(Arc::new(move || w.signal())),
        )) {
            Ok((t, rx)) => (Some(t), rx),
            Err(e) => {
                tracing::warn!("touch service unavailable: {e}");
                (None, unbounded().1)
            }
        };

        // A shutdown or logoff restores touch first (the watcher runs the handler), then the app quits.
        let session = touch.as_ref().and_then(|t| {
            let h = handle.clone();
            match SessionEndWatcher::for_touch(
                t.handle(),
                DEFAULT_RESTORE_TIMEOUT,
                Box::new(move |ending| {
                    if ending {
                        h.update(|s: &mut State, tx| s.finish_quit(tx));
                    }
                }),
            ) {
                Ok(w) => Some(w),
                Err(e) => {
                    tracing::warn!("session-end watcher unavailable: {e}");
                    None
                }
            }
        });

        let (audio_tx, audio_rx) = unbounded();
        let w = wake.clone();
        let audio = match AudioService::spawn(audio_tx, Some(Box::new(move || w.signal()))) {
            Ok(a) => Some(a),
            Err(e) => {
                tracing::warn!("audio service unavailable: {e}");
                None
            }
        };

        let (lookups, jobs) = unbounded::<(DeviceId, String)>();
        let lookup_worker = std::thread::Builder::new()
            .name("container-lookup".into())
            .spawn(move || lookup_loop(jobs, commands))
            .ok();

        Ok(Backend {
            input: Some(input),
            input_rx,
            bluetooth,
            bluetooth_rx,
            touch,
            touch_rx,
            audio,
            audio_rx,
            session,
            lookups: Some(lookups),
            lookup_worker,
            pump: Some((wake, pump)),
        })
    }

    pub fn drain(&self) -> Drained {
        let mut d = Drained::default();
        d.input.extend(self.input_rx.try_iter().take(BATCH));
        d.bluetooth.extend(self.bluetooth_rx.try_iter().take(BATCH));
        d.touch.extend(self.touch_rx.try_iter().take(BATCH));
        d.audio.extend(self.audio_rx.try_iter().take(BATCH));
        d.more =
            d.input.len() == BATCH || d.bluetooth.len() == BATCH || d.touch.len() == BATCH || d.audio.len() == BATCH;
        d
    }

    pub fn set_rules(&self, rules: Vec<MappingRule>) {
        if let Some(i) = &self.input {
            i.send(InputCommand::SetRules(rules));
        }
    }

    pub fn set_mappings_enabled(&self, on: bool) {
        if let Some(i) = &self.input {
            i.send(InputCommand::SetMappingsEnabled(on));
        }
    }

    /// Asks the lookup worker to resolve these collections' containers (blocking WinRT calls, off the UI thread).
    pub fn lookup_containers(&self, devices: Vec<(DeviceId, String)>) {
        if let Some(tx) = &self.lookups {
            for d in devices {
                let _ = tx.send(d);
            }
        }
    }

    pub fn audio(&self, cmd: AudioCommand) {
        if let Some(a) = &self.audio {
            a.send(cmd);
        }
    }

    pub fn touch_handle(&self) -> Option<TouchHandle> {
        self.touch.as_ref().map(|t| t.handle())
    }

    /// Stops every thread: the session watcher, the touch service (without restoring: the caller did),
    /// the Bluetooth watcher, then the input thread, which unhooks the keyboard and replays held keys.
    pub fn shutdown(mut self) {
        self.stop();
    }

    fn stop(&mut self) {
        if let Some(s) = self.session.take() {
            s.stop();
        }
        if let Some(t) = self.touch.take() {
            t.shutdown();
        }
        if let Some(a) = self.audio.take() {
            a.shutdown();
        }
        if let Some(mut b) = self.bluetooth.take() {
            b.stop();
        }
        self.lookups = None;
        if let Some(w) = self.lookup_worker.take() {
            let _ = w.join();
        }
        if let Some(i) = self.input.take() {
            i.shutdown();
        }
        // Dropping the last token sender ends the pump.
        self.pump = None;
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Resolves each collection's PnP container once; the input thread then announces the change.
fn lookup_loop(jobs: Receiver<(DeviceId, String)>, commands: InputCommands) {
    let mut tried: std::collections::HashSet<(DeviceId, String)> = std::collections::HashSet::new();
    while let Ok(job) = jobs.recv() {
        if !tried.insert(job.clone()) {
            continue;
        }
        let container: Option<Guid> = bluetooth::container_id_for_interface(&job.1);
        if container.is_some() {
            commands.send(InputCommand::SetContainerId {
                device: job.0,
                container,
            });
        }
    }
}
