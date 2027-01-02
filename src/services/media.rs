//! Read the actual bd-player projection on the private Baby Dragon bus.
//! Transport methods are sent only after an explicit action, to the same
//! unique D-Bus owner and track/status the user selected. Never activate apps.
use crate::notifications::PrivateBus;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};
use zbus::{
    blocking::{Connection, Proxy, fdo::DBusProxy},
    names::BusName,
    zvariant::{ObjectPath, OwnedValue},
};

const SERVICE: &str = "org.mpris.MediaPlayer2.bd_player";
const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Playback {
    Playing,
    Paused,
    Stopped,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Player {
    owner: String,
    track: Option<String>,
    pub title: String,
    pub playback: Playback,
    pub can_play: bool,
    pub can_pause: bool,
    pub can_next: bool,
    pub can_previous: bool,
    pub can_stop: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Transport {
    Previous,
    Play,
    Pause,
    Next,
    Stop,
}
impl Transport {
    fn method(self) -> &'static str {
        match self {
            Self::Previous => "Previous",
            Self::Play => "Play",
            Self::Pause => "Pause",
            Self::Next => "Next",
            Self::Stop => "Stop",
        }
    }
    pub(crate) fn allowed(self, player: &Player) -> bool {
        match self {
            Self::Previous => player.can_previous,
            Self::Play => player.can_play && player.playback != Playback::Playing,
            Self::Pause => player.can_pause && player.playback == Playback::Playing,
            Self::Next => player.can_next,
            Self::Stop => player.can_stop,
        }
    }
}
#[derive(Clone, Debug, Default)]
pub(crate) struct Snapshot {
    pub player: Option<Player>,
    pub notice: String,
}
struct Request {
    expected: Player,
    action: Transport,
}

fn owner(conn: &Connection) -> Option<String> {
    // GetNameOwner returns only an existing owner; never triggers activation.
    DBusProxy::new(conn)
        .ok()?
        .get_name_owner(BusName::try_from(SERVICE).ok()?)
        .ok()
        .map(|owner| owner.to_string())
}
fn clean(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        .take(120)
        .collect()
}
fn read(conn: &Connection) -> Option<Player> {
    let owner_name = owner(conn)?;
    let proxy = Proxy::new(conn, owner_name.as_str(), PATH, PROPERTIES).ok()?;
    let mut props: HashMap<String, OwnedValue> = proxy.call("GetAll", &(PLAYER,)).ok()?;
    let playback = match <&str>::try_from(props.get("PlaybackStatus")?).ok()? {
        "Playing" => Playback::Playing,
        "Paused" => Playback::Paused,
        "Stopped" => Playback::Stopped,
        _ => return None,
    };
    let yes = |name: &str| {
        props
            .get(name)
            .and_then(|value| bool::try_from(value).ok())
            .unwrap_or(false)
    };
    let controls = yes("CanControl");
    let can_play = controls && yes("CanPlay");
    let can_pause = controls && yes("CanPause");
    let can_next = controls && yes("CanGoNext");
    let can_previous = controls && yes("CanGoPrevious");
    let metadata: HashMap<String, OwnedValue> = props
        .remove("Metadata")
        .and_then(|value| value.try_into().ok())
        .unwrap_or_default();
    let track = metadata
        .get("mpris:trackid")
        .and_then(|value| <&ObjectPath<'_>>::try_from(value).ok())
        .filter(|id| id.as_str().len() <= 1024)
        .map(|id| id.as_str().to_string());
    let title = metadata
        .get("xesam:title")
        .and_then(|value| <&str>::try_from(value).ok())
        .map(clean)
        .unwrap_or_default();
    // Discard a projection if the service changed owners mid-read.
    if owner(conn).as_deref() != Some(&owner_name) {
        return None;
    }
    let controllable_track = track.is_some() || playback == Playback::Stopped;
    drop(proxy);
    Some(Player {
        owner: owner_name,
        track,
        title,
        playback,
        can_play: can_play && controllable_track,
        can_pause: can_pause && controllable_track,
        can_next: can_next && controllable_track,
        can_previous: can_previous && controllable_track,
        can_stop: controls && controllable_track && playback != Playback::Stopped,
    })
}
fn apply(conn: &Connection, request: Request) -> bool {
    let Some(current) = read(conn) else {
        return false;
    };
    if current.owner != request.expected.owner
        || current.track != request.expected.track
        || current.playback != request.expected.playback
        || !request.action.allowed(&current)
    {
        return false;
    }
    // The unique owner prevents an unrelated or newly started player from
    // receiving stale commands even if it acquires the well-known bus name.
    Proxy::new(conn, current.owner.as_str(), PATH, PLAYER)
        .and_then(|proxy| proxy.call::<_, _, ()>(request.action.method(), &()))
        .is_ok()
}

#[derive(Clone)]
pub(crate) struct Handle {
    state: Arc<Mutex<Snapshot>>,
    send: mpsc::SyncSender<Request>,
}
impl Handle {
    pub(crate) fn fixture() -> Self {
        let (send, _) = mpsc::sync_channel(1);
        Self {
            state: Arc::new(Mutex::new(Snapshot {
                player: Some(Player {
                    owner: ":fixture".into(),
                    track: Some("/fixture".into()),
                    title: "Synthetic Now Playing".into(),
                    playback: Playback::Playing,
                    can_play: false,
                    can_pause: false,
                    can_next: false,
                    can_previous: false,
                    can_stop: false,
                }),
                notice: String::new(),
            })),
            send,
        }
    }
    pub(crate) fn start() -> Option<Self> {
        Self::on_bus(crate::notifications::private_bus().ok()?)
    }
    fn on_bus(bus: PrivateBus) -> Option<Self> {
        let state = Arc::new(Mutex::new(Snapshot::default()));
        let view = state.clone();
        let (send, receive) = mpsc::sync_channel::<Request>(2);
        std::thread::Builder::new()
            .name("bd-media-panel".into())
            .spawn(move || {
                let conn = zbus::blocking::connection::Builder::address(bus.address())
                    .and_then(|builder| builder.method_timeout(Duration::from_millis(400)).build());
                let Ok(conn) = conn else {
                    return;
                };
                let mut notice = String::new();
                loop {
                    *view.lock().unwrap() = Snapshot {
                        player: read(&conn),
                        notice: std::mem::take(&mut notice),
                    };
                    match receive.recv_timeout(Duration::from_millis(500)) {
                        Ok(request) => {
                            if !apply(&conn, request) {
                                notice = "Media control unavailable or changed".into();
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
            })
            .ok()?;
        Some(Self { state, send })
    }
    pub(crate) fn snapshot(&self) -> Snapshot {
        self.state.lock().unwrap().clone()
    }
    pub(crate) fn key(&self, key: crate::shell_control::MediaKey) {
        use crate::shell_control::MediaKey;
        let Some(player) = self.snapshot().player else {
            return;
        };
        let action = match key {
            MediaKey::Toggle if player.playback == Playback::Playing => Transport::Pause,
            MediaKey::Toggle => Transport::Play,
            MediaKey::Pause => Transport::Pause,
            MediaKey::Previous => Transport::Previous,
            MediaKey::Next => Transport::Next,
            MediaKey::Stop => Transport::Stop,
            MediaKey::VolumeUp | MediaKey::VolumeDown | MediaKey::VolumeMute => return,
        };
        let _ = self.send(player, action);
    }
    pub(crate) fn send(&self, expected: Player, action: Transport) -> bool {
        action.allowed(&expected) && self.send.try_send(Request { expected, action }).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use zbus::zvariant::{Str, Value};
    struct Fixture {
        calls: Arc<AtomicU32>,
        track: Arc<AtomicU32>,
    }
    #[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
    impl Fixture {
        #[zbus(property)]
        fn playback_status(&self) -> &str {
            "Playing"
        }
        #[zbus(property)]
        fn metadata(&self) -> HashMap<String, OwnedValue> {
            let track = format!(
                "/org/babydragon/Fixture/{}",
                self.track.load(Ordering::SeqCst)
            );
            let path = ObjectPath::try_from(track).unwrap();
            HashMap::from([
                (
                    "xesam:title".into(),
                    OwnedValue::from(Str::from("Fixture\n title")),
                ),
                (
                    "mpris:trackid".into(),
                    OwnedValue::try_from(Value::from(path)).unwrap(),
                ),
            ])
        }
        #[zbus(property)]
        fn can_control(&self) -> bool {
            true
        }
        #[zbus(property)]
        fn can_play(&self) -> bool {
            true
        }
        #[zbus(property)]
        fn can_pause(&self) -> bool {
            true
        }
        #[zbus(property)]
        fn can_go_next(&self) -> bool {
            true
        }
        #[zbus(property)]
        fn can_go_previous(&self) -> bool {
            false
        }
        fn next(&self) {
            self.calls.fetch_add(1, Ordering::SeqCst);
        }
        fn pause(&self) {
            self.calls.fetch_add(1, Ordering::SeqCst);
        }
    }
    fn until(mut check: impl FnMut() -> bool) {
        for _ in 0..150 {
            if check() {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("Media panel fixture timed out")
    }
    #[test]
    fn private_media_projection_validates_owner_track_and_capability() {
        let bus = crate::test_bus::TestBus::new();
        let cap = PrivateBus::validate(bus.root.path(), &bus.socket, &bus.address).unwrap();
        let handle = Handle::on_bus(cap).unwrap();
        let calls = Arc::new(AtomicU32::new(0));
        let track = Arc::new(AtomicU32::new(1));
        let player = zbus::blocking::connection::Builder::address(bus.address.as_str())
            .unwrap()
            .serve_at(
                PATH,
                Fixture {
                    calls: calls.clone(),
                    track: track.clone(),
                },
            )
            .unwrap()
            .name(SERVICE)
            .unwrap()
            .build()
            .unwrap();
        until(|| handle.snapshot().player.is_some());
        let shown = handle.snapshot().player.unwrap();
        assert_eq!(shown.title, "Fixture title");
        assert_eq!(shown.playback, Playback::Playing);
        assert!(!shown.can_previous);
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert!(!handle.send(shown.clone(), Transport::Previous));
        assert!(handle.send(shown.clone(), Transport::Next));
        until(|| calls.load(Ordering::SeqCst) == 1);
        track.store(2, Ordering::SeqCst);
        assert!(handle.send(shown.clone(), Transport::Pause));
        until(|| !handle.snapshot().notice.is_empty());
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        handle.key(crate::shell_control::MediaKey::Toggle);
        until(|| calls.load(Ordering::SeqCst) == 2);
        let current = handle.snapshot().player.unwrap();
        drop(player);
        until(|| handle.snapshot().player.is_none());
        let replacement = zbus::blocking::connection::Builder::address(bus.address.as_str())
            .unwrap()
            .serve_at(
                PATH,
                Fixture {
                    calls: calls.clone(),
                    track: track.clone(),
                },
            )
            .unwrap()
            .name(SERVICE)
            .unwrap()
            .build()
            .unwrap();
        until(|| handle.snapshot().player.is_some());
        assert!(handle.send(current, Transport::Next));
        until(|| !handle.snapshot().notice.is_empty());
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        drop(replacement);
    }
}
