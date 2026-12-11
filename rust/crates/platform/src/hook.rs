//! Low-level keyboard hook (`WH_KEYBOARD_LL`, the Win32 side of `Mapping/KeyBlocker.cs`).
//!
//! [`KeyboardHook::install`] installs the hook on the calling thread, which must run a message loop (Windows
//! calls the hook procedure from that thread's `GetMessage`/`PeekMessage`). The procedure is a plain
//! `extern "system" fn`: it converts `KBDLLHOOKSTRUCT` into a [`HookKey`], lets the app's own input
//! ([`crate::send::SIGNATURE`]) through without asking, and otherwise calls the handler registered for this
//! thread (a thread-local function pointer). It never unwinds into Windows: a panicking handler counts as
//! [`HookDecision::Pass`]. The hook is removed when the [`KeyboardHook`] is dropped.

use idi_core::key_block::HookKey;

use crate::send::SIGNATURE;

#[cfg(windows)]
pub use imp::*;

/// `LLKHF_EXTENDED`.
pub const LLKHF_EXTENDED: u32 = 0x01;
/// `LLKHF_INJECTED`.
pub const LLKHF_INJECTED: u32 = 0x10;
/// `LLKHF_UP`.
pub const LLKHF_UP: u32 = 0x80;

/// Converts the fields of a `KBDLLHOOKSTRUCT` into the core's [`HookKey`].
pub fn hook_key(vk_code: u32, scan_code: u32, flags: u32, extra_info: usize) -> HookKey {
    HookKey {
        vk: vk_code as u16,
        down: flags & LLKHF_UP == 0,
        scan: scan_code as u16,
        extended: flags & LLKHF_EXTENDED != 0,
        ours: extra_info == SIGNATURE,
    }
}

#[cfg(windows)]
mod imp {
    use std::cell::Cell;
    use std::marker::PhantomData;
    use std::panic::catch_unwind;

    use idi_core::key_block::{HookDecision, HookKey};
    use windows::Win32::Foundation::{HINSTANCE, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, HC_ACTION, HHOOK, KBDLLHOOKSTRUCT, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL,
    };

    use super::hook_key;

    /// Decides what happens to a key that is not the app's own input. Runs on the hook's thread; keep it fast
    /// (Windows removes hooks that exceed `LowLevelHooksTimeout`).
    pub type HookHandler = fn(HookKey) -> HookDecision;

    thread_local! {
        static HANDLER: Cell<Option<HookHandler>> = const { Cell::new(None) };
    }

    /// An installed `WH_KEYBOARD_LL` hook; unhooked on drop. Not `Send`: it belongs to the installing thread.
    pub struct KeyboardHook {
        hook: HHOOK,
        _thread_bound: PhantomData<*const ()>,
    }

    impl std::fmt::Debug for KeyboardHook {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("KeyboardHook").field("hook", &self.hook.0).finish()
        }
    }

    impl KeyboardHook {
        /// Installs the hook on this thread with `handler`. Fails if this thread already has one.
        pub fn install(handler: HookHandler) -> windows::core::Result<KeyboardHook> {
            if HANDLER.with(Cell::get).is_some() {
                return Err(windows::core::Error::new(
                    windows::Win32::Foundation::E_ILLEGAL_STATE_CHANGE,
                    "a keyboard hook is already installed on this thread",
                ));
            }
            HANDLER.with(|h| h.set(Some(handler)));
            // SAFETY: `hook_proc` is a valid hook procedure for the lifetime of the process; the module handle
            // is this executable's.
            let result = unsafe {
                let module: HINSTANCE = GetModuleHandleW(None)?.into();
                SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), Some(module), 0)
            };
            match result {
                Ok(hook) => Ok(KeyboardHook {
                    hook,
                    _thread_bound: PhantomData,
                }),
                Err(e) => {
                    HANDLER.with(|h| h.set(None));
                    Err(e)
                }
            }
        }
    }

    impl Drop for KeyboardHook {
        fn drop(&mut self) {
            // SAFETY: the hook was installed by `install` and is removed once.
            if let Err(e) = unsafe { UnhookWindowsHookEx(self.hook) } {
                tracing::warn!("UnhookWindowsHookEx failed: {e}");
            }
            // `try_with`: the hook may be dropped during thread-local destruction.
            let _ = HANDLER.try_with(|h| h.set(None));
        }
    }

    /// Whether this thread currently has a hook installed by [`KeyboardHook::install`].
    pub fn is_installed() -> bool {
        HANDLER.try_with(Cell::get).ok().flatten().is_some()
    }

    fn decide(lparam: LPARAM) -> HookDecision {
        if lparam.0 == 0 {
            return HookDecision::Pass;
        }
        // SAFETY: for `HC_ACTION`, lParam points to a KBDLLHOOKSTRUCT valid for the duration of the call.
        let k = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let key = hook_key(k.vkCode, k.scanCode, k.flags.0, k.dwExtraInfo);
        if key.ours {
            return HookDecision::Pass;
        }
        let Some(handler) = HANDLER.try_with(Cell::get).ok().flatten() else {
            return HookDecision::Pass;
        };
        handler(key)
    }

    unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code == HC_ACTION as i32 {
            // Never unwind into Windows.
            if let Ok(HookDecision::Swallow) = catch_unwind(|| decide(lparam)) {
                return LRESULT(1);
            }
        }
        // SAFETY: forwarding the hook call unchanged.
        unsafe { CallNextHookEx(None, code, wparam, lparam) }
    }
}

/// Serializes tests that use process-wide input state: Raw Input registrations (one target window per process,
/// removed for the whole process on unregister) and low-level hooks.
#[cfg(test)]
pub(crate) fn live_input_test_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_hook_structs() {
        let k = hook_key(0x87, 0x76, 0, 0);
        assert_eq!(
            k,
            HookKey {
                vk: 0x87,
                down: true,
                scan: 0x76,
                extended: false,
                ours: false
            }
        );
        let k = hook_key(0xAF, 0x30, LLKHF_UP | LLKHF_EXTENDED | LLKHF_INJECTED, SIGNATURE);
        assert!(!k.down && k.extended && k.ours);
        assert!(!hook_key(0x41, 0, LLKHF_INJECTED, 1).ours);
    }

    #[cfg(windows)]
    #[test]
    fn installs_once_per_thread_and_unhooks_on_drop() {
        use idi_core::key_block::HookDecision;
        fn pass(_: HookKey) -> HookDecision {
            HookDecision::Pass
        }
        std::thread::spawn(|| {
            assert!(!is_installed());
            let hook = KeyboardHook::install(pass).expect("install");
            assert!(is_installed());
            assert!(KeyboardHook::install(pass).is_err());
            assert!(is_installed(), "a refused second install keeps the first");
            drop(hook);
            assert!(!is_installed());
            let again = KeyboardHook::install(pass).expect("reinstall");
            drop(again);
        })
        .join()
        .unwrap();
    }

    /// Live: the hook sees injected F23 events (not tagged), swallows them, and never sees tagged input.
    #[cfg(windows)]
    #[test]
    fn hook_sees_untagged_keys_only() {
        use std::sync::Mutex;
        use std::time::{Duration, Instant};

        use idi_core::key_block::HookDecision;
        use windows::Win32::UI::Input::KeyboardAndMouse::SendInput;
        use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, MSG, PM_REMOVE, PeekMessageW};

        const F23: u16 = 0x86;
        static SEEN: Mutex<Vec<HookKey>> = Mutex::new(Vec::new());
        fn handler(key: HookKey) -> HookDecision {
            if key.vk == F23 {
                SEEN.lock().unwrap().push(key);
                HookDecision::Swallow
            } else {
                HookDecision::Pass
            }
        }

        let _live = live_input_test_lock();
        std::thread::spawn(|| {
            let _hook = KeyboardHook::install(handler).expect("install");
            let mut untagged = [
                crate::send::keyboard_input(F23, 0x6E, false, false),
                crate::send::keyboard_input(F23, 0x6E, true, false),
            ];
            for i in &mut untagged {
                i.Anonymous.ki.dwExtraInfo = 0;
            }
            // SAFETY: valid inputs.
            unsafe { SendInput(&untagged, size_of_val(&untagged[0]) as i32) };
            assert!(crate::send::replay(F23, 0x6E, false, false));
            assert!(crate::send::replay(F23, 0x6E, true, false));
            let deadline = Instant::now() + Duration::from_millis(300);
            let mut msg = MSG::default();
            while Instant::now() < deadline {
                // SAFETY: pumping this thread's queue so the hook gets called.
                unsafe {
                    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        DispatchMessageW(&msg);
                    }
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        })
        .join()
        .unwrap();
        let seen = SEEN.lock().unwrap().clone();
        assert_eq!(
            seen.iter().map(|k| k.down).collect::<Vec<_>>(),
            [true, false],
            "{seen:?}"
        );
        assert!(seen.iter().all(|k| !k.ours && k.scan == 0x6E));
    }
}
