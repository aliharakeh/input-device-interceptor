//! The window: sidebar, workspace header, signal card, sections, toasts and the settings sheet.

pub mod common;
pub mod gallery;
pub mod icons;
pub mod mappings;
pub mod settings;
pub mod sidebar;
pub mod signal_card;
pub mod sound;
pub mod stream;
pub mod touch;

use rune::{Cx, El, col, row, spacer, text};
use rune_kit::{Badge, SegmentedControl, Toast, ToastRegion};

use crate::state::{Section, Selection, State, ToastAction, ToastKind};
use crate::theme::Theme;
use common::{chip, pill};

/// `AppSpec::view`.
pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    if s.gallery {
        return gallery::view(s, cx);
    }
    let dark = s.is_dark(cx.system_dark());
    if s.settings.reduce_motion {
        cx.reduced_motion(true);
    }
    let t = s.themes.get(dark);
    let mut layer = Vec::new();

    let main = workspace(s, t, &mut layer);
    settings::build(s, t, &mut layer);
    layer.push(toasts(s, t));

    let body = row()
        .key("root-body")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(t.kit.c.bg_base)
        .child(sidebar::build(s, t))
        .child(main);
    rune_kit::root(body, layer)
}

fn workspace(s: &State, t: &Theme, layer: &mut Vec<El>) -> El {
    let mut main = col()
        .key("workspace")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .min_h(0.0)
        .px(24.0)
        .py(20.0)
        .gap(16.0)
        .child(header(s, t))
        .child(signal_card::build(s, t));
    if s.selection != Selection::None {
        main = main.child(tabs(s, t));
        main = main.child(match s.section {
            Section::Stream => stream::build(s, t),
            Section::Mappings => mappings::build(s, t, layer),
            Section::Touch => touch::build(s, t),
            Section::Sound => sound::build(s, t),
        });
    }
    main
}

fn header(s: &State, t: &Theme) -> El {
    let k = &t.kit;
    let mut pills = row().key("header-pills").gap(8.0).center_y();
    let (title, subtitle) = match s.selection {
        Selection::None => (
            "Input Device Interceptor".to_owned(),
            "See what an input device sends, and change what it does.".to_owned(),
        ),
        Selection::Bluetooth(c) => match s.bt_by_container(c) {
            Some(b) => {
                let (label, color) = if b.is_connected {
                    ("Connected", t.status.mapped)
                } else {
                    ("Not connected", k.c.text_muted)
                };
                pills = pills
                    .child(chip(t, label, color))
                    .child(pill(t, b.transport.clone(), false));
                if let Some(v) = s.selected_collections().iter().find_map(|d| d.info.vid_pid.clone()) {
                    pills = pills.child(pill(t, v, true));
                }
                (b.name.clone(), b.input_summary.trim_start_matches("· ").to_owned())
            }
            None => (String::new(), String::new()),
        },
        Selection::Device(id) => match s.device(id) {
            Some(d) => {
                pills = pills.child(chip(t, "Connected", t.status.mapped));
                if d.info.is_bluetooth {
                    pills = pills.child(pill(t, "Bluetooth", false));
                }
                if let Some(v) = &d.info.vid_pid {
                    pills = pills.child(pill(t, v.clone(), true));
                }
                (s.display_name(&d.info), d.info.kind.clone())
            }
            None => (String::new(), String::new()),
        },
    };
    row()
        .key("workspace-header")
        .w_full()
        .gap(16.0)
        .center_y()
        .child(
            col()
                .gap(2.0)
                .min_w(0.0)
                .grow(1.0)
                .child(text(title).font(t.ty.heading).color(k.c.text_base).truncate())
                .child(text(subtitle).font(t.ty.body).color(k.c.text_muted).truncate()),
        )
        .child(spacer())
        .child(pills)
        .child(hide_button(s, t))
}

/// Hides the selected device from the sidebar's lists, or brings it back.
fn hide_button(s: &State, t: &Theme) -> El {
    let Some(key) = s.selected_device_key() else {
        return rune::el();
    };
    let hidden = s.selection_hidden();
    rune_kit::IconButton::new(if hidden { &icons::EYE } else { &icons::EYE_OFF })
        .variant(rune_kit::IconButtonVariant::GhostMuted)
        .label(if hidden { "Unhide device" } else { "Hide device" })
        .on_press(move |s: &mut State| {
            s.set_hidden(key.clone(), !hidden);
            if !hidden {
                s.show_hidden = true;
            }
        })
        .build(&t.kit)
        .key("hide-device")
}

fn tabs(s: &State, t: &Theme) -> El {
    let k = &t.kit;
    let mut order = vec![Section::Stream, Section::Mappings];
    if s.section_available(Section::Touch) {
        order.push(Section::Touch);
    }
    if s.section_available(Section::Sound) {
        order.push(Section::Sound);
    }
    let labels: Vec<&str> = order
        .iter()
        .map(|sec| match sec {
            Section::Stream => "Stream",
            Section::Mappings => "Mappings",
            Section::Touch => "Touch",
            Section::Sound => "Sound",
        })
        .collect();
    let selected = order.iter().position(|x| *x == s.section);
    let mut seg = SegmentedControl::new(&labels, selected)
        .label("Section")
        .as_tabs()
        .width(Some(120.0 * order.len() as f32));
    let count = s.selected_rules().len();
    if count > 0 {
        seg = seg.trailing(1, Badge::new(count.to_string()).mono().build(k));
    }
    let pick = order.clone();
    row().key("section-tabs").w_full().child(
        seg.on_pick(move |s: &mut State, i, _| {
            s.section = pick.get(i).copied().unwrap_or(Section::Stream);
            s.op_select = None;
            s.rule_menu = None;
        })
        .build(k)
        .key("section-control"),
    )
}

fn toasts(s: &State, t: &Theme) -> El {
    let k = &t.kit;
    let mut region = ToastRegion::new();
    for item in &s.toasts {
        let id = item.id;
        let mut toast = Toast::new(format!("toast-{id}"), item.text.clone())
            .width(360.0)
            .wrap_title(true)
            .on_close(move |s: &mut State| s.dismiss_toast(id));
        toast = match item.kind {
            ToastKind::Info => toast,
            ToastKind::Warning => toast.icon(k, k.glyph.circle_x).role("alert"),
            ToastKind::Error => toast.icon(k, k.glyph.circle_x).role("alert"),
        };
        if let Some(ToastAction::UndoDelete) = item.action {
            toast = toast.action(k, "Undo", true, |s: &mut State, _: &mut rune::Tx| s.undo_delete());
        }
        region = region.toast(toast.build(k));
    }
    region.build(k)
}
