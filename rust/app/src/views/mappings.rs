//! The Mappings section: one sentence per rule ("When ⟨trigger⟩ do ⟨action⟩"), its parameter
//! (scroll notches or a recorded shortcut), "Block Windows default", and a ⋯ menu.

use idi_core::mapping::{MappingOperation, MappingOptions, MappingRule};
use idi_core::model::Guid;
use idi_core::text;
use rune::{El, Shortcut, ShortcutError, Tx, col, el, row, spacer, text as txt};
use rune_kit::{IconButton, IconButtonVariant, Menu, MenuItem, Select, ShortcutRecorder, Slider, Switch};

use super::common::{caption, card};
use super::icons;
use crate::keymap;
use crate::state::State;
use crate::theme::Theme;

const NOTCH_MIN: f64 = 0.1;
const NOTCH_MAX: f64 = 100.0;

/// Slider position (0..1) of a notch amount, on a log scale: 0.1 to 100 is three decades.
pub fn slider_of(notches: f64) -> f32 {
    let n = notches.clamp(NOTCH_MIN, NOTCH_MAX);
    ((n / NOTCH_MIN).ln() / (NOTCH_MAX / NOTCH_MIN).ln()) as f32
}

/// Notches for a slider position, rounded to a pleasant step (0.1 below 2, 0.5 below 10, whole above).
pub fn notches_of(position: f32) -> f64 {
    let raw = NOTCH_MIN * (NOTCH_MAX / NOTCH_MIN).powf(f64::from(position.clamp(0.0, 1.0)));
    let step = if raw < 2.0 {
        0.1
    } else if raw < 10.0 {
        0.5
    } else {
        1.0
    };
    ((raw / step).round() * step).clamp(NOTCH_MIN, NOTCH_MAX)
}

pub fn build(s: &State, t: &Theme, layer: &mut Vec<El>) -> El {
    let k = &t.kit;
    let rules = s.selected_rules();
    let options: Vec<(String, String)> = s.trigger_options();
    let mut labels: Vec<&str> = options.iter().map(|(_, l)| l.as_str()).collect();
    if labels.is_empty() {
        // Nothing suggested for this kind of device and no input seen yet. Choosing this line
        // matches no trigger, so it only closes the list.
        labels.push("Press a button on the device first");
    }
    let add = Select::new("add-trigger", &labels)
        .label("Add mapping")
        .placeholder("+ Add mapping")
        .current(None)
        .open(s.add_open)
        .on_toggle(|s: &mut State| s.add_open = !s.add_open)
        .on_close(|s: &mut State| s.add_open = false)
        .on_choose(|s: &mut State, label: &str, _: &mut Tx| {
            s.add_open = false;
            let id = s
                .trigger_options()
                .into_iter()
                .find(|(_, l)| l == label)
                .map(|(id, _)| id);
            if let Some(id) = id
                && let Some(rule) = s.add_rule(&id)
            {
                s.focus_rule = Some(rule);
            }
        })
        // No `.key()` here: the popup anchors to the trigger's own key (`add-trigger-trigger`).
        .build(k, layer);

    let header = row()
        .key("mappings-header")
        .w_full()
        .flex_wrap()
        .center_y()
        .gaps(8.0, 12.0)
        .child(
            col()
                .gap(2.0)
                .shrink()
                .child(txt("Mappings".to_owned()).font(t.ty.title).color(k.c.text_base))
                .child(
                    caption(
                        t,
                        if s.mappings_enabled {
                            "Rules run while the master Mappings switch is on."
                        } else {
                            "The master Mappings switch is off: no rule runs."
                        },
                    )
                    .wrap(),
                ),
        )
        .child(spacer())
        .child(el().w(240.0).child(add));

    let mut list = col().key("mappings-list").w_full().gap(10.0);
    if rules.is_empty() {
        list = list.child(empty(s, t));
    } else {
        for r in rules {
            list = list.child(rule_row(s, t, r, layer));
        }
    }
    col()
        .key("mappings")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(12.0)
        .child(header)
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(rune::ScrollSpec { stick_bottom: false })
                .child(list),
        )
}

fn empty(s: &State, t: &Theme) -> El {
    card(t)
        .key("mappings-empty")
        .w_full()
        .py(28.0)
        .px(20.0)
        .gap(4.0)
        .center()
        .child(
            txt(format!("No mappings for {} yet.", s.selected_name()))
                .font(t.ty.body_medium)
                .color(t.kit.c.text_base),
        )
        .child(
            txt(
                "Press a button or swipe on it, then choose “Remap this” — or pick a trigger from “+ Add mapping”."
                    .to_owned(),
            )
            .font(t.ty.body)
            .color(t.kit.c.text_muted)
            .wrap(),
        )
}

fn sentence_word(t: &Theme, w: &str) -> El {
    txt(w.to_owned()).font(t.ty.body).color(t.kit.c.text_muted)
}

fn rule_row(s: &State, t: &Theme, r: &MappingRule, layer: &mut Vec<El>) -> El {
    let k = &t.kit;
    let id = r.id;
    let focused = s.focus_rule == Some(id);
    let labels: Vec<&str> = MappingOptions::OPERATIONS.iter().map(|(l, _)| *l).collect();
    let current_label = r.operation.label();

    let enabled = Switch::new(r.enabled)
        .label(format!("Enable mapping for {}", r.trigger_label()))
        .hide_label()
        .on_toggle(move |s: &mut State| s.toggle_enabled(id))
        .build(k)
        .key(format!("rule-enabled-{id}"));

    let op = Select::new(format!("op-{id}"), &labels)
        .label("Action")
        .current(Some(current_label))
        .open(s.op_select == Some(id))
        .on_toggle(move |s: &mut State| s.op_select = if s.op_select == Some(id) { None } else { Some(id) })
        .on_close(|s: &mut State| s.op_select = None)
        .on_choose(move |s: &mut State, v: &str, _: &mut Tx| {
            s.op_select = None;
            if let Some((_, op)) = MappingOptions::OPERATIONS.iter().find(|(l, _)| *l == v) {
                s.set_operation(id, *op);
            }
        })
        .build(k, layer);

    let menu_open = s.rule_menu == Some(id);
    let more = IconButton::new(&icons::MORE)
        .variant(IconButtonVariant::GhostMuted)
        .label("Mapping actions")
        .expanded(menu_open)
        .on_press(move |s: &mut State| s.rule_menu = if s.rule_menu == Some(id) { None } else { Some(id) })
        .build(k)
        .key(format!("rule-more-{id}"));
    let menu = Menu::new(format!("rule-menu-{id}"))
        .trigger(more)
        .item(MenuItem::new("Duplicate").on_select(move |s: &mut State| {
            s.rule_menu = None;
            s.duplicate_rule(id);
        }))
        .item(MenuItem::new("Delete").on_select(move |s: &mut State| {
            s.rule_menu = None;
            s.delete_rule(id);
        }))
        .open(menu_open)
        .on_close(|s: &mut State| s.rule_menu = None)
        .build(k, layer);

    let sentence = row()
        .key(format!("rule-sentence-{id}"))
        .gap(8.0)
        .center_y()
        .grow(1.0)
        .min_w(0.0)
        .child(sentence_word(t, "When"))
        .child(
            txt(r.trigger_label())
                .font(t.ty.body_medium)
                .color(if r.enabled { k.c.text_base } else { k.c.text_muted })
                .truncate(),
        )
        .child(sentence_word(t, "do"))
        .child(op);

    let line1 = row()
        .w_full()
        .gap(12.0)
        .center_y()
        .child(enabled)
        .child(sentence)
        .child(menu);

    let mut params = row()
        .key(format!("rule-params-{id}"))
        .w_full()
        .flex_wrap()
        .gaps(8.0, 16.0)
        .center_y()
        .pl(48.0);
    match r.operation {
        MappingOperation::ScrollUp | MappingOperation::ScrollDown => {
            params = params.child(scroll_control(t, r));
        }
        MappingOperation::Keyboard => {
            params = params.child(shortcut_control(s, t, r));
        }
        MappingOperation::BlockOnly => {
            params = params.child(caption(t, "Only blocks Windows' default for this input."));
        }
    }
    params = params.child(spacer()).child(block_switch(t, r));

    card(t)
        .key(format!("rule-{id}"))
        .w_full()
        .px(14.0)
        .py(12.0)
        .gap(10.0)
        .border(
            1.0,
            if focused {
                t.status.accent.alpha(0.6)
            } else {
                k.c.border_weak
            },
        )
        .child(line1)
        .child(params)
}

fn scroll_control(t: &Theme, r: &MappingRule) -> El {
    let id = r.id;
    let notches = r.scroll_amount;
    let text_value = format!(
        "{} notch{}",
        text::fixed(notches, 2),
        if (notches - 1.0).abs() < 1e-9 { "" } else { "es" }
    );
    row()
        .gap(12.0)
        .center_y()
        .child(
            Slider::new(format!("scroll-{id}"), slider_of(notches))
                .range(0.0..=1.0)
                .label("Scroll amount in notches")
                .hide_label()
                .value_text(text_value.clone())
                .width(220.0)
                .on_change(move |s: &mut State, v, done| s.set_scroll_amount(id, notches_of(v), done))
                .build(&t.kit),
        )
        .child(txt(text_value).font(t.ty.mono).color(t.kit.c.text_base).w(104.0))
}

fn shortcut_control(s: &State, t: &Theme, r: &MappingRule) -> El {
    let id = r.id;
    let k = &t.kit;
    // The whole shortcut as text: the recorder stays empty for keys it can't express.
    let mut out = row().key(format!("rule-key-{id}")).gap(8.0).center_y().flex_wrap();
    if let Some(state) = s.recorders.get(&id) {
        out = out.child(recorder(t, id, state));
    }
    out.child(txt(r.key_combo_text()).font(t.ty.mono).color(k.c.text_base))
}

fn recorder(t: &Theme, id: Guid, state: &rune_kit::ShortcutRecorderState) -> El {
    let k = &t.kit;
    ShortcutRecorder::new(format!("recorder-{id}"), state, move |s: &mut State| {
        s.recorders
            .entry(id)
            .or_insert_with(|| rune_kit::ShortcutRecorderState::new(None))
    })
    .label("Keyboard shortcut to send")
    .allow_unmodified()
    .width(200.0)
    .error_message(|_, shortcut| match shortcut {
        Some(_) => "That key can't be sent by a mapping.".to_owned(),
        None => "A keyboard shortcut needs a key.".to_owned(),
    })
    .on_change(move |s: &mut State, shortcut: Option<&Shortcut>, _tx: &mut Tx| {
        let Some(sc) = shortcut else {
            return Err(ShortcutError::InvalidAccelerator(String::new()));
        };
        match keymap::parse(&sc.to_string()) {
            Some((ctrl, alt, shift, win, vk)) => {
                s.set_shortcut(id, (ctrl, alt, shift, win), vk);
                Ok(())
            }
            None => Err(ShortcutError::InvalidAccelerator(sc.to_string())),
        }
    })
    .build(k)
}

fn block_switch(t: &Theme, r: &MappingRule) -> El {
    let id = r.id;
    let can = r.can_block();
    let mut sw = Switch::new(r.block_default && can)
        .label("Block Windows default")
        .on_toggle(move |s: &mut State| s.toggle_block(id));
    if !can {
        sw = sw.state(rune_kit::State::Disabled);
    }
    // A disabled switch explains itself: the tooltip is core's "why it can't be blocked" text.
    row()
        .key(format!("rule-block-{id}"))
        .help(r.block_hint())
        .child(sw.build(&t.kit))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slider_positions_cover_0_1_to_100_notches_on_a_log_scale() {
        assert!((slider_of(0.1) - 0.0).abs() < 1e-6);
        assert!((slider_of(100.0) - 1.0).abs() < 1e-6);
        assert!((slider_of(3.0) - 0.4924).abs() < 0.001);
        assert_eq!(notches_of(0.0), 0.1);
        assert_eq!(notches_of(1.0), 100.0);
    }

    #[test]
    fn notches_round_to_steps_and_round_trip_close_to_the_input() {
        for n in [0.1, 0.5, 1.0, 2.5, 3.0, 7.5, 12.0, 50.0, 100.0] {
            let back = notches_of(slider_of(n));
            assert!((back - n).abs() <= n.max(1.0) * 0.06, "{n} -> {back}");
        }
        assert_eq!(notches_of(slider_of(3.0)), 3.0);
        assert!(notches_of(0.5) > 0.1 && notches_of(0.5) < 100.0);
    }
}
