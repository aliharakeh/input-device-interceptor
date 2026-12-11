//! App-level flows on [`State`]: Quit (restore touch off the UI thread, then unhook and exit),
//! touch actions, and the login item.

use idi_platform::touch_service::{QUIT_FAILED_TEXT, QUIT_FAILED_TITLE, TouchAction};
use rune::login_item::{LoginItemOptions, disable_with, enable_with, status_with};
use rune::{MessageDialog, Tx};

use crate::state::{State, ToastKind};

/// The Run-key value name the C# app used, so both apps share one startup entry.
pub const LOGIN_ID: &str = "InputDeviceInterceptor";

pub fn login_options() -> LoginItemOptions {
    LoginItemOptions::new().app_id(LOGIN_ID).arg("--startup")
}

impl State {
    /// Quit: restore touch on a worker (a UAC prompt may be up), then shut the backend down and exit.
    /// If touch can't be restored the app stays open and a modal says so.
    pub fn begin_quit(&mut self, tx: &mut Tx) {
        if self.quitting {
            return;
        }
        let touch = self.backend.as_ref().and_then(|b| b.touch_handle());
        let (Some(touch), Some(handle)) = (touch, self.handle.clone()) else {
            self.finish_quit(tx);
            return;
        };
        self.quitting = true;
        self.toast("Restoring touch…", ToastKind::Info);
        std::thread::spawn(move || {
            let ok = touch.restore_for_exit(false, idi_platform::session_end::DEFAULT_RESTORE_TIMEOUT);
            if ok {
                handle.update(|s: &mut State, tx| s.finish_quit(tx));
            } else {
                handle.update(|s: &mut State, _| {
                    s.quitting = false;
                    s.toasts.clear();
                });
                MessageDialog::error(QUIT_FAILED_TITLE)
                    .title(QUIT_FAILED_TITLE)
                    .detail(QUIT_FAILED_TEXT)
                    .show();
            }
        });
    }

    /// Stops the backend threads (unhooks the keyboard) and exits.
    pub fn finish_quit(&mut self, tx: &mut Tx) {
        self.flush_rules();
        self.shutdown_backend();
        tx.quit();
    }

    pub fn shutdown_backend(&mut self) {
        if let Some(b) = self.backend.take() {
            b.shutdown();
        }
    }

    pub fn touch_primary_action(&mut self, tx: &mut Tx) {
        let Some(panel) = self.touch_panel() else { return };
        let Some(bt) = self.selected_bluetooth().cloned() else {
            return;
        };
        match panel.action {
            TouchAction::GetHidHide => {
                if let Err(e) = tx.open_url(idi_platform::hidhide::DOWNLOAD_URL) {
                    self.toast(format!("Could not open the download page: {e}"), ToastKind::Error);
                }
            }
            TouchAction::Block => {
                let paths = self.visible_touch_collections(&bt);
                if let Some(h) = self.backend.as_ref().and_then(|b| b.touch_handle()) {
                    h.block(&bt, paths);
                }
            }
            TouchAction::Allow => {
                if let Some(h) = self.backend.as_ref().and_then(|b| b.touch_handle()) {
                    h.allow(&bt.device_key());
                }
            }
        }
    }

    pub fn touch_toggle_reading(&mut self) {
        let on = self.touch.as_ref().is_some_and(|t| t.read_while_blocked);
        if let Some(h) = self.backend.as_ref().and_then(|b| b.touch_handle()) {
            h.set_read_while_blocked(!on);
        }
    }

    pub fn toggle_start_with_windows(&mut self, _tx: &mut Tx) {
        let want = !self.start_with_windows;
        let opts = login_options();
        let result = if want { enable_with(&opts) } else { disable_with(&opts) };
        match result {
            Ok(_) => {
                self.start_with_windows = status_with(&opts).is_enabled();
                self.login_note = None;
            }
            Err(e) => {
                self.login_note = Some(format!("Could not change startup: {e}"));
            }
        }
    }

    pub fn refresh_login_item(&mut self) {
        self.start_with_windows = status_with(&login_options()).is_enabled();
    }

    /// Keeps one shortcut recorder (showing the rule's current key) and one key list per keyboard rule.
    pub fn sync_recorders(&mut self) {
        use rune_kit::ShortcutRecorderState;
        let ids: std::collections::HashSet<_> = self.rules.iter().map(|r| r.id).collect();
        self.recorders.retain(|id, _| ids.contains(id));
        self.key_pickers.retain(|id, _| ids.contains(id));
        for r in self.rules.iter().filter(|r| r.is_keyboard()) {
            self.key_pickers.entry(r.id).or_default();
            // `None` for a key the recorder can't express (a media key): it shows as empty.
            let want = crate::keymap::text_of(r).and_then(|t| t.parse::<rune::Shortcut>().ok());
            match self.recorders.get(&r.id) {
                Some(st) if st.shortcut() == want.as_ref() || st.is_recording() => {}
                _ => {
                    self.recorders.insert(r.id, ShortcutRecorderState::new(want));
                }
            }
        }
    }
}
