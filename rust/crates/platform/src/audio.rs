//! Audio output endpoints (Core Audio) matched to devices by PnP container id, and their master volume.
//!
//! # Threading
//!
//! [`AudioService`] owns a worker thread in the COM MTA. It re-reads the render endpoints every
//! [`REFRESH_INTERVAL`] and sends [`AudioMsg::Endpoints`] when anything changed (an endpoint appeared, became
//! active, or its volume moved). [`AudioCommand::Apply`] with `wait` keeps retrying for [`APPLY_WAIT`]: a
//! Bluetooth headset's audio endpoint becomes active a few seconds after the device reports "connected".

use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, unbounded};
use idi_core::model::Guid;

/// How often endpoints are re-read.
pub const REFRESH_INTERVAL: Duration = Duration::from_millis(1500);
/// How long an apply waits for the device's endpoint to become active.
pub const APPLY_WAIT: Duration = Duration::from_secs(20);

/// One audio output of a device.
#[derive(Clone, Debug, PartialEq)]
pub struct AudioEndpoint {
    pub id: String,
    pub container: Guid,
    pub name: String,
    /// Plugged in / connected (`DEVICE_STATE_ACTIVE`). Only active endpoints have a volume.
    pub active: bool,
    pub volume: Option<f32>,
    pub muted: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum AudioCommand {
    Refresh,
    /// Sets the master volume of every active output of `container`. With `wait`, retries until one is active.
    Apply {
        container: Guid,
        level: f32,
        wait: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum AudioMsg {
    Endpoints(Vec<AudioEndpoint>),
    /// A level was set on `count` outputs of `container`.
    Applied {
        container: Guid,
        level: f32,
        count: usize,
    },
    /// The device's output never became active within [`APPLY_WAIT`].
    NotApplied {
        container: Guid,
    },
}

/// Called after messages were sent, to wake the receiver.
pub type Waker = Box<dyn Fn() + Send + Sync>;

/// Applies queued in a worker; pure so it can be tested.
#[derive(Default, Debug)]
pub(crate) struct Pending(Vec<(Guid, f32, Instant)>);

impl Pending {
    /// Queues (or replaces) an apply for `container`.
    pub fn push(&mut self, container: Guid, level: f32, deadline: Instant) {
        self.0.retain(|p| p.0 != container);
        self.0.push((container, level, deadline));
    }

    /// Tries each queued apply with `apply` (returns how many outputs were set). Returns the finished
    /// (`Some(count)`) and expired (`None`) ones; the rest stay queued.
    pub fn run(&mut self, now: Instant, mut apply: impl FnMut(Guid, f32) -> usize) -> Vec<(Guid, f32, Option<usize>)> {
        let mut out = Vec::new();
        self.0.retain(|&(c, level, deadline)| {
            let n = apply(c, level);
            if n > 0 {
                out.push((c, level, Some(n)));
                false
            } else if now >= deadline {
                out.push((c, level, None));
                false
            } else {
                true
            }
        });
        out
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// The worker. Dropping it (or [`AudioService::shutdown`]) stops the thread.
pub struct AudioService {
    tx: Option<Sender<AudioCommand>>,
    join: Option<std::thread::JoinHandle<()>>,
}

impl AudioService {
    pub fn spawn(out: Sender<AudioMsg>, waker: Option<Waker>) -> std::io::Result<AudioService> {
        let (tx, rx) = unbounded();
        let join = std::thread::Builder::new()
            .name("audio".into())
            .spawn(move || worker(rx, out, waker))?;
        Ok(AudioService {
            tx: Some(tx),
            join: Some(join),
        })
    }

    pub fn send(&self, cmd: AudioCommand) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(cmd);
        }
    }

    pub fn shutdown(mut self) {
        self.stop();
    }

    fn stop(&mut self) {
        self.tx = None;
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

impl Drop for AudioService {
    fn drop(&mut self) {
        self.stop();
    }
}

fn worker(rx: Receiver<AudioCommand>, out: Sender<AudioMsg>, waker: Option<Waker>) {
    let _com = imp::Com::init_mta();
    let wake = || {
        if let Some(w) = &waker {
            w();
        }
    };
    let mut last: Option<Vec<AudioEndpoint>> = None;
    let mut pending = Pending::default();
    let mut next_refresh = Instant::now();
    loop {
        let now = Instant::now();
        let mut force = false;
        let timeout = next_refresh.saturating_duration_since(now);
        match rx.recv_timeout(timeout) {
            Ok(AudioCommand::Refresh) => force = true,
            Ok(AudioCommand::Apply { container, level, wait }) => {
                let deadline = if wait {
                    Instant::now() + APPLY_WAIT
                } else {
                    Instant::now()
                };
                pending.push(container, level, deadline);
            }
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
            Err(crossbeam_channel::RecvTimeoutError::Disconnected) => return,
        }
        let mut sent = false;
        if !pending.is_empty() {
            for (container, level, done) in pending.run(Instant::now(), imp::set_volume) {
                let msg = match done {
                    Some(count) => AudioMsg::Applied {
                        container,
                        level,
                        count,
                    },
                    None => AudioMsg::NotApplied { container },
                };
                let _ = out.send(msg);
                sent = true;
                force = true;
            }
        }
        if force || Instant::now() >= next_refresh {
            let now_eps = imp::endpoints().unwrap_or_else(|e| {
                tracing::debug!("audio endpoints unavailable: {e}");
                Vec::new()
            });
            if last.as_ref() != Some(&now_eps) {
                let _ = out.send(AudioMsg::Endpoints(now_eps.clone()));
                last = Some(now_eps);
                sent = true;
            }
            // Retry pending applies on the refresh cadence, a little faster while waiting.
            next_refresh = Instant::now()
                + if pending.is_empty() {
                    REFRESH_INTERVAL
                } else {
                    Duration::from_millis(500)
                };
        }
        if sent {
            wake();
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::AudioEndpoint;
    use idi_core::model::Guid;
    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{
        DEVICE_STATE, DEVICE_STATE_ACTIVE, DEVICE_STATE_DISABLED, DEVICE_STATE_UNPLUGGED, IMMDevice,
        IMMDeviceEnumerator, MMDeviceEnumerator, eRender,
    };
    use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToBSTR, PropVariantToGUID};
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize, STGM_READ,
    };
    use windows::core::{GUID, Result};

    const PKEY_DEVICE_CONTAINER_ID: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0x8c7ed206_3f8a_4827_b3ab_ae9e1faefc6c),
        pid: 2,
    };
    const PKEY_DEVICE_FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
        pid: 14,
    };

    /// COM for the worker thread, released on drop when this call initialized it.
    pub struct Com(bool);

    impl Com {
        pub fn init_mta() -> Com {
            // SAFETY: plain COM initialization of the current thread; balanced in Drop when it succeeded.
            let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            Com(hr.is_ok())
        }
    }

    impl Drop for Com {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: balances the successful CoInitializeEx in `init_mta` on the same thread.
                unsafe { CoUninitialize() };
            }
        }
    }

    fn enumerator() -> Result<IMMDeviceEnumerator> {
        // SAFETY: creating the system MMDeviceEnumerator; COM is initialized on this thread.
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
    }

    fn render_devices(mask: DEVICE_STATE) -> Result<Vec<IMMDevice>> {
        let en = enumerator()?;
        // SAFETY: COM calls on valid interfaces.
        unsafe {
            let coll = en.EnumAudioEndpoints(eRender, mask)?;
            let n = coll.GetCount()?;
            (0..n).map(|i| coll.Item(i)).collect()
        }
    }

    struct Props {
        container: Option<Guid>,
        name: String,
    }

    fn props(dev: &IMMDevice) -> Result<Props> {
        // SAFETY: reads two properties; each PROPVARIANT is cleared after it is converted.
        unsafe {
            let store = dev.OpenPropertyStore(STGM_READ)?;
            let mut v = store.GetValue(&PKEY_DEVICE_CONTAINER_ID)?;
            let container = PropVariantToGUID(&v)
                .ok()
                .map(|g| Guid::from_fields(g.data1, g.data2, g.data3, g.data4));
            let _ = PropVariantClear(&mut v);
            let mut v = store.GetValue(&PKEY_DEVICE_FRIENDLY_NAME)?;
            let name = PropVariantToBSTR(&v)
                .map(|b| String::from_utf16_lossy(&b))
                .unwrap_or_default();
            let _ = PropVariantClear(&mut v);
            Ok(Props { container, name })
        }
    }

    fn volume_of(dev: &IMMDevice) -> Result<IAudioEndpointVolume> {
        // SAFETY: activates the endpoint volume interface of a valid device.
        unsafe { dev.Activate(CLSCTX_ALL, None) }
    }

    /// Render endpoints (active, unplugged or disabled) that belong to a device container.
    pub fn endpoints() -> Result<Vec<AudioEndpoint>> {
        let mut out = Vec::new();
        for dev in render_devices(DEVICE_STATE(
            DEVICE_STATE_ACTIVE.0 | DEVICE_STATE_UNPLUGGED.0 | DEVICE_STATE_DISABLED.0,
        ))? {
            let Ok(p) = props(&dev) else { continue };
            let Some(container) = p.container else { continue };
            // SAFETY: COM calls on a valid device; the id string is freed by `to_string` + CoTaskMemFree.
            let (id, active) = unsafe {
                let raw = dev.GetId()?;
                let id = raw.to_string().unwrap_or_default();
                windows::Win32::System::Com::CoTaskMemFree(Some(raw.0 as _));
                (id, dev.GetState()? == DEVICE_STATE_ACTIVE)
            };
            let (volume, muted) = if active {
                match volume_of(&dev) {
                    // SAFETY: reads on a valid endpoint volume interface.
                    Ok(v) => unsafe {
                        (
                            v.GetMasterVolumeLevelScalar().ok(),
                            v.GetMute().map(|b| b.as_bool()).unwrap_or(false),
                        )
                    },
                    Err(_) => (None, false),
                }
            } else {
                (None, false)
            };
            // Volume is rounded to whole percent so tiny float noise doesn't look like a change.
            let volume = volume.map(|v| (v * 100.0).round() / 100.0);
            out.push(AudioEndpoint {
                id,
                container,
                name: p.name,
                active,
                volume,
                muted,
            });
        }
        out.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(out)
    }

    /// Sets the master volume of every active render endpoint of `container`; returns how many were set.
    pub fn set_volume(container: Guid, level: f32) -> usize {
        let level = idi_core::volume::clamp_level(level);
        let Ok(devs) = render_devices(DEVICE_STATE_ACTIVE) else {
            return 0;
        };
        let mut n = 0;
        for dev in devs {
            if props(&dev).ok().and_then(|p| p.container) != Some(container) {
                continue;
            }
            match volume_of(&dev) {
                // SAFETY: a write on a valid endpoint volume interface.
                Ok(v) => match unsafe { v.SetMasterVolumeLevelScalar(level, std::ptr::null()) } {
                    Ok(()) => n += 1,
                    Err(e) => tracing::warn!("set volume of {container}: {e}"),
                },
                Err(e) => tracing::warn!("volume control of {container}: {e}"),
            }
        }
        n
    }
}

#[cfg(not(windows))]
mod imp {
    use super::AudioEndpoint;
    use idi_core::model::Guid;

    pub struct Com;
    impl Com {
        pub fn init_mta() -> Com {
            Com
        }
    }
    pub fn endpoints() -> std::io::Result<Vec<AudioEndpoint>> {
        Ok(Vec::new())
    }
    pub fn set_volume(_: Guid, _: f32) -> usize {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_applies_retry_until_set_or_expired() {
        let t0 = Instant::now();
        let (a, b) = (Guid(1), Guid(2));
        let mut p = Pending::default();
        p.push(a, 0.4, t0 + Duration::from_secs(10));
        p.push(b, 0.6, t0);
        p.push(a, 0.5, t0 + Duration::from_secs(10)); // replaces
        let done = p.run(t0, |_, _| 0);
        assert_eq!(done, vec![(b, 0.6, None)]);
        let done = p.run(t0, |c, l| usize::from(c == a && l == 0.5));
        assert_eq!(done, vec![(a, 0.5, Some(1))]);
        assert!(p.is_empty());
    }
}
