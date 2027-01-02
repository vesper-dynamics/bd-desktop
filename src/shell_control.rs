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
use tokio::sync::oneshot;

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
    /// Focus the first mapped window of an explicitly spawned process.
    LaunchFocus {
        /// Actual process ID from Child::id.
        pid: u32,
        /// Workspace on which the user launched it.
        workspace: usize,
    },
    /// Minimize this stable window ID.
    Minimize {
        /// Foreign-toplevel identifier.
        id: String,
    },
    /// Request that this stable window ID close cleanly.
    Close {
        /// Foreign-toplevel identifier.
        id: String,
    },
    /// Toggle Show Desktop on the active workspace (minimize all or restore).
    ShowDesktop,
    /// Request a graceful close of all native-session windows, then exit.
    Logout,
    /// Stop waiting for windows to close. Already closed apps are not reopened.
    CancelLogout,
    /// Request the verified native session locker.
    Lock,
    /// Switch to one of the four virtual workspaces.
    Workspace {
        /// Zero-based workspace index.
        index: usize,
    },
    /// Move the specified live window to a deliberate workspace.
    MoveWindow {
        /// Stable compositor window identifier.
        id: String,
        /// Zero-based destination.
        workspace: usize,
    },
    /// Explicitly enable or disable automatic tiling for one workspace.
    SetTiling {
        /// Zero-based workspace index.
        workspace: usize,
        /// New policy.
        enabled: bool,
    },
}
#[derive(Serialize)]
struct Request<'a> {
    version: u8,
    token: &'a str,
    action: Action,
}
/// Bounds in compositor logical coordinates (not a captured image).
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
pub struct Geometry {
    /// Left edge.
    pub x: i32,
    /// Top edge.
    pub y: i32,
    /// Width in logical pixels.
    pub width: i32,
    /// Height in logical pixels.
    pub height: i32,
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
    /// A window currently placed by automatic tiling.
    #[serde(default)]
    pub tiled: bool,
    /// Compositor-owned manual placement preference.
    #[serde(default)]
    pub placement: Option<String>,
    /// Best-known compositor geometry; absent when unavailable.
    #[serde(default)]
    pub geometry: Option<Geometry>,
    /// Actual mapped buffer geometry when available; hidden windows need not have one.
    #[serde(default)]
    pub committed_geometry: Option<Geometry>,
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

/// Logical output metadata reported by the compositor.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct OutputInfo {
    /// Output connector or logical name.
    pub name: String,
    /// Logical width in pixels.
    pub width: i32,
    /// Logical height in pixels.
    pub height: i32,
    /// Whether this output is the primary desktop output.
    #[serde(default)]
    pub primary: bool,
}

/// Most recent response from the private compositor channel.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct ControlSnapshot {
    /// Whether the request succeeded.
    pub ok: bool,
    /// True only in the native compositor, not previews.
    #[serde(default)]
    pub native_session: bool,
    /// Whether there is a session to leave. In a preview, only the preview.
    #[serde(default)]
    pub logout_available: bool,
    /// Logging out waits for applications to close.
    #[serde(default)]
    pub logout_pending: bool,
    /// Real native locker is configured and installed.
    #[serde(default)]
    pub lock_available: bool,
    /// A lock provider is starting; not yet locked.
    #[serde(default)]
    pub lock_starting: bool,
    /// Actual locker startup failure, when present.
    #[serde(default)]
    pub lock_notice: Option<String>,
    /// Active zero-based workspace.
    pub workspace: usize,
    /// Bounded list of live compositor windows.
    pub windows: Vec<WindowState>,
    /// Error without secret or raw payload details.
    pub error: Option<String>,
    /// Per-workspace tiling policy, when supported by the compositor.
    #[serde(default)]
    pub tiling: Option<[bool; 4]>,
    /// Whether Show Desktop currently has windows minimized on the active workspace.
    #[serde(default)]
    pub show_desktop_active: bool,
    /// Whether a fullscreen window is active on the current workspace.
    #[serde(default)]
    pub fullscreen_active: bool,
    /// Whether the compositor pointer currently rests inside a mapped shell panel.
    #[serde(default)]
    pub pointer_on_panel: bool,
    /// Actual pointer inside a mapped task menu, absent on older compositors.
    #[serde(default)]
    pub(crate) pointer_on_task_menu: Option<bool>,
    /// Logical output width.
    #[serde(default)]
    pub output_width: i32,
    /// Logical output height.
    #[serde(default)]
    pub output_height: i32,
    /// Available logical outputs reported by the compositor.
    #[serde(default)]
    pub outputs: Vec<OutputInfo>,
    #[serde(default)]
    pub(crate) toggle_overview: bool,
    #[serde(default)]
    pub(crate) toggle_launcher: bool,
    #[serde(default)]
    pub(crate) media_keys: Vec<MediaKey>,
}
impl ControlSnapshot {
    /// Older compositors only said whether the session is native.
    pub(crate) fn can_log_out(&self) -> bool {
        self.ok && (self.logout_available || self.native_session)
    }
}
/// The compositor gave no answer.
const SILENT: &str = "Nested control unavailable";
/// An action, and where to say whether the compositor accepted it.
type Queued = (Action, Option<oneshot::Sender<Result<(), String>>>);
/// Lightweight sender and in-memory view. Dropping it stops the worker.
#[derive(Clone)]
pub struct ShellControl {
    sender: mpsc::SyncSender<Queued>,
    shared: Arc<Mutex<ControlSnapshot>>,
    volume_event: Arc<Mutex<Option<MediaKey>>>,
    overview_event: Arc<Mutex<bool>>,
    launcher_event: Arc<Mutex<bool>>,
}
impl ShellControl {
    /// Connect only when a nested compositor explicitly provided both credentials.
    pub fn from_environment() -> Option<Self> {
        Self::with_services(None, false, false, false)
    }
    pub(crate) fn with_services(
        media: Option<crate::services::media::Handle>,
        volume_osd: bool,
        overview: bool,
        launcher: bool,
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
        let overview_event = Arc::new(Mutex::new(false));
        let overview_pending = overview_event.clone();
        let launcher_event = Arc::new(Mutex::new(false));
        let launcher_pending = launcher_event.clone();
        std::thread::Builder::new()
            .name("bd-shell-control".into())
            .spawn(move || {
                loop {
                    let (action, reply): Queued =
                        match receiver.recv_timeout(Duration::from_millis(250)) {
                            Ok(queued) => queued,
                            Err(mpsc::RecvTimeoutError::Timeout) => {
                                if media.is_some() || volume_osd || overview || launcher {
                                    (Action::PollMedia, None)
                                } else {
                                    (Action::Snapshot, None)
                                }
                            }
                            Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        };
                    // Each request is attempted exactly once. No effect replay.
                    let mut snapshot =
                        exchange(&path, &token, action).unwrap_or_else(|_| ControlSnapshot {
                            error: Some(SILENT.into()),
                            ..Default::default()
                        });
                    if let Some(reply) = reply {
                        let refused = !snapshot.ok && snapshot.error.as_deref() != Some(SILENT);
                        let _ = reply.send(outcome(&snapshot));
                        // A refusal describes the request, not the desktop.
                        if refused {
                            continue;
                        }
                    }
                    let toggle_launcher =
                        snapshot.ok && launcher && std::mem::take(&mut snapshot.toggle_launcher);
                    if snapshot.ok {
                        if overview && std::mem::take(&mut snapshot.toggle_overview) {
                            let mut pending = overview_pending.lock().unwrap();
                            *pending = !*pending;
                        }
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
                        *overview_pending.lock().unwrap() = false;
                        *launcher_pending.lock().unwrap() = false;
                    }
                    *view.lock().unwrap() = snapshot;
                    // Publish the successful output geometry before signaling
                    // the UI; a first key press must not see stale dimensions.
                    if toggle_launcher {
                        let mut pending = launcher_pending.lock().unwrap();
                        *pending = !*pending;
                    }
                }
            })
            .ok()?;
        Some(Self {
            sender,
            shared,
            volume_event,
            overview_event,
            launcher_event,
        })
    }
    /// Get the latest snapshot without blocking the UI on I/O.
    pub fn snapshot(&self) -> ControlSnapshot {
        self.shared.lock().unwrap().clone()
    }
    pub(crate) fn take_volume_event(&self) -> Option<MediaKey> {
        self.volume_event.lock().unwrap().take()
    }
    pub(crate) fn take_launcher_event(&self) -> bool {
        std::mem::take(&mut *self.launcher_event.lock().unwrap())
    }
    pub(crate) fn take_overview_event(&self) -> bool {
        std::mem::take(&mut *self.overview_event.lock().unwrap())
    }
    pub(crate) fn focus_launch(&self, pid: u32) {
        let state = self.snapshot();
        if state.ok {
            let _ = self.send(Action::LaunchFocus {
                pid,
                workspace: state.workspace,
            });
        }
    }
    /// Enqueue a deliberately selected action; never retry a full queue.
    pub fn send(&self, action: Action) -> bool {
        self.sender.try_send((action, None)).is_ok()
    }
    /// Like [`Self::send`], and say whether the compositor accepted it. The
    /// answer may be awaited on any executor; an error is for the user.
    pub(crate) fn request(
        &self,
        action: Action,
    ) -> impl Future<Output = Result<(), String>> + use<> {
        let (reply, answer) = oneshot::channel();
        let queued = self.sender.try_send((action, Some(reply))).is_ok();
        async move {
            let gone = || "the desktop did not answer".to_owned();
            if !queued {
                return Err(gone());
            }
            answer.await.map_err(|_| gone())?
        }
    }
}
fn outcome(response: &ControlSnapshot) -> Result<(), String> {
    if response.ok {
        return Ok(());
    }
    let reason = response.error.clone();
    Err(reason.unwrap_or_else(|| "the desktop refused".into()))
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
fn a_refusal_is_not_an_acceptance() {
    let response: ControlSnapshot = serde_json::from_value(serde_json::json!({
        "ok": false, "workspace": 0, "windows": [], "error": "logout unavailable"
    }))
    .unwrap();
    assert_eq!(outcome(&response), Err("logout unavailable".into()));
    assert!(outcome(&ControlSnapshot::default()).is_err());
    let accepted = ControlSnapshot {
        ok: true,
        ..Default::default()
    };
    assert_eq!(outcome(&accepted), Ok(()));
}

#[test]
fn workspace_requests_match_additive_wire_contract() {
    assert_eq!(
        serde_json::to_value(Action::MoveWindow {
            id: "fixture".into(),
            workspace: 3
        })
        .unwrap(),
        serde_json::json!({"kind":"move_window","id":"fixture","workspace":3})
    );
    assert_eq!(
        serde_json::to_value(Action::SetTiling {
            workspace: 1,
            enabled: true
        })
        .unwrap(),
        serde_json::json!({"kind":"set_tiling","workspace":1,"enabled":true})
    );
    assert_eq!(
        serde_json::to_value(Action::Close {
            id: "fixture".into()
        })
        .unwrap(),
        serde_json::json!({"kind":"close","id":"fixture"})
    );
    assert_eq!(
        serde_json::to_value(Action::ShowDesktop).unwrap(),
        serde_json::json!({"kind":"show_desktop"})
    );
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
