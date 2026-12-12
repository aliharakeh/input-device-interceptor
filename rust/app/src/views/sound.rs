//! The Sound section of an audio device: its outputs and current volume, and the saved default volume
//! that is set when the app starts and whenever the device connects.

use idi_core::volume::percent_text;
use rune::{El, col, row, text};
use rune_kit::{Button, ButtonVariant, Slider, Switch};

use super::common::{caption, card};
use crate::state::State;
use crate::theme::Theme;

pub fn build(s: &State, t: &Theme) -> El {
    let k = &t.kit;
    let Some((c, endpoints)) = s.selected_audio() else {
        return card(t).key("sound-empty").w_full().padding(20.0).child(
            text("This device has no audio output.".to_owned())
                .font(t.ty.body)
                .color(k.c.text_muted),
        );
    };
    let saved = s.volumes.get(c);
    let enabled = saved.is_some_and(|d| d.enabled);
    let current = s.current_volume(c);
    let level = saved.map(|d| d.level).or(current).unwrap_or(0.5);

    // Outputs and what they're at now.
    let mut outputs = card(t).key("sound-outputs").w_full().px(16.0).py(14.0).gap(6.0).child(
        text("Audio outputs".to_owned())
            .font(t.ty.body_medium)
            .color(k.c.text_base),
    );
    for e in &endpoints {
        let state = match (e.active, e.volume) {
            (true, Some(v)) if e.muted => format!("{} · muted", percent_text(v)),
            (true, Some(v)) => percent_text(v),
            (true, None) => "Active".to_owned(),
            (false, _) => "Not connected".to_owned(),
        };
        outputs = outputs.child(
            row()
                .key(format!("sound-ep-{}", e.id))
                .w_full()
                .gap(12.0)
                .justify_between()
                .child(text(e.name.clone()).font(t.ty.body).color(k.c.text_base).truncate())
                .child(text(state).font(t.ty.mono).color(k.c.text_muted)),
        );
    }

    let slider_text = percent_text(level);
    let mut default = card(t).key("sound-default").w_full().px(16.0).py(14.0).gap(12.0).child(
        Switch::new(enabled)
            .label("Set volume when connected")
            .description("Saved for this device. The app sets it when it starts and every time the device connects.")
            .on_toggle(move |s: &mut State| s.toggle_default_volume(c))
            .build(k)
            .key("sound-enabled"),
    );
    if enabled {
        default = default
            .child(
                row()
                    .key("sound-level")
                    .gap(12.0)
                    .center_y()
                    .child(
                        Slider::new("sound-slider", level)
                            .range(0.0..=1.0)
                            .label("Default volume")
                            .hide_label()
                            .value_text(slider_text.clone())
                            .width(260.0)
                            .on_change(move |s: &mut State, v, done| s.set_default_volume(c, v, done))
                            .build(k),
                    )
                    .child(text(slider_text).font(t.ty.mono).color(k.c.text_base).w(56.0)),
            )
            .child(
                row()
                    .key("sound-actions")
                    .gap(8.0)
                    .child(
                        Button::new("Apply now")
                            .variant(ButtonVariant::Neutral)
                            .disabled(current.is_none())
                            .on_press(move |s: &mut State, _: &mut rune::Tx| s.apply_default_now(c))
                            .build(k)
                            .key("sound-apply"),
                    )
                    .child(
                        Button::new("Use current volume")
                            .variant(ButtonVariant::Neutral)
                            .disabled(current.is_none())
                            .on_press(move |s: &mut State, _: &mut rune::Tx| s.use_current_volume(c))
                            .build(k)
                            .key("sound-use-current"),
                    ),
            );
    } else {
        default = default.child(caption(t, "Off: Windows keeps whatever volume the device had."));
    }

    col()
        .key("sound")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(14.0)
        .child(outputs)
        .child(default)
}
