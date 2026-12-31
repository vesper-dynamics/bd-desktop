//! Read-only system status and explicitly gated audio effects. System-bus
//! adapters never start a service or change network/power configuration.
use std::{
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

mod audio;
use crate::shell_control::MediaKey;
pub(crate) use audio::{Audio, AudioAction, Feedback};
use audio::{AudioBackend, AudioTarget, WirePlumber, key_feedback};

#[derive(Clone, Debug, Default)]
pub(crate) struct Snapshot {
    pub audio: Option<Audio>,
    pub network: Option<&'static str>,
    pub wifi_enabled: Option<bool>,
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
        s.wifi_enabled = p.get_property::<bool>("WirelessEnabled").ok();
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
    WakeAudio,
    SampleAudio(u64, MediaKey, Instant),
}

#[derive(Default)]
struct PendingAudio {
    generation: u64,
    target: Option<AudioTarget>,
}
impl PendingAudio {
    fn submit(&mut self, action: AudioAction) -> bool {
        let Some(target) = AudioTarget::merge(self.target, action) else {
            return false;
        };
        if self.target != Some(target) {
            self.generation = self.generation.wrapping_add(1);
            self.target = Some(target);
        }
        true
    }
    fn finish(&mut self, generation: u64) {
        if self.generation == generation {
            self.target = None;
        }
    }
}

#[derive(Clone)]
pub(crate) struct Handle {
    state: Arc<Mutex<Snapshot>>,
    send: mpsc::SyncSender<Request>,
    sampled: Arc<Mutex<Option<AudioSample>>>,
    audio_controls: bool,
    pending: Arc<Mutex<PendingAudio>>,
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
                wifi_enabled: Some(true),
                battery: Some(78),
                on_battery: Some(true),
                notice: String::new(),
            })),
            send,
            sampled: Default::default(),
            audio_controls: false,
            pending: Default::default(),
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
        let pending = Arc::new(Mutex::new(PendingAudio::default()));
        let requests = pending.clone();
        std::thread::Builder::new()
            .name("bd-system-status".into())
            .spawn(move || {
                let system = zbus::blocking::connection::Builder::system()
                    .and_then(|b| b.method_timeout(Duration::from_millis(700)).build())
                    .ok();
                let backend = WirePlumber {
                    identify: audio_controls,
                };
                let mut next_status = Instant::now();
                loop {
                    let work = {
                        let p = requests.lock().unwrap();
                        p.target.map(|target| (p.generation, target))
                    };
                    if let Some((generation, target)) = work {
                        let permit = || {
                            audio_controls
                                && crate::notifications::PrivateBus::environment().is_ok()
                        };
                        let applied = target.apply(&backend, &permit);
                        let after = backend.read();
                        let mut state = view.lock().unwrap();
                        state.audio = after;
                        let mut p = requests.lock().unwrap();
                        if p.generation == generation {
                            state.notice = if applied && target.confirmed(after) {
                                String::new()
                            } else {
                                "Audio change not confirmed".into()
                            };
                            p.finish(generation);
                        }
                    }
                    if Instant::now() >= next_status {
                        let notice = view.lock().unwrap().notice.clone();
                        let mut snapshot = Snapshot {
                            notice,
                            audio: backend.read(),
                            ..Default::default()
                        };
                        if let Some(conn) = &system {
                            read_system(conn, &mut snapshot);
                        }
                        *view.lock().unwrap() = snapshot;
                        next_status = Instant::now() + Duration::from_secs(2);
                    }
                    match receive
                        .recv_timeout(next_status.saturating_duration_since(Instant::now()))
                    {
                        Ok(Request::WakeAudio) => {}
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
            pending,
        })
    }
    pub(crate) fn snapshot(&self) -> Snapshot {
        let state = self.state.lock().unwrap();
        let mut snapshot = state.clone();
        if let Some(target) = self.pending.lock().unwrap().target {
            snapshot.audio = snapshot.audio.map(|audio| target.preview(audio));
        }
        snapshot
    }
    pub(crate) fn controls(&self) -> bool {
        self.audio_controls
    }
    pub(crate) fn send(&self, action: AudioAction) -> bool {
        if !self.audio_controls || !self.pending.lock().unwrap().submit(action) {
            return false;
        }
        // A full channel already wakes the worker. The latest intent lives in
        // the coalescing slot, not in the channel; no final slider value is lost.
        !matches!(
            self.send.try_send(Request::WakeAudio),
            Err(mpsc::TrySendError::Disconnected(_))
        )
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
    fn rapid_audio_intents_keep_the_final_value() {
        let audio = audio::parse_test_audio();
        let mut pending = PendingAudio::default();
        assert!(pending.submit(AudioAction::Volume {
            expected: audio,
            value: 20
        }));
        let old = pending.generation;
        for value in 21..=90 {
            assert!(pending.submit(AudioAction::Volume {
                expected: audio,
                value
            }));
        }
        assert!(pending.submit(AudioAction::Mute {
            expected: audio,
            value: true
        }));
        pending.finish(old);
        let preview = pending.target.unwrap().preview(audio);
        assert_eq!(preview.volume, 90);
        assert!(preview.muted);
        pending.finish(pending.generation);
        assert!(pending.target.is_none());
    }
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
        #[zbus(property)]
        fn wireless_enabled(&self) -> bool {
            true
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
        assert_eq!(s.wifi_enabled, Some(true));
        assert_eq!(s.on_battery, Some(true));
        assert_eq!(s.battery, Some(78));
    }
}
