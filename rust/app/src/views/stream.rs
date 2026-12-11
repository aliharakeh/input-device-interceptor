//! The Stream section: filter chips, search, Copy / Clear / Pause, a virtualised table of the
//! last 2000 inputs, and a detail drawer for the selected row.

use std::borrow::Cow;

use rune::{Align, El, Tx, col, el, row, spacer, text};
use rune_kit::{
    Button, ButtonVariant, Cell, ControlSize, IconButton, IconButtonVariant, Table, TableColumn, TextInput,
};

use super::common::{caption, card, toggle_chip};
use super::icons;
use crate::state::{State, StreamRow, ToastKind};
use crate::theme::Theme;

pub fn build(s: &State, t: &Theme) -> El {
    let k = &t.kit;
    let chips = row()
        .key("stream-filters")
        .gap(8.0)
        .center_y()
        .child(toggle_chip(
            t,
            "filter-applied",
            "Applied",
            s.applied_only,
            "Only inputs Windows acts on or a mapping handled",
            |s: &mut State| {
                s.applied_only = !s.applied_only;
                s.refresh_visible();
            },
        ))
        .child(toggle_chip(
            t,
            "filter-releases",
            "Releases & repeats",
            s.show_releases,
            "Show key releases and auto-repeats",
            |s: &mut State| {
                s.show_releases = !s.show_releases;
                s.refresh_visible();
            },
        ))
        .child(toggle_chip(
            t,
            "filter-movement",
            "Movement",
            s.record_movement,
            "Record pointer, touch and axis movement (merged within 400 ms)",
            |s: &mut State| s.record_movement = !s.record_movement,
        ));

    let search = TextInput::new(&s.search)
        .placeholder("Search the stream")
        .label("Search the stream")
        .width(Some(200.0))
        .on_edit(|s: &mut State| &mut s.search)
        .on_change(|s: &mut State, _| s.refresh_visible())
        .build(k)
        .key("stream-search");

    let tools = row()
        .key("stream-tools")
        .gap(4.0)
        .center_y()
        .child(
            Button::new(if s.paused { "Resume" } else { "Pause" })
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .leading(rune::icon(if s.paused { &icons::PLAY } else { &icons::PAUSE }, 12.0).color(k.c.icon_muted))
                .pressed(s.paused)
                .help("Stop adding rows; the signal card keeps updating")
                .on_press(|s: &mut State| s.paused = !s.paused)
                .build(k)
                .key("stream-pause"),
        )
        .child(
            Button::new("Copy")
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .leading(rune::icon(&icons::COPY, 12.0).color(k.c.icon_muted))
                .help("Copy the visible rows as tab-separated text")
                .on_press(|s: &mut State, tx: &mut Tx| {
                    let rows = s.visible.len();
                    tx.copy(s.tsv());
                    s.toast(
                        format!("Copied {rows} row{}", if rows == 1 { "" } else { "s" }),
                        ToastKind::Info,
                    );
                })
                .build(k)
                .key("stream-copy"),
        )
        .child(
            Button::new("Clear")
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .leading(rune::icon(&icons::CLEAR, 12.0).color(k.c.icon_muted))
                .help("Clear the stream and reset the counters")
                .on_press(|s: &mut State| s.clear_events())
                .build(k)
                .key("stream-clear"),
        );

    let bar = row()
        .key("stream-bar")
        .w_full()
        .flex_wrap()
        .gaps(8.0, 10.0)
        .center_y()
        .child(chips)
        .child(spacer())
        .child(search)
        .child(tools);

    let table = if s.visible.is_empty() { empty(s, t) } else { table(s, t) };
    let mut body = row()
        .key("stream-body")
        .w_full()
        .gap(12.0)
        .grow(1.0)
        .min_h(0.0)
        .child(table);
    if let Some(drawer) = drawer(s, t) {
        body = body.child(drawer);
    }

    col()
        .key("stream")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(12.0)
        .child(bar)
        .child(body)
}

fn empty(s: &State, t: &Theme) -> El {
    let msg = if !s.events.is_empty() {
        "Nothing matches the filters."
    } else if s.paused {
        "Paused. Resume to record new inputs."
    } else {
        "Inputs from this device show up here."
    };
    card(t)
        .key("stream-empty")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .center()
        .gap(4.0)
        .child(text(msg).font(t.ty.body).color(t.kit.c.text_muted))
        .child(if s.record_movement {
            el().h(0.0)
        } else {
            caption(t, "Movement is not recorded. Turn the Movement chip on to see it.")
        })
}

fn table(s: &State, t: &Theme) -> El {
    let k = &t.kit;
    Table::new(
        |s: &State| &s.table,
        |s: &mut State| &mut s.table,
        |s: &State| s.visible.len(),
        |s: &State, i| match s.events.get(s.visible[i]) {
            Some(r) => Cow::Owned(r.seq.to_string()),
            None => Cow::Borrowed("0"),
        },
    )
    .column(TableColumn::new("time", "Time").width(116.0))
    .column(TableColumn::new("action", "Action").width(80.0))
    .column(TableColumn::new("button", "Button").flex(1.0).min(64.0))
    .column(TableColumn::new("code", "Code").width(96.0))
    .column(TableColumn::new("behavior", "Default behavior").flex(1.6).min(80.0))
    .column(TableColumn::new("collection", "Collection").flex(0.8).min(60.0))
    .column(TableColumn::new("details", "Details").flex(1.0).min(60.0))
    .cell(|s: &State, i, col| {
        let Some(r) = s.events.get(s.visible[i]) else {
            return Cell::text("");
        };
        let e = &r.event;
        match col {
            "time" => Cell::text(e.time_text()).mono().muted(),
            "action" => Cell::text(&e.action),
            "button" => Cell::text(&e.name),
            "code" => Cell::text(&e.code).mono(),
            "behavior" => Cell::text(&e.behavior).muted(),
            "collection" => Cell::text(&r.device.kind).muted(),
            _ => Cell::text(&e.details).mono().muted(),
        }
    })
    .on_select(|s: &mut State, id, _| s.detail = id.parse().ok())
    .zebra(true)
    .scroll_bar(true)
    .name("Stream")
    .build(s, k)
    .grow(1.0)
    .shrink()
    .min_w(0.0)
    .min_h(0.0)
    .key("stream-table")
}

/// The detail drawer: every field of the selected row, as the TSV would carry it.
fn drawer(s: &State, t: &Theme) -> Option<El> {
    let k = &t.kit;
    let row_data: &StreamRow = s.row_by_seq(s.detail?)?;
    let e = &row_data.event;
    let field = |label: &str, value: String, mono: bool| {
        col()
            .gap(2.0)
            .child(text(label.to_owned()).font(t.ty.caption).color(k.c.text_muted))
            .child(
                text(if value.is_empty() { "—".to_owned() } else { value })
                    .font(if mono { t.ty.mono } else { t.ty.body })
                    .color(k.c.text_base)
                    .wrap(),
            )
    };
    let close = IconButton::new(&icons::CLOSE)
        .variant(IconButtonVariant::GhostMuted)
        .label("Close details")
        .on_press(|s: &mut State| {
            s.detail = None;
            s.table.clear_selection();
        })
        .build(k)
        .key("drawer-close");
    Some(
        card(t)
            .key("stream-drawer")
            .w(300.0)
            .min_w(220.0)
            .shrink()
            .h_full()
            .min_h(0.0)
            .padding(16.0)
            .gap(12.0)
            .child(
                row()
                    .w_full()
                    .center_y()
                    .child(text("Details").font(t.ty.title).color(k.c.text_base))
                    .child(spacer())
                    .child(close),
            )
            .child(field("Time", e.time_text(), true))
            .child(field("Action", e.action.clone(), false))
            .child(field("Button", e.name.clone(), false))
            .child(field("Code", e.code.clone(), true))
            .child(field("Default behavior", e.behavior.clone(), false))
            .child(field("Device", row_data.device.display(), false))
            .child(field(
                "VID:PID",
                row_data.device.vid_pid.clone().unwrap_or_default(),
                true,
            ))
            .child(field("Details", e.details.clone(), true))
            .child(field(
                "Trigger",
                e.trigger_id
                    .as_deref()
                    .map(idi_core::triggers::describe)
                    .unwrap_or_default(),
                false,
            )),
    )
}

/// Right-aligned numeric text helper kept for column experiments.
#[allow(dead_code)]
fn right(s: &str) -> El {
    text(s.to_owned()).align(Align::End)
}
