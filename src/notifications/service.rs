//! Standard freedesktop notification methods and signals. Bus I/O and expiry
//! happen off the GPUI thread. Never replace an existing notification daemon.
use super::model::{Incoming, Reason, Snapshot, State};
use bd_session::private_bus::PrivateBus;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};
use zbus::{fdo, object_server::SignalEmitter, zvariant::OwnedValue};
const NAME: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
type Shared = Arc<Mutex<State>>;
struct Daemon(Shared);

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Daemon {
    fn get_capabilities(&self) -> Vec<&str> {
        vec!["actions", "body"]
    }
    #[zbus(out_args("name", "vendor", "version", "spec_version"))]
    fn get_server_information(&self) -> (&str, &str, &str, &str) {
        ("Baby Dragon", "Baby Dragon", "0.5", "1.2")
    }
    #[allow(clippy::too_many_arguments)]
    async fn notify(
        &self,
        app_name: String,
        replaces_id: u32,
        _app_icon: String,
        summary: String,
        body: String,
        actions: Vec<String>,
        hints: HashMap<String, OwnedValue>,
        expire_timeout: i32,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> fdo::Result<u32> {
        let resident = hints
            .get("resident")
            .and_then(|v| bool::try_from(v).ok())
            .unwrap_or(false);
        let critical = hints.get("urgency").and_then(|v| u8::try_from(v).ok()) == Some(2);
        let (id, evicted) = self
            .0
            .lock()
            .unwrap()
            .insert(
                Incoming {
                    replaces: replaces_id,
                    app: app_name,
                    summary,
                    body,
                    actions,
                    timeout: expire_timeout,
                    resident,
                    critical,
                    at: jiff::Zoned::now().datetime(),
                },
                Instant::now(),
            )
            .map_err(|e| fdo::Error::InvalidArgs(e.into()))?;
        if let Some(old) = evicted {
            let _ = Self::notification_closed(&emitter, old, Reason::Other as u32).await;
        }
        Ok(id)
    }
    async fn close_notification(
        &self,
        id: u32,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> fdo::Result<()> {
        let closed = self.0.lock().unwrap().close(id, None, Reason::Closed);
        if !closed {
            return Err(fdo::Error::Failed(
                "No active notification with that ID".into(),
            ));
        }
        let _ = Self::notification_closed(&emitter, id, Reason::Closed as u32).await;
        Ok(())
    }
    #[zbus(signal)]
    async fn notification_closed(
        emitter: &SignalEmitter<'_>,
        id: u32,
        reason: u32,
    ) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn action_invoked(
        emitter: &SignalEmitter<'_>,
        id: u32,
        action_key: &str,
    ) -> zbus::Result<()>;
}

#[derive(Clone)]
pub(crate) enum Action {
    Dismiss { id: u32, revision: u64 },
    DismissApp(String),
    DismissAll,
    ClearHistory,
    MarkRead,
    SetDnd(bool),
    Hold { revision: u64, until: Instant },
    Invoke { id: u32, revision: u64, key: String },
}
#[derive(Clone)]
pub(crate) struct Handle {
    sender: mpsc::SyncSender<Action>,
    state: Shared,
    status: Arc<Mutex<String>>,
}
impl Handle {
    pub(crate) fn start() -> Result<Self, String> {
        Self::on_bus(super::private_bus()?).map_err(str::to_owned)
    }
    fn on_bus(bus: PrivateBus) -> Result<Self, &'static str> {
        let state = Arc::new(Mutex::new(State::default()));
        let status = Arc::new(Mutex::new(String::from("Starting notifications")));
        let (sender, receiver) = mpsc::sync_channel(16);
        let actor = state.clone();
        let errors = status.clone();
        std::thread::Builder::new()
            .name("bd-notifications".into())
            .spawn(move || {
                let connection = (|| -> zbus::Result<_> {
                    let conn = zbus::blocking::connection::Builder::address(bus.address())?
                        .serve_at(PATH, Daemon(actor.clone()))?
                        .build()?;
                    // Explicit no queue, no replacement, and refuse any existing owner.
                    let reply = conn.request_name_with_flags(
                        NAME,
                        zbus::fdo::RequestNameFlags::DoNotQueue.into(),
                    )?;
                    if reply != zbus::fdo::RequestNameReply::PrimaryOwner {
                        return Err(zbus::Error::Failure(
                            "Notification name already owned".into(),
                        ));
                    }
                    Ok(conn)
                })();
                let Ok(connection) = connection else {
                    *errors.lock().unwrap() = "Private notification daemon unavailable".into();
                    return;
                };
                errors.lock().unwrap().clear();
                let emit_closed = |id, reason| {
                    let _ = connection.emit_signal(
                        None::<&str>,
                        PATH,
                        NAME,
                        "NotificationClosed",
                        &(id, reason as u32),
                    );
                };
                loop {
                    let action = match receiver.recv_timeout(Duration::from_millis(100)) {
                        Ok(a) => Some(a),
                        Err(mpsc::RecvTimeoutError::Timeout) => None,
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    };
                    let expired = actor.lock().unwrap().expire(Instant::now());
                    for id in expired {
                        emit_closed(id, Reason::Expired);
                    }
                    match action {
                        Some(Action::Dismiss { id, revision }) => {
                            let closed =
                                actor
                                    .lock()
                                    .unwrap()
                                    .close(id, Some(revision), Reason::Dismissed);
                            if closed {
                                emit_closed(id, Reason::Dismissed);
                            }
                        }
                        Some(Action::DismissApp(app)) => {
                            let ids = actor.lock().unwrap().dismiss_app(&app);
                            for id in ids {
                                emit_closed(id, Reason::Dismissed);
                            }
                        }
                        Some(Action::DismissAll) => {
                            let ids = actor.lock().unwrap().dismiss_all();
                            for id in ids {
                                emit_closed(id, Reason::Dismissed);
                            }
                        }
                        Some(Action::ClearHistory) => {
                            actor.lock().unwrap().clear_history();
                        }
                        Some(Action::MarkRead) => {
                            actor.lock().unwrap().mark_read();
                        }
                        Some(Action::SetDnd(enabled)) => {
                            actor.lock().unwrap().set_dnd(enabled);
                        }
                        Some(Action::Hold { revision, until }) => {
                            actor.lock().unwrap().hold(revision, until);
                        }
                        Some(Action::Invoke { id, revision, key }) => {
                            let result = actor.lock().unwrap().action(id, revision, &key);
                            if let Some(dismiss) = result {
                                let _ = connection.emit_signal(
                                    None::<&str>,
                                    PATH,
                                    NAME,
                                    "ActionInvoked",
                                    &(id, key),
                                );
                                if dismiss {
                                    emit_closed(id, Reason::Dismissed);
                                }
                            }
                        }
                        None => {}
                    }
                }
            })
            .map_err(|_| "Could not start notification worker")?;
        Ok(Self {
            sender,
            state,
            status,
        })
    }
    pub(crate) fn snapshot(&self) -> Snapshot {
        let mut s = self.state.lock().unwrap().snapshot();
        s.status = self.status.lock().unwrap().clone();
        s
    }
    pub(crate) fn send(&self, action: Action) -> bool {
        self.sender.try_send(action).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_bus::TestBus;
    fn ready(handle: &Handle) {
        for _ in 0..100 {
            if handle.snapshot().status.is_empty() {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("daemon did not start: {}", handle.snapshot().status)
    }
    fn notify(proxy: &zbus::blocking::Proxy<'_>, replaces: u32, timeout: i32) -> u32 {
        proxy
            .call(
                "Notify",
                &(
                    "Fixture",
                    replaces,
                    "",
                    "Title",
                    "Text",
                    vec!["open", "Open"],
                    HashMap::<String, OwnedValue>::new(),
                    timeout,
                ),
            )
            .unwrap()
    }
    #[test]
    fn private_bus_notification_methods_actions_and_name_ownership() {
        let bus = TestBus::new();
        assert!(
            PrivateBus::validate(bus.root.path(), &bus.socket, "unix:path=/run/user/1000/bus")
                .is_err()
        );
        let service = Handle::on_bus(
            PrivateBus::validate(bus.root.path(), &bus.socket, &bus.address).unwrap(),
        )
        .unwrap();
        ready(&service);
        let conn = bus.connection();
        let proxy = zbus::blocking::Proxy::new(&conn, NAME, PATH, NAME).unwrap();
        let caps: Vec<String> = proxy.call("GetCapabilities", &()).unwrap();
        assert_eq!(caps, ["actions", "body"]);
        let info: (String, String, String, String) =
            proxy.call("GetServerInformation", &()).unwrap();
        assert_eq!(info.0, "Baby Dragon");
        // A second instance may not take, queue for, or replace the name.
        let other = Handle::on_bus(
            PrivateBus::validate(bus.root.path(), &bus.socket, &bus.address).unwrap(),
        )
        .unwrap();
        for _ in 0..100 {
            if other.snapshot().status.contains("unavailable") {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(other.snapshot().status.contains("unavailable"));
        let id = notify(&proxy, 0, 0);
        let first = service.snapshot().active[0].revision;
        assert_eq!(notify(&proxy, id, 0), id);
        let second = service.snapshot().active[0].revision;
        assert_ne!(first, second);
        assert!(service.send(Action::Dismiss {
            id,
            revision: first
        }));
        std::thread::sleep(Duration::from_millis(130));
        assert_eq!(service.snapshot().active.len(), 1);
        // Observe actual bus signals, then trigger a deliberate GUI-equivalent intent.
        let mut action_signal = proxy.receive_signal("ActionInvoked").unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            if let Some(message) = action_signal.next() {
                let value = message.body().deserialize::<(u32, String)>().unwrap();
                let _ = tx.send(value);
            }
        });
        assert!(service.send(Action::Invoke {
            id,
            revision: second,
            key: "open".into()
        }));
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2)).unwrap(),
            (id, "open".into())
        );
        assert_eq!(
            service.snapshot().history.last().unwrap().reason,
            Reason::Dismissed
        );
        let id = notify(&proxy, 0, 0);
        let _: () = proxy.call("CloseNotification", &(id,)).unwrap();
        assert!(service.snapshot().active.is_empty());
        assert_eq!(
            service.snapshot().history.last().unwrap().reason,
            Reason::Closed
        );
        notify(&proxy, 0, 50);
        std::thread::sleep(Duration::from_millis(250));
        assert!(service.snapshot().active.is_empty());
        assert_eq!(
            service.snapshot().history.last().unwrap().reason,
            Reason::Expired
        );
    }
}
