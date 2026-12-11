//! `--gallery`: every component of the Signal theme, light and dark side by side.

use rune::{Cx, El, TextEdit, col, el, row, text};
use rune_kit::shell::{Sidebar, SidebarRow};
use rune_kit::{
    Badge, BadgeVariant, Button, ButtonVariant, Callout, CalloutVariant, Cell, Checkbox, Keybind, Progress,
    SegmentedControl, Select, Slider, Spinner, Switch, TableColumn, TextInput, Toast,
};

use super::common::{chip, pill, toggle_chip};
use super::icons;
use crate::state::State;
use crate::theme::{RADIUS_CARD, RADIUS_CONTROL, RADIUS_TILE, Theme};

pub fn view(s: &State, _cx: &mut Cx<State>) -> El {
    row()
        .key("gallery")
        .w_full()
        .h_full()
        .child(panel(s.themes.get(false)))
        .child(panel(s.themes.get(true)))
}

fn panel(t: &Theme) -> El {
    let k = &t.kit;
    let title = |s: &str| text(s.to_owned()).font(t.ty.caption).color(k.c.text_muted).pt(6.0);
    let edit = TextEdit::new("");
    let labels = ["Stream", "Mappings", "Touch"];
    let mut layer = Vec::new();
    let select = Select::new(
        if t.dark { "g-sel-d" } else { "g-sel-l" },
        &["Scroll down", "Scroll up"],
    )
    .current(Some("Scroll down"))
    .build(k, &mut layer);
    let type_row = |label: &str, style: rune::TextStyle| text(label.to_owned()).font(style).color(k.c.text_base);
    let rows = Sidebar::new()
        .label("Gallery")
        .inset(0.0)
        .child(
            SidebarRow::new("Ring")
                .subtitle("Connected · Bluetooth LE")
                .height(44.0)
                .badge("12")
                .selected(true)
                .build(k)
                .key("g-r1"),
        )
        .child(
            SidebarRow::new("Keyboard")
                .subtitle("Keyboard")
                .height(44.0)
                .build(k)
                .key("g-r2"),
        )
        .build(k)
        .h(100.0);
    let sample_table = {
        let r = |a: &str, b: &str, c: &str| {
            row()
                .w_full()
                .h(28.0)
                .px(12.0)
                .gap(12.0)
                .center_y()
                .child(text(a.to_owned()).font(t.ty.mono).color(k.c.text_muted).w(96.0))
                .child(text(b.to_owned()).font(t.ty.body).color(k.c.text_base).w(96.0))
                .child(text(c.to_owned()).font(t.ty.mono).color(k.c.text_base))
        };
        col()
            .w_full()
            .radius(RADIUS_CARD)
            .border(1.0, k.c.border_weak)
            .fill(t.status.surface)
            .child(r("14:02:11.482", "Pressed", "0x00E9"))
            .child(r("14:02:11.610", "Released", "0x00E9"))
    };
    let _ = (Cell::text(""), TableColumn::new("a", "A"));
    let col_a = col()
        .gap(10.0)
        .w(340.0)
        .child(title("Buttons"))
        .child(
            row()
                .gap(8.0)
                .child(
                    Button::new("Contrast")
                        .variant(ButtonVariant::Contrast)
                        .build(k)
                        .key("g-b1"),
                )
                .child(Button::new("Neutral").build(k).key("g-b2"))
                .child(Button::new("Ghost").variant(ButtonVariant::Ghost).build(k).key("g-b3"))
                .child(Button::new("Off").disabled(true).build(k).key("g-b4")),
        )
        .child(title("Controls"))
        .child(
            row()
                .gap(14.0)
                .center_y()
                .child(Switch::new(true).label("On").build(k).key("g-s1"))
                .child(Switch::new(false).label("Off").build(k).key("g-s2")),
        )
        .child(Checkbox::new(true).label("Checkbox").build(k).key("g-c1"))
        .child(
            SegmentedControl::new(&["System", "Light", "Dark"], Some(1))
                .build(k)
                .key("g-seg"),
        )
        .child(SegmentedControl::new(&labels, Some(0)).as_tabs().build(k).key("g-tabs"))
        .child(
            Slider::new("g-slider", 0.5)
                .range(0.0..=1.0)
                .label("Slider")
                .hide_label()
                .width(240.0)
                .build(k),
        )
        .child(select)
        .child(
            TextInput::new(&edit)
                .placeholder("Text input")
                .width(Some(240.0))
                .build(k)
                .key("g-input"),
        )
        .child(
            row()
                .gap(10.0)
                .center_y()
                .child(Spinner::new().build(k))
                .child(Progress::new(Some(0.6)).build(k)),
        )
        .child(title("Keys, chips, pills"))
        .child(row().gap(6.0).child(Keybind::new(&["Ctrl", "Shift", "A"]).build(k)))
        .child(
            row()
                .gap(6.0)
                .child(chip(t, "Mapped", t.status.mapped))
                .child(chip(t, "Blocked", t.status.blocked))
                .child(chip(t, "Default still runs", t.status.default_runs)),
        )
        .child(
            row()
                .gap(6.0)
                .child(chip(t, "Bluetooth", t.status.info))
                .child(pill(t, "046D:C52B", true))
                .child(Badge::new("12").variant(BadgeVariant::Accent).build(k)),
        )
        .child(
            row()
                .gap(8.0)
                .child(toggle_chip(t, "g-tc1", "Applied", true, "", |_| {}))
                .child(toggle_chip(t, "g-tc2", "Movement", false, "", |_| {})),
        );
    let col_b = col()
        .gap(10.0)
        .w(340.0)
        .child(title("Callouts"))
        .child(
            Callout::new()
                .variant(CalloutVariant::Info)
                .title("Info")
                .description("Windows acts on this device's touch.")
                .build(k)
                .key("g-co1"),
        )
        .child(
            Callout::new()
                .variant(CalloutVariant::Success)
                .title("Blocked")
                .description("Touch is restored on Quit.")
                .build(k)
                .key("g-co2"),
        )
        .child(
            Callout::new()
                .variant(CalloutVariant::Warning)
                .title("Needs HidHide")
                .description("A free driver.")
                .build(k)
                .key("g-co3"),
        )
        .child(title("Toast"))
        .child(Toast::new("g-toast", "Copied 12 rows").width(300.0).closable().build(k))
        .child(title("Sidebar rows"))
        .child(rows)
        .child(title("Stream rows"))
        .child(sample_table)
        .child(title("Type scale and radii"))
        .child(type_row("Display 28", t.ty.display))
        .child(type_row("Heading 20", t.ty.heading))
        .child(type_row("Title 15", t.ty.title))
        .child(type_row("Body 13", t.ty.body))
        .child(type_row("Caption 12", t.ty.caption))
        .child(type_row("Mono 0x00E9 12:03:44.120", t.ty.mono))
        .child(
            row()
                .gap(10.0)
                .child(
                    el().size(48.0, 32.0)
                        .radius(RADIUS_CONTROL)
                        .border(1.0, k.c.border_base)
                        .center()
                        .child(text("8".to_owned()).font(t.ty.caption).color(k.c.text_muted)),
                )
                .child(
                    el().size(64.0, 40.0)
                        .radius(RADIUS_CARD)
                        .border(1.0, k.c.border_base)
                        .center()
                        .child(text("14".to_owned()).font(t.ty.caption).color(k.c.text_muted)),
                )
                .child(
                    el().size(64.0, 64.0)
                        .radius(RADIUS_TILE)
                        .border(1.0, k.c.border_base)
                        .center()
                        .child(text("20".to_owned()).font(t.ty.caption).color(t.status.accent)),
                ),
        )
        .child(rune::icon(&icons::KEYBOARD, 16.0).color(k.c.icon_muted));
    let body = row()
        .key(if t.dark { "gallery-dark" } else { "gallery-light" })
        .w_full()
        .h_full()
        .padding(20.0)
        .gap(24.0)
        .fill(k.c.bg_base)
        .child(
            col()
                .gap(0.0)
                .child(
                    text(if t.dark { "Signal · dark" } else { "Signal · light" }.to_owned())
                        .font(t.ty.heading)
                        .color(k.c.text_base),
                )
                .child(col_a),
        )
        .child(col_b.pt(34.0));
    col().grow(1.0).min_w(0.0).h_full().child(rune_kit::root(body, layer))
}
