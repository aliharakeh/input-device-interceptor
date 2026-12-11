//! Touch blocking without UI and without UAC.
//!
//! `cargo run -p idi-platform --example touch -- [--read <instance id or interface path>] [--seconds N]`
//!
//! 1. Prints HidHide's installation, global hiding state and hidden device list (read-only CLI queries).
//! 2. With `--read`, reads that (hidden) collection directly for N seconds (default 10) and prints the reader
//!    statuses and report sizes. Read-only: nothing is hidden, unhidden or restarted.
//! 3. Runs the touch service with a **fake** driver through a scripted scenario (block, reconnect, allow, quit
//!    with a declined prompt then a retry) and prints the driver calls and the panel texts after each step.

#[cfg(windows)]
fn main() {
    imp::main();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Windows only");
}

#[cfg(windows)]
mod imp {
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use idi_core::model::{BluetoothDevice, Guid};
    use idi_core::store::Store;
    use idi_core::touch::TouchDriver;
    use idi_platform::hid::PreparsedData;
    use idi_platform::hidden_reader::{DirectSink, HiddenReader};
    use idi_platform::hidhide;
    use idi_platform::touch_service::{TouchCommand, TouchService, TouchServiceOptions, TouchSnapshot};

    pub fn main() {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let value = |name: &str| {
            args.iter()
                .position(|a| a == name)
                .and_then(|i| args.get(i + 1))
                .cloned()
        };
        let seconds: u64 = value("--seconds").and_then(|s| s.parse().ok()).unwrap_or(10);

        println!("== HidHide (read-only)");
        match hidhide::cli_path() {
            Some(p) => println!("installed: yes ({})", p.display()),
            None => println!("installed: no — {}", hidhide::DOWNLOAD_URL),
        }
        println!("cloak (global hiding): {:?}", hidhide::cloak_state());
        match hidhide::hidden_devices() {
            Some(list) if list.is_empty() => println!("hidden devices: none"),
            Some(list) => {
                println!("hidden devices:");
                for id in list {
                    println!("  {id}");
                }
            }
            None => println!("hidden devices: unavailable"),
        }

        if let Some(target) = value("--read") {
            read(&target, seconds);
        }

        scenario();
    }

    /// `HID\a\b` → `\\?\HID#a#b#{4d1e55b2-…}` (the HID interface class); paths are kept as they are.
    fn to_interface_path(target: &str) -> String {
        if target.starts_with(r"\\?\") {
            target.to_owned()
        } else {
            format!(
                r"\\?\{}#{{4d1e55b2-f16f-11cf-88cb-001111000030}}",
                target.replace('\\', "#")
            )
        }
    }

    struct PrintSink;

    impl DirectSink for PrintSink {
        fn add(&self, path: &str, name: &str, _: Option<Guid>, preparsed: PreparsedData) -> bool {
            let caps = preparsed.caps();
            println!("  opened {name}: {caps:?} ({path})");
            true
        }
        fn report(&self, _: &str, bytes: Vec<u8>) {
            println!("  report {} bytes: {}", bytes.len(), idi_core::text::hex_bytes(&bytes));
        }
        fn remove(&self, path: &str) {
            println!("  removed {path}");
        }
    }

    fn read(target: &str, seconds: u64) {
        let path = to_interface_path(target);
        println!("\n== Direct read of {path} for {seconds} s");
        let reader = HiddenReader::start(
            &path,
            "Direct",
            None,
            Arc::new(PrintSink),
            Arc::new(|s| println!("  status: {}", s.status)),
        )
        .expect("reader thread");
        std::thread::sleep(Duration::from_secs(seconds));
        println!("  final status: {}", reader.status());
        let stopped = Instant::now();
        reader.stop();
        println!("  stopped in {} ms", stopped.elapsed().as_millis());
    }

    #[derive(Clone)]
    struct FakeDriver {
        decline: Arc<Mutex<bool>>,
        cloak: Arc<Mutex<bool>>,
    }

    impl TouchDriver for FakeDriver {
        fn hide(&mut self, ids: &[String], enable_cloak: bool) -> bool {
            let ok = !*self.decline.lock().unwrap();
            println!("  driver: hide {ids:?} cloak_on={enable_cloak} → {ok}");
            if ok && enable_cloak {
                *self.cloak.lock().unwrap() = true;
            }
            ok
        }
        fn unhide(&mut self, ids: &[String], disable_cloak: bool) -> bool {
            let ok = !*self.decline.lock().unwrap();
            println!("  driver: unhide {ids:?} cloak_off={disable_cloak} → {ok}");
            if ok && disable_cloak {
                *self.cloak.lock().unwrap() = false;
            }
            ok
        }
        fn cloak_state(&mut self) -> Option<bool> {
            Some(*self.cloak.lock().unwrap())
        }
    }

    struct QuietSink;

    impl DirectSink for QuietSink {
        fn add(&self, _: &str, _: &str, _: Option<Guid>, _: PreparsedData) -> bool {
            true
        }
        fn report(&self, _: &str, _: Vec<u8>) {}
        fn remove(&self, path: &str) {
            println!("  sink: remove direct device {path}");
        }
        fn enumerate_devices(&self) {
            println!("  sink: re-enumerate devices");
        }
    }

    fn show(step: &str, snapshot: &TouchSnapshot, ring: &BluetoothDevice) {
        println!("-- {step}");
        match snapshot.panel(ring, 1) {
            Some(p) => {
                println!("  [{}] {}", p.title, p.action.label());
                for line in p.status.lines() {
                    println!("  | {line}");
                }
            }
            None => println!("  (no touch panel)"),
        }
        for c in &snapshot.collections {
            println!(
                "  saved {} applied={} reader={:?}",
                c.entry.instance_id, c.applied, c.reader_status
            );
        }
    }

    fn scenario() {
        println!("\n== Touch service with a fake driver (no UAC)");
        let dir = std::env::temp_dir().join(format!("idi-touch-example-{}", Guid::new_v4()));
        let decline = Arc::new(Mutex::new(false));
        let driver = FakeDriver {
            decline: decline.clone(),
            cloak: Arc::new(Mutex::new(false)),
        };
        let (service, _events) = TouchService::spawn(TouchServiceOptions {
            store: Store::new(&dir),
            driver: Box::new(driver),
            hidhide_installed: Box::new(|| true),
            resolve_instance_id: Box::new(|p: &str| format!("HID\\FAKE&COL02\\{}", p.len())),
            sink: Arc::new(QuietSink),
            waker: None,
        })
        .expect("touch worker");
        let mut ring = BluetoothDevice {
            container_id: Guid::new_v4(),
            name: "Fake ring".into(),
            is_connected: true,
            transport: "Bluetooth LE".into(),
            ..Default::default()
        };
        let path = r"\\?\HID#FAKE&COL02#1&0&0#{4d1e55b2-f16f-11cf-88cb-001111000030}".to_owned();
        let flush = || assert!(service.flush(Duration::from_secs(10)));

        service.connection_changed(std::slice::from_ref(&ring));
        flush();
        show("connected, not blocked", &service.snapshot(), &ring);

        service.block(&ring, vec![path.clone()]);
        flush();
        std::thread::sleep(Duration::from_millis(100)); // let the reader report its status
        show("Block touch from Windows", &service.snapshot(), &ring);

        ring.is_connected = false;
        service.connection_changed(std::slice::from_ref(&ring));
        flush();
        show("device disconnected", &service.snapshot(), &ring);

        ring.is_connected = true;
        service.connection_changed(std::slice::from_ref(&ring));
        flush();
        show("device reconnected (reapplied)", &service.snapshot(), &ring);

        *decline.lock().unwrap() = true;
        let restored = service.restore_for_exit(false, Duration::from_secs(10));
        show(
            &format!("Quit with the prompt declined → restored={restored}"),
            &service.snapshot(),
            &ring,
        );

        *decline.lock().unwrap() = false;
        service.allow(&ring.device_key());
        flush();
        show("Allow touch again", &service.snapshot(), &ring);

        service.block(&ring, vec![path]);
        flush();
        let restored = service.restore_for_exit(false, Duration::from_secs(10));
        show(
            &format!("blocked again, then Quit → restored={restored}"),
            &service.snapshot(),
            &ring,
        );
        service.send(TouchCommand::Shutdown);
        drop(service);
        let _ = std::fs::remove_dir_all(dir);
    }
}
