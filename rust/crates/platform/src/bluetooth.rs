//! Bluetooth device watcher (Classic + LE merged by ContainerId) and ContainerId/InstanceId lookup.
//!
//! Port of `Input/BluetoothWatcher.cs` and of `ResolveContainerAsync` / `GetInstanceIdAsync` in
//! `MainWindow.xaml.cs`.
//!
//! # Threading
//!
//! [`BluetoothWatcher`] runs two WinRT `DeviceWatcher`s (paired Bluetooth Classic and paired Bluetooth LE
//! association endpoints). Their callbacks arrive on thread-pool threads; they update a merge state behind a
//! `Mutex` and send [`BluetoothMsg`]s through a crossbeam channel (sent while the lock is held, so messages keep
//! the order of the state changes), then call the optional waker (outside the lock) so the UI can drain the
//! channel. Any thread may call [`BluetoothWatcher::start`]: if the calling thread has no COM apartment,
//! `windows-core` joins the process-wide MTA implicitly, which is what these agile WinRT objects need.
//!
//! [`container_id_for_interface`] and [`instance_id_for_interface`] **block** until the PnP lookup completes
//! (typically a few milliseconds, but it can take longer while devices are arriving). Call them from a worker
//! thread, never from the UI thread or the input thread.
//!
//! The merge logic ([`MergeState`]) is plain Rust and unit-tested; the WinRT plumbing only feeds it.

use idi_core::model::{BluetoothDevice, Guid};

/// Name used when no endpoint of a device has a non-blank name.
pub const UNNAMED_DEVICE: &str = "Unnamed Bluetooth device";

/// A change in the list of paired Bluetooth devices. Each message carries the device's full current state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BluetoothMsg {
    /// A paired device appeared (first endpoint with a container id).
    Added(BluetoothDevice),
    /// Its name, connection state or transport changed.
    Changed(BluetoothDevice),
    /// Its last endpoint went away (unpaired). Carries the last known state.
    Removed(BluetoothDevice),
}

impl BluetoothMsg {
    /// The device the message is about.
    pub fn device(&self) -> &BluetoothDevice {
        match self {
            BluetoothMsg::Added(d) | BluetoothMsg::Changed(d) | BluetoothMsg::Removed(d) => d,
        }
    }
}

/// Called after messages were sent, to wake the receiver (e.g. the UI event loop).
pub type Waker = Box<dyn Fn() + Send + Sync>;

/// The transport text for a device with Classic and/or LE endpoints.
pub fn transport_text(classic: bool, low_energy: bool) -> &'static str {
    match (classic, low_energy) {
        (true, true) => "Classic + LE",
        (false, true) => "Bluetooth LE",
        _ => "Bluetooth Classic",
    }
}

/// PnP instance id derived from a device interface path, used when the PnP lookup fails:
/// `\\?\HID#<hardware>#<instance>#{interface guid}` → `HID\<hardware>\<instance>`.
///
/// Same as the C# fallback: leading `\` and `?` are trimmed, the text is split on `#` and every part but the
/// last is joined with `\` (so a path without `#` gives an empty string).
pub fn instance_id_from_path(interface_path: &str) -> String {
    let trimmed = interface_path.trim_start_matches(['\\', '?']);
    let parts: Vec<&str> = trimmed.split('#').collect();
    parts[..parts.len() - 1].join("\\")
}

// ------------------------------------------------------------------ merge state (pure)

/// What the merge needs to know about one association endpoint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Endpoint {
    pub name: String,
    pub is_connected: bool,
    /// `Guid::NIL` when the endpoint has no container id (it is kept but never shown).
    pub container: Guid,
    pub low_energy: bool,
}

/// Endpoints by id (in arrival order) and the merged devices by container id.
#[derive(Default, Debug)]
pub(crate) struct MergeState {
    endpoints: Vec<(String, Endpoint)>,
    devices: Vec<BluetoothDevice>,
}

impl MergeState {
    /// An endpoint was added, or an existing one was updated (it keeps its position).
    pub fn upsert(&mut self, id: &str, endpoint: Endpoint) -> Vec<BluetoothMsg> {
        let new_container = endpoint.container;
        let old_container = match self.endpoints.iter_mut().find(|(i, _)| i == id) {
            Some((_, existing)) => Some(std::mem::replace(existing, endpoint).container),
            None => {
                self.endpoints.push((id.to_owned(), endpoint));
                None
            }
        };
        let mut out = Vec::new();
        if let Some(old) = old_container.filter(|&old| old != new_container) {
            out.extend(self.rebuild(old));
        }
        out.extend(self.rebuild(new_container));
        out
    }

    /// An endpoint was removed. Unknown ids are ignored.
    pub fn remove(&mut self, id: &str) -> Vec<BluetoothMsg> {
        match self.endpoints.iter().position(|(i, _)| i == id) {
            Some(index) => {
                let (_, endpoint) = self.endpoints.remove(index);
                self.rebuild(endpoint.container).into_iter().collect()
            }
            None => Vec::new(),
        }
    }

    /// Whether an endpoint id is known.
    #[cfg(test)]
    pub fn contains(&self, id: &str) -> bool {
        self.endpoints.iter().any(|(i, _)| i == id)
    }

    /// The merged devices, in order of appearance.
    pub fn devices(&self) -> &[BluetoothDevice] {
        &self.devices
    }

    fn rebuild(&mut self, container: Guid) -> Option<BluetoothMsg> {
        if container == Guid::NIL {
            return None;
        }
        let parts: Vec<&Endpoint> = self
            .endpoints
            .iter()
            .map(|(_, e)| e)
            .filter(|e| e.container == container)
            .collect();
        let index = self.devices.iter().position(|d| d.container_id == container);

        if parts.is_empty() {
            return index.map(|i| BluetoothMsg::Removed(self.devices.remove(i)));
        }

        let name = parts
            .iter()
            .map(|e| e.name.as_str())
            .find(|n| !n.trim().is_empty())
            .unwrap_or(UNNAMED_DEVICE)
            .to_owned();
        let is_connected = parts.iter().any(|e| e.is_connected);
        let classic = parts.iter().any(|e| !e.low_energy);
        let low_energy = parts.iter().any(|e| e.low_energy);
        let transport = transport_text(classic, low_energy).to_owned();

        match index {
            None => {
                let device = BluetoothDevice {
                    container_id: container,
                    name,
                    is_connected,
                    transport,
                    ..BluetoothDevice::default()
                };
                self.devices.push(device.clone());
                Some(BluetoothMsg::Added(device))
            }
            Some(i) => {
                let device = &mut self.devices[i];
                if device.name == name && device.is_connected == is_connected && device.transport == transport {
                    return None;
                }
                device.name = name;
                device.is_connected = is_connected;
                device.transport = transport;
                Some(BluetoothMsg::Changed(device.clone()))
            }
        }
    }
}

// ------------------------------------------------------------------ WinRT plumbing

#[cfg(windows)]
pub use winrt::{BluetoothWatcher, container_id_for_interface, instance_id_for_interface};

#[cfg(windows)]
mod winrt {
    use super::{BluetoothMsg, Endpoint, MergeState, Waker, instance_id_from_path};
    use crossbeam_channel::Sender;
    use idi_core::model::{BluetoothDevice, Guid};
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex, MutexGuard};
    use windows::Devices::Bluetooth::{BluetoothDevice as WinBluetoothDevice, BluetoothLEDevice};
    use windows::Devices::Enumeration::{
        DeviceInformation, DeviceInformationKind, DeviceInformationUpdate, DeviceWatcher, DeviceWatcherStatus,
    };
    use windows::Foundation::Collections::{IIterable, IMapView};
    use windows::Foundation::{IPropertyValue, PropertyType, TypedEventHandler};
    use windows::core::{GUID, HSTRING, IInspectable, Interface, Ref, Result};

    const IS_CONNECTED_KEY: &str = "System.Devices.Aep.IsConnected";
    const AEP_CONTAINER_KEY: &str = "System.Devices.Aep.ContainerId";
    const CONTAINER_KEY: &str = "System.Devices.ContainerId";
    const INSTANCE_ID_KEY: &str = "System.Devices.DeviceInstanceId";

    struct State {
        merge: MergeState,
        /// The live `DeviceInformation` of each endpoint, so updates can be applied to it.
        infos: HashMap<String, DeviceInformation>,
        stopped: bool,
    }

    struct Shared {
        state: Mutex<State>,
        tx: Sender<BluetoothMsg>,
        waker: Option<Waker>,
    }

    impl Shared {
        fn lock(&self) -> MutexGuard<'_, State> {
            // A panic in a callback must not stop the watcher for good: keep using the state.
            self.state.lock().unwrap_or_else(|e| e.into_inner())
        }

        /// Runs `change` on the state (unless stopped), sends the resulting messages under the lock, then wakes.
        fn apply(&self, change: impl FnOnce(&mut State) -> Vec<BluetoothMsg>) {
            let sent = {
                let mut state = self.lock();
                if state.stopped {
                    return;
                }
                let messages = change(&mut state);
                let sent = !messages.is_empty();
                for message in messages {
                    // The receiver may be gone during shutdown; nothing to do then.
                    let _ = self.tx.send(message);
                }
                sent
            };
            if sent && let Some(waker) = &self.waker {
                waker();
            }
        }
    }

    struct Watch {
        watcher: DeviceWatcher,
        tokens: [i64; 3],
    }

    /// Watches paired Bluetooth Classic and LE devices and their connection state; see the module docs.
    ///
    /// Stops on [`BluetoothWatcher::stop`] or on drop.
    pub struct BluetoothWatcher {
        shared: Arc<Shared>,
        watches: Vec<Watch>,
    }

    impl BluetoothWatcher {
        /// Starts both watchers. Devices already paired arrive as [`BluetoothMsg::Added`] shortly after.
        pub fn start(tx: Sender<BluetoothMsg>, waker: Option<Waker>) -> Result<BluetoothWatcher> {
            let shared = Arc::new(Shared {
                state: Mutex::new(State {
                    merge: MergeState::default(),
                    infos: HashMap::new(),
                    stopped: false,
                }),
                tx,
                waker,
            });
            let mut this = BluetoothWatcher {
                shared,
                watches: Vec::new(),
            };
            // On error, `this` is dropped and stops what was already started.
            let classic = this.watch(&WinBluetoothDevice::GetDeviceSelectorFromPairingState(true)?, false)?;
            this.watches.push(classic);
            let le = this.watch(&BluetoothLEDevice::GetDeviceSelectorFromPairingState(true)?, true)?;
            this.watches.push(le);
            Ok(this)
        }

        /// The merged devices known so far, in order of appearance.
        pub fn devices(&self) -> Vec<BluetoothDevice> {
            self.shared.lock().merge.devices().to_vec()
        }

        /// Stops both watchers; no message is sent afterwards. Idempotent.
        pub fn stop(&mut self) {
            self.shared.lock().stopped = true;
            for watch in self.watches.drain(..) {
                let w = &watch.watcher;
                if matches!(
                    w.Status(),
                    Ok(DeviceWatcherStatus::Started | DeviceWatcherStatus::EnumerationCompleted)
                ) {
                    let _ = w.Stop();
                }
                // Release the handlers (and their reference to the shared state).
                let _ = w.RemoveAdded(watch.tokens[0]);
                let _ = w.RemoveUpdated(watch.tokens[1]);
                let _ = w.RemoveRemoved(watch.tokens[2]);
            }
            let mut state = self.shared.lock();
            state.infos.clear();
        }

        fn watch(&self, selector: &HSTRING, low_energy: bool) -> Result<Watch> {
            let properties = string_list(&[IS_CONNECTED_KEY, AEP_CONTAINER_KEY]);
            let watcher = DeviceInformation::CreateWatcherWithKindAqsFilterAndAdditionalProperties(
                selector,
                &properties,
                DeviceInformationKind::AssociationEndpoint,
            )?;

            let shared = Arc::clone(&self.shared);
            let added = watcher.Added(&TypedEventHandler::new(
                move |_: Ref<DeviceWatcher>, info: Ref<DeviceInformation>| {
                    let info = info.ok()?;
                    let id = info.Id()?.to_string_lossy();
                    let endpoint = endpoint_of(info, low_energy);
                    shared.apply(|state| {
                        state.infos.insert(id.clone(), info.clone());
                        state.merge.upsert(&id, endpoint)
                    });
                    Ok(())
                },
            ))?;

            let shared = Arc::clone(&self.shared);
            let updated = watcher.Updated(&TypedEventHandler::new(
                move |_: Ref<DeviceWatcher>, update: Ref<DeviceInformationUpdate>| {
                    let update = update.ok()?;
                    let id = update.Id()?.to_string_lossy();
                    shared.apply(|state| match state.infos.get(&id) {
                        Some(info) if info.Update(update).is_ok() => {
                            let endpoint = endpoint_of(info, low_energy);
                            state.merge.upsert(&id, endpoint)
                        }
                        _ => Vec::new(),
                    });
                    Ok(())
                },
            ))?;

            let shared = Arc::clone(&self.shared);
            let removed = watcher.Removed(&TypedEventHandler::new(
                move |_: Ref<DeviceWatcher>, update: Ref<DeviceInformationUpdate>| {
                    let id = update.ok()?.Id()?.to_string_lossy();
                    shared.apply(|state| {
                        state.infos.remove(&id);
                        state.merge.remove(&id)
                    });
                    Ok(())
                },
            ))?;

            let watch = Watch {
                watcher,
                tokens: [added, updated, removed],
            };
            watch.watcher.Start()?;
            Ok(watch)
        }
    }

    impl Drop for BluetoothWatcher {
        fn drop(&mut self) {
            self.stop();
        }
    }

    fn endpoint_of(info: &DeviceInformation, low_energy: bool) -> Endpoint {
        let properties = info.Properties().ok();
        let property = |key: &str| properties.as_ref().and_then(|p| lookup(p, key));
        Endpoint {
            name: info.Name().map(|n| n.to_string_lossy()).unwrap_or_default(),
            is_connected: property(IS_CONNECTED_KEY).and_then(|v| as_bool(&v)).unwrap_or(false),
            container: property(AEP_CONTAINER_KEY)
                .and_then(|v| as_guid(&v))
                .unwrap_or(Guid::NIL),
            low_energy,
        }
    }

    /// The ContainerId of the physical device behind a device interface path (e.g. a Raw Input HID path), or
    /// `None` when the interface is unknown to PnP (some virtual devices) or has no container.
    ///
    /// **Blocks** until the PnP query completes: call it from a worker thread.
    pub fn container_id_for_interface(interface_path: &str) -> Option<Guid> {
        if interface_path.is_empty() {
            return None;
        }
        interface_property(interface_path, CONTAINER_KEY)
            .and_then(|v| as_guid(&v))
            .filter(|&g| g != Guid::NIL)
    }

    /// The PnP device instance id (what HidHide and pnputil want) of a device interface path. Falls back to
    /// [`instance_id_from_path`](super::instance_id_from_path) when PnP does not know the interface.
    ///
    /// **Blocks** until the PnP query completes: call it from a worker thread.
    pub fn instance_id_for_interface(interface_path: &str) -> String {
        if !interface_path.is_empty()
            && let Some(id) = interface_property(interface_path, INSTANCE_ID_KEY).and_then(|v| as_string(&v))
            && !id.is_empty()
        {
            return id;
        }
        instance_id_from_path(interface_path)
    }

    fn interface_property(interface_path: &str, key: &str) -> Option<IInspectable> {
        let info = DeviceInformation::CreateFromIdAsyncWithKindAndAdditionalProperties(
            &HSTRING::from(interface_path),
            &string_list(&[key]),
            DeviceInformationKind::DeviceInterface,
        )
        .ok()?
        .join()
        .ok()?;
        lookup(&info.Properties().ok()?, key)
    }

    fn string_list(items: &[&str]) -> IIterable<HSTRING> {
        IIterable::from(items.iter().map(|s| HSTRING::from(*s)).collect::<Vec<_>>())
    }

    fn lookup(properties: &IMapView<HSTRING, IInspectable>, key: &str) -> Option<IInspectable> {
        let key = HSTRING::from(key);
        if !properties.HasKey(&key).ok()? {
            return None;
        }
        // A property without a value is returned as a null object (an error here).
        properties.Lookup(&key).ok()
    }

    fn property_value(value: &IInspectable, expected: PropertyType) -> Option<IPropertyValue> {
        let value = value.cast::<IPropertyValue>().ok()?;
        (value.Type().ok()? == expected).then_some(value)
    }

    fn as_bool(value: &IInspectable) -> Option<bool> {
        property_value(value, PropertyType::Boolean)?.GetBoolean().ok()
    }

    fn as_guid(value: &IInspectable) -> Option<Guid> {
        let g: GUID = property_value(value, PropertyType::Guid)?.GetGuid().ok()?;
        Some(Guid::from_fields(g.data1, g.data2, g.data3, g.data4))
    }

    fn as_string(value: &IInspectable) -> Option<String> {
        Some(
            property_value(value, PropertyType::String)?
                .GetString()
                .ok()?
                .to_string_lossy(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Guid = Guid(0xaaaa_0000_0000_0000_0000_0000_0000_0001);
    const B: Guid = Guid(0xbbbb_0000_0000_0000_0000_0000_0000_0002);

    fn ep(name: &str, connected: bool, container: Guid, le: bool) -> Endpoint {
        Endpoint {
            name: name.to_owned(),
            is_connected: connected,
            container,
            low_energy: le,
        }
    }

    fn device(container: Guid, name: &str, connected: bool, transport: &str) -> BluetoothDevice {
        BluetoothDevice {
            container_id: container,
            name: name.to_owned(),
            is_connected: connected,
            transport: transport.to_owned(),
            ..BluetoothDevice::default()
        }
    }

    #[test]
    fn transport_texts() {
        assert_eq!(transport_text(true, true), "Classic + LE");
        assert_eq!(transport_text(false, true), "Bluetooth LE");
        assert_eq!(transport_text(true, false), "Bluetooth Classic");
        assert_eq!(transport_text(false, false), "Bluetooth Classic");
    }

    #[test]
    fn instance_id_fallback() {
        assert_eq!(
            instance_id_from_path(
                r"\\?\HID#VID_046D&PID_C52B&MI_00#7&1a2b3c4d&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}"
            ),
            r"HID\VID_046D&PID_C52B&MI_00\7&1a2b3c4d&0&0000"
        );
        assert_eq!(
            instance_id_from_path(
                r"\\?\HID#{00001124-0000-1000-8000-00805f9b34fb}_VID&0002045e_PID&0815&Col01#a&1&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}\KBD"
            ),
            r"HID\{00001124-0000-1000-8000-00805f9b34fb}_VID&0002045e_PID&0815&Col01\a&1&0&0000"
        );
        assert_eq!(instance_id_from_path(r"HID#a#b#{guid}"), r"HID\a\b");
        assert_eq!(instance_id_from_path(r"\\?\nohash"), "");
        assert_eq!(instance_id_from_path(""), "");
    }

    #[test]
    fn first_endpoint_adds_device() {
        let mut s = MergeState::default();
        let out = s.upsert("e1", ep("Pen", false, A, false));
        assert_eq!(
            out,
            vec![BluetoothMsg::Added(device(A, "Pen", false, "Bluetooth Classic"))]
        );
        assert_eq!(s.devices().len(), 1);
    }

    #[test]
    fn endpoints_without_container_are_ignored() {
        let mut s = MergeState::default();
        assert!(s.upsert("e1", ep("Ghost", true, Guid::NIL, false)).is_empty());
        assert!(s.contains("e1"));
        assert!(s.devices().is_empty());
        assert!(s.remove("e1").is_empty());
        assert!(!s.contains("e1"));
    }

    #[test]
    fn classic_and_le_merge_by_container() {
        let mut s = MergeState::default();
        s.upsert("classic", ep("Ring", false, A, false));
        let out = s.upsert("le", ep("Ring LE", true, A, true));
        assert_eq!(
            out,
            vec![BluetoothMsg::Changed(device(A, "Ring", true, "Classic + LE"))]
        );
        // A second device stays separate.
        let out = s.upsert("other", ep("Mouse", false, B, true));
        assert_eq!(
            out,
            vec![BluetoothMsg::Added(device(B, "Mouse", false, "Bluetooth LE"))]
        );
        assert_eq!(s.devices().len(), 2);
    }

    #[test]
    fn name_is_first_non_blank_or_unnamed() {
        let mut s = MergeState::default();
        let out = s.upsert("e1", ep("  ", false, A, true));
        assert_eq!(
            out,
            vec![BluetoothMsg::Added(device(A, UNNAMED_DEVICE, false, "Bluetooth LE"))]
        );
        let out = s.upsert("e2", ep("Keyboard", false, A, true));
        assert_eq!(
            out,
            vec![BluetoothMsg::Changed(device(A, "Keyboard", false, "Bluetooth LE"))]
        );
        // The first endpoint gets a name: it comes first (arrival order is kept on update).
        let out = s.upsert("e1", ep("Keyboard Classic", false, A, true));
        assert_eq!(
            out,
            vec![BluetoothMsg::Changed(device(
                A,
                "Keyboard Classic",
                false,
                "Bluetooth LE"
            ))]
        );
    }

    #[test]
    fn changed_only_when_data_changes() {
        let mut s = MergeState::default();
        s.upsert("e1", ep("Pen", false, A, false));
        assert!(s.upsert("e1", ep("Pen", false, A, false)).is_empty());
        // A second endpoint that changes nothing visible.
        assert!(s.upsert("e2", ep("Other", false, A, false)).is_empty());
        let out = s.upsert("e2", ep("Other", true, A, false));
        assert_eq!(
            out,
            vec![BluetoothMsg::Changed(device(A, "Pen", true, "Bluetooth Classic"))]
        );
        // Connected stays true while any endpoint is connected.
        assert!(s.upsert("e1", ep("Pen", true, A, false)).is_empty());
        let out = s.upsert("e2", ep("Other", false, A, false));
        assert!(out.is_empty(), "e1 still connected: {out:?}");
    }

    #[test]
    fn removing_last_endpoint_removes_device() {
        let mut s = MergeState::default();
        s.upsert("classic", ep("Ring", true, A, false));
        s.upsert("le", ep("Ring", false, A, true));
        let out = s.remove("classic");
        assert_eq!(
            out,
            vec![BluetoothMsg::Changed(device(A, "Ring", false, "Bluetooth LE"))]
        );
        let out = s.remove("le");
        assert_eq!(
            out,
            vec![BluetoothMsg::Removed(device(A, "Ring", false, "Bluetooth LE"))]
        );
        assert!(s.devices().is_empty());
        assert!(s.remove("le").is_empty());
        assert!(s.remove("unknown").is_empty());
        // Pairing again adds it again.
        let out = s.upsert("le", ep("Ring", false, A, true));
        assert_eq!(out, vec![BluetoothMsg::Added(device(A, "Ring", false, "Bluetooth LE"))]);
    }

    #[test]
    fn container_change_rebuilds_both() {
        let mut s = MergeState::default();
        s.upsert("e1", ep("Pen", false, A, false));
        let out = s.upsert("e1", ep("Pen", false, B, false));
        assert_eq!(
            out,
            vec![
                BluetoothMsg::Removed(device(A, "Pen", false, "Bluetooth Classic")),
                BluetoothMsg::Added(device(B, "Pen", false, "Bluetooth Classic")),
            ]
        );
        // Losing the container removes it.
        let out = s.upsert("e1", ep("Pen", false, Guid::NIL, false));
        assert_eq!(
            out,
            vec![BluetoothMsg::Removed(device(B, "Pen", false, "Bluetooth Classic"))]
        );
    }

    #[test]
    fn msg_device_accessor() {
        let d = device(A, "Pen", false, "Bluetooth LE");
        assert_eq!(BluetoothMsg::Removed(d.clone()).device(), &d);
    }
}
