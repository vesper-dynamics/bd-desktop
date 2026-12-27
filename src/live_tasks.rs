//! Read-only foreign-toplevel client on an explicitly selected nested display.
//! Runs on one reader thread and publishes bounded, committed snapshots.
use std::{
    collections::BTreeMap,
    io,
    net::Shutdown,
    os::unix::net::UnixStream,
    sync::{Arc, Mutex},
};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, protocol::wl_registry};
use wayland_protocols::ext::foreign_toplevel_list::v1::client::{
    ext_foreign_toplevel_handle_v1 as handle, ext_foreign_toplevel_list_v1 as list,
};

/// A committed toplevel reported by the nested compositor.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveTask {
    /// Compositor-provided identifier, not an authentication token.
    pub identifier: String,
    /// Bounded display-only window title.
    pub title: String,
    /// Bounded display-only app ID.
    pub app_id: String,
}
/// Readable state of the optional task list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskSnapshot {
    /// Most recent committed metadata.
    pub tasks: Vec<LiveTask>,
    /// Status or error, empty after a successful bind.
    pub status: String,
    /// More handles were advertised than the bounded list can hold.
    pub limited: bool,
}
struct Reader {
    shared: Arc<Mutex<TaskSnapshot>>,
    pending: BTreeMap<u32, LiveTask>,
    committed: BTreeMap<u32, LiveTask>,
    manager: Option<list::ExtForeignToplevelListV1>,
    limited: bool,
}
impl Reader {
    fn publish(&self) {
        let mut snapshot = self.shared.lock().unwrap();
        snapshot.tasks = self.committed.values().cloned().collect();
        snapshot.limited = self.limited;
    }
}
fn display_text(value: &str) -> String {
    value.chars().filter(|c| !c.is_control()).take(96).collect()
}
fn permitted_socket(name: &str) -> bool {
    name.strip_prefix("bd-dragon-")
        .and_then(|part| part.parse::<u8>().ok())
        .is_some_and(|number| (1..32).contains(&number))
        && !name.contains('/')
}

/// Verify the opt-in panel will use a Baby Dragon nested display, not the host.
pub fn nested_display_selected() -> bool {
    std::env::var("WAYLAND_DISPLAY").is_ok_and(|name| permitted_socket(&name))
        && std::env::var_os("WAYLAND_SOCKET").is_none()
}

/// A live list connection; dropping it shuts down its own reader socket.
pub struct LiveTasks {
    shared: Arc<Mutex<TaskSnapshot>>,
    cancel: UnixStream,
}
impl LiveTasks {
    /// Connect only to the explicitly selected Baby Dragon nested socket.
    /// No access to the host display, even if its protocol happens to exist.
    pub fn connect() -> Result<Self, String> {
        let name =
            std::env::var("WAYLAND_DISPLAY").map_err(|_| "No nested WAYLAND_DISPLAY selected")?;
        if !nested_display_selected() {
            return Err("Live task list requires a bd-dragon-1…31 nested display".into());
        }
        let directory = std::env::var_os("XDG_RUNTIME_DIR").ok_or("Missing XDG_RUNTIME_DIR")?;
        let stream = UnixStream::connect(std::path::PathBuf::from(directory).join(name))
            .map_err(|e| e.to_string())?;
        Self::from_stream(stream).map_err(|e| e.to_string())
    }
    fn from_stream(stream: UnixStream) -> io::Result<Self> {
        let cancel = stream.try_clone()?;
        let shared = Arc::new(Mutex::new(TaskSnapshot {
            status: "Connecting to nested task list…".into(),
            ..Default::default()
        }));
        let result = shared.clone();
        std::thread::Builder::new()
            .name("bd-live-tasks".into())
            .spawn(move || {
                let run = || -> Result<(), String> {
                    let connection = Connection::from_socket(stream).map_err(|e| e.to_string())?;
                    let mut queue = connection.new_event_queue::<Reader>();
                    let qh = queue.handle();
                    let _registry = connection.display().get_registry(&qh, ());
                    let mut reader = Reader {
                        shared: result.clone(),
                        pending: BTreeMap::new(),
                        committed: BTreeMap::new(),
                        manager: None,
                        limited: false,
                    };
                    queue.roundtrip(&mut reader).map_err(|e| e.to_string())?;
                    if reader.manager.is_none() {
                        return Err("Nested compositor does not advertise a task list".into());
                    }
                    reader.shared.lock().unwrap().status.clear();
                    loop {
                        queue
                            .blocking_dispatch(&mut reader)
                            .map_err(|e| e.to_string())?;
                    }
                };
                if let Err(error) = run() {
                    let mut snapshot = result.lock().unwrap();
                    snapshot.tasks.clear();
                    snapshot.status = display_text(&error);
                }
            })?;
        Ok(Self { shared, cancel })
    }
    /// Read the latest view without doing I/O.
    pub fn snapshot(&self) -> TaskSnapshot {
        self.shared.lock().unwrap().clone()
    }
}
impl Drop for LiveTasks {
    fn drop(&mut self) {
        let _ = self.cancel.shutdown(Shutdown::Both);
    }
}
impl Dispatch<wl_registry::WlRegistry, ()> for Reader {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
            && interface == "ext_foreign_toplevel_list_v1"
            && state.manager.is_none()
        {
            state.manager = Some(registry.bind(name, version.min(1), qh, ()));
        }
    }
}
impl Dispatch<list::ExtForeignToplevelListV1, ()> for Reader {
    fn event(
        state: &mut Self,
        _: &list::ExtForeignToplevelListV1,
        event: list::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let list::Event::Toplevel { toplevel } = event {
            if state.pending.len() >= 128 {
                state.limited = true;
                toplevel.destroy();
                state.publish();
            } else {
                state
                    .pending
                    .insert(toplevel.id().protocol_id(), LiveTask::default());
            }
        }
    }
    wayland_client::event_created_child!(Reader, list::ExtForeignToplevelListV1, [0 => (handle::ExtForeignToplevelHandleV1, ())]);
}
impl Dispatch<handle::ExtForeignToplevelHandleV1, ()> for Reader {
    fn event(
        state: &mut Self,
        proxy: &handle::ExtForeignToplevelHandleV1,
        event: handle::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let id = proxy.id().protocol_id();
        let Some(task) = state.pending.get_mut(&id) else {
            return;
        };
        match event {
            handle::Event::Identifier { identifier } => task.identifier = display_text(&identifier),
            handle::Event::Title { title } => task.title = display_text(&title),
            handle::Event::AppId { app_id } => task.app_id = display_text(&app_id),
            handle::Event::Done => {
                state.committed.insert(id, task.clone());
                state.publish();
            }
            handle::Event::Closed => {
                state.pending.remove(&id);
                state.committed.remove(&id);
                proxy.destroy();
                state.publish();
            }
            _ => {}
        }
    }
}
#[test]
fn explicit_nested_socket_and_display_labels() {
    assert!(permitted_socket("bd-dragon-1"));
    for bad in [
        "wayland-0",
        "/tmp/bd-dragon-1",
        "bd-dragon-0",
        "bd-dragon-32",
        "bd-dragon-1/../wayland-0",
    ] {
        assert!(!permitted_socket(bad));
    }
    assert_eq!(display_text("A\nB\u{001b}"), "AB");
    assert_eq!(display_text(&"é".repeat(200)).chars().count(), 96);
}

#[cfg(test)]
mod protocol_test {
    use super::*;
    use std::{
        sync::Arc,
        time::{Duration, Instant},
    };
    use wayland_protocols::ext::foreign_toplevel_list::v1::server::{
        ext_foreign_toplevel_handle_v1 as sh, ext_foreign_toplevel_list_v1 as sl,
    };
    use wayland_server::{
        Client, DataInit, Dispatch as ServerDispatch, Display, DisplayHandle, GlobalDispatch, New,
        Resource,
        backend::{ClientData, ClientId, DisconnectReason},
    };

    #[derive(Default)]
    struct Fixture {
        window: Option<sh::ExtForeignToplevelHandleV1>,
    }
    struct Data;
    impl ClientData for Data {
        fn initialized(&self, _: ClientId) {}
        fn disconnected(&self, _: ClientId, _: DisconnectReason) {}
    }
    impl GlobalDispatch<sl::ExtForeignToplevelListV1, ()> for Fixture {
        fn bind(
            state: &mut Self,
            dh: &DisplayHandle,
            client: &Client,
            resource: New<sl::ExtForeignToplevelListV1>,
            _: &(),
            data: &mut DataInit<'_, Self>,
        ) {
            let manager = data.init(resource, ());
            let window = client
                .create_resource::<sh::ExtForeignToplevelHandleV1, _, Self>(
                    dh,
                    manager.version(),
                    (),
                )
                .unwrap();
            manager.toplevel(&window);
            window.identifier("fixture-1".into());
            window.title("Before".into());
            window.app_id("org.babydragon.fixture".into());
            window.done();
            state.window = Some(window);
        }
    }
    impl ServerDispatch<sl::ExtForeignToplevelListV1, ()> for Fixture {
        fn request(
            _: &mut Self,
            _: &Client,
            _: &sl::ExtForeignToplevelListV1,
            _: sl::Request,
            _: &(),
            _: &DisplayHandle,
            _: &mut DataInit<'_, Self>,
        ) {
        }
    }
    impl ServerDispatch<sh::ExtForeignToplevelHandleV1, ()> for Fixture {
        fn request(
            _: &mut Self,
            _: &Client,
            _: &sh::ExtForeignToplevelHandleV1,
            _: sh::Request,
            _: &(),
            _: &DisplayHandle,
            _: &mut DataInit<'_, Self>,
        ) {
        }
    }
    #[test]
    fn real_protocol_snapshot_is_atomic_and_closes() {
        let (a, b) = UnixStream::pair().unwrap();
        let mut display = Display::<Fixture>::new().unwrap();
        let mut dh = display.handle();
        dh.create_global::<Fixture, sl::ExtForeignToplevelListV1, _>(1, ());
        dh.insert_client(a, Arc::new(Data)).unwrap();
        let mut state = Fixture::default();
        let tasks = LiveTasks::from_stream(b).unwrap();
        let mut pump = |state: &mut Fixture, expected: &str| {
            let deadline = Instant::now() + Duration::from_secs(2);
            loop {
                display.dispatch_clients(state).unwrap();
                display.flush_clients().unwrap();
                let snapshot = tasks.snapshot();
                if snapshot.status.is_empty()
                    && snapshot
                        .tasks
                        .first()
                        .map(|task| task.title.as_str())
                        .unwrap_or("")
                        == expected
                {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "missing {expected}: {snapshot:?}"
                );
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        pump(&mut state, "Before");
        let window = state.window.clone().unwrap();
        window.title("After".into());
        pump(&mut state, "Before"); // pending title must not be published before done
        window.done();
        pump(&mut state, "After");
        window.closed();
        pump(&mut state, "");
        assert!(tasks.snapshot().tasks.is_empty());
    }
}
