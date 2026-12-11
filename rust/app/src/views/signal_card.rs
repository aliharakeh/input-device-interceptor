//! The signal card: a big keycap / gesture tile that springs in on every new input, what the
//! input is, what Windows does with it, the mapping result, status chips and "Remap this".

use idi_core::model::InputEvent;
use rune::{Align, El, Transition, col, el, row, spacer, text};
use rune_kit::{Button, ButtonVariant, Spinner};

use super::common::{body, caption, card, chip, fact};
use crate::state::{Section, Selection, Signal, State};
use crate::theme::{RADIUS_TILE, Theme};

/// What the status chips of a signal say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChipKind {
    Mapped,
    Blocked,
    DefaultRuns,
}

/// The mapping facts of an event, read from the texts the input thread already rewrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub chips: Vec<ChipKind>,
    /// What Windows does.
    pub windows: String,
    /// The mapping line.
    pub mapping: String,
}

pub fn outcome(e: &InputEvent) -> Outcome {
    if let Some(rest) = e.behavior.strip_prefix("Mapped to ") {
        let summary = rest.split(';').next().unwrap_or(rest).trim().to_owned();
        if rest.contains("Windows default blocked") {
            let inner = rest
                .split_once('(')
                .map(|(_, tail)| tail.trim_end_matches(')').to_owned())
                .unwrap_or_default();
            return Outcome {
                chips: vec![ChipKind::Mapped, ChipKind::Blocked],
                windows: format!("Blocked — its default action doesn't run ({inner})"),
                mapping: summary,
            };
        }
        let inner = rest
            .split_once(": ")
            .map(|(_, tail)| tail.to_owned())
            .unwrap_or_default();
        return Outcome {
            chips: vec![ChipKind::Mapped, ChipKind::DefaultRuns],
            windows: format!("Still runs — {inner}"),
            mapping: summary,
        };
    }
    Outcome {
        chips: if e.is_applied {
            vec![ChipKind::DefaultRuns]
        } else {
            Vec::new()
        },
        windows: e.behavior.clone(),
        mapping: if e.trigger_id.is_some() {
            "Not mapped yet".to_owned()
        } else {
            "Can't be mapped".to_owned()
        },
    }
}

/// The short text on the tile: a key's own name, an arrow for a swipe, initials otherwise.
pub fn tile_glyph(e: &InputEvent) -> String {
    let name = e.name.trim();
    let lower = name.to_lowercase();
    for (word, arrow) in [("up", "↑"), ("down", "↓"), ("left", "←"), ("right", "→")] {
        if (lower.contains("swipe") || lower.contains("drag") || lower.contains("scroll") || lower.contains("wheel"))
            && lower.split_whitespace().any(|w| w == word)
        {
            return arrow.to_owned();
        }
    }
    if lower.contains("tap") {
        return "•".to_owned();
    }
    if name.chars().count() <= 3 {
        return name.to_uppercase();
    }
    let initials: String = name
        .split(|c: char| !c.is_alphanumeric())
        .filter_map(|w| w.chars().next())
        .take(3)
        .collect();
    initials.to_uppercase()
}

pub fn build(s: &State, t: &Theme) -> El {
    match (&s.selection, &s.last) {
        (Selection::None, _) => message_card(
            t,
            "Choose a device",
            "Pick a Bluetooth device or an input on the left to see what it sends.",
            false,
        ),
        (_, None) => message_card(
            t,
            "Waiting for input…",
            "Press a button, scroll or swipe on the device. The last input shows up here.",
            true,
        ),
        (_, Some(sig)) => signal(s, t, sig),
    }
}

fn message_card(t: &Theme, title: &str, hint: &str, waiting: bool) -> El {
    let k = &t.kit;
    card(t).key("signal-card").w_full().px(20.0).py(18.0).child(
        row()
            .gap(20.0)
            .center_y()
            .child(
                el().key("tile-empty")
                    .size(88.0, 88.0)
                    .radius(RADIUS_TILE)
                    .border(1.5, k.c.border_base)
                    .center()
                    .child(if waiting {
                        Spinner::new().size(22.0).build(k)
                    } else {
                        text("?").font(t.ty.mono_display).color(k.c.text_faint)
                    }),
            )
            .child(
                col()
                    .gap(4.0)
                    .grow(1.0)
                    .min_w(0.0)
                    .child(text(title.to_owned()).font(t.ty.title).color(k.c.text_base))
                    .child(text(hint.to_owned()).font(t.ty.body).color(k.c.text_muted).wrap()),
            ),
    )
}

fn signal(s: &State, t: &Theme, sig: &Signal) -> El {
    let k = &t.kit;
    let e = &sig.event;
    let out = outcome(e);
    let has_rule = e
        .trigger_id
        .as_ref()
        .is_some_and(|id| s.selected_rules().iter().any(|r| &r.trigger_id == id));

    let tile = el()
        .key(format!("tile-{}", sig.seq))
        .absolute(0.0, 0.0)
        .size(88.0, 88.0)
        .radius(RADIUS_TILE)
        .fill(t.status.raised)
        .border(1.0, k.c.border_base)
        .shadow(0.0, 0.0, t.status.accent.alpha(0.0))
        .shadow(2.0, 10.0, k.c.black.alpha(if t.dark { 0.35 } else { 0.10 }))
        .center()
        .transition(Transition::asymmetric(
            Transition::scale(0.9)
                .combined(Transition::opacity())
                .springs(rune::SpringPair::new(
                    crate::theme::Theme::snappy(),
                    crate::theme::Theme::snappy(),
                )),
            Transition::opacity(),
        ))
        .child(
            text(tile_glyph(e))
                .font(t.ty.mono_display)
                .color(t.status.accent)
                .align(Align::Center),
        );
    // The slot keeps its size while the old tile leaves and the new one springs in.
    let slot = el().key("tile-slot").size(88.0, 88.0).child(tile);

    let mut chips = row().key("signal-chips").gap(6.0);
    for c in &out.chips {
        let (label, color) = match c {
            ChipKind::Mapped => ("Mapped", t.status.mapped),
            ChipKind::Blocked => ("Blocked", t.status.blocked),
            ChipKind::DefaultRuns => ("Default still runs", t.status.default_runs),
        };
        chips = chips.child(chip(t, label, color));
    }
    if out.chips.is_empty() {
        chips = chips.child(chip(t, "Windows ignores it", k.c.text_muted));
    }

    let mapped_ink = if out.chips.contains(&ChipKind::Mapped) {
        k.c.text_base
    } else {
        k.c.text_muted
    };
    let facts = col()
        .key("signal-facts")
        .gap(4.0)
        .w_full()
        .child(fact(
            t,
            "fact-input",
            "It is",
            row()
                .gap(8.0)
                .child(
                    text(e.action.clone())
                        .font(t.ty.body_medium)
                        .color(k.c.text_base)
                        .truncate(),
                )
                .child(text(e.code.clone()).font(t.ty.mono).color(k.c.text_muted)),
        ))
        .child(fact(t, "fact-windows", "Windows", body(t, out.windows.clone()).wrap()))
        .child(fact(
            t,
            "fact-mapping",
            "Mapping",
            text(out.mapping.clone()).font(t.ty.body).color(mapped_ink).wrap(),
        ));

    let remap = Button::new(if has_rule { "Edit mapping" } else { "Remap this" })
        .variant(ButtonVariant::Contrast)
        .disabled(s.last_mappable.is_none())
        .help(match &s.last_mappable {
            Some(m) => format!(
                "Create or open a mapping for {}",
                idi_core::triggers::describe(&m.trigger_id)
            ),
            None => "This input can't be mapped".to_owned(),
        })
        .on_press(|s: &mut State| {
            if let Some(id) = s.remap_last() {
                s.section = Section::Mappings;
                s.op_select = None;
                s.rule_menu = None;
                s.focus_rule = Some(id);
            }
        })
        .build(k)
        .key("remap-this");

    card(t).key("signal-card").w_full().px(20.0).py(18.0).child(
        row().gap(20.0).items_start().child(slot).child(
            col()
                .gap(10.0)
                .grow(1.0)
                .min_w(0.0)
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .gap(10.0)
                        .child(text(e.name.clone()).font(t.ty.title).color(k.c.text_base).truncate())
                        .child(
                            text(sig.device_line.clone())
                                .font(t.ty.caption)
                                .color(k.c.text_faint)
                                .truncate(),
                        )
                        .child(spacer())
                        .child(
                            text(e.time_text())
                                .font(t.ty.mono_small)
                                .color(k.c.text_faint)
                                .key("signal-time"),
                        ),
                )
                .child(facts)
                .child(row().w_full().center_y().justify_between().child(chips).child(remap))
                .child(if e.details.is_empty() {
                    el().h(0.0)
                } else {
                    caption(t, e.details.clone()).key("signal-details")
                }),
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use idi_core::model::{DeviceId, EventTime};

    fn ev(name: &str, behavior: &str, trigger: Option<&str>, applied: bool) -> InputEvent {
        InputEvent {
            time: EventTime::default(),
            device: DeviceId(1),
            action: "Pressed".into(),
            name: name.into(),
            code: "0x1".into(),
            behavior: behavior.into(),
            details: String::new(),
            is_minor: false,
            is_movement: false,
            is_relative: false,
            dx: 0,
            dy: 0,
            reports: 1,
            is_applied: applied,
            trigger_id: trigger.map(str::to_owned),
        }
    }

    #[test]
    fn tile_text_is_a_key_name_an_arrow_or_initials() {
        assert_eq!(tile_glyph(&ev("A", "", None, false)), "A");
        assert_eq!(tile_glyph(&ev("F12", "", None, false)), "F12");
        assert_eq!(tile_glyph(&ev("Swipe up", "", None, false)), "↑");
        assert_eq!(tile_glyph(&ev("Mouse wheel left", "", None, false)), "←");
        assert_eq!(tile_glyph(&ev("Tap", "", None, false)), "•");
        assert_eq!(tile_glyph(&ev("Volume Up", "", None, false)), "VU");
        assert_eq!(tile_glyph(&ev("Left button", "", None, false)), "LB");
    }

    #[test]
    fn mapped_and_blocked_events_get_their_chips_and_lines() {
        let blocked = ev(
            "Volume Up",
            "Mapped to Scroll down 3; Windows default blocked (Raises the volume)",
            Some("key:AF"),
            true,
        );
        let o = outcome(&blocked);
        assert_eq!(o.chips, vec![ChipKind::Mapped, ChipKind::Blocked]);
        assert_eq!(o.mapping, "Scroll down 3");
        assert!(o.windows.contains("Raises the volume"));

        let runs = ev(
            "Left",
            "Mapped to Ctrl+C; Windows default still runs: Clicks",
            Some("mouse:0001"),
            true,
        );
        let o = outcome(&runs);
        assert_eq!(o.chips, vec![ChipKind::Mapped, ChipKind::DefaultRuns]);
        assert!(o.windows.ends_with("Clicks"));

        let plain = ev("Left", "Clicks what is under the pointer", Some("mouse:0001"), true);
        let o = outcome(&plain);
        assert_eq!(o.chips, vec![ChipKind::DefaultRuns]);
        assert_eq!(o.mapping, "Not mapped yet");
        let unmappable = ev("Odd", "Nothing", None, false);
        let o = outcome(&unmappable);
        assert!(o.chips.is_empty());
        assert_eq!(o.mapping, "Can't be mapped");
    }
}
