//! The Touch section: a status callout, one primary action, a spinner while Windows asks for
//! administrator approval, the "Read touch for mappings" switch and the reader status.

use idi_platform::touch_service::{MSG_WAITING_FOR_APPROVAL, TouchAction, TouchPanel};
use rune::{El, col, row, text};
use rune_kit::{Button, ButtonVariant, Callout, CalloutVariant, Spinner, Switch};

use super::common::{caption, card};
use crate::state::State;
use crate::theme::Theme;

pub fn callout_variant(panel: &TouchPanel, blocked_applied: bool) -> CalloutVariant {
    match panel.action {
        TouchAction::GetHidHide => CalloutVariant::Warning,
        TouchAction::Allow if blocked_applied => CalloutVariant::Success,
        TouchAction::Allow => CalloutVariant::Warning,
        TouchAction::Block => CalloutVariant::Info,
    }
}

pub fn build(s: &State, t: &Theme) -> El {
    let k = &t.kit;
    let Some(panel) = s.touch_panel() else {
        return card(t).key("touch-empty").w_full().padding(20.0).child(
            text("This device has no touch input.".to_owned())
                .font(t.ty.body)
                .color(k.c.text_muted),
        );
    };
    let key = s.selected_bluetooth().map(|b| b.device_key()).unwrap_or_default();
    let (applied, readers) = match &s.touch {
        Some(snap) => {
            let blocked = snap.blocked_for(&key);
            let mut readers: Vec<String> = Vec::new();
            for r in blocked.iter().filter_map(|c| c.reader_status.clone()) {
                if !readers.contains(&r) {
                    readers.push(r);
                }
            }
            (!blocked.is_empty() && blocked.iter().all(|c| c.applied), readers)
        }
        None => (false, Vec::new()),
    };

    // The per-device message (waiting, declined…) is the first line; it is shown beside the spinner.
    let status = panel
        .status
        .strip_prefix(&format!("{MSG_WAITING_FOR_APPROVAL}\n"))
        .unwrap_or(&panel.status)
        .to_owned();
    let callout = Callout::new()
        .variant(callout_variant(&panel, applied))
        .title(panel.title.clone())
        .description(status)
        .build(k)
        .key("touch-status");

    let label = panel.action.label();
    let action = Button::new(label)
        .variant(if panel.action == TouchAction::Allow {
            ButtonVariant::Neutral
        } else {
            ButtonVariant::Contrast
        })
        .disabled(!panel.action_enabled)
        .on_press(|s: &mut State, tx: &mut rune::Tx| s.touch_primary_action(tx))
        .build(k)
        .key("touch-action");

    let mut action_row = row().key("touch-action-row").gap(12.0).center_y().child(action);
    if panel.busy {
        action_row = action_row
            .child(Spinner::new().size(16.0).build(k).key("touch-spinner"))
            .child(
                text(MSG_WAITING_FOR_APPROVAL.to_owned())
                    .font(t.ty.body)
                    .color(k.c.text_muted),
            );
    }

    let mut out = col()
        .key("touch")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(14.0)
        .child(callout)
        .child(action_row);

    if panel.read_switch_visible {
        out = out.child(
            card(t)
                .key("touch-read")
                .w_full()
                .px(16.0)
                .py(14.0)
                .gap(8.0)
                .child(
                    Switch::new(panel.read_switch_checked)
                        .label("Read touch for mappings")
                        .description("The app reads the hidden touch channel itself, so touch mappings keep working while Windows can't see it.")
                        .state(if panel.read_switch_enabled {
                            rune_kit::State::Rest
                        } else {
                            rune_kit::State::Disabled
                        })
                        .on_toggle(|s: &mut State| s.touch_toggle_reading())
                        .build(k)
                        .key("touch-read-switch"),
                )
                .child(if readers.is_empty() {
                    caption(t, "Reader: off")
                } else {
                    text(format!("Reader: {}", readers.join(" ")))
                        .font(t.ty.mono_small)
                        .color(k.c.text_muted)
                        .wrap()
                        .key("touch-reader-status")
                }),
        );
    }
    out
}
