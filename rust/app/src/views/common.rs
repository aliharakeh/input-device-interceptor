//! Small building blocks shared by the views: cards, chips, pills, toggle chips and dots.

use rune::{Color, El, col, el, row, text};
use rune_kit::{Badge, BadgeVariant};

use crate::state::State;
use crate::theme::{RADIUS_CARD, Theme};

/// A raised card: surface fill, hairline border, 14 pt corners.
pub fn card(t: &Theme) -> El {
    col()
        .fill(t.status.surface)
        .border(1.0, t.kit.c.border_weak)
        .radius(RADIUS_CARD)
}

/// A status chip: a wash of `color` with the colour as ink and a soft border.
pub fn chip(t: &Theme, label: impl Into<String>, color: Color) -> El {
    let (fill, ink, border) = t.chip(color);
    Badge::new(label).colors(fill, ink, Some(border)).build(&t.kit)
}

/// A neutral pill (device facts: transport, VID:PID).
pub fn pill(t: &Theme, label: impl Into<String>, mono: bool) -> El {
    let b = Badge::new(label).variant(BadgeVariant::Subtle);
    (if mono { b.mono() } else { b }).build(&t.kit)
}

/// A filled dot.
pub fn dot(color: Color, size: f32) -> El {
    el().size(size, size).radius(size / 2.0).fill(color)
}

/// An outlined dot (a device that is not connected).
pub fn ring(color: Color, size: f32) -> El {
    el().size(size, size).radius(size / 2.0).border(1.5, color)
}

/// A rounded toggle chip: accent wash when on. `on_press` flips the state it shows.
pub fn toggle_chip(t: &Theme, key: &str, label: &str, on: bool, help: &str, on_press: fn(&mut State)) -> El {
    let k = &t.kit;
    let accent = t.status.accent;
    row()
        .key(key.to_owned())
        .role("checkbox")
        .checked(on)
        .label(label.to_owned())
        .help(help.to_owned())
        .focusable(true)
        .h(28.0)
        .px(12.0)
        .center_y()
        .gap(6.0)
        .radius(14.0)
        .fill(if on {
            accent.alpha(if t.dark { 0.16 } else { 0.12 })
        } else {
            Color::TRANSPARENT
        })
        .border(1.0, if on { accent.alpha(0.55) } else { k.c.border_base })
        .hover(if on { accent.alpha(0.22) } else { k.c.hover })
        .on_press(on_press)
        .child(
            text(label.to_owned())
                .font(t.ty.body_medium)
                .color(if on { accent } else { k.c.text_muted })
                .a11y_hidden(),
        )
}

/// A muted caption.
pub fn caption(t: &Theme, s: impl Into<String>) -> El {
    text(s.into()).font(t.ty.caption).color(t.kit.c.text_muted)
}

/// Body text in the default ink.
pub fn body(t: &Theme, s: impl Into<String>) -> El {
    text(s.into()).font(t.ty.body).color(t.kit.c.text_base)
}

/// A labelled line of the signal card: a muted label and its value.
pub fn fact(t: &Theme, key: &str, label: &str, value: El) -> El {
    row()
        .key(key.to_owned())
        .w_full()
        .gap(12.0)
        .items_start()
        .child(
            text(label.to_owned())
                .font(t.ty.caption)
                .color(t.kit.c.text_muted)
                .w(64.0)
                .pt(2.0),
        )
        .child(value.grow(1.0).min_w(0.0))
}
