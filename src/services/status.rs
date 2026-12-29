//! Read-only system status and explicitly gated audio effects. System-bus
//! adapters never start a service or change network/power configuration.
use std::{
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

mod audio;
use crate::shell_control::MediaKey;
pub(crate) use audio::{Audio, AudioAction, Feedback};
use audio::{AudioBackend, WirePlumber, apply_audio, key_feedback};

#[derive(Clone, Debug, Default)]
pub(crate) struct Snapshot {
    pub audio: Option<Audio>,
    pub network: Option<&'static str>,
    pub battery: Option<u8>,
    pub on_battery: Option<bool>,
    pub notice: String,
}
fn network_label(state: u32, connectivity: u32) -> &'static str {
    match state {
        10 => "Network asleep",
        20 | 30 => "Disconnected",
        40 => "Connecting",
        50..=70 => match connectivity {
            4 => "Internet connected",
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
    pub feedback: Feedback,
}
enum Request {
    Apply(AudioAction),
    SampleAudio(u64, MediaKey, Instant),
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
                    sink: None,
                }),
                network: Some("Internet connected"),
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
                let backend = WirePlumber {
                    identify: audio_controls,
                };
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
                            if !apply_audio(
                                &backend,
                                audio_controls,
                                action,
                                &|| crate::notifications::PrivateBus::environment().is_ok(),
                            ) {
                                notice =
                                    "Audio change not confirmed: stale status or control unavailable".into();
                            }
                        }
                        Ok(Request::SampleAudio(serial, key, deadline)) => {
                            let (audio, feedback) =
                                key_feedback(&backend, audio_controls, key, deadline, || {
                                    crate::notifications::PrivateBus::environment().is_ok()
                                });
                            view.lock().unwrap().audio = audio;
                            *samples.lock().unwrap() = Some(AudioSample {
                                serial,
                                audio,
                                feedback,
                            });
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
    /// An authenticated routed key requests a fresh sample, optionally applying an explicitly enabled action.
    pub(crate) fn request_sample(&self, serial: u64, key: MediaKey, deadline: Instant) -> bool {
        self.send
            .try_send(Request::SampleAudio(serial, key, deadline))
            .is_ok()
    }
    pub(crate) fn sample(&self) -> Option<AudioSample> {
        *self.sampled.lock().unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn network_status_labels() {
        assert_eq!(network_label(70, 4), "Internet connected");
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
        assert_eq!(s.network, Some("Internet connected"));
        assert_eq!(s.on_battery, Some(true));
        assert_eq!(s.battery, Some(78));
    }
}
