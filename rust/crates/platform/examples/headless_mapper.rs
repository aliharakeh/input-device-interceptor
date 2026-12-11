//! Runs the mapping rules without UI: the input thread with the low-level keyboard hook, key blocking and
//! mapping execution, printing every event (mapped ones show `→ …`) until Ctrl+C or `--seconds N`.
//!
//! ```text
//! cargo run -p idi-platform --example headless_mapper -- [--rules path] [--seconds N] [--no-hook] [--movement]
//! ```
//!
//! Rules come from `%AppData%\InputDeviceInterceptor\mappings.json` unless `--rules` names another file (same
//! JSON). The file is only read. The hook is removed and held-back keys are replayed before exit.
//!
//! `--self-test` injects, 0.5 s after start: one wheel notch up and half a notch down and Shift+F20 through the
//! app's `SendInput` helpers (tagged), then untagged F21 and F22 presses (as if from another program). With a
//! rule that blocks F22 for some device, the F22 events show up ~150 ms late (held back, then replayed).

#[cfg(windows)]
fn main() {
    imp::main();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("headless_mapper only runs on Windows");
}

#[cfg(windows)]
mod imp {
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    use idi_core::mapping::MappingRule;
    use idi_core::model::{DeviceId, DeviceInfo};
    use idi_core::store::{self, Store};
    use idi_platform::bluetooth::container_id_for_interface;
    use idi_platform::input_thread::{InputCommand, InputMsg, InputThread, InputThreadOptions};
    use windows::Win32::Foundation::TRUE;
    use windows::Win32::System::Console::SetConsoleCtrlHandler;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, INPUT, SendInput};
    use windows::core::BOOL;

    static STOP: AtomicBool = AtomicBool::new(false);

    unsafe extern "system" fn on_ctrl(_: u32) -> BOOL {
        STOP.store(true, Ordering::SeqCst);
        TRUE
    }

    struct Args {
        rules: Option<PathBuf>,
        seconds: u64,
        hook: bool,
        movement: bool,
        self_test: bool,
    }

    const USAGE: &str = "usage: headless_mapper [--rules path] [--seconds N] [--no-hook] [--movement] [--self-test]";

    fn args() -> Args {
        let mut a = Args {
            rules: None,
            seconds: 20,
            hook: true,
            movement: false,
            self_test: false,
        };
        let mut it = std::env::args().skip(1);
        while let Some(arg) = it.next() {
            match arg.as_str() {
                "--rules" => a.rules = it.next().map(PathBuf::from),
                "--seconds" => match it.next().and_then(|s| s.parse().ok()) {
                    Some(s) => a.seconds = s,
                    None => fail("--seconds needs a number"),
                },
                "--no-hook" => a.hook = false,
                "--movement" => a.movement = true,
                "--self-test" => a.self_test = true,
                other => fail(&format!("unknown argument {other}")),
            }
        }
        a
    }

    fn fail(message: &str) -> ! {
        eprintln!("{message}; {USAGE}");
        std::process::exit(2);
    }

    fn load_rules(path: Option<PathBuf>) -> (PathBuf, Vec<MappingRule>) {
        match path {
            Some(path) => {
                let text = std::fs::read_to_string(&path)
                    .unwrap_or_else(|e| fail(&format!("cannot read {}: {e}", path.display())));
                let rules = store::from_json::<Vec<MappingRule>>(&text)
                    .unwrap_or_else(|e| fail(&format!("invalid rules in {}: {e}", path.display())));
                (path, rules)
            }
            None => {
                let dir = store::data_dir_from_env().unwrap_or_else(|| fail("APPDATA is not set"));
                let store = Store::new(dir);
                (store.mappings_path(), store.load_mappings())
            }
        }
    }

    pub fn main() {
        let args = args();
        let (path, rules) = load_rules(args.rules);
        println!("# {} rules from {}", rules.len(), path.display());
        for r in &rules {
            println!(
                "rule\t{}\t{}\t{} → {}\t{}{}",
                r.device_key,
                r.device_name,
                r.trigger_label(),
                r.summary(),
                if r.enabled { "enabled" } else { "disabled" },
                if r.block_default { ", blocks default" } else { "" },
            );
        }

        // SAFETY: registers a handler with static lifetime.
        unsafe {
            let _ = SetConsoleCtrlHandler(Some(on_ctrl), true);
        }
        let (thread, rx) = InputThread::spawn(InputThreadOptions {
            keyboard_hook: args.hook,
            rules,
            mappings_enabled: true,
            ..Default::default()
        })
        .expect("input thread");
        println!(
            "# window: {:?}; keyboard hook: {}",
            thread.window_kind(),
            thread.hook_active()
        );

        let start = Instant::now();
        let deadline = start + Duration::from_secs(args.seconds);
        let tester = args.self_test.then(|| std::thread::spawn(move || self_test(start)));
        let mut devices: HashMap<DeviceId, DeviceInfo> = HashMap::new();
        devices.insert(DeviceId::INJECTED, DeviceInfo::injected());
        let (mut events, mut mapped) = (0usize, 0usize);

        // `bt:` rules match once a collection's container id is known: resolve it on a worker (blocking WinRT
        // lookup) and tell the input thread, like the UI does.
        let (lookup_tx, lookup_rx) = crossbeam_channel::unbounded::<(DeviceId, String)>();
        let commands = thread.commands();
        let resolver = std::thread::spawn(move || {
            for (id, path) in lookup_rx {
                let container = container_id_for_interface(&path);
                commands.send(InputCommand::SetContainerId { device: id, container });
            }
        });
        let resolve = |id: DeviceId, info: &DeviceInfo| {
            if !id.is_injected() && info.container_id.is_none() && !info.path.is_empty() {
                let _ = lookup_tx.send((id, info.path.clone()));
            }
        };

        while !STOP.load(Ordering::SeqCst) && Instant::now() < deadline {
            let msg = match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(m) => m,
                Err(crossbeam_channel::RecvTimeoutError::Timeout) => continue,
                Err(_) => break,
            };
            match msg {
                InputMsg::SubscriptionsRefused(r) => println!("# could not subscribe to: {}", r.join(", ")),
                InputMsg::HookFailed(e) => println!("# {e}"),
                InputMsg::Devices(list) => {
                    println!("# {} devices", list.len());
                    for e in list {
                        resolve(e.id, &e.info);
                        devices.insert(e.id, e.info);
                    }
                }
                InputMsg::DeviceArrived(e) => {
                    resolve(e.id, &e.info);
                    devices.insert(e.id, e.info);
                }
                InputMsg::DeviceChanged(e) => {
                    if e.info.is_bluetooth
                        && let Some(c) = e.info.container_id
                    {
                        println!("# {} → bt:{c}", e.info.display());
                    }
                    devices.insert(e.id, e.info);
                }
                InputMsg::DeviceRemoved(e) => {
                    devices.remove(&e.id);
                }
                InputMsg::Event(e) => {
                    if e.is_movement && !args.movement {
                        continue;
                    }
                    events += 1;
                    let is_mapped = e.action.contains(" → ");
                    mapped += usize::from(is_mapped);
                    let device = devices
                        .get(&e.device)
                        .map(|d| d.display())
                        .unwrap_or_else(|| format!("device {:#x}", e.device.0));
                    println!(
                        "{}\t+{}ms\t{}\t{}\t{}\t{}\t{}\t{}{}",
                        e.time_text(),
                        start.elapsed().as_millis(),
                        device,
                        e.action,
                        e.name,
                        e.code,
                        e.behavior,
                        e.details,
                        if is_mapped { "\t[mapped]" } else { "" }
                    );
                }
                _ => {}
            }
        }
        if let Some(t) = tester {
            let _ = t.join();
        }
        drop(lookup_tx);
        let _ = resolver.join();
        thread.shutdown(); // unhooks and replays held-back keys
        println!("# {events} events, {mapped} mapped; stopped cleanly");
        let stuck: Vec<String> = [0x10u16, 0x83, 0x84, 0x85]
            .into_iter()
            // SAFETY: plain key state query.
            .filter(|&vk| unsafe { GetAsyncKeyState(i32::from(vk)) } < 0)
            .map(|vk| format!("{vk:#04x}"))
            .collect();
        if args.self_test {
            println!(
                "# keys still down: {}",
                if stuck.is_empty() {
                    "none".into()
                } else {
                    stuck.join(", ")
                }
            );
        }
    }

    fn self_test(start: Instant) {
        use idi_platform::send;

        let log = |what: &str| println!("# self-test +{}ms: {what}", start.elapsed().as_millis());
        let untagged = |vk: u16| {
            let mut inputs = [
                send::keyboard_input(vk, send::scan_code(vk), false, false),
                send::keyboard_input(vk, send::scan_code(vk), true, false),
            ];
            for i in &mut inputs {
                i.Anonymous.ki.dwExtraInfo = 0;
            }
            // SAFETY: valid keyboard inputs.
            unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) }
        };
        std::thread::sleep(Duration::from_millis(500));
        log("scroll(1.0)");
        send::scroll(1.0);
        std::thread::sleep(Duration::from_millis(100));
        log("scroll(-0.5)");
        send::scroll(-0.5);
        std::thread::sleep(Duration::from_millis(100));
        log("key_combo(Shift+F20)");
        send::key_combo(false, false, true, false, 0x83);
        std::thread::sleep(Duration::from_millis(300));
        log("untagged F21 down/up");
        untagged(0x84);
        std::thread::sleep(Duration::from_millis(300));
        log("untagged F22 down/up");
        untagged(0x85);
        std::thread::sleep(Duration::from_millis(500));
        log("done");
    }
}
