//! Read-only system status and explicitly gated audio effects. System-bus
//! adapters never start a service or change network/power configuration.
use std::{
    io::Read,
    process::{Command, Stdio},
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Audio {
    pub volume: u16,
    pub muted: bool,
}
#[derive(Clone, Debug, Default)]
pub(crate) struct Snapshot {
    pub audio: Option<Audio>,
    pub network: Option<&'static str>,
    pub battery: Option<u8>,
    pub on_battery: Option<bool>,
    pub notice: String,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum AudioAction {
    Volume { expected: Audio, value: u8 },
    Mute { expected: Audio, value: bool },
}
trait AudioBackend {
    fn read(&self) -> Option<Audio>;
    fn set_volume(&self, volume: u8) -> bool;
    fn set_mute(&self, mute: bool) -> bool;
}
fn run_wpctl(args: &[&str]) -> Option<String> {
    let mut child = Command::new("wpctl")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + Duration::from_millis(800);
    loop {
        match child.try_wait() {
            Ok(Some(exit)) => {
                if !exit.success() {
                    return None;
                }
                let mut value = String::new();
                child
                    .stdout
                    .take()?
                    .take(1024)
                    .read_to_string(&mut value)
                    .ok()?;
                return Some(value);
            }
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}
fn parse_audio(text: &str) -> Option<Audio> {
    let mut fields = text.split_whitespace();
    if fields.next()? != "Volume:" {
        return None;
    }
    let value = fields.next()?.parse::<f32>().ok()?;
    if !value.is_finite() || value < 0. || value > 4. {
        return None;
    }
    let muted = match fields.next() {
        None => false,
        Some("[MUTED]") => true,
        _ => return None,
    };
    if fields.next().is_some() {
        return None;
    }
    Some(Audio {
        volume: (value * 100.).round() as u16,
        muted,
    })
}
struct WirePlumber;
const SINK: &str = "@DEFAULT_AUDIO_SINK@";
impl AudioBackend for WirePlumber {
    fn read(&self) -> Option<Audio> {
        parse_audio(&run_wpctl(&["get-volume", SINK])?)
    }
    fn set_volume(&self, volume: u8) -> bool {
        let value = format!("{:.2}", f32::from(volume) / 100.);
        run_wpctl(&["set-volume", "-l", "1.0", SINK, &value]).is_some()
    }
    fn set_mute(&self, mute: bool) -> bool {
        run_wpctl(&["set-mute", SINK, if mute { "1" } else { "0" }]).is_some()
    }
}
fn apply_audio(backend: &impl AudioBackend, enabled: bool, action: AudioAction) -> bool {
    if !enabled {
        return false;
    }
    let expected = match action {
        AudioAction::Volume { expected, .. } | AudioAction::Mute { expected, .. } => expected,
    };
    if backend.read() != Some(expected) {
        return false;
    }
    match action {
        AudioAction::Volume { value, .. } if value <= 100 => backend.set_volume(value),
        AudioAction::Mute { value, .. } => backend.set_mute(value),
        _ => false,
    }
}

fn network_label(state: u32, connectivity: u32) -> &'static str {
    match state {
        10 => "Network asleep",
        20 | 30 => "Disconnected",
        40 => "Connecting",
        50..=70 => match connectivity {
            4 => "Online",
            3 => "Limited",
            2 => "Portal",
            1 => "No internet",
            _ => "Connected",
        },
        _ => "Network unknown",
    }
}
fn owned(conn: &zbus::blocking::Connection, name: &str) -> bool {
    use zbus::{blocking::fdo::DBusProxy, names::BusName};
    BusName::try_from(name)
        .ok()
        .and_then(|name| {
            DBusProxy::new(conn)
                .ok()
                .and_then(|p| p.name_has_owner(name).ok())
        })
        .unwrap_or(false)
}
fn read_system(conn: &zbus::blocking::Connection, s: &mut Snapshot) {
    use zbus::blocking::Proxy;
    let nm = "org.freedesktop.NetworkManager";
    if owned(conn, nm)
        && let Ok(p) = Proxy::new(conn, nm, "/org/freedesktop/NetworkManager", nm)
    {
        s.network = p
            .get_property::<u32>("State")
            .ok()
            .map(|state| network_label(state, p.get_property::<u32>("Connectivity").unwrap_or(0)));
    }
    let upower = "org.freedesktop.UPower";
    if owned(conn, upower) {
        if let Ok(p) = Proxy::new(conn, upower, "/org/freedesktop/UPower", upower) {
            s.on_battery = p.get_property::<bool>("OnBattery").ok();
        }
        if let Ok(p) = Proxy::new(
            conn,
            upower,
            "/org/freedesktop/UPower/devices/DisplayDevice",
            "org.freedesktop.UPower.Device",
        ) && p.get_property::<bool>("IsPresent").unwrap_or(false)
        {
            s.battery = p
                .get_property::<f64>("Percentage")
                .ok()
                .filter(|n| n.is_finite() && (0.0..=100.0).contains(n))
                .map(|n| n.round() as u8);
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct AudioSample {
    pub serial: u64,
    pub audio: Option<Audio>,
}
enum Request {
    Apply(AudioAction),
    SampleAudio(u64),
}

#[derive(Clone)]
pub(crate) struct Handle {
    state: Arc<Mutex<Snapshot>>,
    send: mpsc::SyncSender<Request>,
    sampled: Arc<Mutex<Option<AudioSample>>>,
    audio_controls: bool,
}
impl Handle {
    pub(crate) fn fixture() -> Self {
        let (send, _receive) = mpsc::sync_channel(1);
        Self {
            state: Arc::new(Mutex::new(Snapshot {
                audio: Some(Audio {
                    volume: 65,
                    muted: false,
                }),
                network: Some("Online"),
                battery: Some(78),
                on_battery: Some(true),
                notice: String::new(),
            })),
            send,
            sampled: Default::default(),
            audio_controls: false,
        }
    }

    pub(crate) fn start(audio_controls: bool) -> Option<Self> {
        let audio_controls =
            audio_controls && crate::notifications::PrivateBus::environment().is_ok();
        let state = Arc::new(Mutex::new(Snapshot::default()));
        let view = state.clone();
        let (send, receive) = mpsc::sync_channel(4);
        let sampled = Arc::new(Mutex::new(None));
        let samples = sampled.clone();
        std::thread::Builder::new()
            .name("bd-system-status".into())
            .spawn(move || {
                let system = zbus::blocking::connection::Builder::system()
                    .and_then(|b| b.method_timeout(Duration::from_millis(700)).build())
                    .ok();
                let backend = WirePlumber;
                let mut notice = String::new();
                loop {
                    let mut snapshot = Snapshot {
                        audio: backend.read(),
                        notice: std::mem::take(&mut notice),
                        ..Default::default()
                    };
                    if let Some(conn) = &system {
                        read_system(conn, &mut snapshot);
                    }
                    *view.lock().unwrap() = snapshot;
                    match receive.recv_timeout(Duration::from_secs(2)) {
                        Ok(Request::Apply(action)) => {
                            if !apply_audio(&backend, audio_controls, action) {
                                notice =
                                    "Audio unchanged: status stale or control unavailable".into();
                            }
                        }
                        Ok(Request::SampleAudio(serial)) => {
                            let audio = backend.read();
                            *samples.lock().unwrap() = Some(AudioSample { serial, audio });
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
            })
            .ok()?;
        Some(Self {
            state,
            send,
            sampled,
            audio_controls,
        })
    }
    pub(crate) fn snapshot(&self) -> Snapshot {
        self.state.lock().unwrap().clone()
    }
    pub(crate) fn controls(&self) -> bool {
        self.audio_controls
    }
    pub(crate) fn send(&self, action: AudioAction) -> bool {
        self.audio_controls && self.send.try_send(Request::Apply(action)).is_ok()
    }
    /// A routed volume key requests a fresh read only. No audio write is queued.
    pub(crate) fn request_sample(&self, serial: u64) -> bool {
        self.send.try_send(Request::SampleAudio(serial)).is_ok()
    }
    pub(crate) fn sample(&self) -> Option<AudioSample> {
        *self.sampled.lock().unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    struct Fake {
        current: Cell<Audio>,
        writes: Cell<usize>,
    }
    impl AudioBackend for Fake {
        fn read(&self) -> Option<Audio> {
            Some(self.current.get())
        }
        fn set_volume(&self, value: u8) -> bool {
            self.writes.set(self.writes.get() + 1);
            self.current.set(Audio {
                volume: u16::from(value),
                ..self.current.get()
            });
            true
        }
        fn set_mute(&self, value: bool) -> bool {
            self.writes.set(self.writes.get() + 1);
            self.current.set(Audio {
                muted: value,
                ..self.current.get()
            });
            true
        }
    }
    #[test]
    fn read_only_and_stale_controls_have_no_effect() {
        let current = Audio {
            volume: 50,
            muted: false,
        };
        let fake = Fake {
            current: Cell::new(current),
            writes: Cell::new(0),
        };
        let action = AudioAction::Volume {
            expected: current,
            value: 70,
        };
        assert!(!apply_audio(&fake, false, action));
        assert_eq!(fake.writes.get(), 0);
        assert!(apply_audio(&fake, true, action));
        assert!(!apply_audio(&fake, true, action));
        assert_eq!(fake.writes.get(), 1);
        assert!(!apply_audio(
            &fake,
            true,
            AudioAction::Volume {
                expected: fake.current.get(),
                value: 200
            }
        ));
        assert!(apply_audio(
            &fake,
            true,
            AudioAction::Mute {
                expected: fake.current.get(),
                value: true
            }
        ));
        assert_eq!(fake.writes.get(), 2);
    }
    #[test]
    fn parse_status_strictly() {
        assert_eq!(
            parse_audio("Volume: 0.42 [MUTED]\n"),
            Some(Audio {
                volume: 42,
                muted: true
            })
        );
        assert_eq!(parse_audio("Volume: NaN"), None);
        assert_eq!(parse_audio("Volume: -1"), None);
        assert_eq!(network_label(70, 4), "Online");
        assert_eq!(network_label(20, 4), "Disconnected");
    }
    struct NetworkFixture;
    #[zbus::interface(name = "org.freedesktop.NetworkManager")]
    impl NetworkFixture {
        #[zbus(property)]
        fn state(&self) -> u32 {
            70
        }
        #[zbus(property)]
        fn connectivity(&self) -> u32 {
            4
        }
    }
    struct PowerFixture;
    #[zbus::interface(name = "org.freedesktop.UPower")]
    impl PowerFixture {
        #[zbus(property)]
        fn on_battery(&self) -> bool {
            true
        }
    }
    struct BatteryFixture;
    #[zbus::interface(name = "org.freedesktop.UPower.Device")]
    impl BatteryFixture {
        #[zbus(property)]
        fn is_present(&self) -> bool {
            true
        }
        #[zbus(property)]
        fn percentage(&self) -> f64 {
            78.0
        }
    }
    #[test]
    fn private_bus_reads_only_network_and_power_properties() {
        let bus = crate::test_bus::TestBus::new();
        let client = bus.connection();
        let mut s = Snapshot::default();
        read_system(&client, &mut s);
        assert_eq!(s.network, None);
        assert_eq!(s.battery, None);
        let _network = zbus::blocking::connection::Builder::address(bus.address.as_str())
            .unwrap()
            .serve_at("/org/freedesktop/NetworkManager", NetworkFixture)
            .unwrap()
            .name("org.freedesktop.NetworkManager")
            .unwrap()
            .build()
            .unwrap();
        let _power = zbus::blocking::connection::Builder::address(bus.address.as_str())
            .unwrap()
            .serve_at("/org/freedesktop/UPower", PowerFixture)
            .unwrap()
            .serve_at(
                "/org/freedesktop/UPower/devices/DisplayDevice",
                BatteryFixture,
            )
            .unwrap()
            .name("org.freedesktop.UPower")
            .unwrap()
            .build()
            .unwrap();
        read_system(&client, &mut s);
        assert_eq!(s.network, Some("Online"));
        assert_eq!(s.on_battery, Some(true));
        assert_eq!(s.battery, Some(78));
    }
}
