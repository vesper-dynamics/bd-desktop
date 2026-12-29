//! Optional authenticated nested shell control, separate from the read-only
//! Wayland task feed. Requests are literal typed actions; no shell commands,
//! automation, host session access, or retries of effects.
use serde::{Deserialize, Serialize};
use std::{
    io::{BufRead, BufReader, Read, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

/// Explicit compositor request or read-only snapshot.
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Action {
    /// Query current compositor state.
    Snapshot,
    /// Consume queued deliberate compositor hardware media keys.
    PollMedia,
    /// Restore and activate this stable window ID.
    Activate {
        /// Foreign-toplevel identifier.
        id: String,
    },
    /// Minimize this stable window ID.
    Minimize {
        /// Foreign-toplevel identifier.
        id: String,
    },
    /// Switch to one of the four virtual workspaces.
    Workspace {
        /// Zero-based workspace index.
        index: usize,
    },
}
#[derive(Serialize)]
struct Request<'a> {
    version: u8,
    token: &'a str,
    action: Action,
}
/// Compositor-owned window state, joined to metadata using identifier.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct WindowState {
    /// Stable foreign-toplevel identifier.
    pub id: String,
    /// Workspace index.
    pub workspace: usize,
    /// Whether intentionally minimized.
    pub minimized: bool,
    /// Whether currently selected in the active workspace.
    pub active: bool,
}
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MediaKey {
    Toggle,
    Pause,
    Previous,
    Next,
    Stop,
    VolumeUp,
    VolumeDown,
    VolumeMute,
}

impl MediaKey {
    pub(crate) fn volume(self) -> bool {
        matches!(self, Self::VolumeUp | Self::VolumeDown | Self::VolumeMute)
    }
}

/// Most recent response from the private compositor channel.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct ControlSnapshot {
    /// Whether the request succeeded.
    pub ok: bool,
    /// Active zero-based workspace.
    pub workspace: usize,
    /// Bounded list of live compositor windows.
    pub windows: Vec<WindowState>,
    /// Error without secret or raw payload details.
    pub error: Option<String>,
    #[serde(default)]
    pub(crate) media_keys: Vec<MediaKey>,
}
/// Lightweight sender and in-memory view. Dropping it stops the worker.
pub struct ShellControl {
    sender: mpsc::SyncSender<Action>,
    shared: Arc<Mutex<ControlSnapshot>>,
    volume_event: Arc<Mutex<Option<MediaKey>>>,
}
impl ShellControl {
    /// Connect only when a nested compositor explicitly provided both credentials.
    pub fn from_environment() -> Option<Self> {
        Self::with_services(None, false)
    }
    pub(crate) fn with_services(
        media: Option<crate::services::media::Handle>,
        volume_osd: bool,
    ) -> Option<Self> {
        if !crate::live_tasks::nested_display_selected() {
            return None;
        }
        let runtime = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?);
        let path = PathBuf::from(std::env::var_os("BD_CONTROL_SOCKET")?);
        let name = path.file_name()?.to_str()?;
        let token = std::env::var("BD_CONTROL_TOKEN").ok()?;
        if path.parent() != Some(runtime.as_path())
            || !name
                .strip_prefix("bd-control-")
                .is_some_and(|s| s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            || token.len() != 48
            || !token.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return None;
        }
        let (sender, receiver) = mpsc::sync_channel(8);
        let shared = Arc::new(Mutex::new(ControlSnapshot::default()));
        let view = shared.clone();
        let volume_event = Arc::new(Mutex::new(None));
        let volume = volume_event.clone();
        std::thread::Builder::new()
            .name("bd-shell-control".into())
            .spawn(move || {
                loop {
                    let action = match receiver.recv_timeout(Duration::from_millis(250)) {
                        Ok(action) => action,
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            if media.is_some() || volume_osd {
                                Action::PollMedia
                            } else {
                                Action::Snapshot
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    };
                    // Each request is attempted exactly once. No effect replay.
                    let mut snapshot =
                        exchange(&path, &token, action).unwrap_or_else(|_| ControlSnapshot {
                            error: Some("Nested control unavailable".into()),
                            ..Default::default()
                        });
                    if snapshot.ok {
                        for key in snapshot.media_keys.drain(..) {
                            if key.volume() {
                                // Coalesce repeated hardware key observations;
                                // audio authorization is checked by the status adapter.
                                if volume_osd {
                                    *volume.lock().unwrap() = Some(key);
                                }
                            } else if let Some(media) = &media {
                                media.key(key);
                            }
                        }
                    } else {
                        *volume.lock().unwrap() = None;
                    }
                    *view.lock().unwrap() = snapshot;
                }
            })
            .ok()?;
        Some(Self {
            sender,
            shared,
            volume_event,
        })
    }
    /// Get the latest snapshot without blocking the UI on I/O.
    pub fn snapshot(&self) -> ControlSnapshot {
        self.shared.lock().unwrap().clone()
    }
    pub(crate) fn take_volume_event(&self) -> Option<MediaKey> {
        self.volume_event.lock().unwrap().take()
    }
    /// Enqueue a deliberately selected action; never retry a full queue.
    pub fn send(&self, action: Action) -> bool {
        self.sender.try_send(action).is_ok()
    }
}
fn exchange(path: &Path, token: &str, action: Action) -> std::io::Result<ControlSnapshot> {
    let mut stream = UnixStream::connect(path)?;
    stream.set_read_timeout(Some(Duration::from_millis(800)))?;
    stream.set_write_timeout(Some(Duration::from_millis(200)))?;
    serde_json::to_writer(
        &mut stream,
        &Request {
            version: 1,
            token,
            action,
        },
    )?;
    stream.write_all(b"\n")?;
    let mut response = Vec::new();
    BufReader::new(stream)
        .take(64 * 1024)
        .read_until(b'\n', &mut response)?;
    if response.last() != Some(&b'\n') {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "incomplete control response",
        ));
    }
    serde_json::from_slice(&response).map_err(std::io::Error::other)
}
#[test]
fn requests_are_typed_and_no_shell_command_exists() {
    let request = Request {
        version: 1,
        token: "fixture",
        action: Action::Activate {
            id: "window-1".into(),
        },
    };
    let value = serde_json::to_value(request).unwrap();
    assert_eq!(value["action"]["kind"], "activate");
    assert_eq!(value["action"]["id"], "window-1");
    assert_eq!(value["version"], 1);
}

#[test]
fn exchange_uses_private_socket_and_typed_response() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("fixture-control");
    let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
    let child = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut line = String::new();
        BufReader::new(&mut stream).read_line(&mut line).unwrap();
        let request: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(request["token"], "fixture");
        assert_eq!(request["action"]["kind"], "workspace");
        assert_eq!(request["action"]["index"], 2);
        stream
            .write_all(b"{\"ok\":true,\"workspace\":2,\"windows\":[],\"error\":null}\n")
            .unwrap();
    });
    let response = exchange(&path, "fixture", Action::Workspace { index: 2 }).unwrap();
    assert!(response.ok);
    assert_eq!(response.workspace, 2);
    child.join().unwrap();
}

#[test]
fn routed_volume_variants_are_distinct_from_transport() {
    for (name, expected) in [
        ("volume_up", MediaKey::VolumeUp),
        ("volume_down", MediaKey::VolumeDown),
        ("volume_mute", MediaKey::VolumeMute),
    ] {
        let key: MediaKey = serde_json::from_value(serde_json::Value::String(name.into())).unwrap();
        assert_eq!(key, expected);
        assert!(key.volume());
    }
    assert!(!MediaKey::Toggle.volume());
}
