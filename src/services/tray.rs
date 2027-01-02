//! Private-session StatusNotifierWatcher and bounded host projection. Tray
//! activation is an explicitly selected D-Bus call, never a shell command.
use crate::notifications::PrivateBus;
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};
use zbus::{
    fdo, message::Header, names::BusName, object_server::SignalEmitter, zvariant::ObjectPath,
};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const PATH: &str = "/StatusNotifierWatcher";
const ITEM: &str = "org.kde.StatusNotifierItem";
const LIMIT: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Item {
    id: String,
    owner: String,
    path: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub id: String,
    pub title: String,
    pub icon: Option<PathBuf>,
}
#[derive(Clone, Debug, Default)]
pub(crate) struct Snapshot {
    pub entries: Vec<Entry>,
    pub status: String,
}
type Registry = Arc<Mutex<Vec<Item>>>;
struct Watcher(Registry);

async fn owned_item(
    service: &str,
    header: &Header<'_>,
    conn: &zbus::Connection,
) -> fdo::Result<Item> {
    let sender = header
        .sender()
        .ok_or_else(|| fdo::Error::AccessDenied("Missing sender".into()))?;
    if service.len() > 255 {
        return Err(fdo::Error::InvalidArgs("Item address too long".into()));
    }
    let (owner, path) = if service.starts_with('/') {
        ObjectPath::try_from(service)
            .map_err(|_| fdo::Error::InvalidArgs("Invalid item object path".into()))?;
        (sender.as_str().to_owned(), service.to_owned())
    } else {
        let name = BusName::try_from(service)
            .map_err(|_| fdo::Error::InvalidArgs("Invalid item service name".into()))?;
        let owner = fdo::DBusProxy::new(conn)
            .await?
            .get_name_owner(name)
            .await?;
        if owner.as_str() != sender.as_str() {
            return Err(fdo::Error::AccessDenied(
                "Item is not owned by sender".into(),
            ));
        }
        (owner.as_str().to_owned(), "/StatusNotifierItem".into())
    };
    Ok(Item {
        id: format!("{owner}{path}"),
        owner,
        path,
    })
}

#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    async fn register_status_notifier_item(
        &self,
        service: String,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> fdo::Result<()> {
        let item = owned_item(&service, &header, conn).await?;
        let added = {
            let mut registry = self.0.lock().unwrap();
            if registry.iter().any(|v| v.id == item.id) {
                false
            } else if registry.len() >= LIMIT {
                return Err(fdo::Error::LimitsExceeded("Tray item limit reached".into()));
            } else {
                registry.push(item.clone());
                true
            }
        };
        if added {
            let _ = Self::status_notifier_item_registered(&emitter, &item.id).await;
        }
        Ok(())
    }
    async fn register_status_notifier_host(
        &self,
        service: String,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> fdo::Result<()> {
        // The panel is already the host. Validate other registrations but do
        // not grant extra authority or change any external session.
        owned_item(&service, &header, conn).await?;
        let _ = Self::status_notifier_host_registered(&emitter).await;
        Ok(())
    }
    #[zbus(property)]
    fn registered_status_notifier_items(&self) -> Vec<String> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .map(|i| i.id.clone())
            .collect()
    }
    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn protocol_version(&self) -> i32 {
        0
    }
    #[zbus(signal)]
    async fn status_notifier_item_registered(
        emitter: &SignalEmitter<'_>,
        service: &str,
    ) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn status_notifier_item_unregistered(
        emitter: &SignalEmitter<'_>,
        service: &str,
    ) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn status_notifier_host_registered(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

fn clean(value: &str, max: usize) -> String {
    value
        .chars()
        .filter(|c| !c.is_control() && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        .take(max)
        .collect()
}
fn live(conn: &zbus::blocking::Connection, item: &Item) -> bool {
    BusName::try_from(item.owner.as_str())
        .ok()
        .and_then(|name| {
            zbus::blocking::fdo::DBusProxy::new(conn)
                .ok()
                .and_then(|p| p.name_has_owner(name).ok())
        })
        .unwrap_or(false)
}
fn project(
    conn: &zbus::blocking::Connection,
    registry: &Registry,
    resolver: &crate::catalog::IconResolver,
    cache: &mut BTreeMap<String, Option<PathBuf>>,
) -> Vec<Entry> {
    let snapshot = registry.lock().unwrap().clone();
    let mut result = Vec::new();
    for item in snapshot {
        if !live(conn, &item) {
            registry.lock().unwrap().retain(|v| v.id != item.id);
            let _ = conn.emit_signal(
                None::<&str>,
                PATH,
                WATCHER,
                "StatusNotifierItemUnregistered",
                &(item.id,),
            );
            continue;
        }
        let Ok(proxy) =
            zbus::blocking::Proxy::new(conn, item.owner.as_str(), item.path.as_str(), ITEM)
        else {
            continue;
        };
        let title = proxy
            .get_property::<String>("Title")
            .ok()
            .map_or(String::new(), |s| clean(&s, 64));
        let icon = proxy
            .get_property::<String>("IconName")
            .ok()
            .map_or(String::new(), |s| clean(&s, 128));
        // Some clients only provide pixmaps. Keep a textual fallback and never
        // load file paths/URLs presented as icon names.
        if cache.len() >= 64 {
            cache.clear();
        }
        let icon = if !icon.is_empty()
            && icon != "."
            && icon != ".."
            && icon
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
        {
            cache
                .entry(icon.clone())
                .or_insert_with(|| resolver.lookup(&icon))
                .clone()
        } else {
            None
        };
        result.push(Entry {
            id: item.id,
            title: if title.is_empty() {
                "Tray item".into()
            } else {
                title
            },
            icon,
        });
    }
    result
}
fn activate(conn: &zbus::blocking::Connection, registry: &Registry, id: &str) -> bool {
    let item = registry
        .lock()
        .unwrap()
        .iter()
        .find(|v| v.id == id)
        .cloned();
    let Some(item) = item else {
        return false;
    };
    if !live(conn, &item) {
        return false;
    }
    zbus::blocking::Proxy::new(conn, item.owner.as_str(), item.path.as_str(), ITEM)
        .and_then(|p| p.call::<_, _, ()>("Activate", &(0i32, 0i32)))
        .is_ok()
}
#[derive(Clone)]
pub(crate) struct Handle {
    state: Arc<Mutex<Snapshot>>,
    send: mpsc::SyncSender<String>,
}
impl Handle {
    pub(crate) fn start() -> Option<Self> {
        Self::on_bus(crate::notifications::private_bus().ok()?)
    }
    fn on_bus(bus: PrivateBus) -> Option<Self> {
        let state = Arc::new(Mutex::new(Snapshot {
            entries: vec![],
            status: "Starting tray".into(),
        }));
        let view = state.clone();
        let (send, receive) = mpsc::sync_channel::<String>(8);
        std::thread::Builder::new()
            .name("bd-tray".into())
            .spawn(move || {
                let registry = Arc::new(Mutex::new(Vec::new()));
                let conn = (|| -> zbus::Result<_> {
                    let conn = zbus::blocking::connection::Builder::address(bus.address())?
                        .method_timeout(Duration::from_millis(250))
                        .serve_at(PATH, Watcher(registry.clone()))?
                        .build()?;
                    if conn.request_name_with_flags(
                        WATCHER,
                        zbus::fdo::RequestNameFlags::DoNotQueue.into(),
                    )? != zbus::fdo::RequestNameReply::PrimaryOwner
                    {
                        return Err(zbus::Error::Failure(
                            "Existing status notifier watcher".into(),
                        ));
                    }
                    Ok(conn)
                })();
                let Ok(conn) = conn else {
                    view.lock().unwrap().status = "Private tray unavailable".into();
                    return;
                };
                let mut notice = String::new();
                let mut theme = crate::catalog::IconResolver::selected_theme();
                let mut resolver = crate::catalog::IconResolver::for_theme(&theme);
                let mut cache = BTreeMap::new();
                loop {
                    let selected = crate::catalog::IconResolver::selected_theme();
                    if selected != theme {
                        theme = selected;
                        resolver = crate::catalog::IconResolver::for_theme(&theme);
                        cache.clear();
                    }
                    let entries = project(&conn, &registry, &resolver, &mut cache);
                    *view.lock().unwrap() = Snapshot {
                        entries,
                        status: std::mem::take(&mut notice),
                    };
                    match receive.recv_timeout(Duration::from_secs(1)) {
                        Ok(id) => {
                            if !activate(&conn, &registry, &id) {
                                notice = "Tray item unavailable".into();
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
    pub(crate) fn activate(&self, id: String) -> bool {
        self.send.try_send(id).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    struct Fixture(Arc<AtomicU32>);
    #[zbus::interface(name = "org.kde.StatusNotifierItem")]
    impl Fixture {
        #[zbus(property)]
        fn title(&self) -> &str {
            "Synthetic tray"
        }
        #[zbus(property)]
        fn icon_name(&self) -> &str {
            "audio-volume-high"
        }
        fn activate(&self, _x: i32, _y: i32) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }
    fn until(mut check: impl FnMut() -> bool) {
        for _ in 0..150 {
            if check() {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("Tray test timed out")
    }
    #[test]
    fn private_watcher_registers_activates_and_forgets_disconnected_items() {
        let bus = crate::test_bus::TestBus::new();
        let capability = PrivateBus::validate(bus.root.path(), &bus.socket, &bus.address).unwrap();
        let handle = Handle::on_bus(capability).unwrap();
        until(|| handle.snapshot().status.is_empty());
        let count = Arc::new(AtomicU32::new(0));
        let item = zbus::blocking::connection::Builder::address(bus.address.as_str())
            .unwrap()
            .serve_at("/StatusNotifierItem", Fixture(count.clone()))
            .unwrap()
            .name("org.example.BdTestTray")
            .unwrap()
            .build()
            .unwrap();
        let proxy = zbus::blocking::Proxy::new(&item, WATCHER, PATH, WATCHER).unwrap();
        assert!(
            proxy
                .get_property::<bool>("IsStatusNotifierHostRegistered")
                .unwrap()
        );
        let stranger = bus.connection();
        let other = zbus::blocking::Proxy::new(&stranger, WATCHER, PATH, WATCHER).unwrap();
        assert!(
            other
                .call::<_, _, ()>("RegisterStatusNotifierItem", &("org.example.BdTestTray",))
                .is_err()
        );
        proxy
            .call::<_, _, ()>("RegisterStatusNotifierItem", &("org.example.BdTestTray",))
            .unwrap();
        proxy
            .call::<_, _, ()>("RegisterStatusNotifierItem", &("/StatusNotifierItem",))
            .unwrap();
        until(|| handle.snapshot().entries.len() == 1);
        let entry = handle.snapshot().entries[0].clone();
        assert_eq!(entry.title, "Synthetic tray");
        assert_eq!(count.load(Ordering::SeqCst), 0);
        assert!(handle.activate(entry.id.clone()));
        until(|| count.load(Ordering::SeqCst) == 1);
        drop(proxy);
        drop(item);
        until(|| handle.snapshot().entries.is_empty());
        assert!(handle.activate(entry.id));
        std::thread::sleep(Duration::from_millis(120));
        assert_eq!(count.load(Ordering::SeqCst), 1);
    }
}
