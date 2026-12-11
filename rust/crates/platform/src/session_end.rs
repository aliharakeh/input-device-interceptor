//! Restores touch when Windows ends the session (C# `Application.SessionEnding`).
//!
//! [`SessionEndWatcher`] runs a hidden **top-level** window on its own thread (message-only windows don't get
//! `WM_QUERYENDSESSION`). On `WM_QUERYENDSESSION` it calls `ShutdownBlockReasonCreate`
//! ([`SHUTDOWN_BLOCK_REASON`]), runs the query handler synchronously (normally
//! [`TouchHandle::restore_for_exit`](crate::touch_service::TouchHandle::restore_for_exit) with a timeout), removes
//! the reason and allows the shutdown (it never vetoes). `WM_ENDSESSION` is reported to the app so it can exit
//! (or resume after a cancelled shutdown). If Windows sends `WM_ENDSESSION` without a query first, the handler runs
//! then.

use std::time::Duration;

/// Shown by Windows while the app holds up shutdown.
pub const SHUTDOWN_BLOCK_REASON: &str = "Restoring touch input…";

/// How long [`SessionEndWatcher::for_touch`] waits for the restore.
pub const DEFAULT_RESTORE_TIMEOUT: Duration = Duration::from_secs(30);

/// Handlers, called on the watcher's thread.
pub struct SessionEndOptions {
    /// `WM_QUERYENDSESSION` (or an unannounced `WM_ENDSESSION(TRUE)`): restore touch now, synchronously.
    pub on_query_end: Box<dyn FnMut() + Send>,
    /// `WM_ENDSESSION`: `true` = the session really ends (quit now), `false` = the shutdown was cancelled.
    pub on_end: Box<dyn FnMut(bool) + Send>,
}

#[cfg(windows)]
pub use imp::*;

#[cfg(windows)]
mod imp {
    use std::cell::RefCell;
    use std::ffi::c_void;
    use std::io;
    use std::sync::mpsc;
    use std::thread::JoinHandle;
    use std::time::Duration;

    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Shutdown::{ShutdownBlockReasonCreate, ShutdownBlockReasonDestroy};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, MSG, PostMessageW,
        PostQuitMessage, RegisterClassExW, TranslateMessage, WM_CLOSE, WM_DESTROY, WM_ENDSESSION, WM_QUERYENDSESSION,
        WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_POPUP,
    };
    use windows::core::{HSTRING, PCWSTR, w};

    use super::{SHUTDOWN_BLOCK_REASON, SessionEndOptions};
    use crate::touch_service::{TouchCommand, TouchHandle};

    const CLASS_NAME: PCWSTR = w!("InputDeviceInterceptor.SessionEnd");

    struct State {
        options: SessionEndOptions,
        queried: bool,
    }

    thread_local! {
        static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    }

    /// The running watcher. Dropping it destroys the window and joins the thread.
    pub struct SessionEndWatcher {
        hwnd: isize,
        join: Option<JoinHandle<()>>,
    }

    impl SessionEndWatcher {
        /// Starts the thread and its hidden window; returns once the window exists.
        pub fn start(options: SessionEndOptions) -> io::Result<SessionEndWatcher> {
            let (ready_tx, ready_rx) = mpsc::channel::<Result<isize, String>>();
            let join = std::thread::Builder::new()
                .name("session-end".into())
                .spawn(move || run(options, ready_tx))?;
            match ready_rx.recv() {
                Ok(Ok(hwnd)) => Ok(SessionEndWatcher { hwnd, join: Some(join) }),
                Ok(Err(e)) => {
                    let _ = join.join();
                    Err(io::Error::other(e))
                }
                Err(_) => {
                    let _ = join.join();
                    Err(io::Error::other("session-end thread exited during start-up"))
                }
            }
        }

        /// Restores touch through `touch` (waiting at most `timeout`) when the session ends; a cancelled shutdown
        /// sends [`TouchCommand::Resume`]. `on_end` is then called as in [`SessionEndOptions::on_end`].
        pub fn for_touch(
            touch: TouchHandle,
            timeout: Duration,
            mut on_end: Box<dyn FnMut(bool) + Send>,
        ) -> io::Result<SessionEndWatcher> {
            let resume = touch.clone();
            SessionEndWatcher::start(SessionEndOptions {
                on_query_end: Box::new(move || {
                    let restored = touch.restore_for_exit(true, timeout);
                    tracing::info!("session ending: touch restored = {restored}");
                }),
                on_end: Box::new(move |ending| {
                    if !ending {
                        resume.send(TouchCommand::Resume);
                    }
                    on_end(ending);
                }),
            })
        }

        /// The window handle (as an integer), e.g. for tests that send it messages.
        pub fn hwnd(&self) -> isize {
            self.hwnd
        }

        /// Destroys the window and joins the thread.
        pub fn stop(mut self) {
            self.stop_inner();
        }

        fn stop_inner(&mut self) {
            if let Some(join) = self.join.take() {
                // SAFETY: posting to our own window; a stale handle just fails.
                let _ = unsafe { PostMessageW(Some(hwnd(self.hwnd)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
                let _ = join.join();
            }
        }
    }

    impl Drop for SessionEndWatcher {
        fn drop(&mut self) {
            self.stop_inner();
        }
    }

    fn hwnd(value: isize) -> HWND {
        HWND(value as *mut c_void)
    }

    fn run(options: SessionEndOptions, ready: mpsc::Sender<Result<isize, String>>) {
        STATE.with(|s| {
            *s.borrow_mut() = Some(State {
                options,
                queried: false,
            })
        });
        // SAFETY: standard window class registration and creation on this thread.
        let window = unsafe {
            let instance = match GetModuleHandleW(None) {
                Ok(h) => h,
                Err(e) => {
                    let _ = ready.send(Err(e.to_string()));
                    return;
                }
            };
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(wndproc),
                hInstance: instance.into(),
                lpszClassName: CLASS_NAME,
                ..Default::default()
            };
            // Fails harmlessly with ERROR_CLASS_ALREADY_EXISTS on a second watcher.
            RegisterClassExW(&class);
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                CLASS_NAME,
                w!("Input Device Interceptor"),
                WS_POPUP, // top-level, never shown
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance.into()),
                None,
            )
        };
        let window = match window {
            Ok(w) => w,
            Err(e) => {
                let _ = ready.send(Err(e.to_string()));
                return;
            }
        };
        let _ = ready.send(Ok(window.0 as isize));
        let mut msg = MSG::default();
        // SAFETY: plain message loop on the window's thread.
        unsafe {
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        STATE.with(|s| s.borrow_mut().take());
    }

    fn with_state(f: impl FnOnce(&mut State)) {
        STATE.with(|s| {
            if let Ok(mut guard) = s.try_borrow_mut()
                && let Some(state) = guard.as_mut()
                && let Err(panic) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(state)))
            {
                tracing::error!("session-end handler panicked: {panic:?}");
            }
        });
    }

    fn restore(window: HWND, state: &mut State) {
        let reason = HSTRING::from(SHUTDOWN_BLOCK_REASON);
        // SAFETY: our own top-level window.
        let blocked = unsafe { ShutdownBlockReasonCreate(window, &reason) }.is_ok();
        (state.options.on_query_end)();
        if blocked {
            // SAFETY: same window.
            let _ = unsafe { ShutdownBlockReasonDestroy(window) };
        }
        state.queried = true;
    }

    unsafe extern "system" fn wndproc(window: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        match msg {
            WM_QUERYENDSESSION => {
                with_state(|state| restore(window, state));
                LRESULT(1) // never veto
            }
            WM_ENDSESSION => {
                let ending = wparam.0 != 0;
                with_state(|state| {
                    if ending && !state.queried {
                        restore(window, state);
                    }
                    state.queried = false;
                    (state.options.on_end)(ending);
                });
                LRESULT(0)
            }
            WM_CLOSE => {
                // SAFETY: our own window, on its thread.
                let _ = unsafe { DestroyWindow(window) };
                LRESULT(0)
            }
            WM_DESTROY => {
                // SAFETY: ends this thread's message loop.
                unsafe { PostQuitMessage(0) };
                LRESULT(0)
            }
            // SAFETY: default processing.
            _ => unsafe { DefWindowProcW(window, msg, wparam, lparam) },
        }
    }

    #[cfg(test)]
    mod tests {
        use std::sync::{Arc, Mutex};

        use windows::Win32::UI::WindowsAndMessaging::{
            ENDSESSION_LOGOFF, GA_PARENT, GetAncestor, GetDesktopWindow, SendMessageW,
        };

        use super::*;

        fn send(watcher: &SessionEndWatcher, msg: u32, wparam: usize, lparam: isize) -> isize {
            // SAFETY: synchronous message to our test window (handled on its thread).
            unsafe { SendMessageW(hwnd(watcher.hwnd()), msg, Some(WPARAM(wparam)), Some(LPARAM(lparam))) }.0
        }

        #[test]
        fn handles_query_and_end_session_messages() {
            let log = Arc::new(Mutex::new(Vec::<String>::new()));
            let (q, e) = (log.clone(), log.clone());
            let watcher = SessionEndWatcher::start(SessionEndOptions {
                on_query_end: Box::new(move || q.lock().unwrap().push("query".into())),
                on_end: Box::new(move |ending| e.lock().unwrap().push(format!("end {ending}"))),
            })
            .unwrap();
            // A top-level window (its parent is the desktop), not a message-only one.
            // SAFETY: plain queries on a valid window.
            unsafe {
                assert_eq!(GetAncestor(hwnd(watcher.hwnd()), GA_PARENT), GetDesktopWindow());
            }
            let logoff = ENDSESSION_LOGOFF as isize;
            assert_eq!(send(&watcher, WM_QUERYENDSESSION, 0, logoff), 1);
            assert_eq!(send(&watcher, WM_ENDSESSION, 0, logoff), 0); // cancelled
            // Unannounced end: the handler still runs first.
            send(&watcher, WM_ENDSESSION, 1, logoff);
            // Query then end: the handler runs once.
            send(&watcher, WM_QUERYENDSESSION, 0, 0);
            send(&watcher, WM_ENDSESSION, 1, 0);
            watcher.stop();
            assert_eq!(
                *log.lock().unwrap(),
                ["query", "end false", "query", "end true", "query", "end true"]
            );
        }

        #[derive(Clone, Default)]
        struct Driver(Arc<Mutex<Vec<&'static str>>>);

        impl idi_core::touch::TouchDriver for Driver {
            fn hide(&mut self, _: &[String], _: bool) -> bool {
                self.0.lock().unwrap().push("hide");
                true
            }
            fn unhide(&mut self, _: &[String], _: bool) -> bool {
                self.0.lock().unwrap().push("unhide");
                true
            }
            fn cloak_state(&mut self) -> Option<bool> {
                Some(false)
            }
        }

        struct Sink;
        impl crate::hidden_reader::DirectSink for Sink {
            fn add(&self, _: &str, _: &str, _: Option<idi_core::model::Guid>, _: crate::hid::PreparsedData) -> bool {
                true
            }
            fn report(&self, _: &str, _: Vec<u8>) {}
            fn remove(&self, _: &str) {}
        }

        #[test]
        fn restores_touch_through_the_service_and_resumes_when_cancelled() {
            use crate::touch_service::{TouchService, TouchServiceOptions};
            use idi_core::model::Guid;

            let dir = std::env::temp_dir().join(format!("idi-session-end-test-{}", Guid::new_v4()));
            let driver = Driver::default();
            let (service, _events) = TouchService::spawn(TouchServiceOptions {
                store: idi_core::store::Store::new(&dir),
                driver: Box::new(driver.clone()),
                hidhide_installed: Box::new(|| true),
                resolve_instance_id: Box::new(|p: &str| format!("ID-{p}")),
                sink: Arc::new(Sink),
                waker: None,
            })
            .unwrap();
            let ring = Guid(1);
            service.send(TouchCommand::ConnectionChanged {
                connected: [ring].into(),
            });
            service.send(TouchCommand::SetReadWhileBlocked(false));
            service.send(TouchCommand::Block {
                device_key: idi_core::mapping::device_key_bt(ring),
                device_name: "Ring".into(),
                container: ring,
                collections: vec![r"\\?\HID#FAKE#1#{4d1e55b2-f16f-11cf-88cb-001111000030}".into()],
            });
            assert!(service.flush(Duration::from_secs(10)));
            let ends = Arc::new(Mutex::new(Vec::new()));
            let e = ends.clone();
            let watcher = SessionEndWatcher::for_touch(
                service.handle(),
                Duration::from_secs(10),
                Box::new(move |ending| e.lock().unwrap().push(ending)),
            )
            .unwrap();
            send(&watcher, WM_QUERYENDSESSION, 0, 0);
            assert_eq!(*driver.0.lock().unwrap(), ["hide", "unhide"]);
            assert!(service.snapshot().exited);
            // Shutdown cancelled: blocking comes back.
            send(&watcher, WM_ENDSESSION, 0, 0);
            assert!(service.flush(Duration::from_secs(10)));
            assert_eq!(*driver.0.lock().unwrap(), ["hide", "unhide", "hide"]);
            assert_eq!(*ends.lock().unwrap(), [false]);
            watcher.stop();
            service.shutdown();
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}
