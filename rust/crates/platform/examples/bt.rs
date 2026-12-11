//! Lists paired Bluetooth devices and their changes, and resolves device interface paths.
//!
//! ```text
//! cargo run -p idi-platform --example bt -- [--seconds N] [INTERFACE_PATH ...]
//! ```
//!
//! For each `INTERFACE_PATH` (a Raw Input–style HID path such as `\\?\HID#VID_046D&PID_C52B&MI_00#...#{guid}`)
//! it prints the PnP container id and device instance id, then watches Bluetooth devices for `N` seconds
//! (default 10; 0 skips watching).

#[cfg(windows)]
fn main() {
    use idi_platform::bluetooth::{
        BluetoothMsg, BluetoothWatcher, container_id_for_interface, instance_id_for_interface,
    };
    use std::time::{Duration, Instant};

    let mut seconds = 10u64;
    let mut paths = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--seconds" {
            seconds = args
                .next()
                .and_then(|s| s.parse().ok())
                .expect("--seconds needs a number");
        } else {
            paths.push(arg);
        }
    }

    for path in &paths {
        let started = Instant::now();
        let container = container_id_for_interface(path);
        let instance = instance_id_for_interface(path);
        println!("{path}");
        println!(
            "  container: {}",
            container.map_or_else(|| "(none)".to_owned(), |g| g.to_string())
        );
        println!("  instance:  {instance}");
        println!("  ({} ms)", started.elapsed().as_millis());
    }

    if seconds == 0 {
        return;
    }

    let (tx, rx) = crossbeam_channel::unbounded();
    let watcher = BluetoothWatcher::start(tx, None).expect("start Bluetooth watcher");
    println!("Watching paired Bluetooth devices for {seconds} s…");
    let started = Instant::now();
    let deadline = started + Duration::from_secs(seconds);
    while let Ok(msg) = rx.recv_deadline(deadline) {
        let (what, device) = match &msg {
            BluetoothMsg::Added(d) => ("Added  ", d),
            BluetoothMsg::Changed(d) => ("Changed", d),
            BluetoothMsg::Removed(d) => ("Removed", d),
        };
        println!(
            "[{:>6} ms] {what} {}  {}  bt:{}",
            started.elapsed().as_millis(),
            device.name,
            device.status(),
            device.container_id
        );
    }
    let devices = watcher.devices();
    println!("{} device(s):", devices.len());
    for d in devices {
        println!("  {}  {}  bt:{}", d.name, d.status(), d.container_id);
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Windows only.");
}
