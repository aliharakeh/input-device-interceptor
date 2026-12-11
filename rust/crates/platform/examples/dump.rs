//! Runs the input thread headless and prints devices and decoded events until Ctrl+C or `--seconds N`.
//!
//! ```text
//! cargo run -p idi-platform --example dump -- [--seconds N] [--movement] [--all-devices]
//! ```
//!
//! Events: time, device, action, name, code, behavior, details (tab-separated). `--movement` also prints
//! movement reports; `--all-devices` also lists vendor-defined collections.

#[cfg(windows)]
fn main() {
    imp::main();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("dump only runs on Windows");
}

#[cfg(windows)]
mod imp {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    use idi_core::model::{DeviceId, DeviceInfo};
    use idi_platform::input_thread::{InputCommand, InputMsg, InputThread, InputThreadOptions};
    use idi_platform::raw_input::{DeviceEntry, is_listed};
    use windows::Win32::Foundation::TRUE;
    use windows::Win32::System::Console::SetConsoleCtrlHandler;
    use windows::core::BOOL;

    static STOP: AtomicBool = AtomicBool::new(false);

    unsafe extern "system" fn on_ctrl(_: u32) -> BOOL {
        STOP.store(true, Ordering::SeqCst);
        TRUE
    }

    struct Args {
        seconds: Option<u64>,
        movement: bool,
        all_devices: bool,
    }

    fn args() -> Args {
        let mut a = Args {
            seconds: None,
            movement: false,
            all_devices: false,
        };
        let mut it = std::env::args().skip(1);
        while let Some(arg) = it.next() {
            match arg.as_str() {
                "--seconds" => a.seconds = it.next().and_then(|s| s.parse().ok()),
                "--movement" => a.movement = true,
                "--all-devices" => a.all_devices = true,
                other => {
                    eprintln!("unknown argument {other}; usage: dump [--seconds N] [--movement] [--all-devices]");
                    std::process::exit(2);
                }
            }
        }
        a
    }

    fn device_line(prefix: &str, e: &DeviceEntry) -> String {
        let i = &e.info;
        format!(
            "{prefix} [{:#x}] {} · VID:PID {} · manufacturer {} · {}{}{}",
            e.id.0,
            i.display(),
            i.vid_pid.as_deref().unwrap_or("?"),
            i.manufacturer.as_deref().unwrap_or("?"),
            if i.is_bluetooth { "Bluetooth · " } else { "" },
            if i.name_is_fallback { "(fallback name) · " } else { "" },
            i.path
        )
    }

    pub fn main() {
        let args = args();
        // SAFETY: registers a handler with static lifetime.
        unsafe {
            let _ = SetConsoleCtrlHandler(Some(on_ctrl), true);
        }
        let (thread, rx) = InputThread::spawn(InputThreadOptions::default()).expect("input thread");
        println!("# window: {:?}", thread.window_kind());
        let deadline = args.seconds.map(|s| Instant::now() + Duration::from_secs(s));
        let mut devices: HashMap<DeviceId, DeviceInfo> = HashMap::new();
        devices.insert(DeviceId::INJECTED, DeviceInfo::injected());
        let mut events = 0usize;

        while !STOP.load(Ordering::SeqCst) && deadline.is_none_or(|d| Instant::now() < d) {
            let msg = match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(m) => m,
                Err(crossbeam_channel::RecvTimeoutError::Timeout) => continue,
                Err(_) => break,
            };
            match msg {
                InputMsg::SubscriptionsRefused(r) => println!("# could not subscribe to: {}", r.join(", ")),
                InputMsg::Devices(list) => {
                    println!("# {} devices", list.len());
                    for e in &list {
                        if args.all_devices || is_listed(&e.info) {
                            println!("{}", device_line("device", e));
                        }
                        devices.insert(e.id, e.info.clone());
                    }
                }
                InputMsg::DeviceArrived(e) => {
                    println!("{}", device_line("arrived", &e));
                    devices.insert(e.id, e.info);
                }
                InputMsg::DeviceRemoved(e) => {
                    println!("{}", device_line("removed", &e));
                    devices.remove(&e.id);
                }
                InputMsg::DeviceChanged(e) => {
                    println!("{}", device_line("changed", &e));
                    devices.insert(e.id, e.info);
                }
                InputMsg::Event(e) => {
                    if e.is_movement && !args.movement {
                        continue;
                    }
                    events += 1;
                    let device = devices
                        .get(&e.device)
                        .map(|d| d.display())
                        .unwrap_or_else(|| format!("device {:#x}", e.device.0));
                    println!(
                        "{}\t{}\t{}\t{}\t{}\t{}\t{}",
                        e.time_text(),
                        device,
                        e.action,
                        e.name,
                        e.code,
                        e.behavior,
                        e.details
                    );
                }
                _ => {}
            }
        }
        thread.send(InputCommand::EnumerateDevices); // harmless; exercises the command path before shutdown
        thread.shutdown();
        println!("# {events} events; stopped cleanly");
    }
}
