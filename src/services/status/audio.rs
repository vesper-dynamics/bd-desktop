//! Sound in the shell: the default output, and changes to exactly that output.
//!
//! bd-system reaches the sound server and confirms every change. This decides
//! when the shell may ask, and keeps only the latest position of a slider.
use super::{PendingAudio, Snapshot};
use crate::shell_control::MediaKey;
use bd_system::{
    Change, Error, Result,
    audio::{self, Direction, Id, Volume},
};
use std::{
    sync::{Arc, Mutex},
    time::Instant,
};
use tokio::sync::mpsc;

/// The default output as the shell shows it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Audio {
    pub volume: u16,
    pub muted: bool,
    /// What to change. `None` where the shell only shows it.
    pub sink: Option<Id>,
}
impl Audio {
    fn of(snapshot: &audio::Snapshot, controls: bool) -> Option<Self> {
        let device = snapshot.default_device(Direction::Output)?;
        Some(Self {
            volume: device.volume?.percent().round() as u16,
            muted: device.is_muted.unwrap_or(false),
            sink: controls.then_some(device.id),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum AudioAction {
    Volume { expected: Audio, value: u8 },
    Mute { expected: Audio, value: bool },
}

/// Latest requested fields for one exact output. Rapid slider events replace
/// each other rather than filling a queue of stale absolute changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct AudioTarget {
    sink: Id,
    volume: Option<u8>,
    muted: Option<bool>,
}
impl AudioTarget {
    pub(super) fn merge(previous: Option<Self>, action: AudioAction) -> Option<Self> {
        let expected = match action {
            AudioAction::Volume { expected, .. } | AudioAction::Mute { expected, .. } => expected,
        };
        let sink = expected.sink?;
        let mut target = previous.filter(|p| p.sink == sink).unwrap_or(Self {
            sink,
            volume: None,
            muted: None,
        });
        match action {
            AudioAction::Volume { value, .. } if value <= 100 => target.volume = Some(value),
            AudioAction::Mute { value, .. } => target.muted = Some(value),
            AudioAction::Volume { .. } => return None,
        }
        Some(target)
    }

    /// What a volume key asks of this output.
    fn of_key(key: MediaKey, now: Audio) -> Option<Self> {
        let volume = |value: u16| AudioAction::Volume {
            expected: now,
            value: value.min(100) as u8,
        };
        let action = match key {
            MediaKey::VolumeUp => volume(now.volume.saturating_add(5)),
            MediaKey::VolumeDown => volume(now.volume.saturating_sub(5)),
            MediaKey::VolumeMute => AudioAction::Mute {
                expected: now,
                value: !now.muted,
            },
            _ => return None,
        };
        Self::merge(None, action)
    }

    pub(super) fn preview(self, mut audio: Audio) -> Audio {
        if audio.sink == Some(self.sink) {
            audio.volume = self.volume.map_or(audio.volume, u16::from);
            audio.muted = self.muted.unwrap_or(audio.muted);
        }
        audio
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Feedback {
    ReadOnly,
    Applied,
    Unconfirmed,
}

/// The output after a volume key, for the overlay that asked with `serial`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct AudioSample {
    pub serial: u64,
    pub audio: Option<Audio>,
    pub feedback: Feedback,
}

pub(super) enum Request {
    /// There is a new [`PendingAudio`].
    Wake,
    Sample(u64, MediaKey, Instant),
}

/// Follows the sound server and carries out what the shell asks.
pub(super) struct Worker {
    pub audio: audio::Audio,
    /// Whether the shell was started with sound controls.
    pub controls: bool,
    /// Asked again before every change.
    pub permitted: fn() -> bool,
    pub state: Arc<Mutex<Snapshot>>,
    pub pending: Arc<Mutex<PendingAudio>>,
    pub sampled: Arc<Mutex<Option<AudioSample>>>,
}
impl Worker {
    /// Runs until every handle is gone.
    pub(super) async fn run(self, mut requests: mpsc::Receiver<Request>) {
        let mut watch = self.audio.watch();
        loop {
            while let Some((generation, target)) = self.next_target() {
                let result = self.change(target).await;
                self.finish(generation, &result);
            }
            tokio::select! {
                Some(change) = watch.next() => self.show(match change {
                    Change::Now(now) => Audio::of(&now, self.controls),
                    Change::Unavailable(_) => None,
                }),
                request = requests.recv() => match request {
                    Some(Request::Wake) => {}
                    Some(Request::Sample(serial, key, deadline)) => {
                        let (audio, feedback) = self.press(key, deadline).await;
                        *self.sampled.lock().unwrap() = Some(AudioSample {
                            serial,
                            audio,
                            feedback,
                        });
                    }
                    None => return,
                },
            }
        }
    }

    fn next_target(&self) -> Option<(u64, AudioTarget)> {
        let pending = self.pending.lock().unwrap();
        pending.target.map(|target| (pending.generation, target))
    }

    fn show(&self, audio: Option<Audio>) {
        self.state.lock().unwrap().audio = audio;
    }

    fn finish(&self, generation: u64, result: &Result<()>) {
        let mut state = self.state.lock().unwrap();
        let mut pending = self.pending.lock().unwrap();
        // A newer position says for itself how it went.
        if pending.finish(generation) {
            state.notice = result.as_ref().err().map(explain).unwrap_or_default();
        }
    }

    /// Bring the shown output to `target`. An output that is no longer the
    /// default, or was connected again, is left alone.
    async fn change(&self, target: AudioTarget) -> Result<()> {
        if !self.controls || !(self.permitted)() {
            return Err(Error::Denied("sound controls are off".into()));
        }
        let shown = self.state.lock().unwrap().audio;
        let Some(mut now) = shown.filter(|audio| audio.sink == Some(target.sink)) else {
            return Err(Error::Changed("the sound output changed".into()));
        };
        if let Some(value) = target.volume.filter(|v| now.volume != u16::from(*v)) {
            let volume = Volume::new(value.into())?;
            self.audio.set_volume(&target.sink, volume).await?;
            now.volume = value.into();
            self.show(Some(now));
        }
        if let Some(muted) = target.muted.filter(|muted| now.muted != *muted) {
            self.audio.set_muted(&target.sink, muted).await?;
            now.muted = muted;
            self.show(Some(now));
        }
        Ok(())
    }

    /// A hardware volume key. It counts from a fresh reading, and only until
    /// `deadline`: a late answer must not surprise anybody.
    async fn press(&self, key: MediaKey, deadline: Instant) -> (Option<Audio>, Feedback) {
        let before = self.read().await;
        if !self.controls {
            return (before, Feedback::ReadOnly);
        }
        let target = before.and_then(|now| AudioTarget::of_key(key, now));
        let Some(target) = target.filter(|_| Instant::now() < deadline) else {
            return (before, Feedback::Unconfirmed);
        };
        let change = tokio::time::timeout_at(deadline.into(), self.change(target));
        let applied = matches!(change.await, Ok(Ok(())));
        let after = self.read().await;
        let confirmed = applied && after.is_some_and(|now| target.preview(now) == now);
        let feedback = if confirmed {
            Feedback::Applied
        } else {
            Feedback::Unconfirmed
        };
        (after, feedback)
    }

    async fn read(&self) -> Option<Audio> {
        let now = self.audio.snapshot().await.ok();
        let audio = now.and_then(|now| Audio::of(&now, self.controls));
        self.show(audio);
        audio
    }
}

fn explain(error: &Error) -> String {
    match error {
        Error::Changed(_) => "The sound output changed. Try again.".into(),
        Error::Unavailable { .. } => "Sound is unavailable.".into(),
        Error::Unconfirmed(_) => "Audio change not confirmed.".into(),
        error => format!("Sound did not change: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, path::Path, time::Duration};

    /// A worker on bd-testkit's stand-in sound server.
    struct Fixture {
        folder: tempfile::TempDir,
        worker: Worker,
    }
    impl Fixture {
        async fn new() -> Self {
            let folder = tempfile::tempdir().unwrap();
            let fake = Path::new(env!("CARGO_MANIFEST_DIR")).join("../bd-testkit/fakes/sound");
            for tool in ["pw-dump", "wpctl"] {
                std::os::unix::fs::symlink(&fake, folder.path().join(tool)).unwrap();
            }
            let worker = Worker {
                audio: audio::Audio::with_programs(folder.path()),
                controls: true,
                permitted: || true,
                state: Default::default(),
                pending: Default::default(),
                sampled: Default::default(),
            };
            worker.read().await;
            Self { folder, worker }
        }
        fn shown(&self) -> Audio {
            self.worker.state.lock().unwrap().audio.unwrap()
        }
        fn set(&self, name: &str, value: &str) {
            fs::write(self.folder.path().join("sound").join(name), value).unwrap();
        }
        fn asked(&self) -> Vec<String> {
            let log = fs::read_to_string(self.folder.path().join("sound/log"));
            log.unwrap_or_default().lines().map(Into::into).collect()
        }
        fn volume(&self, value: u8) -> AudioTarget {
            let expected = self.shown();
            AudioTarget::merge(None, AudioAction::Volume { expected, value }).unwrap()
        }
    }
    fn soon() -> Instant {
        Instant::now() + Duration::from_secs(10)
    }

    #[tokio::test]
    async fn a_slider_keeps_only_its_final_value_for_one_output() {
        let fixture = Fixture::new().await;
        let expected = fixture.shown();
        let mut pending = PendingAudio::default();
        for value in 20..=90 {
            assert!(pending.submit(AudioAction::Volume { expected, value }));
        }
        let old = pending.generation;
        let value = true;
        assert!(pending.submit(AudioAction::Mute { expected, value }));
        assert!(!pending.finish(old));
        let preview = pending.target.unwrap().preview(expected);
        assert_eq!((preview.volume, preview.muted), (90, true));
        let value = 101;
        assert!(!pending.submit(AudioAction::Volume { expected, value }));
        assert!(pending.finish(pending.generation) && pending.target.is_none());
    }

    #[tokio::test]
    async fn changes_need_permission_and_the_output_that_was_shown() {
        let mut fixture = Fixture::new().await;
        assert_eq!(fixture.shown().volume, 65);
        let target = fixture.volume(40);
        fixture.worker.permitted = || false;
        let refused = fixture.worker.change(target).await;
        assert!(matches!(refused, Err(Error::Denied(_))));
        let (_, feedback) = fixture.worker.press(MediaKey::VolumeUp, soon()).await;
        assert_eq!(feedback, Feedback::Unconfirmed);
        fixture.worker.permitted = || true;
        // Connected again: the same number, another device.
        fixture.set("serial", "202");
        let replaced = fixture.worker.change(target).await;
        assert!(matches!(replaced, Err(Error::Changed(_))), "{replaced:?}");
        assert!(fixture.asked().is_empty());
        fixture.worker.read().await;
        fixture.worker.change(fixture.volume(40)).await.unwrap();
        assert_eq!(fixture.shown().volume, 40);
        assert_eq!(fixture.asked(), ["set-volume 42 0.4000"]);
    }

    #[tokio::test]
    async fn keys_are_bounded_fresh_and_end_at_their_deadline() {
        let mut fixture = Fixture::new().await;
        fixture.set("volume", "0.98");
        let up = fixture.worker.press(MediaKey::VolumeUp, soon()).await;
        assert_eq!((up.0.unwrap().volume, up.1), (100, Feedback::Applied));
        fixture.set("volume", "0.02");
        let down = fixture.worker.press(MediaKey::VolumeDown, soon()).await;
        assert_eq!((down.0.unwrap().volume, down.1), (0, Feedback::Applied));
        let mute = fixture.worker.press(MediaKey::VolumeMute, soon()).await;
        assert!(mute.0.unwrap().muted && mute.1 == Feedback::Applied);
        let asked = fixture.asked().len();
        let late = fixture.worker.press(MediaKey::VolumeUp, Instant::now());
        assert_eq!(late.await.1, Feedback::Unconfirmed);
        fixture.worker.controls = false;
        let shown = fixture.worker.press(MediaKey::VolumeUp, soon()).await;
        assert_eq!(shown.1, Feedback::ReadOnly);
        assert_eq!(fixture.asked().len(), asked);
    }

    #[tokio::test]
    async fn accepting_without_doing_it_is_reported() {
        let fixture = Fixture::new().await;
        fixture.set("ignore", "");
        let deadline = Instant::now() + Duration::from_millis(600);
        let (after, feedback) = fixture.worker.press(MediaKey::VolumeUp, deadline).await;
        assert_eq!(
            (after.unwrap().volume, feedback),
            (65, Feedback::Unconfirmed)
        );
        let result = fixture.worker.change(fixture.volume(30)).await;
        let value = 30;
        let expected = fixture.shown();
        let action = AudioAction::Volume { expected, value };
        assert!(fixture.worker.pending.lock().unwrap().submit(action));
        fixture.worker.finish(1, &result);
        let state = fixture.worker.state.lock().unwrap();
        assert_eq!(state.notice, "Audio change not confirmed.");
        assert_eq!(state.audio.unwrap().volume, 65);
    }

    #[tokio::test]
    async fn the_worker_follows_the_server_and_ends_with_its_handles() {
        let fixture = Fixture::new().await;
        let state = fixture.worker.state.clone();
        let folder = fixture.folder;
        let (send, requests) = mpsc::channel(4);
        let worker = tokio::spawn(fixture.worker.run(requests));
        let until = async |test: &dyn Fn(Option<Audio>) -> bool| {
            let wait = async {
                while !test(state.lock().unwrap().audio) {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            };
            tokio::time::timeout(Duration::from_secs(8), wait)
                .await
                .expect("the shown state did not follow");
        };
        fs::write(folder.path().join("sound/volume"), "0.3").unwrap();
        until(&|audio| audio.is_some_and(|a| a.volume == 30)).await;
        fs::write(folder.path().join("sound/absent"), "").unwrap();
        until(&|audio| audio.is_none()).await;
        fs::remove_file(folder.path().join("sound/absent")).unwrap();
        until(&|audio| audio.is_some()).await;
        drop(send);
        let ended = tokio::time::timeout(Duration::from_secs(2), worker).await;
        ended.expect("the worker did not end").unwrap();
    }
}
