//! Direct reads of HID collections hidden from Windows by HidHide, so Windows no longer acts on them but this app
//! still sees them. Port of `Input/HiddenDeviceReader.cs`.
//!
//! [`HiddenReader::start`] runs one thread per collection: it opens the collection (read + write, falling back to
//! read-only on access denied, overlapped), gets its preparsed data, registers it with the input thread through a
//! [`DirectSink`] (`InputCommand::AddDirectDevice`) and forwards every input report (`DirectReport`). When the
//! device sleeps or drops off it retries every [`RETRY_DELAY`]. Status texts (the C# strings, see
//! [`open_error_status`]) go to a [`StatusCallback`]. [`HiddenReader::stop`] cancels the pending read
//! (`CancelIoEx`), joins the thread and removes the direct device (`RemoveDirectDevice`).

use std::sync::Arc;
use std::time::Duration;

use idi_core::model::Guid;

/// Delay between reconnection attempts.
pub const RETRY_DELAY: Duration = Duration::from_secs(5);

/// Status before the first attempt.
pub const STATUS_STARTING: &str = "Starting…";
/// Status while reports are being read.
pub const STATUS_READING: &str = "Reading touch directly — Windows doesn't see it";
/// Status when `HidD_GetPreparsedData` fails.
pub const STATUS_DESCRIPTOR_FAILED: &str = "Can't read the device's HID descriptor";
/// Status for errors 2/3 (file/path not found) when opening.
pub const STATUS_WAITING: &str = "Waiting for the device (asleep or disconnected)…";
/// Status for error 5 (access denied, read-only included) when opening.
pub const STATUS_ACCESS_DENIED: &str =
    "Access denied — this copy of the app isn't on HidHide's allowed list. Block touch again to add it.";
/// Status for error 32 (sharing violation) when opening.
pub const STATUS_SHARING_VIOLATION: &str =
    "Windows still holds the touch channel — turn the ring off and on (or Allow, then Block again).";

/// The status shown when `CreateFile` fails with `error` (C# `ReadUntilDisconnectedAsync`).
pub fn open_error_status(error: u32) -> String {
    match error {
        2 | 3 => STATUS_WAITING.to_owned(),
        5 => STATUS_ACCESS_DENIED.to_owned(),
        32 => STATUS_SHARING_VIOLATION.to_owned(),
        _ => format!("Can't open the device (error {error})"),
    }
}

/// The status shown when a read fails (C#: `Reading stopped: {ex.Message}`).
pub fn read_error_status(message: &str) -> String {
    format!("Reading stopped: {}", message.trim_end())
}

/// A status change of one reader.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReaderStatus {
    /// The collection's interface path.
    pub path: String,
    pub status: String,
}

/// Receives status changes (from the reader's thread; keep it cheap).
pub type StatusCallback = Arc<dyn Fn(ReaderStatus) + Send + Sync>;

/// A [`StatusCallback`] that sends into a channel and then calls `waker`.
pub fn channel_status(
    tx: crossbeam_channel::Sender<ReaderStatus>,
    waker: Option<Arc<dyn Fn() + Send + Sync>>,
) -> StatusCallback {
    Arc::new(move |status| {
        if tx.send(status).is_ok()
            && let Some(w) = &waker
        {
            w();
        }
    })
}

/// Where a reader delivers the collection and its reports: the input thread ([`crate::input_thread::InputCommands`])
/// or a fake in tests.
pub trait DirectSink: Send + Sync {
    /// Registers the opened collection (`AddDirectDevice`). False if the receiver is gone.
    #[cfg(windows)]
    fn add(&self, path: &str, name: &str, container: Option<Guid>, preparsed: crate::hid::PreparsedData) -> bool;
    /// One input report (`DirectReport`).
    fn report(&self, path: &str, bytes: Vec<u8>);
    /// The reader stopped (`RemoveDirectDevice`).
    fn remove(&self, path: &str);
    /// Re-enumerate Raw Input devices (`EnumerateDevices`), after collections were given back to Windows.
    fn enumerate_devices(&self) {}
}

#[cfg(windows)]
impl DirectSink for crate::input_thread::InputCommands {
    fn add(&self, path: &str, name: &str, container: Option<Guid>, preparsed: crate::hid::PreparsedData) -> bool {
        self.send(crate::input_thread::InputCommand::AddDirectDevice {
            path: path.to_owned(),
            name: name.to_owned(),
            container,
            preparsed,
        })
    }
    fn report(&self, path: &str, bytes: Vec<u8>) {
        self.send(crate::input_thread::InputCommand::DirectReport {
            path: path.to_owned(),
            bytes,
        });
    }
    fn remove(&self, path: &str) {
        self.send(crate::input_thread::InputCommand::RemoveDirectDevice { path: path.to_owned() });
    }
    fn enumerate_devices(&self) {
        self.send(crate::input_thread::InputCommand::EnumerateDevices);
    }
}

#[cfg(windows)]
pub use imp::*;

#[cfg(windows)]
mod imp {
    use std::io;
    use std::sync::{Arc, Mutex, PoisonError};
    use std::thread::JoinHandle;

    use idi_core::model::Guid;
    use windows::Win32::Foundation::{
        CloseHandle, ERROR_ACCESS_DENIED, ERROR_IO_PENDING, GENERIC_READ, GENERIC_WRITE, HANDLE, WAIT_OBJECT_0,
    };
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, ReadFile,
    };
    use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
    use windows::Win32::System::Threading::{
        CreateEventW, INFINITE, ResetEvent, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
    };
    use windows::core::HSTRING;

    use super::{
        DirectSink, RETRY_DELAY, ReaderStatus, STATUS_DESCRIPTOR_FAILED, STATUS_READING, STATUS_STARTING,
        StatusCallback, open_error_status, read_error_status,
    };
    use crate::hid::PreparsedData;

    /// A manual-reset Win32 event, closed on drop.
    struct Event(HANDLE);

    // SAFETY: event handles may be used from any thread.
    unsafe impl Send for Event {}
    // SAFETY: SetEvent/WaitFor* are thread-safe.
    unsafe impl Sync for Event {}

    impl Event {
        fn new() -> io::Result<Event> {
            // SAFETY: unnamed manual-reset event, initially non-signaled.
            unsafe { CreateEventW(None, true, false, None) }
                .map(Event)
                .map_err(io::Error::other)
        }
        fn set(&self) {
            // SAFETY: valid handle.
            let _ = unsafe { SetEvent(self.0) };
        }
        fn is_set(&self) -> bool {
            // SAFETY: valid handle; zero timeout.
            unsafe { WaitForSingleObject(self.0, 0) == WAIT_OBJECT_0 }
        }
        /// True if the event was set within `ms`.
        fn wait(&self, ms: u32) -> bool {
            // SAFETY: valid handle.
            unsafe { WaitForSingleObject(self.0, ms) == WAIT_OBJECT_0 }
        }
    }

    impl Drop for Event {
        fn drop(&mut self) {
            // SAFETY: closed exactly once.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }

    struct File(HANDLE);

    impl Drop for File {
        fn drop(&mut self) {
            // SAFETY: closed exactly once.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }

    /// The Win32 error code inside an `HRESULT_FROM_WIN32` error (else the raw HRESULT).
    fn win32_code(e: &windows::core::Error) -> u32 {
        let hr = e.code().0 as u32;
        if hr & 0xFFFF_0000 == 0x8007_0000 {
            hr & 0xFFFF
        } else {
            hr
        }
    }

    struct Shared {
        path: String,
        status: Mutex<String>,
        on_status: StatusCallback,
    }

    impl Shared {
        fn set_status(&self, status: String) {
            {
                let mut current = self.status.lock().unwrap_or_else(PoisonError::into_inner);
                if *current == status {
                    return;
                }
                current.clone_from(&status);
            }
            (self.on_status)(ReaderStatus {
                path: self.path.clone(),
                status,
            });
        }
    }

    /// A running reader of one hidden collection. Dropping it stops it.
    pub struct HiddenReader {
        shared: Arc<Shared>,
        cancel: Arc<Event>,
        sink: Arc<dyn DirectSink>,
        join: Option<JoinHandle<()>>,
    }

    impl HiddenReader {
        /// Starts reading `path` on a new thread. `name` and `container` describe the direct device given to
        /// the sink. The status starts as [`STATUS_STARTING`] (not reported through `on_status`).
        pub fn start(
            path: &str,
            name: &str,
            container: Option<Guid>,
            sink: Arc<dyn DirectSink>,
            on_status: StatusCallback,
        ) -> io::Result<HiddenReader> {
            let shared = Arc::new(Shared {
                path: path.to_owned(),
                status: Mutex::new(STATUS_STARTING.to_owned()),
                on_status,
            });
            let cancel = Arc::new(Event::new()?);
            let join = {
                let (shared, cancel, sink, name) = (shared.clone(), cancel.clone(), sink.clone(), name.to_owned());
                std::thread::Builder::new()
                    .name("hidden-reader".into())
                    .spawn(move || run(&shared, &cancel, sink.as_ref(), &name, container))?
            };
            Ok(HiddenReader {
                shared,
                cancel,
                sink,
                join: Some(join),
            })
        }

        /// The collection's interface path.
        pub fn path(&self) -> &str {
            &self.shared.path
        }

        /// The latest status text.
        pub fn status(&self) -> String {
            self.shared
                .status
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        }

        /// Cancels the pending read, joins the thread and removes the direct device from the sink.
        pub fn stop(mut self) {
            self.stop_inner();
        }

        fn stop_inner(&mut self) {
            if let Some(join) = self.join.take() {
                self.cancel.set();
                let _ = join.join();
                self.sink.remove(&self.shared.path);
            }
        }
    }

    impl Drop for HiddenReader {
        fn drop(&mut self) {
            self.stop_inner();
        }
    }

    enum Outcome {
        Cancelled,
        Retry,
    }

    fn run(shared: &Shared, cancel: &Event, sink: &dyn DirectSink, name: &str, container: Option<Guid>) {
        let retry_ms = RETRY_DELAY.as_millis() as u32;
        loop {
            if cancel.is_set() {
                break;
            }
            match read_until_disconnected(shared, cancel, sink, name, container) {
                Ok(Outcome::Cancelled) => break,
                Ok(Outcome::Retry) => {}
                Err(message) => shared.set_status(read_error_status(&message)),
            }
            if cancel.wait(retry_ms) {
                break;
            }
        }
    }

    fn open(path: &HSTRING, access: u32) -> windows::core::Result<File> {
        // SAFETY: valid path; the handle is owned by `File`.
        unsafe {
            CreateFileW(
                path,
                access,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                None,
            )
        }
        .map(File)
    }

    /// Err = a read error message (the caller shows "Reading stopped: …").
    fn read_until_disconnected(
        shared: &Shared,
        cancel: &Event,
        sink: &dyn DirectSink,
        name: &str,
        container: Option<Guid>,
    ) -> Result<Outcome, String> {
        let wide = HSTRING::from(shared.path.as_str());
        // Open like a regular HID client (read + write); fall back to read-only if write access is refused.
        let file = match open(&wide, GENERIC_READ.0 | GENERIC_WRITE.0) {
            Err(e) if win32_code(&e) == ERROR_ACCESS_DENIED.0 => open(&wide, GENERIC_READ.0),
            other => other,
        };
        let file = match file {
            Ok(f) => f,
            Err(e) => {
                shared.set_status(open_error_status(win32_code(&e)));
                return Ok(Outcome::Retry);
            }
        };
        let Some(preparsed) = PreparsedData::from_handle(file.0) else {
            shared.set_status(STATUS_DESCRIPTOR_FAILED.to_owned());
            return Ok(Outcome::Retry);
        };
        let length = preparsed
            .caps()
            .map_or(0, |c| usize::from(c.input_report_byte_length))
            .max(1);
        sink.add(&shared.path, name, container, preparsed);
        shared.set_status(STATUS_READING.to_owned());

        let io_event = Event::new().map_err(|e| e.to_string())?;
        let mut buffer = vec![0u8; length];
        loop {
            if cancel.is_set() {
                return Ok(Outcome::Cancelled);
            }
            let read = read_one(&file, &io_event, cancel, &mut buffer)?;
            match read {
                None => return Ok(Outcome::Cancelled),
                Some(0) => return Ok(Outcome::Retry),
                Some(n) => sink.report(&shared.path, buffer[..n].to_vec()),
            }
        }
    }

    /// One overlapped read. `None` when cancelled; `Some(bytes read)` otherwise.
    fn read_one(file: &File, io_event: &Event, cancel: &Event, buffer: &mut [u8]) -> Result<Option<usize>, String> {
        let mut ov = OVERLAPPED {
            hEvent: io_event.0,
            ..Default::default()
        };
        // SAFETY: valid event handle.
        let _ = unsafe { ResetEvent(io_event.0) };
        // SAFETY: `buffer` and `ov` stay alive and unmoved until the operation completes: every path below
        // waits for completion (GetOverlappedResult with wait = true after CancelIoEx).
        let started = unsafe { ReadFile(file.0, Some(buffer), None, Some(&mut ov)) };
        if let Err(e) = started
            && win32_code(&e) != ERROR_IO_PENDING.0
        {
            return Err(e.message());
        }
        let handles = [io_event.0, cancel.0];
        // SAFETY: two valid handles.
        let which = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
        let cancelled = which.0 == WAIT_OBJECT_0.0 + 1;
        if cancelled {
            // SAFETY: cancels our own pending read; then wait for it to finish before `buffer` goes away.
            unsafe {
                let _ = CancelIoEx(file.0, Some(&ov));
            }
        }
        let mut transferred = 0u32;
        // SAFETY: `ov` belongs to the read above; waiting makes sure the kernel is done with `buffer`.
        let result = unsafe { GetOverlappedResult(file.0, &ov, &mut transferred, true) };
        if cancelled {
            return Ok(None);
        }
        match result {
            Ok(()) => Ok(Some(transferred as usize)),
            Err(e) => Err(e.message()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_open_errors_to_csharp_statuses() {
        assert_eq!(open_error_status(2), "Waiting for the device (asleep or disconnected)…");
        assert_eq!(open_error_status(3), STATUS_WAITING);
        assert_eq!(
            open_error_status(5),
            "Access denied — this copy of the app isn't on HidHide's allowed list. Block touch again to add it."
        );
        assert_eq!(
            open_error_status(32),
            "Windows still holds the touch channel — turn the ring off and on (or Allow, then Block again)."
        );
        assert_eq!(open_error_status(1167), "Can't open the device (error 1167)");
        assert_eq!(
            read_error_status("The device is not connected.\r\n"),
            "Reading stopped: The device is not connected."
        );
        assert_eq!(STATUS_READING, "Reading touch directly — Windows doesn't see it");
        assert_eq!(STATUS_DESCRIPTOR_FAILED, "Can't read the device's HID descriptor");
        assert_eq!(STATUS_STARTING, "Starting…");
    }

    #[cfg(windows)]
    mod live {
        use std::sync::{Arc, Mutex};
        use std::time::{Duration, Instant};

        use super::super::*;
        use crate::hid::PreparsedData;

        #[derive(Default)]
        pub(crate) struct RecordingSink {
            pub added: Mutex<Vec<String>>,
            pub removed: Mutex<Vec<String>>,
        }

        impl DirectSink for RecordingSink {
            fn add(&self, path: &str, _: &str, _: Option<Guid>, _: PreparsedData) -> bool {
                self.added.lock().unwrap().push(path.to_owned());
                true
            }
            fn report(&self, _: &str, _: Vec<u8>) {}
            fn remove(&self, path: &str) {
                self.removed.lock().unwrap().push(path.to_owned());
            }
        }

        #[test]
        fn missing_device_waits_and_stops_promptly() {
            let path = r"\\?\HID#VID_0000&PID_0000&COL09#0&deadbeef&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
            let sink = Arc::new(RecordingSink::default());
            let (tx, rx) = crossbeam_channel::unbounded();
            let woken = Arc::new(Mutex::new(0));
            let w = woken.clone();
            let reader = HiddenReader::start(
                path,
                "Ring",
                None,
                sink.clone(),
                channel_status(tx, Some(Arc::new(move || *w.lock().unwrap() += 1))),
            )
            .unwrap();
            assert_eq!(reader.path(), path);
            let status = rx.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(status.path, path);
            assert_eq!(status.status, STATUS_WAITING);
            assert_eq!(reader.status(), STATUS_WAITING);
            // The waker runs right after the send.
            let deadline = Instant::now() + Duration::from_secs(5);
            while *woken.lock().unwrap() == 0 && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(*woken.lock().unwrap(), 1);
            // Stopping cancels the 5 s retry wait right away.
            let started = Instant::now();
            reader.stop();
            assert!(started.elapsed() < Duration::from_secs(2));
            assert!(sink.added.lock().unwrap().is_empty());
            assert_eq!(*sink.removed.lock().unwrap(), [path]);
        }
    }
}
