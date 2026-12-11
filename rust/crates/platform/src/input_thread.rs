//! The input thread: owns raw input, the decoder, the device registry, the low-level keyboard hook, the key
//! blocker and mapping execution.
//!
//! [`InputThread::spawn`] starts a dedicated thread with a message-only window (`HWND_MESSAGE`) that receives
//! `WM_INPUT` in the background (`RIDEV_INPUTSINK`) and device arrival/removal (`RIDEV_DEVNOTIFY`), and runs a
//! `GetMessage` loop. Results leave through a crossbeam channel of [`InputMsg`]; after each batch the optional
//! waker is called so a UI can wake up without polling. Commands ([`InputCommand`]) come in through a channel
//! plus a `PostMessage` to the window that wakes the loop.
//!
//! All handling happens in the window procedure, on a thread-local [`ThreadState`] borrowed for the duration of
//! one message. The low-level keyboard hook procedure uses the same `with_state` helper: hooks are called while
//! the thread waits in `GetMessage`, when no borrow is active (if one is, the key passes).
//!
//! Mappings: the thread runs the [`MappingEngine`] on every event with a trigger (except injected input),
//! performs the actions with `SendInput` ([`crate::send`]) and sends the event rewritten by
//! [`idi_core::mapping::apply_fired`] ("Pressed → Scroll down 3"). With the hook enabled
//! ([`InputThreadOptions::keyboard_hook`]), keys whose rule says "block Windows default" go through the core
//! [`idi_core::key_block::KeyBlocker`]: the hook holds candidates back, raw input decides (swallow or replay),
//! and a 30 ms timer replays keys whose raw input never came. The rules live in a [`Mappings`] snapshot
//! (`arc-swap`): read lock-free by the hook and the thread, replaced by the UI with
//! [`InputCommand::SetRules`] / [`InputCommand::SetMappingsEnabled`] or directly through
//! [`InputThread::mappings`]. The thread never writes the rules to disk.

use std::sync::Arc;

use arc_swap::ArcSwap;
use idi_core::mapping::{MappingEngine, MappingRule};
use idi_core::model::{DeviceId, Guid, InputEvent};

use crate::raw_input::DeviceEntry;

#[cfg(windows)]
pub use imp::*;

/// Called after messages were sent, from the input thread (keep it cheap and non-blocking).
pub type Waker = Box<dyn Fn() + Send>;

/// The shared, lock-free snapshot of the mapping rules and master switch. Cloning shares the same snapshot.
#[derive(Clone)]
pub struct Mappings(Arc<ArcSwap<MappingEngine>>);

impl std::fmt::Debug for Mappings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let e = self.0.load();
        f.debug_struct("Mappings")
            .field("rules", &e.rules().len())
            .field("enabled", &e.enabled())
            .finish()
    }
}

impl Mappings {
    pub fn new(rules: Vec<MappingRule>, enabled: bool) -> Mappings {
        let mut engine = MappingEngine::new(rules);
        engine.set_enabled(enabled);
        Mappings(Arc::new(ArcSwap::from_pointee(engine)))
    }

    /// The current engine (cheap; lock-free).
    pub fn load(&self) -> Arc<MappingEngine> {
        self.0.load_full()
    }

    /// Replaces the rules, keeping the master switch.
    pub fn set_rules(&self, rules: Vec<MappingRule>) {
        self.0.rcu(|current| {
            let mut engine = MappingEngine::clone(current);
            engine.set_rules(rules.clone());
            engine
        });
    }

    /// Sets the master switch ("Mappings" on/off), keeping the rules.
    pub fn set_enabled(&self, enabled: bool) {
        self.0.rcu(|current| {
            let mut engine = MappingEngine::clone(current);
            engine.set_enabled(enabled);
            engine
        });
    }

    pub fn enabled(&self) -> bool {
        self.0.load().enabled()
    }

    /// A copy of the current rules.
    pub fn rules(&self) -> Vec<MappingRule> {
        self.0.load().rules().to_vec()
    }
}

impl Default for Mappings {
    fn default() -> Self {
        Mappings::new(Vec::new(), true)
    }
}

/// What the input thread reports.
#[derive(Debug)]
#[non_exhaustive]
pub enum InputMsg {
    /// Subscriptions Windows refused, as `"{label} ({error})"`. Sent once at start, only if any.
    SubscriptionsRefused(Vec<String>),
    /// Every known device (Raw Input and direct, not the injected pseudo-device), sorted by
    /// [`crate::raw_input::display_order`]. Sent at start and for each [`InputCommand::EnumerateDevices`].
    /// The UI should filter with [`crate::raw_input::is_listed`].
    Devices(Vec<DeviceEntry>),
    /// A device seen for the first time (arrival notification, first input from an unknown handle, or a new
    /// direct collection).
    DeviceArrived(DeviceEntry),
    /// A device that went away (removal notification, gone at re-enumeration, or a direct collection removed).
    DeviceRemoved(DeviceEntry),
    /// A device's info changed (e.g. its container id was set).
    DeviceChanged(DeviceEntry),
    /// One decoded input. `event.device` refers to a device from the messages above
    /// ([`DeviceId::INJECTED`] = input without a device handle). When mapping rules fired, their actions were
    /// already performed and the event is rewritten (`Pressed → Scroll down 3`, "Mapped to …" behavior,
    /// `is_applied`).
    Event(InputEvent),
    /// The low-level keyboard hook could not be installed (sent once at start): mappings still run, but
    /// "block Windows default" for keys does nothing.
    HookFailed(String),
}

/// What the input thread can be asked to do.
#[non_exhaustive]
pub enum InputCommand {
    /// Re-enumerate Raw Input devices: creates missing ones, drops vanished ones, replies with
    /// [`InputMsg::Devices`].
    EnumerateDevices,
    /// Sets the PnP container of a device (resolved by the app through WinRT); replies with
    /// [`InputMsg::DeviceChanged`]. Mapping scopes (`bt:{container}`) depend on it.
    SetContainerId { device: DeviceId, container: Option<Guid> },
    /// Starts decoding a collection read directly (hidden from Windows). Raw input for the same path is ignored
    /// from now on. Replies with [`InputMsg::DeviceArrived`] (a direct id, see
    /// [`crate::raw_input::is_direct_id`]); an existing entry for the same path is replaced.
    #[cfg(windows)]
    AddDirectDevice {
        path: String,
        name: String,
        container: Option<Guid>,
        preparsed: crate::hid::PreparsedData,
    },
    /// Stops decoding a direct collection (case-insensitive path); replies with [`InputMsg::DeviceRemoved`].
    RemoveDirectDevice { path: String },
    /// One input report read directly from a collection added with `AddDirectDevice`.
    DirectReport { path: String, bytes: Vec<u8> },
    /// Replaces the mapping rules (same as [`Mappings::set_rules`] on [`InputThread::mappings`]). The UI keeps
    /// persisting them; the thread never writes files.
    SetRules(Vec<MappingRule>),
    /// The "Mappings" master switch (same as [`Mappings::set_enabled`]).
    SetMappingsEnabled(bool),
    /// Stops the thread (unhooks, replays keys still held back, unregisters raw input, destroys the window).
    Shutdown,
}

impl std::fmt::Debug for InputCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            InputCommand::EnumerateDevices => f.write_str("EnumerateDevices"),
            InputCommand::SetContainerId { device, container } => f
                .debug_struct("SetContainerId")
                .field("device", device)
                .field("container", container)
                .finish(),
            #[cfg(windows)]
            InputCommand::AddDirectDevice { path, name, .. } => f
                .debug_struct("AddDirectDevice")
                .field("path", path)
                .field("name", name)
                .finish_non_exhaustive(),
            InputCommand::RemoveDirectDevice { path } => {
                f.debug_struct("RemoveDirectDevice").field("path", path).finish()
            }
            InputCommand::DirectReport { path, bytes } => f
                .debug_struct("DirectReport")
                .field("path", path)
                .field("len", &bytes.len())
                .finish(),
            InputCommand::SetRules(rules) => f.debug_tuple("SetRules").field(&rules.len()).finish(),
            InputCommand::SetMappingsEnabled(on) => f.debug_tuple("SetMappingsEnabled").field(on).finish(),
            InputCommand::Shutdown => f.write_str("Shutdown"),
        }
    }
}

/// The kind of window that receives raw input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowKind {
    /// A message-only window (`HWND_MESSAGE`): the default. `RIDEV_INPUTSINK` delivers background input to it
    /// (verified on Windows 11, see `docs/rust-rewrite-progress.md`).
    MessageOnly,
    /// A hidden top-level tool window (never shown); used if a message-only window can't be created.
    HiddenToolWindow,
}

/// Options for [`InputThread::spawn`].
pub struct InputThreadOptions {
    /// Called after each batch of messages.
    pub waker: Option<Waker>,
    /// Force the hidden top-level window instead of a message-only window.
    pub force_top_level_window: bool,
    /// Install the low-level keyboard hook (needed to block keys). Default false, so diagnostics such as the
    /// dump example run without touching the keyboard.
    pub keyboard_hook: bool,
    /// Initial mapping rules.
    pub rules: Vec<MappingRule>,
    /// Initial state of the "Mappings" master switch (default true).
    pub mappings_enabled: bool,
}

impl Default for InputThreadOptions {
    fn default() -> Self {
        InputThreadOptions {
            waker: None,
            force_top_level_window: false,
            keyboard_hook: false,
            rules: Vec::new(),
            mappings_enabled: true,
        }
    }
}

#[cfg(windows)]
mod imp {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::io;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::mpsc;
    use std::thread::JoinHandle;
    use std::time::Instant;

    use crossbeam_channel::{Receiver, Sender, TryRecvError, unbounded};
    use idi_core::decode::{DecodeOutput, Decoder};
    use idi_core::key_block::{EXPIRE_INTERVAL_MS, HookDecision, HookKey, KeyBlocker};
    use idi_core::mapping::apply_fired;
    use idi_core::model::{DeviceId, DeviceInfo, Guid};
    use windows::Win32::Foundation::{HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GIDC_ARRIVAL, GIDC_REMOVAL, GetMessageW,
        HWND_MESSAGE, KillTimer, MSG, PostMessageW, PostQuitMessage, RegisterClassExW, SetTimer, WINDOW_EX_STYLE,
        WM_APP, WM_INPUT, WM_INPUT_DEVICE_CHANGE, WM_TIMER, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_OVERLAPPED, WS_POPUP,
    };
    use windows::core::{PCWSTR, w};

    use super::{InputCommand, InputMsg, InputThreadOptions, Mappings, Waker, WindowKind};
    use crate::hid::PreparsedData;
    use crate::hook::KeyboardHook;
    use crate::raw_input::{
        self, DeviceEntry, LocalClock, RawInputData, RawInputReader, create_device, device_handle, device_id,
        device_list, direct_device_id, display_order, is_direct_id,
    };
    use crate::send;

    /// Posted to the window when commands are waiting in the channel.
    pub const WM_IDI_COMMAND: u32 = WM_APP + 1;

    const CLASS_NAME: PCWSTR = w!("InputDeviceInterceptor.InputThread");

    /// `WM_TIMER` id of the key blocker's expiry timer (runs only while keys are held back or noted).
    const TIMER_EXPIRE: usize = 1;
    /// `WM_TIMER` id of the Raw Input registration check (the UI toolkit may remove our registrations).
    const TIMER_REREGISTER: usize = 2;
    const REREGISTER_INTERVAL_MS: u32 = 500;

    struct Ready {
        hwnd: isize,
        window: WindowKind,
        hook_active: bool,
    }

    /// Cloneable sender of commands to the input thread (usable from any thread, e.g. the hidden reader).
    #[derive(Clone)]
    pub struct InputCommands {
        tx: Sender<InputCommand>,
        hwnd: isize,
    }

    impl InputCommands {
        /// Queues a command and wakes the input thread. False if the thread is gone.
        pub fn send(&self, command: InputCommand) -> bool {
            if self.tx.send(command).is_err() {
                return false;
            }
            // SAFETY: posting to a window of another thread is allowed; a stale handle just fails.
            unsafe {
                PostMessageW(
                    Some(HWND(self.hwnd as *mut c_void)),
                    WM_IDI_COMMAND,
                    WPARAM(0),
                    LPARAM(0),
                )
            }
            .is_ok()
        }
    }

    /// The running input thread. Dropping it shuts the thread down and joins it.
    pub struct InputThread {
        commands: InputCommands,
        window: WindowKind,
        mappings: Mappings,
        hook_active: bool,
        join: Option<JoinHandle<()>>,
    }

    impl InputThread {
        /// Starts the thread, creates its window, subscribes to raw input, installs the keyboard hook if asked
        /// and enumerates devices. Returns once the window exists; the first messages are
        /// [`InputMsg::SubscriptionsRefused`] and [`InputMsg::HookFailed`] (if any) then [`InputMsg::Devices`].
        pub fn spawn(mut options: InputThreadOptions) -> io::Result<(InputThread, Receiver<InputMsg>)> {
            let (msg_tx, msg_rx) = unbounded();
            let (cmd_tx, cmd_rx) = unbounded();
            let (ready_tx, ready_rx) = mpsc::channel::<Result<Ready, String>>();
            let mappings = Mappings::new(std::mem::take(&mut options.rules), options.mappings_enabled);
            let thread_mappings = mappings.clone();
            let join = std::thread::Builder::new()
                .name("input".into())
                .spawn(move || run(options, thread_mappings, msg_tx, cmd_rx, ready_tx))?;
            match ready_rx.recv() {
                Ok(Ok(ready)) => Ok((
                    InputThread {
                        commands: InputCommands {
                            tx: cmd_tx,
                            hwnd: ready.hwnd,
                        },
                        window: ready.window,
                        mappings,
                        hook_active: ready.hook_active,
                        join: Some(join),
                    },
                    msg_rx,
                )),
                Ok(Err(e)) => {
                    let _ = join.join();
                    Err(io::Error::other(e))
                }
                Err(_) => {
                    let _ = join.join();
                    Err(io::Error::other("input thread exited during start-up"))
                }
            }
        }

        /// A cloneable command sender.
        pub fn commands(&self) -> InputCommands {
            self.commands.clone()
        }

        /// Queues a command. False if the thread is gone.
        pub fn send(&self, command: InputCommand) -> bool {
            self.commands.send(command)
        }

        /// Which window receives raw input.
        pub fn window_kind(&self) -> WindowKind {
            self.window
        }

        /// The shared mapping snapshot: the UI can read it, or replace rules / the master switch directly
        /// (lock-free; takes effect for the next input).
        pub fn mappings(&self) -> Mappings {
            self.mappings.clone()
        }

        /// Whether the low-level keyboard hook is installed.
        pub fn hook_active(&self) -> bool {
            self.hook_active
        }

        /// Stops the thread and waits for it.
        pub fn shutdown(mut self) {
            self.stop();
        }

        fn stop(&mut self) {
            if let Some(join) = self.join.take() {
                self.commands.send(InputCommand::Shutdown);
                if join.join().is_err() {
                    tracing::error!("input thread panicked");
                }
            }
        }
    }

    impl Drop for InputThread {
        fn drop(&mut self) {
            self.stop();
        }
    }

    // ------------------------------------------------------------------ thread body

    thread_local! {
        static STATE: RefCell<Option<ThreadState>> = const { RefCell::new(None) };
    }

    /// Runs `f` on this thread's state if it exists and isn't already borrowed (re-entrant calls get `None`).
    /// Panics inside `f` are caught and logged (they must not unwind into Windows). Wakes the UI afterwards if
    /// messages were sent.
    pub(crate) fn with_state<R>(f: impl FnOnce(&mut ThreadState) -> R) -> Option<R> {
        STATE.with(|cell| {
            let mut guard = cell.try_borrow_mut().ok()?;
            let state = guard.as_mut()?;
            let result = catch_unwind(AssertUnwindSafe(|| f(state)));
            state.wake();
            match result {
                Ok(r) => Some(r),
                Err(_) => {
                    tracing::error!("panic while handling input; continuing");
                    None
                }
            }
        })
    }

    /// The hook procedure's handler: runs the key blocker on the thread state. If the state is busy (a
    /// re-entrant call) or gone, the key passes.
    fn on_hook(key: HookKey) -> HookDecision {
        with_state(|s| s.on_hook_key(key)).unwrap_or(HookDecision::Pass)
    }

    fn run(
        options: InputThreadOptions,
        mappings: Mappings,
        tx: Sender<InputMsg>,
        commands: Receiver<InputCommand>,
        ready: mpsc::Sender<Result<Ready, String>>,
    ) {
        let (hwnd, window) = match create_window(options.force_top_level_window) {
            Ok(w) => w,
            Err(e) => {
                let _ = ready.send(Err(format!("could not create the input window: {e}")));
                return;
            }
        };
        let refused = raw_input::register(hwnd);
        // SAFETY: timer on our own window.
        unsafe { SetTimer(Some(hwnd), TIMER_REREGISTER, REREGISTER_INTERVAL_MS, None) };
        let state = ThreadState {
            hwnd,
            tx,
            waker: options.waker,
            pending_wake: false,
            commands,
            decoder: Decoder::new(),
            reader: RawInputReader::new(),
            clock: LocalClock::new(),
            out: DecodeOutput::default(),
            direct: HashMap::new(),
            next_direct: 1,
            quitting: false,
            mappings,
            blocker: KeyBlocker::new(),
            hook: None,
            expiry_timer: false,
            epoch: Instant::now(),
        };
        STATE.with(|cell| *cell.borrow_mut() = Some(state));
        // The state exists before the hook, so the first hook call finds it.
        let hook_error = if options.keyboard_hook {
            match KeyboardHook::install(on_hook) {
                Ok(hook) => {
                    with_state(|s| s.hook = Some(hook));
                    None
                }
                Err(e) => Some(format!("could not install the keyboard hook: {e}")),
            }
        } else {
            None
        };
        let hook_active = with_state(|s| s.hook.is_some()).unwrap_or(false);
        let _ = ready.send(Ok(Ready {
            hwnd: hwnd.0 as isize,
            window,
            hook_active,
        }));

        with_state(|s| {
            if !refused.is_empty() {
                s.send(InputMsg::SubscriptionsRefused(refused));
            }
            if let Some(e) = hook_error {
                tracing::warn!("{e}");
                s.send(InputMsg::HookFailed(e));
            }
            s.enumerate();
        });

        let mut msg = MSG::default();
        loop {
            // SAFETY: standard message loop on this thread's queue.
            let r = unsafe { GetMessageW(&mut msg, None, 0, 0) };
            if r.0 == 0 || r.0 == -1 {
                break;
            }
            // SAFETY: dispatching a message retrieved above.
            unsafe { DispatchMessageW(&msg) };
        }

        // Unhook first, then give back every key still held back so none is lost or stuck.
        with_state(|s| s.stop_hook());
        raw_input::unregister();
        STATE.with(|cell| cell.borrow_mut().take());
        // SAFETY: the window belongs to this thread.
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }

    fn create_window(force_top_level: bool) -> windows::core::Result<(HWND, WindowKind)> {
        // SAFETY: plain Win32 window creation on this thread.
        unsafe {
            let instance: HINSTANCE = GetModuleHandleW(None)?.into();
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(wndproc),
                hInstance: instance,
                lpszClassName: CLASS_NAME,
                ..Default::default()
            };
            // Fails harmlessly with ERROR_CLASS_ALREADY_EXISTS when a second thread is spawned.
            RegisterClassExW(&class);
            if !force_top_level
                && let Ok(hwnd) = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    CLASS_NAME,
                    w!("Input Device Interceptor input"),
                    WS_OVERLAPPED,
                    0,
                    0,
                    0,
                    0,
                    Some(HWND_MESSAGE),
                    None,
                    Some(instance),
                    None,
                )
            {
                return Ok((hwnd, WindowKind::MessageOnly));
            }
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                CLASS_NAME,
                w!("Input Device Interceptor input"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance),
                None,
            )?;
            Ok((hwnd, WindowKind::HiddenToolWindow))
        }
    }

    unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        match msg {
            WM_INPUT => {
                with_state(|s| s.on_raw_input(lparam));
                // Not handled: DefWindowProc must still run to free the input.
            }
            WM_INPUT_DEVICE_CHANGE => {
                with_state(|s| s.on_device_change(wparam.0 as u32, HANDLE(lparam.0 as *mut c_void)));
                return LRESULT(0);
            }
            WM_TIMER => {
                with_state(|s| s.on_timer(wparam.0));
                return LRESULT(0);
            }
            WM_IDI_COMMAND => {
                with_state(|s| s.drain_commands());
                return LRESULT(0);
            }
            _ => {}
        }
        // SAFETY: default processing for our own window.
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    // ------------------------------------------------------------------ state

    /// Everything the input thread owns.
    pub struct ThreadState {
        hwnd: HWND,
        tx: Sender<InputMsg>,
        waker: Option<Waker>,
        pending_wake: bool,
        commands: Receiver<InputCommand>,
        /// The device registry: every Raw Input and direct device with its decode state.
        decoder: Decoder,
        reader: RawInputReader,
        clock: LocalClock,
        /// Reused output of each decoder call.
        out: DecodeOutput,
        /// Upper-cased direct path → id.
        direct: HashMap<String, DeviceId>,
        next_direct: u64,
        quitting: bool,
        /// Rules snapshot shared with the UI.
        mappings: Mappings,
        blocker: KeyBlocker,
        /// `Some` while the low-level keyboard hook is installed.
        hook: Option<KeyboardHook>,
        /// Whether `TIMER_EXPIRE` is running.
        expiry_timer: bool,
        /// Origin of the key blocker's monotonic milliseconds.
        epoch: Instant,
    }

    impl ThreadState {
        /// The window that receives raw input (and timers).
        pub fn hwnd(&self) -> HWND {
            self.hwnd
        }

        pub fn decoder(&self) -> &Decoder {
            &self.decoder
        }

        /// Sends a message to the UI; the waker runs once the current window message is handled.
        pub fn send(&mut self, msg: InputMsg) {
            if self.tx.send(msg).is_ok() {
                self.pending_wake = true;
            }
        }

        fn wake(&mut self) {
            if std::mem::take(&mut self.pending_wake)
                && let Some(waker) = &self.waker
            {
                waker();
            }
        }

        /// Starts (or restarts) a `WM_TIMER` with this id on the input window.
        pub fn set_timer(&self, id: usize, interval_ms: u32) {
            // SAFETY: timer on our own window.
            unsafe { SetTimer(Some(self.hwnd), id, interval_ms, None) };
        }

        pub fn kill_timer(&self, id: usize) {
            // SAFETY: timer on our own window.
            unsafe {
                let _ = KillTimer(Some(self.hwnd), id);
            }
        }

        fn on_timer(&mut self, id: usize) {
            if id == TIMER_REREGISTER {
                if raw_input::ensure_registered(self.hwnd) {
                    tracing::debug!("Raw Input registrations were removed by someone else; registered again");
                }
                return;
            }
            if id == TIMER_EXPIRE {
                let replays = self.blocker.expire(self.now_ms());
                for r in replays {
                    send::replay_key(r);
                }
                self.update_expiry_timer();
            }
        }

        // ---------------------------------------------------------------- key blocking

        /// Monotonic milliseconds for the key blocker.
        fn now_ms(&self) -> u64 {
            self.epoch.elapsed().as_millis() as u64
        }

        /// The hook's decision for a key that is not the app's own input.
        fn on_hook_key(&mut self, key: HookKey) -> HookDecision {
            if self.hook.is_none() {
                return HookDecision::Pass;
            }
            let now = self.now_ms();
            let engine = self.mappings.0.load();
            let decision = self.blocker.on_hook_key(&**engine, key, now);
            drop(engine);
            self.update_expiry_timer();
            decision
        }

        /// Runs the expiry timer only while the blocker waits for something.
        fn update_expiry_timer(&mut self) {
            let needed = self.blocker.has_pending();
            if needed && !self.expiry_timer {
                self.set_timer(TIMER_EXPIRE, EXPIRE_INTERVAL_MS as u32);
                self.expiry_timer = true;
            } else if !needed && self.expiry_timer {
                self.kill_timer(TIMER_EXPIRE);
                self.expiry_timer = false;
            }
        }

        /// Removes the hook and replays every key still held back (oldest first).
        fn stop_hook(&mut self) {
            if self.hook.take().is_none() {
                return;
            }
            for r in self.blocker.expire(u64::MAX) {
                send::replay_key(r);
            }
            self.kill_timer(TIMER_EXPIRE);
            self.expiry_timer = false;
        }

        fn entry(&self, id: DeviceId) -> Option<DeviceEntry> {
            self.decoder
                .device(id)
                .map(|info| DeviceEntry { id, info: info.clone() })
        }

        // ---------------------------------------------------------------- raw input

        fn on_raw_input(&mut self, lparam: LPARAM) {
            let now = self.clock.now();
            let Some(input) = self.reader.read(lparam) else { return };
            let device = input.device();
            let mut out = std::mem::take(&mut self.out);
            out.clear();
            // Copy what we need out of the reader's buffer before touching the registry.
            enum Owned {
                Keyboard(idi_core::decode::KeyboardData),
                Mouse(idi_core::decode::MouseData),
                Hid(usize, usize, Vec<u8>),
            }
            let owned = match input {
                RawInputData::Keyboard(_, k) => Owned::Keyboard(k),
                RawInputData::Mouse(_, m) => Owned::Mouse(m),
                RawInputData::Hid { size, count, data, .. } => Owned::Hid(size, count, data.to_vec()),
            };
            if !self.decoder.contains(device) {
                self.add_raw_device(device_handle(device), true);
            }
            match owned {
                Owned::Keyboard(k) => self.decoder.keyboard(device, now, k, &mut out),
                Owned::Mouse(m) => self.decoder.mouse(device, now, m, &mut out),
                Owned::Hid(size, count, data) => self.decoder.hid_reports(device, now, size, count, &data, &mut out),
            }
            self.process(&mut out);
            self.out = out;
        }

        /// Handles one decoder result.
        fn process(&mut self, out: &mut DecodeOutput) {
            let engine = self.mappings.load();
            // Raw keys first: they decide keys the hook is holding back (swallow, or replay now).
            if self.hook.is_some() && !out.raw_keys.is_empty() {
                let now = self.now_ms();
                for key in out.raw_keys.drain(..) {
                    let Some(info) = self.decoder.device(key.device) else {
                        continue;
                    };
                    if let Some(replay) = self.blocker.note_raw(&*engine, info, key.vk, key.down, now) {
                        send::replay_key(replay);
                    }
                }
                self.update_expiry_timer();
            }
            out.raw_keys.clear();

            for mut event in out.events.drain(..) {
                if event.trigger_id.is_some()
                    && !event.device.is_injected()
                    && let Some(info) = self.decoder.device(event.device)
                {
                    let fired = engine.execute(&event, info);
                    if !fired.is_empty() {
                        for action in fired.iter().filter_map(|f| f.action.as_ref()) {
                            send::perform(action);
                        }
                        apply_fired(&mut event, &fired);
                    }
                }
                self.send(InputMsg::Event(event));
            }
        }

        fn on_device_change(&mut self, code: u32, handle: HANDLE) {
            let id = device_id(handle);
            if code == GIDC_ARRIVAL {
                if !self.decoder.contains(id) {
                    self.add_raw_device(handle, true);
                }
            } else if code == GIDC_REMOVAL
                && let Some(info) = self.decoder.remove_device(id)
            {
                self.send(InputMsg::DeviceRemoved(DeviceEntry { id, info }));
            }
        }

        /// Creates and registers a Raw Input device; announces it with `DeviceArrived` if `announce`.
        fn add_raw_device(&mut self, handle: HANDLE, announce: bool) {
            if handle.0.is_null() {
                return;
            }
            let device = create_device(handle);
            let id = device.id;
            let hid = device
                .hid
                .map(|(layout, p)| (layout, Box::new(p) as Box<dyn idi_core::decode::HidParser>));
            self.decoder.add_device(id, device.info, hid);
            if announce && let Some(entry) = self.entry(id) {
                self.send(InputMsg::DeviceArrived(entry));
            }
        }

        fn enumerate(&mut self) {
            let current = device_list();
            let ids: Vec<DeviceId> = current.iter().map(|(h, _)| device_id(*h)).collect();
            for (handle, _) in &current {
                if !self.decoder.contains(device_id(*handle)) {
                    self.add_raw_device(*handle, false);
                }
            }
            let stale: Vec<DeviceId> = self
                .decoder
                .devices()
                .map(|(id, _)| id)
                .filter(|&id| !id.is_injected() && !is_direct_id(id) && !ids.contains(&id))
                .collect();
            for id in stale {
                if let Some(info) = self.decoder.remove_device(id) {
                    self.send(InputMsg::DeviceRemoved(DeviceEntry { id, info }));
                }
            }
            let mut all: Vec<DeviceEntry> = self
                .decoder
                .devices()
                .filter(|(id, _)| !id.is_injected())
                .map(|(id, info)| DeviceEntry { id, info: info.clone() })
                .collect();
            all.sort_by(|a, b| display_order(&a.info, &b.info).then(a.id.cmp(&b.id)));
            self.send(InputMsg::Devices(all));
        }

        // ---------------------------------------------------------------- commands

        fn drain_commands(&mut self) {
            loop {
                if self.quitting {
                    return;
                }
                match self.commands.try_recv() {
                    Ok(command) => self.on_command(command),
                    Err(TryRecvError::Empty | TryRecvError::Disconnected) => return,
                }
            }
        }

        fn on_command(&mut self, command: InputCommand) {
            match command {
                InputCommand::EnumerateDevices => self.enumerate(),
                InputCommand::SetContainerId { device, container } => self.set_container(device, container),
                InputCommand::AddDirectDevice {
                    path,
                    name,
                    container,
                    preparsed,
                } => self.add_direct(&path, &name, container, preparsed),
                InputCommand::RemoveDirectDevice { path } => self.remove_direct(&path),
                InputCommand::DirectReport { path, bytes } => self.direct_report(&path, &bytes),
                InputCommand::SetRules(rules) => self.mappings.set_rules(rules),
                InputCommand::SetMappingsEnabled(enabled) => self.mappings.set_enabled(enabled),
                InputCommand::Shutdown => {
                    self.quitting = true;
                    // SAFETY: ends this thread's message loop.
                    unsafe { PostQuitMessage(0) };
                }
            }
        }

        fn set_container(&mut self, id: DeviceId, container: Option<Guid>) {
            let Some(info) = self.decoder.device_mut(id) else {
                return;
            };
            if info.container_id == container {
                return;
            }
            info.container_id = container;
            if let Some(entry) = self.entry(id) {
                self.send(InputMsg::DeviceChanged(entry));
            }
        }

        fn add_direct(&mut self, path: &str, name: &str, container: Option<Guid>, preparsed: PreparsedData) {
            self.remove_direct(path);
            let id = direct_device_id(self.next_direct);
            self.next_direct += 1;
            let layout = preparsed.layout();
            let info = DeviceInfo::direct(path, name, container, layout.usage_page, layout.usage);
            self.decoder.set_direct_path(path);
            self.decoder.add_device(id, info, Some((layout, Box::new(preparsed))));
            self.direct.insert(path.to_uppercase(), id);
            if let Some(entry) = self.entry(id) {
                self.send(InputMsg::DeviceArrived(entry));
            }
        }

        fn remove_direct(&mut self, path: &str) {
            self.decoder.clear_direct_path(path);
            if let Some(id) = self.direct.remove(&path.to_uppercase())
                && let Some(info) = self.decoder.remove_device(id)
            {
                self.send(InputMsg::DeviceRemoved(DeviceEntry { id, info }));
            }
        }

        fn direct_report(&mut self, path: &str, bytes: &[u8]) {
            let Some(&id) = self.direct.get(&path.to_uppercase()) else {
                return;
            };
            let now = self.clock.now();
            let mut out = std::mem::take(&mut self.out);
            out.clear();
            self.decoder.hid_report(id, now, bytes, &mut out);
            self.process(&mut out);
            self.out = out;
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use super::*;

    fn first_devices(rx: &crossbeam_channel::Receiver<InputMsg>) -> Vec<DeviceEntry> {
        loop {
            match rx.recv_timeout(Duration::from_secs(10)).expect("no device list") {
                InputMsg::Devices(d) => return d,
                InputMsg::SubscriptionsRefused(r) => panic!("refused: {r:?}"),
                _ => {}
            }
        }
    }

    #[test]
    fn starts_enumerates_and_shuts_down() {
        let _live = crate::hook::live_input_test_lock();
        let wakes = Arc::new(AtomicUsize::new(0));
        let w = wakes.clone();
        let (thread, rx) = InputThread::spawn(InputThreadOptions {
            waker: Some(Box::new(move || {
                w.fetch_add(1, Ordering::SeqCst);
            })),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(thread.window_kind(), WindowKind::MessageOnly);
        let devices = first_devices(&rx);
        assert!(devices.iter().all(|d| !d.id.is_injected()));
        assert!(wakes.load(Ordering::SeqCst) >= 1);

        // A second enumeration lists the same devices and announces nothing new.
        assert!(thread.send(InputCommand::EnumerateDevices));
        let again = first_devices(&rx);
        assert_eq!(
            again.iter().map(|d| d.id).collect::<Vec<_>>(),
            devices.iter().map(|d| d.id).collect::<Vec<_>>()
        );

        let commands = thread.commands();
        thread.shutdown();
        assert!(!commands.send(InputCommand::EnumerateDevices));
    }

    #[test]
    fn mappings_snapshot_updates_keep_the_other_half() {
        let mut rule = MappingRule::new("dev:x", "X", "key:85");
        rule.block_default = true;
        let m = Mappings::new(vec![rule.clone()], false);
        assert!(!m.enabled());
        assert!(!m.load().is_block_candidate(0x85));
        m.set_enabled(true);
        assert!(m.load().is_block_candidate(0x85));
        assert_eq!(m.rules(), [rule]);
        let shared = m.clone();
        shared.set_rules(Vec::new());
        assert!(m.enabled(), "set_rules keeps the switch");
        assert!(m.rules().is_empty());
        assert!(!m.load().is_block_candidate(0x85));
    }

    #[test]
    fn commands_update_the_shared_rules() {
        let _live = crate::hook::live_input_test_lock();
        let (thread, rx) = InputThread::spawn(InputThreadOptions::default()).unwrap();
        first_devices(&rx);
        assert!(!thread.hook_active());
        let mappings = thread.mappings();
        assert!(mappings.enabled() && mappings.rules().is_empty());
        thread.send(InputCommand::SetRules(vec![MappingRule::new("dev:x", "X", "wheel:up")]));
        thread.send(InputCommand::SetMappingsEnabled(false));
        thread.send(InputCommand::EnumerateDevices); // processed after the two above
        first_devices(&rx);
        assert_eq!(mappings.rules().len(), 1);
        assert!(!mappings.enabled());
        thread.shutdown();
    }

    /// Live, injects F21/F22 system-wide (keys without default action). F22 is a block candidate (a rule for
    /// another device): the hook holds the untagged injected press back, raw input never names a device for it,
    /// so the expiry timer replays it after ~150 ms (tagged, so the hook lets the replay through). F21 is not a
    /// candidate and passes at once. Nothing stays held.
    #[test]
    fn hook_holds_candidates_and_replays_them() {
        use std::time::Instant;

        use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, INPUT, SendInput};

        let _live = crate::hook::live_input_test_lock();
        const F21: u16 = 0x84;
        const F22: u16 = 0x85;
        let mut rule = MappingRule::new("dev:no-such-device", "Nobody", idi_core::triggers::key(F22));
        rule.block_default = true;
        rule.operation = idi_core::mapping::MappingOperation::BlockOnly;
        let (thread, rx) = InputThread::spawn(InputThreadOptions {
            keyboard_hook: true,
            rules: vec![rule],
            ..Default::default()
        })
        .unwrap();
        assert!(thread.hook_active());
        first_devices(&rx);

        let untagged = |vk: u16, up: bool| -> INPUT {
            let mut i = crate::send::keyboard_input(vk, crate::send::scan_code(vk), up, false);
            i.Anonymous.ki.dwExtraInfo = 0;
            i
        };
        let wait_for = |vk_name: &str, action: &str, start: Instant| -> Duration {
            let deadline = start + Duration::from_secs(3);
            while let Some(left) = deadline.checked_duration_since(Instant::now()) {
                if let Ok(InputMsg::Event(e)) = rx.recv_timeout(left)
                    && e.name == vk_name
                    && e.action == action
                {
                    assert!(e.device.is_injected());
                    return start.elapsed();
                }
            }
            panic!("no {action} {vk_name}");
        };

        let start = Instant::now();
        // SAFETY: valid inputs.
        unsafe { SendInput(&[untagged(F21, false), untagged(F21, true)], size_of::<INPUT>() as i32) };
        let pass = wait_for("F21", "Released", start);

        let start = Instant::now();
        // SAFETY: valid inputs.
        unsafe { SendInput(&[untagged(F22, false), untagged(F22, true)], size_of::<INPUT>() as i32) };
        let pressed = wait_for("F22", "Pressed", start);
        let released = wait_for("F22", "Released", start);
        thread.shutdown();

        assert!(pass < Duration::from_millis(140), "F21 passed in {pass:?}");
        assert!(pressed >= Duration::from_millis(140), "F22 replayed after {pressed:?}");
        assert!(released >= pressed && released < Duration::from_secs(1), "{released:?}");
        // SAFETY: plain key state query.
        let down = |vk: u16| unsafe { GetAsyncKeyState(i32::from(vk)) } < 0;
        assert!(!down(F21) && !down(F22), "a test key is stuck");
    }

    #[test]
    fn direct_devices_without_descriptor_round_trip() {
        let _live = crate::hook::live_input_test_lock();
        let (thread, rx) = InputThread::spawn(InputThreadOptions {
            force_top_level_window: true,
            ..Default::default()
        })
        .unwrap();
        assert_eq!(thread.window_kind(), WindowKind::HiddenToolWindow);
        first_devices(&rx);
        // Unknown paths are ignored.
        thread.send(InputCommand::DirectReport {
            path: "nope".into(),
            bytes: vec![1, 2],
        });
        thread.send(InputCommand::RemoveDirectDevice { path: "nope".into() });
        thread.send(InputCommand::EnumerateDevices);
        // Nothing but the device list comes back. Real input (a physical mouse moving while the
        // test runs) is ambient and not part of what is tested here, so `Event`s are skipped.
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            match rx.recv_timeout(left).unwrap() {
                InputMsg::Devices(_) => break,
                InputMsg::Event(_) => continue,
                other => panic!("unexpected {other:?}"),
            }
        }
        drop(thread);
    }
}
