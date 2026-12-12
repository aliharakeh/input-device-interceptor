//! The Settings sheet: Start with Windows, Close to tray, Theme, Reduce motion, About.
//! Every change is saved at once.

use idi_core::store::{GpuChoice, Theme as ThemeSetting};
use rune::{ColorScheme, El, Tx, col, row, spacer, text};
use rune_kit::{Button, ButtonVariant, Dialog, SegmentedControl, Select, Switch};

use super::common::{caption, pill};
use crate::state::State;
use crate::theme::Theme;

pub const THEMES: [(&str, ThemeSetting); 3] = [
    ("System", ThemeSetting::System),
    ("Light", ThemeSetting::Light),
    ("Dark", ThemeSetting::Dark),
];

/// The options of the "Graphics card" list: the fixed choices, then each GPU Windows reports.
pub fn gpu_options(adapters: &[String]) -> Vec<(String, GpuChoice)> {
    let mut out = vec![
        ("Automatic".to_owned(), GpuChoice::Auto),
        ("Power saving".to_owned(), GpuChoice::LowPower),
        ("High performance".to_owned(), GpuChoice::HighPerformance),
    ];
    out.extend(adapters.iter().map(|a| (a.clone(), GpuChoice::Adapter(a.clone()))));
    out
}

/// The label of a choice; a saved adapter that is no longer installed still shows by name.
pub fn gpu_label(choice: &GpuChoice, adapters: &[String]) -> String {
    match gpu_options(adapters).into_iter().find(|(_, c)| c == choice) {
        Some((l, _)) => l,
        None => match choice {
            GpuChoice::Adapter(name) => format!("{name} (not found)"),
            _ => "Automatic".to_owned(),
        },
    }
}

pub fn scheme_of(theme: ThemeSetting) -> ColorScheme {
    match theme {
        ThemeSetting::System => ColorScheme::System,
        ThemeSetting::Light => ColorScheme::Light,
        ThemeSetting::Dark => ColorScheme::Dark,
    }
}

/// Pushes the settings dialog into `layer` (closed unless `settings_open`).
pub fn build(s: &State, t: &Theme, layer: &mut Vec<El>) {
    let k = &t.kit;
    let line = |label: &str, hint: Option<String>, control: El| {
        row()
            .w_full()
            .gap(16.0)
            .center_y()
            .child(
                col()
                    .gap(2.0)
                    .grow(1.0)
                    .min_w(0.0)
                    .child(text(label.to_owned()).font(t.ty.body_medium).color(k.c.text_base))
                    .child(match hint {
                        Some(h) => text(h).font(t.ty.caption).color(k.c.text_muted).wrap(),
                        None => rune::el().h(0.0),
                    }),
            )
            .child(control)
    };

    let startup = line(
        "Start with Windows",
        Some(
            s.login_note
                .clone()
                .unwrap_or_else(|| "Starts hidden in the tray when you sign in.".to_owned()),
        ),
        Switch::new(s.start_with_windows)
            .label("Start with Windows")
            .hide_label()
            .on_toggle_tx(|s: &mut State, tx: &mut Tx| s.toggle_start_with_windows(tx))
            .build(k)
            .key("settings-startup"),
    );
    let tray = line(
        "Close to tray",
        Some("The close button hides the window; use Quit to exit.".to_owned()),
        Switch::new(s.settings.close_to_tray)
            .label("Close to tray")
            .hide_label()
            .on_toggle(|s: &mut State| {
                s.settings.close_to_tray = !s.settings.close_to_tray;
                s.save_settings();
            })
            .build(k)
            .key("settings-close-to-tray"),
    );
    let minimized = line(
        "Start minimized",
        Some("Open hidden in the tray every time the app starts; use the tray icon to show it.".to_owned()),
        Switch::new(s.settings.start_minimized)
            .label("Start minimized")
            .hide_label()
            .on_toggle(|s: &mut State| {
                s.settings.start_minimized = !s.settings.start_minimized;
                s.save_settings();
            })
            .build(k)
            .key("settings-start-minimized"),
    );

    // Popups go above the dialog, so they are added to the layer after it.
    let mut popups = Vec::new();
    let options = gpu_options(&s.gpu_adapters);
    let gpu_labels: Vec<&str> = options.iter().map(|(l, _)| l.as_str()).collect();
    let current = gpu_label(&s.settings.gpu, &s.gpu_adapters);
    let gpu_hint = if s.settings.gpu != s.gpu_started {
        "Restart the app (Quit, then open it) to switch.".to_owned()
    } else {
        "The GPU that draws this window. Changes apply after a restart.".to_owned()
    };
    let gpu = line(
        "Graphics card",
        Some(gpu_hint),
        Select::new("settings-gpu", &gpu_labels)
            .label("Graphics card")
            .current(Some(current.as_str()))
            .open(s.gpu_select_open)
            .width(220.0)
            .on_toggle(|s: &mut State| s.gpu_select_open = !s.gpu_select_open)
            .on_close(|s: &mut State| s.gpu_select_open = false)
            .on_choose(|s: &mut State, label: &str, _: &mut Tx| {
                s.gpu_select_open = false;
                if let Some((_, c)) = gpu_options(&s.gpu_adapters).into_iter().find(|(l, _)| l == label) {
                    s.settings.gpu = c;
                    s.save_settings();
                }
            })
            .build(k, &mut popups),
    );

    let labels: Vec<&str> = THEMES.iter().map(|(l, _)| *l).collect();
    let selected = THEMES.iter().position(|(_, v)| *v == s.settings.theme);
    let theme = line(
        "Theme",
        None,
        SegmentedControl::new(&labels, selected)
            .label("Theme")
            .width(Some(220.0))
            .on_pick(|s: &mut State, i, tx: &mut Tx| {
                s.settings.theme = THEMES[i.min(2)].1;
                tx.set_color_scheme(scheme_of(s.settings.theme));
                s.save_settings();
            })
            .build(k)
            .key("settings-theme"),
    );
    let motion = line(
        "Reduce motion",
        Some("Static poses instead of springs and pulses.".to_owned()),
        Switch::new(s.settings.reduce_motion)
            .label("Reduce motion")
            .hide_label()
            .on_toggle(|s: &mut State| {
                s.settings.reduce_motion = !s.settings.reduce_motion;
                s.save_settings();
            })
            .build(k)
            .key("settings-reduce-motion"),
    );

    let about = col()
        .key("settings-about")
        .w_full()
        .gap(6.0)
        .child(text("About".to_owned()).font(t.ty.title).color(k.c.text_base))
        .child(
            row()
                .gap(8.0)
                .center_y()
                .child(
                    text("Input Device Interceptor".to_owned())
                        .font(t.ty.body)
                        .color(k.c.text_base),
                )
                .child(pill(t, format!("v{}", env!("CARGO_PKG_VERSION")), true)),
        )
        .child(
            row().gap(8.0).child(caption(t, "Data folder")).child(
                text(s.data_folder.clone())
                    .font(t.ty.mono_small)
                    .color(k.c.text_base)
                    .wrap()
                    .grow(1.0)
                    .min_w(0.0),
            ),
        )
        .child(
            row().gap(8.0).center_y().child(caption(t, "HidHide")).child(
                text(if s.hidhide_installed {
                    "Installed"
                } else {
                    "Not installed — needed only to block touch"
                })
                .font(t.ty.body)
                .color(if s.hidhide_installed {
                    t.status.mapped
                } else {
                    t.status.default_runs
                }),
            ),
        );

    let footer = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(
            Button::new("Quit")
                .variant(ButtonVariant::Ghost)
                .help("Restore touch and exit the app")
                .on_press(|s: &mut State, tx: &mut Tx| {
                    s.settings_open = false;
                    s.begin_quit(tx);
                })
                .build(k)
                .key("settings-quit"),
        )
        .child(spacer())
        .child(
            Button::new("Done")
                .variant(ButtonVariant::Contrast)
                .on_press(|s: &mut State| s.settings_open = false)
                .build(k)
                .key("settings-done"),
        );

    Dialog::new("settings", "Settings")
        .open(s.settings_open)
        .width(540.0)
        .fit()
        .body_padded(true)
        .on_close(|s: &mut State| s.settings_open = false)
        .footer(footer)
        .child(
            col()
                .key("settings-body")
                .w_full()
                .gap(16.0)
                .child(startup)
                .child(minimized)
                .child(tray)
                .child(theme)
                .child(motion)
                .child(gpu)
                .child(about),
        )
        .build(k, layer);
    layer.extend(popups);
}
