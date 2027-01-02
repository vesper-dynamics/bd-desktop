//! Status of the services the shell shows, and explicitly gated sound changes.
//! Everything reaches the system through bd-system, on one thread of its own.
use bd_system::Change;
use std::{
    sync::{Arc, Mutex},
    time::Instant,
};
use tokio::sync::mpsc::{self, error::TrySendError};

mod audio;
mod drives;
mod system;
use crate::shell_control::MediaKey;
pub(crate) use audio::{Audio, AudioAction, AudioSample, Feedback};
use audio::{AudioTarget, Request, Worker};
pub(crate) use drives::{Removable, switch};
pub(crate) use system::{Network, Supply};

/// What is known about one service.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum Reading<T> {
    /// It has not answered yet.
    #[default]
    Waiting,
    Now(T),
    /// Why not.
    Unavailable(String),
}
impl<T> Reading<T> {
    pub(crate) fn now(&self) -> Option<&T> {
        match self {
            Self::Now(now) => Some(now),
            _ => None,
        }
    }
    fn map<U>(self, map: impl FnOnce(T) -> U) -> Reading<U> {
        match self {
            Self::Waiting => Reading::Waiting,
            Self::Now(now) => Reading::Now(map(now)),
            Self::Unavailable(reason) => Reading::Unavailable(reason),
        }
    }
    /// What to show instead of a state.
    pub(crate) fn absence(&self) -> &'static str {
        match self {
            Self::Waiting => "Checking…",
            _ => "Unavailable",
        }
    }
}
impl<T> From<Change<T>> for Reading<T> {
    fn from(change: Change<T>) -> Self {
        match change {
            Change::Now(now) => Self::Now(now),
            Change::Unavailable(error) => Self::Unavailable(error.to_string()),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Snapshot {
    /// The default output. `None` if there is no output or no sound server.
    pub audio: Option<Audio>,
    pub network: Reading<Network>,
    pub supply: Reading<Supply>,
    /// Empty unless one is connected.
    pub drives: Vec<Removable>,
    pub notice: String,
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
    /// Whether this was still the latest.
    fn finish(&mut self, generation: u64) -> bool {
        let latest = self.generation == generation;
        if latest {
            self.target = None;
        }
        latest
    }
}

/// Run `work` until the session ends the shell with `SIGTERM`. Listening
/// replaces the signal's usual effect, so this waits even after `work` is done.
async fn until_terminated(work: impl Future<Output = ()>) {
    use tokio::signal::unix::{SignalKind, signal};
    let Ok(mut terminate) = signal(SignalKind::terminate()) else {
        work.await;
        return std::future::pending().await;
    };
    tokio::select! {
        () = work => {}
        _ = terminate.recv() => return,
    }
    terminate.recv().await;
}

#[derive(Clone)]
pub(crate) struct Handle {
    state: Arc<Mutex<Snapshot>>,
    send: mpsc::Sender<Request>,
    sampled: Arc<Mutex<Option<AudioSample>>>,
    audio_controls: bool,
    pending: Arc<Mutex<PendingAudio>>,
    /// Runs requests. `None` for a fixture.
    runtime: Option<tokio::runtime::Handle>,
}
impl Handle {
    pub(crate) fn fixture() -> Self {
        let (send, _receive) = mpsc::channel(1);
        Self {
            state: Arc::new(Mutex::new(Snapshot {
                audio: Some(Audio {
                    volume: 65,
                    muted: false,
                    sink: None,
                }),
                network: Reading::Now(Network {
                    label: "Internet connected",
                    is_problem: false,
                    is_wifi_enabled: true,
                }),
                supply: Reading::Now(Supply {
                    is_on_battery: true,
                    battery: Some(78),
                }),
                drives: Vec::new(),
                notice: String::new(),
            })),
            send,
            sampled: Default::default(),
            audio_controls: false,
            pending: Default::default(),
            runtime: None,
        }
    }

    pub(crate) fn start(audio_controls: bool) -> Option<Self> {
        let audio_controls = audio_controls && crate::notifications::private_bus().is_ok();
        let state = Arc::new(Mutex::new(Snapshot::default()));
        let (send, receive) = mpsc::channel(4);
        let sampled = Arc::new(Mutex::new(None));
        let pending = Arc::new(Mutex::new(PendingAudio::default()));
        let worker = Worker {
            audio: bd_system::audio::Audio::new(),
            controls: audio_controls,
            permitted: || crate::notifications::private_bus().is_ok(),
            state: state.clone(),
            pending: pending.clone(),
            sampled: sampled.clone(),
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .ok()?;
        let handle = runtime.handle().clone();
        let view = state.clone();
        std::thread::Builder::new()
            .name("bd-system".into())
            .spawn(move || {
                runtime.block_on(until_terminated(async {
                    tokio::select! {
                        () = worker.run(receive) => {}
                        () = system::follow(bd_system::System::connect, view) => {}
                    }
                }));
                // Ends the helpers of the watch, which outlive a plain exit.
                drop(runtime);
                std::process::exit(128 + libc::SIGTERM);
            })
            .ok()?;
        Some(Self {
            state,
            send,
            sampled,
            audio_controls,
            pending,
            runtime: Some(handle),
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
            self.send.try_send(Request::Wake),
            Err(TrySendError::Closed(_))
        )
    }
    /// An authenticated routed key requests a fresh sample, optionally applying an explicitly enabled action.
    pub(crate) fn request_sample(&self, serial: u64, key: MediaKey, deadline: Instant) -> bool {
        self.send
            .try_send(Request::Sample(serial, key, deadline))
            .is_ok()
    }
    pub(crate) fn sample(&self) -> Option<AudioSample> {
        *self.sampled.lock().unwrap()
    }
    /// Tell the user something in quick settings, until the next message.
    pub(crate) fn say(&self, notice: String) {
        self.state.lock().unwrap().notice = notice;
    }
    /// Do one thing once. The answer may be awaited on any executor.
    pub(crate) fn request(
        &self,
        request: super::session::SystemRequest,
        authorization: bd_system::Authorization,
    ) -> impl Future<Output = bd_system::Result<()>> + use<> {
        let task = self.runtime.as_ref().map(|runtime| {
            runtime.spawn(async move {
                let system = bd_system::System::connect().await?;
                request.perform(&system, authorization).await
            })
        });
        async move {
            let ended = || bd_system::Error::Failed("system controls are not running".into());
            task.ok_or_else(ended)?.await.map_err(|_| ended())?
        }
    }
}
