//! Fake devices, events and rules for `--demo` and headless snapshots (no hardware needed).

use std::sync::Arc;

use idi_core::mapping::{MappingOperation, MappingRule};
use idi_core::model::{BluetoothDevice, DeviceId, DeviceInfo, EventTime, Guid, InputEvent};
use idi_platform::raw_input::DeviceEntry;
use idi_platform::touch_service::TouchSnapshot;

use crate::state::{Section, Selection, State};

const RING: Guid = Guid(0x6fdd_c8a2_afde_11f0_b03a_3800_259e_f006);
const HEADSET: Guid = Guid(0x2a2a_2b2b_3c3c_4d4d_5e5e_6f6f_7a7a_8b8b);
const BOARD: Guid = Guid(0x1111_2222_3333_4444_5555_6666_7777_8888);

fn info(path: &str, name: &str, kind: &str, vid_pid: &str, container: Option<Guid>, bt: bool) -> DeviceInfo {
    DeviceInfo {
        path: path.into(),
        name: name.into(),
        kind: kind.into(),
        vid_pid: Some(vid_pid.into()),
        is_bluetooth: bt,
        container_id: container,
        manufacturer: Some("Demo Inc.".into()),
        ..DeviceInfo::default()
    }
}

#[allow(clippy::too_many_arguments)]
fn ev(
    t: i64,
    device: u64,
    action: &str,
    name: &str,
    code: &str,
    behavior: &str,
    details: &str,
    trigger: Option<&str>,
    applied: bool,
    minor: bool,
) -> InputEvent {
    InputEvent {
        time: EventTime::new(1_760_000_000_000 + t, 0),
        device: DeviceId(device),
        action: action.into(),
        name: name.into(),
        code: code.into(),
        behavior: behavior.into(),
        details: details.into(),
        is_minor: minor,
        is_movement: false,
        is_relative: false,
        dx: 0,
        dy: 0,
        reports: 1,
        is_applied: applied,
        trigger_id: trigger.map(str::to_owned),
    }
}

impl State {
    /// A state full of plausible data; the ring is selected with its stream showing.
    pub fn demo() -> State {
        let mut s = State::new();
        s.hidhide_installed = true;
        s.gpu_adapters = vec![
            "Intel(R) Arc(TM) Graphics".into(),
            "NVIDIA GeForce RTX 4070 Laptop GPU".into(),
        ];
        s.data_folder = r"C:\Users\you\AppData\Roaming\InputDeviceInterceptor".into();
        s.bluetooth = vec![
            BluetoothDevice {
                container_id: RING,
                name: "Smart Ring".into(),
                is_connected: true,
                transport: "Bluetooth LE".into(),
                ..BluetoothDevice::default()
            },
            BluetoothDevice {
                container_id: HEADSET,
                name: "Studio Headphones".into(),
                is_connected: true,
                transport: "Bluetooth Classic".into(),
                ..BluetoothDevice::default()
            },
            BluetoothDevice {
                container_id: BOARD,
                name: "Keychron K3".into(),
                is_connected: false,
                transport: "Classic + LE".into(),
                ..BluetoothDevice::default()
            },
        ];
        let list = [
            (
                1,
                info(
                    r"\\?\HID#VID_1EA7&PID_0064&COL01#1",
                    "Smart Ring",
                    "Consumer Control (media keys)",
                    "1EA7:0064",
                    Some(RING),
                    true,
                ),
            ),
            (
                2,
                info(
                    r"\\?\HID#VID_1EA7&PID_0064&COL02#2",
                    "Smart Ring",
                    "Touch Screen",
                    "1EA7:0064",
                    Some(RING),
                    true,
                ),
            ),
            (
                3,
                info(
                    r"\\?\HID#VID_1EA7&PID_0064&COL03#3",
                    "Smart Ring",
                    "Mouse",
                    "1EA7:0064",
                    Some(RING),
                    true,
                ),
            ),
            (
                4,
                info(
                    r"\\?\HID#VID_0B05&PID_19B6#4",
                    "ASUSTeK Computer Inc.",
                    "Keyboard",
                    "0B05:19B6",
                    None,
                    false,
                ),
            ),
            (
                5,
                info(
                    r"\\?\HID#VID_1EA7&PID_0066#5",
                    "2.4G Mouse",
                    "Mouse",
                    "1EA7:0066",
                    None,
                    false,
                ),
            ),
        ];
        for (id, i) in list {
            s.upsert_device(DeviceEntry {
                id: DeviceId(id),
                info: i,
            });
        }
        s.devices
            .sort_by(|a, b| idi_platform::raw_input::display_order(&a.info, &b.info));
        s.expanded.insert(RING);
        s.update_input_summaries();
        s.select(Selection::Bluetooth(RING));
        s.record_movement = true;

        let rows = [
            ev(
                0,
                1,
                "Pressed",
                "Volume Up",
                "0x00E9",
                "Mapped to Scroll down 3; Windows default blocked (raises the volume)",
                "",
                Some("hid:000C:00E9"),
                true,
                false,
            ),
            ev(130, 1, "Released", "Volume Up", "0x00E9", "—", "", None, false, true),
            ev(
                900,
                2,
                "Swipe",
                "Swipe up",
                "↑ 142",
                "Windows scrolls the window under the fake finger",
                "from 40,300 to 40,158",
                Some("touch:up"),
                true,
                false,
            ),
            ev(
                1500,
                3,
                "Pressed",
                "Left button",
                "0x0001",
                "Clicks what is under the pointer",
                "",
                Some("mouse:0001"),
                true,
                false,
            ),
            ev(
                1620,
                3,
                "Released",
                "Left button",
                "0x0001",
                "Clicks what is under the pointer",
                "click",
                None,
                true,
                true,
            ),
            ev(
                2300,
                1,
                "Pressed",
                "Play/Pause",
                "0x00CD",
                "Toggles media playback",
                "",
                Some("hid:000C:00CD"),
                true,
                false,
            ),
            ev(
                3100,
                2,
                "Tap",
                "Tap",
                "•",
                "Windows clicks at the fake finger",
                "",
                Some("touch:tap"),
                true,
                false,
            ),
            ev(
                3900,
                3,
                "Scroll",
                "Mouse wheel up",
                "WHEEL +120",
                "Scrolls what is under the pointer",
                "1 notch",
                Some("wheel:up"),
                true,
                false,
            ),
        ];
        for e in rows {
            s.on_input(e);
        }
        let mut mv = ev(
            4400,
            3,
            "Move",
            "Pointer move",
            "Δ +14, -6",
            "Moves the pointer",
            "9 reports",
            None,
            true,
            false,
        );
        mv.is_movement = true;
        mv.is_relative = true;
        s.on_input(mv);
        s.clock = 1.0;
        s.pulses.clear();

        let key = idi_core::mapping::device_key_bt(RING);
        let mut a = MappingRule::new(key.clone(), "Smart Ring", "hid:000C:00E9");
        a.block_default = true;
        a.scroll_amount = 3.0;
        let mut b = MappingRule::new(key.clone(), "Smart Ring", "touch:up");
        b.operation = MappingOperation::Keyboard;
        b.ctrl = true;
        b.shift = true;
        b.key_vk = 0x54;
        let mut c = MappingRule::new(key, "Smart Ring", "hid:000C:00CD");
        c.operation = MappingOperation::ScrollUp;
        c.scroll_amount = 0.5;
        c.block_default = true;
        c.enabled = false;
        s.rules = vec![a, b, c];
        s.sync_recorders();

        s.touch = Some(TouchSnapshot {
            hidhide_installed: true,
            busy: false,
            exit_pending: false,
            exited: false,
            read_while_blocked: true,
            collections: Vec::new(),
            messages: Default::default(),
            connected: [RING].into_iter().collect(),
        });
        s.audio = vec![idi_platform::audio::AudioEndpoint {
            id: "{0.0.0.00000000}.{demo-headset}".into(),
            container: HEADSET,
            name: "Headphones (Studio Headphones)".into(),
            active: true,
            volume: Some(0.62),
            muted: false,
        }];
        s.volumes.entry(HEADSET, "Studio Headphones", 0.35);
        s
    }

    pub fn demo_scene(section: Section) -> State {
        let mut s = State::demo();
        if section == Section::Sound {
            s.select(Selection::Bluetooth(HEADSET));
        }
        s.section = section;
        s
    }
}

#[allow(dead_code)]
fn _keep(_: Arc<()>) {}
