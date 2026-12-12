//! The sidebar: Bluetooth devices (expandable to their input collections), "Other inputs",
//! and at the bottom the master Mappings switch and Settings.

use idi_core::model::BluetoothDevice;
use rune::{El, Transition, col, el, row, text};
use rune_kit::shell::{Sidebar, SidebarRow, SidebarSection};
use rune_kit::{IconButton, IconButtonVariant, Switch};

use super::common::{dot, ring};
use super::icons;
use crate::state::{DeviceRow, PulseKey, Selection, State};
use crate::theme::Theme;

pub const WIDTH: f32 = 280.0;

pub fn build(s: &State, t: &Theme) -> El {
    let k = &t.kit;
    let mut bluetooth = Vec::new();
    let mut hidden = Vec::new();
    for b in &s.bluetooth {
        if s.is_bt_hidden(b.container_id) {
            hidden.push(hidden_bt_row(s, t, b));
            continue;
        }
        bluetooth.push(bt_row(s, t, b));
        if s.expanded.contains(&b.container_id) {
            for d in s.collections_of(b.container_id) {
                bluetooth.push(collection_row(s, t, d));
            }
        }
    }
    let mut others = Vec::new();
    for d in s.other_inputs() {
        if s.is_dev_hidden(d) {
            hidden.push(hidden_dev_row(s, t, d));
        } else {
            others.push(other_row(s, t, d));
        }
    }
    let visible_bt = s.bluetooth.iter().filter(|b| !s.is_bt_hidden(b.container_id)).count();

    let mut sidebar = Sidebar::new()
        .label("Devices")
        .inset(8.0)
        .header_padding(8.0, 4.0)
        .row_gap(2.0);
    sidebar = sidebar.section(
        SidebarSection::new("Bluetooth")
            .count(visible_bt)
            .rows(if bluetooth.is_empty() {
                vec![empty_row(t, "No paired Bluetooth devices")]
            } else {
                bluetooth
            }),
    );
    sidebar = sidebar.section(
        SidebarSection::new("Other inputs")
            .count(others.len())
            .rows(if others.is_empty() {
                vec![empty_row(t, "Nothing else is sending input")]
            } else {
                others
            }),
    );
    if !hidden.is_empty() {
        sidebar = sidebar.section(
            SidebarSection::new("Hidden")
                .count(hidden.len())
                .collapsed(!s.show_hidden)
                .on_toggle(|s: &mut State, _| s.show_hidden = !s.show_hidden)
                .rows(hidden),
        );
    }
    sidebar = sidebar.footer(footer(s, t));

    col()
        .key("sidebar")
        .w(WIDTH)
        .h_full()
        .min_h(0.0)
        .fill(t.status.surface)
        .border(1.0, k.c.border_weak)
        .child(brand(t))
        .child(sidebar.build(k).grow(1.0).min_h(0.0))
}

fn brand(t: &Theme) -> El {
    row()
        .key("brand")
        .w_full()
        .px(18.0)
        .pt(16.0)
        .pb(6.0)
        .gap(10.0)
        .center_y()
        .child(
            el().size(22.0, 22.0)
                .radius(7.0)
                .fill(t.status.raised)
                .border(1.0, t.kit.c.border_base)
                .center()
                .child(
                    el().size(10.0, 10.0)
                        .radius(5.0)
                        .border(1.5, t.status.accent)
                        .center()
                        .child(dot(t.status.accent, 3.0)),
                ),
        )
        .child(
            text("Input Device Interceptor")
                .font(t.ty.body_medium)
                .color(t.kit.c.text_base)
                .truncate(),
        )
}

fn empty_row(t: &Theme, label: &str) -> El {
    text(label.to_owned())
        .font(t.ty.caption)
        .color(t.kit.c.text_faint)
        .px(10.0)
        .py(6.0)
}

/// A device's dot with its accent pulse ring behind it.
fn status_dot(s: &State, t: &Theme, key: PulseKey, connected: bool, base: rune::Color) -> El {
    let dotted = if connected {
        dot(base, 8.0)
    } else {
        ring(t.kit.c.icon_faint, 8.0)
    };
    let mut stack = el().size(16.0, 16.0).center().child(dotted);
    if let Some((seq, _)) = s.pulses.get(&key) {
        stack = stack.child(
            el().key(format!("pulse-{seq}"))
                .absolute(0.0, 0.0)
                .size(16.0, 16.0)
                .radius(8.0)
                .border(1.5, t.status.accent)
                .transition(Transition::asymmetric(
                    Transition::scale(0.9).combined(Transition::opacity()),
                    Transition::scale(1.1).combined(Transition::opacity()),
                ))
                .a11y_hidden(),
        );
    }
    stack
}

fn bt_row(s: &State, t: &Theme, b: &BluetoothDevice) -> El {
    let c = b.container_id;
    let expanded = s.expanded.contains(&c);
    let selected = s.selection == Selection::Bluetooth(c);
    let chevron = IconButton::new(&icons::CHEVRON)
        .variant(IconButtonVariant::GhostMuted)
        .control_size(rune_kit::ControlSize::Mini)
        .label(if expanded { "Hide inputs" } else { "Show inputs" })
        .expanded(expanded)
        .on_press(move |s: &mut State| {
            if !s.expanded.remove(&c) {
                s.expanded.insert(c);
            }
        })
        .build(&t.kit)
        .key(format!("bt-expand-{c}"))
        .rotate(if expanded { std::f32::consts::FRAC_PI_2 } else { 0.0 });
    let mut r = SidebarRow::new(b.name.clone())
        .height(46.0)
        .avatar(status_dot(s, t, PulseKey::Bluetooth(c), b.is_connected, t.status.info))
        .subtitle(b.status())
        .selected(selected)
        .trailing(chevron)
        .on_select(move |s: &mut State, _| s.select(Selection::Bluetooth(c)));
    if b.event_count > 0 {
        r = r.badge(count_text(b.event_count));
    }
    r.build(&t.kit).key(format!("bt-{c}"))
}

fn collection_row(s: &State, t: &Theme, d: &DeviceRow) -> El {
    let id = d.id;
    let mut r = SidebarRow::new(d.info.kind.clone())
        .depth(1)
        .avatar(status_dot(s, t, PulseKey::Device(id), true, t.kit.c.icon_muted))
        .selected(s.selection == Selection::Device(id))
        .on_select(move |s: &mut State, _| s.select(Selection::Device(id)));
    if d.count > 0 {
        r = r.badge(count_text(d.count));
    }
    r.build(&t.kit).key(format!("dev-{}", id.0)).help(d.info.tooltip())
}

fn other_row(s: &State, t: &Theme, d: &DeviceRow) -> El {
    let id = d.id;
    let mut r = SidebarRow::new(s.display_name(&d.info))
        .height(46.0)
        .avatar(status_dot(s, t, PulseKey::Device(id), true, t.kit.c.icon_muted))
        .subtitle(d.info.kind.clone())
        .selected(s.selection == Selection::Device(id))
        .on_select(move |s: &mut State, _| s.select(Selection::Device(id)));
    if d.count > 0 {
        r = r.badge(count_text(d.count));
    }
    r.build(&t.kit).key(format!("dev-{}", id.0)).help(d.info.tooltip())
}

fn unhide_button(t: &Theme, key: String, el_key: String) -> El {
    IconButton::new(&icons::EYE)
        .variant(IconButtonVariant::GhostMuted)
        .control_size(rune_kit::ControlSize::Mini)
        .label("Unhide")
        .on_press(move |s: &mut State| s.set_hidden(key.clone(), false))
        .build(&t.kit)
        .key(el_key)
}

fn hidden_bt_row(s: &State, t: &Theme, b: &BluetoothDevice) -> El {
    let c = b.container_id;
    SidebarRow::new(b.name.clone())
        .height(46.0)
        .avatar(status_dot(
            s,
            t,
            PulseKey::Bluetooth(c),
            b.is_connected,
            t.kit.c.icon_faint,
        ))
        .subtitle(b.status())
        .selected(s.selection == Selection::Bluetooth(c))
        .trailing(unhide_button(t, b.device_key(), format!("unhide-bt-{c}")))
        .on_select(move |s: &mut State, _| s.select(Selection::Bluetooth(c)))
        .build(&t.kit)
        .key(format!("hidden-bt-{c}"))
}

fn hidden_dev_row(s: &State, t: &Theme, d: &DeviceRow) -> El {
    let id = d.id;
    SidebarRow::new(s.display_name(&d.info))
        .height(46.0)
        .avatar(status_dot(s, t, PulseKey::Device(id), true, t.kit.c.icon_faint))
        .subtitle(d.info.kind.clone())
        .selected(s.selection == Selection::Device(id))
        .trailing(unhide_button(
            t,
            idi_core::mapping::device_key_dev(&d.info.path),
            format!("unhide-dev-{}", id.0),
        ))
        .on_select(move |s: &mut State, _| s.select(Selection::Device(id)))
        .build(&t.kit)
        .key(format!("hidden-dev-{}", id.0))
        .help(d.info.tooltip())
}

fn count_text(n: u64) -> String {
    if n > 999 { "999+".into() } else { n.to_string() }
}

fn footer(s: &State, t: &Theme) -> El {
    col()
        .key("sidebar-footer")
        .w_full()
        .gap(4.0)
        .child(
            row()
                .key("mappings-row")
                .w_full()
                .h(36.0)
                .px(10.0)
                .center_y()
                .justify_between()
                .child(text("Mappings").font(t.ty.body_medium).color(t.kit.c.text_base))
                .child(
                    Switch::new(s.mappings_enabled)
                        .label("Mappings")
                        .hide_label()
                        .on_toggle(|s: &mut State| {
                            let on = !s.mappings_enabled;
                            s.set_mappings_enabled(on);
                        })
                        .build(&t.kit)
                        .key("mappings-switch"),
                ),
        )
        .child(
            SidebarRow::new("Settings")
                .icon(&icons::SETTINGS)
                .on_select(|s: &mut State, _| s.settings_open = true)
                .build(&t.kit)
                .key("settings-open"),
        )
}
