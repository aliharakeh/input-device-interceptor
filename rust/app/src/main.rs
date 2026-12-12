//! Input Device Interceptor: see what an input device sends, and change what it does.

// No console window in release builds; debug builds keep the console for logs.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod backend;
mod demo;
mod flow;
mod keymap;
mod state;
mod theme;
mod tray;
mod views;

use std::sync::Arc;
use std::time::Duration;

use idi_core::store::{AppSettings, GpuChoice, Store, data_dir_from_env};
use idi_platform::touch_service::TouchEvent;
use rune::{App, AppSpec, CloseResponse, Tx};

use backend::Backend;
use state::{Section, Selection, State, ToastKind};

/// Names the app to the OS: single-instance pipe, tray.
const APP_ID: &str = "com.trinov.InputDeviceInterceptor";
const TITLE: &str = "Input Device Interceptor";

const FONTS: &[&[u8]] = &[
    include_bytes!("../assets/fonts/Inter-Variable.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-Variable.ttf"),
];

const USAGE: &str = "\
Flags (besides Rune's --snap/--theme/--scale/--scene in debug builds):
  --startup          start hidden in the tray (what the Run key passes)
  --demo             fake devices, events and rules; no hardware, nothing saved
  --gallery          the component gallery, light and dark side by side
  --quit-after <s>   quit through the Quit flow after <s> seconds (unattended runs)";

#[derive(Debug, Default, PartialEq)]
struct Flags {
    startup: bool,
    demo: bool,
    gallery: bool,
    quit_after: Option<Duration>,
}

fn parse_flags(args: &[String]) -> anyhow::Result<Flags> {
    let mut flags = Flags::default();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let (name, inline) = match arg.split_once('=') {
            Some((n, v)) => (n, Some(v.to_owned())),
            None => (arg.as_str(), None),
        };
        match name {
            "--startup" => flags.startup = true,
            "--demo" => flags.demo = true,
            "--gallery" => flags.gallery = true,
            "--quit-after" => {
                let v = inline
                    .or_else(|| it.next().cloned())
                    .ok_or_else(|| anyhow::anyhow!("--quit-after needs seconds\n{USAGE}"))?;
                flags.quit_after = Some(Duration::from_secs_f64(v.parse()?));
            }
            _ => anyhow::bail!("unknown argument {arg}\n{USAGE}"),
        }
    }
    Ok(flags)
}

type Scene = (&'static str, fn(&mut State));

const SCENES: &[Scene] = &[
    ("stream", |s| *s = State::demo()),
    ("mappings", |s| *s = State::demo_scene(Section::Mappings)),
    ("mappings-add", |s| {
        *s = State::demo_scene(Section::Mappings);
        s.add_open = true;
    }),
    ("mappings-op", |s| {
        *s = State::demo_scene(Section::Mappings);
        s.op_select = s.selected_rules().first().map(|r| r.id);
    }),
    ("mappings-menu", |s| {
        *s = State::demo_scene(Section::Mappings);
        s.rule_menu = s.selected_rules().first().map(|r| r.id);
    }),
    ("touch", |s| *s = State::demo_scene(Section::Touch)),
    ("sound", |s| *s = State::demo_scene(Section::Sound)),
    ("hidden", |s| {
        *s = State::demo();
        let key = s.bluetooth[2].device_key();
        s.settings.hidden_devices.push(key);
        s.show_hidden = true;
    }),
    ("settings", |s| {
        *s = State::demo();
        s.settings_open = true;
    }),
    ("settings-gpu", |s| {
        *s = State::demo();
        s.settings_open = true;
        s.gpu_select_open = true;
    }),
    ("empty", |s| {
        *s = State::demo();
        s.select(Selection::None);
    }),
    ("waiting", |s| {
        *s = State::demo();
        s.last = None;
        s.clear_events();
    }),
    ("toast", |s| {
        *s = State::demo();
        s.toast("Copied 8 rows", ToastKind::Info);
    }),
    ("gallery", |s| s.gallery = true),
];

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();
    let flags = parse_flags(rune::extra_args())?;
    run_ui(flags)
}

/// Picks the GPU before any window or GPU thread exists. Returns the power preference to hand to Rune.
/// A named adapter is pinned through `WGPU_ADAPTER_NAME` (a value the user set in the environment wins);
/// one that is no longer installed falls back to the automatic choice.
fn choose_gpu(choice: &GpuChoice) -> Option<rune::wgpu::PowerPreference> {
    match choice {
        GpuChoice::Auto => None,
        GpuChoice::LowPower => Some(rune::wgpu::PowerPreference::LowPower),
        GpuChoice::HighPerformance => Some(rune::wgpu::PowerPreference::HighPerformance),
        GpuChoice::Adapter(name) => {
            if std::env::var_os("WGPU_ADAPTER_NAME").is_some() {
                tracing::info!("WGPU_ADAPTER_NAME is set; the GPU setting is ignored");
            } else if idi_platform::gpu::adapter_names().iter().any(|a| a == name) {
                // SAFETY: called at the top of `run_ui`, before the app starts any thread.
                unsafe { std::env::set_var("WGPU_ADAPTER_NAME", name) };
                tracing::info!("drawing on {name}");
            } else {
                tracing::warn!("GPU \"{name}\" not found; using the automatic choice");
            }
            None
        }
    }
}

fn run_ui(flags: Flags) -> anyhow::Result<()> {
    let headless = rune::is_headless();
    let live = !headless && !flags.demo && !flags.gallery;
    // Settings are read before the window exists: they choose the GPU and whether the window opens.
    let boot: AppSettings = if live {
        data_dir_from_env()
            .map(|d| Store::new(d).load_settings())
            .unwrap_or_default()
    } else {
        AppSettings::default()
    };
    let power = choose_gpu(&boot.gpu);
    rune::set_app_id(APP_ID);
    if !headless && !flags.demo && !flags.gallery && !rune::single_instance(APP_ID) {
        tracing::info!("another instance runs; it was asked to show its window");
        return Ok(());
    }
    #[cfg(windows)]
    rune::set_app_icon_resource(1);

    let spec = AppSpec::<State> {
        min_size: Some((900.0, 580.0)),
        poll: Some(poll),
        fonts: FONTS,
        families: ("Inter", "JetBrains Mono"),
        scenes: SCENES,
        ..AppSpec::new(TITLE, (1180.0, 780.0), State::demo, views::view)
    };
    let mut app = App::new(spec)
        .keep_running()
        .on_close_request(on_close_request)
        .on_reopen(on_reopen)
        .ambient_fps(60.0);
    if let Some(p) = power {
        app = app.gpu_power_preference(p);
    }
    if (flags.startup || (live && boot.start_minimized)) && !flags.demo {
        app = app.windowless();
    }
    let handle = app.handle();
    let mut tray = None;
    if live {
        match tray::install(APP_ID, TITLE, handle.clone()) {
            Ok(t) => tray = Some(Arc::new(t)),
            Err(e) => tracing::warn!("tray unavailable: {e}"),
        }
    }
    let tray_for_state = tray.clone();
    let started_gpu = boot.gpu.clone();
    let init_handle = handle.clone();
    let demo = flags.demo;
    let gallery = flags.gallery;
    app = app.init(move || {
        if live {
            let mut s = live_state(init_handle, tray_for_state);
            s.gpu_started = started_gpu;
            s
        } else {
            let mut s = State::demo();
            s.gallery = gallery;
            if !demo && !gallery {
                s.toasts.clear();
            }
            s
        }
    });
    if let Some(after) = flags.quit_after {
        let h = handle.clone();
        std::thread::spawn(move || {
            std::thread::sleep(after);
            tracing::info!("--quit-after elapsed: running the Quit flow");
            h.update(|s: &mut State, tx| s.begin_quit(tx));
        });
    }
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        startup = flags.startup,
        "starting UI"
    );
    app.run();
    drop(tray);
    tracing::info!("exited");
    Ok(())
}

/// The real state: settings and rules from `%AppData%`, and every backend thread.
fn live_state(handle: rune::AppHandle<State>, tray: Option<Arc<rune::Tray>>) -> State {
    let mut s = State::new();
    s.handle = Some(handle.clone());
    s.tray = tray;
    s.hidhide_installed = idi_platform::hidhide::is_installed();
    s.gpu_adapters = idi_platform::gpu::adapter_names();
    s.refresh_login_item();
    if let Some(dir) = data_dir_from_env() {
        s.data_folder = dir.display().to_string();
        let store = Store::new(dir);
        s.settings = store.load_settings();
        s.rules = store.load_mappings();
        s.volumes = store.load_volumes();
        s.sync_recorders();
        match Backend::start(handle, Store::new(store.dir()), s.rules.clone(), s.mappings_enabled) {
            Ok(b) => {
                s.backend = Some(b);
                s.apply_saved_volumes();
            }
            Err(e) => {
                tracing::error!("could not start the input thread: {e}");
                s.toast(format!("Could not start input capture: {e}"), ToastKind::Error);
            }
        }
        s.store = Some(store);
    } else {
        s.toast(
            "The data folder (%APPDATA%) is unknown; nothing will be saved.",
            ToastKind::Warning,
        );
    }
    s
}

/// `AppSpec::poll`: drains the backend channels in batches, expires toasts and pulses.
fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    s.clock = now;
    let mut changed = false;
    if let Some(d) = s.backend.as_ref().map(Backend::drain) {
        let touch = s.backend.as_ref().and_then(Backend::touch_handle);
        changed |= !(d.input.is_empty() && d.bluetooth.is_empty() && d.touch.is_empty() && d.audio.is_empty());
        for m in d.audio {
            s.apply_audio(m);
        }
        let had_bt = !d.bluetooth.is_empty();
        for m in d.bluetooth {
            s.apply_bluetooth(m);
        }
        if had_bt && let Some(t) = &touch {
            t.connection_changed(&s.bluetooth);
        }
        let mut lookups = Vec::new();
        for m in d.input {
            lookups.extend(s.apply_input(m));
        }
        if !lookups.is_empty()
            && let Some(b) = &s.backend
        {
            b.lookup_containers(lookups);
        }
        let mut refresh = s.touch.is_none();
        for e in d.touch {
            match e {
                TouchEvent::Changed => refresh = true,
                TouchEvent::Status(text) => {
                    s.toast(text, ToastKind::Warning);
                }
                _ => {}
            }
        }
        if refresh && let Some(t) = &touch {
            s.apply_touch_snapshot(t.snapshot());
            changed = true;
        }
        if d.more {
            tx.request_poll();
        }
    }
    let (expired, next) = s.expire(now);
    if let Some(n) = next {
        tx.wake_at(n);
    }
    s.sync_tray();
    changed || expired
}

/// `App::on_close_request`: the close button hides to the tray, or quits when "Close to tray" is off.
fn on_close_request(s: &mut State, tx: &mut Tx) -> CloseResponse {
    match (&s.handle, s.settings.close_to_tray) {
        (Some(h), true) => {
            h.hide();
            CloseResponse::Defer
        }
        (Some(_), false) => {
            s.begin_quit(tx);
            CloseResponse::Defer
        }
        _ => {
            tx.quit();
            CloseResponse::Close
        }
    }
}

/// `App::on_reopen`: a second launch shows the hidden window.
fn on_reopen(s: &mut State, _visible: bool, _tx: &mut Tx) -> bool {
    if let Some(h) = &s.handle {
        h.open();
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn flags_parse() {
        let f = parse_flags(&args(&["--startup", "--demo", "--quit-after=2.5"])).unwrap();
        assert_eq!(
            f,
            Flags {
                startup: true,
                demo: true,
                gallery: false,
                quit_after: Some(Duration::from_millis(2500))
            }
        );
        assert!(parse_flags(&args(&["--nope"])).is_err());
        assert!(parse_flags(&args(&["--quit-after"])).is_err());
    }
}
