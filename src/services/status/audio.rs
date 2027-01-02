//! Guarded local WirePlumber adapter. No implicit writes or fallback mutation.
use std::{
    io::Read,
    process::{Command, Stdio},
    time::{Duration, Instant},
};
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Audio {
    pub volume: u16,
    pub muted: bool,
    pub sink: Option<SinkIdentity>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct SinkIdentity {
    id: u32,
    pub(crate) serial: u64,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum AudioAction {
    Volume { expected: Audio, value: u8 },
    Mute { expected: Audio, value: bool },
}
pub(super) trait AudioBackend {
    fn read(&self) -> Option<Audio>;
    fn set_volume(&self, sink: SinkIdentity, volume: u8, permit: &dyn Fn() -> bool) -> bool;
    fn set_mute(&self, sink: SinkIdentity, mute: bool, permit: &dyn Fn() -> bool) -> bool;
}
fn run_wpctl(args: &[&str]) -> Option<String> {
    let mut command = Command::new("wpctl");
    command.args(args);
    run_helper(command, Duration::from_millis(800))
}

// Read concurrently with the helper. A descendant may keep its output open
// even after the helper has exited, so EOF and exit share the same deadline.
fn run_helper(mut command: Command, limit: Duration) -> Option<String> {
    use std::os::{fd::OwnedFd, unix::net::UnixStream};
    const MAX: usize = 16 * 1024;
    let (mut reader, writer) = UnixStream::pair().ok()?;
    reader.set_nonblocking(true).ok()?;
    bd_session::environment::remove_secrets(&mut command);
    let mut child = command
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(OwnedFd::from(writer))
        .spawn()
        .ok()?;
    drop(command);
    let deadline = Instant::now() + limit;
    let mut bytes = Vec::new();
    let mut chunk = [0; 4096];
    let mut eof = false;
    while Instant::now() < deadline {
        if !eof {
            match reader.read(&mut chunk) {
                Ok(0) => eof = true,
                Ok(n) if bytes.len() + n <= MAX => {
                    bytes.extend_from_slice(&chunk[..n]);
                    continue;
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
                _ => break,
            }
        }
        match child.try_wait() {
            Ok(Some(status)) if !status.success() => return None,
            Ok(Some(_)) if eof => return String::from_utf8(bytes).ok(),
            Err(_) => break,
            _ => std::thread::sleep(Duration::from_millis(5)),
        }
    }
    _ = child.kill();
    _ = child.wait();
    None
}

fn parse_audio(text: &str) -> Option<Audio> {
    let mut fields = text.split_whitespace();
    if fields.next()? != "Volume:" {
        return None;
    }
    let value = fields.next()?.parse::<f32>().ok()?;
    if !value.is_finite() || value < 0. || value > 4. {
        return None;
    }
    let muted = match fields.next() {
        None => false,
        Some("[MUTED]") => true,
        _ => return None,
    };
    if fields.next().is_some() {
        return None;
    }
    Some(Audio {
        volume: (value * 100.).round() as u16,
        muted,
        sink: None,
    })
}
pub(super) struct WirePlumber {
    pub(super) identify: bool,
}
const SINK: &str = "@DEFAULT_AUDIO_SINK@";

fn parse_sink(text: &str) -> Option<SinkIdentity> {
    let mut lines = text.lines();
    let header = lines.next()?.trim();
    let (id, kind) = header.strip_prefix("id ")?.split_once(", type ")?;
    if kind != "PipeWire:Interface:Node" {
        return None;
    }
    let id = id.parse::<u32>().ok().filter(|id| *id != 0)?;
    let mut serial = None;
    let mut media_class = None;
    for line in lines {
        let line = line.trim().trim_start_matches('*').trim();
        if let Some(value) = line.strip_prefix("object.serial = ") {
            if serial.is_some() {
                return None;
            }
            serial = Some(
                value
                    .strip_prefix('"')?
                    .strip_suffix('"')?
                    .parse::<u64>()
                    .ok()?,
            );
        }
        if let Some(value) = line.strip_prefix("media.class = ")
            && media_class.replace(value).is_some()
        {
            return None;
        }
    }
    (media_class == Some("\"Audio/Sink\"")).then_some(SinkIdentity {
        id,
        serial: serial.filter(|serial| *serial != 0)?,
    })
}
fn default_sink() -> Option<SinkIdentity> {
    parse_sink(&run_wpctl(&["inspect", SINK])?)
}
impl AudioBackend for WirePlumber {
    fn read(&self) -> Option<Audio> {
        if self.identify
            && let Some(sink) = default_sink()
            && let Some(mut audio) = parse_audio(&run_wpctl(&["get-volume", &sink.id.to_string()])?)
            && default_sink() == Some(sink)
        {
            audio.sink = Some(sink);
            return Some(audio);
        }
        parse_audio(&run_wpctl(&["get-volume", SINK])?)
    }
    fn set_volume(&self, sink: SinkIdentity, volume: u8, permit: &dyn Fn() -> bool) -> bool {
        let value = format!("{:.2}", f32::from(volume) / 100.);
        default_sink() == Some(sink)
            && permit()
            && run_wpctl(&["set-volume", "-l", "1.0", &sink.id.to_string(), &value]).is_some()
    }
    fn set_mute(&self, sink: SinkIdentity, mute: bool, permit: &dyn Fn() -> bool) -> bool {
        default_sink() == Some(sink)
            && permit()
            && run_wpctl(&[
                "set-mute",
                &sink.id.to_string(),
                if mute { "1" } else { "0" },
            ])
            .is_some()
    }
}
pub(super) fn apply_audio(
    backend: &impl AudioBackend,
    enabled: bool,
    action: AudioAction,
    permit: &dyn Fn() -> bool,
) -> bool {
    if !enabled || !permit() {
        return false;
    }
    let expected = match action {
        AudioAction::Volume { expected, .. } | AudioAction::Mute { expected, .. } => expected,
    };
    let Some(sink) = expected.sink else {
        return false;
    };
    if backend.read() != Some(expected) {
        return false;
    }
    match action {
        AudioAction::Volume { value, .. } if value <= 100 => {
            backend.set_volume(sink, value, permit)
        }
        AudioAction::Mute { value, .. } => backend.set_mute(sink, value, permit),
        _ => false,
    }
}

/// Latest requested fields for one exact sink. Rapid slider events replace
/// each other rather than filling a queue of stale absolute changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct AudioTarget {
    pub sink: SinkIdentity,
    pub volume: Option<u8>,
    pub muted: Option<bool>,
}
impl AudioTarget {
    pub fn merge(previous: Option<Self>, action: AudioAction) -> Option<Self> {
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
            _ => return None,
        }
        Some(target)
    }

    pub fn preview(self, mut audio: Audio) -> Audio {
        if audio.sink == Some(self.sink) {
            if let Some(value) = self.volume {
                audio.volume = u16::from(value);
            }
            if let Some(value) = self.muted {
                audio.muted = value;
            }
        }
        audio
    }

    pub fn apply(self, backend: &impl AudioBackend, permit: &dyn Fn() -> bool) -> bool {
        let Some(current) = backend.read().filter(|a| a.sink == Some(self.sink)) else {
            return false;
        };
        if !permit() {
            return false;
        }
        // The slider is an absolute direct-manipulation control. Earlier
        // writes from the same gesture must not invalidate later positions.
        // The device identity is still checked every time.
        if let Some(value) = self.volume
            && current.volume != u16::from(value)
            && !backend.set_volume(self.sink, value, permit)
        {
            return false;
        }
        if let Some(value) = self.muted
            && current.muted != value
            && !backend.set_mute(self.sink, value, permit)
        {
            return false;
        }
        true
    }

    pub fn confirmed(self, audio: Option<Audio>) -> bool {
        audio.is_some_and(|a| {
            a.sink == Some(self.sink)
                && self.volume.is_none_or(|v| a.volume == u16::from(v))
                && self.muted.is_none_or(|v| a.muted == v)
        })
    }
}

use crate::shell_control::MediaKey;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Feedback {
    ReadOnly,
    Applied,
    Unconfirmed,
}

pub(super) fn key_feedback(
    backend: &impl AudioBackend,
    enabled: bool,
    key: MediaKey,
    deadline: Instant,
    authorized: impl Fn() -> bool,
) -> (Option<Audio>, Feedback) {
    let before = backend.read();
    if !enabled {
        return (before, Feedback::ReadOnly);
    }
    let Some(expected) = before.filter(|a| a.sink.is_some()) else {
        return (before, Feedback::Unconfirmed);
    };
    let action = match key {
        MediaKey::VolumeUp => AudioAction::Volume {
            expected,
            value: expected.volume.saturating_add(5).min(100) as u8,
        },
        MediaKey::VolumeDown => AudioAction::Volume {
            expected,
            value: expected.volume.saturating_sub(5).min(100) as u8,
        },
        MediaKey::VolumeMute => AudioAction::Mute {
            expected,
            value: !expected.muted,
        },
        _ => return (before, Feedback::Unconfirmed),
    };
    let applied = apply_audio(backend, true, action, &|| {
        Instant::now() < deadline && authorized()
    });
    let after = backend.read();
    let confirmed = applied
        && after.is_some_and(|a| {
            a.sink == expected.sink
                && match action {
                    AudioAction::Volume { value, .. } => {
                        a.volume == u16::from(value) && a.muted == expected.muted
                    }
                    AudioAction::Mute { value, .. } => {
                        a.muted == value && a.volume == expected.volume
                    }
                }
        });
    (
        after,
        if confirmed {
            Feedback::Applied
        } else {
            Feedback::Unconfirmed
        },
    )
}

#[cfg(test)]
pub(super) fn parse_test_audio() -> Audio {
    Audio {
        volume: 50,
        muted: false,
        sink: Some(SinkIdentity {
            id: 42,
            serial: 101,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    #[test]
    fn helper_gets_no_authority_and_cannot_hold_output_open() {
        let mut child = Command::new("/bin/sh");
        for name in bd_session::environment::SECRETS {
            child.env(name, "fixture");
        }
        child.args(["-c",r#"printf '%s' "$BD_CONTROL_TOKEN$BD_PRIVATE_BUS$BD_SESSION_LINK$BD_BRIDGE_SOCKET$BD_CONTROL_SOCKET""#]);
        assert_eq!(
            run_helper(child, Duration::from_secs(1)).as_deref(),
            Some("")
        );
        let mut held = Command::new("/bin/sh");
        held.args(["-c", "sleep 0.4 &"]);
        assert!(run_helper(held, Duration::from_millis(80)).is_none());
    }

    struct Fake {
        current: Cell<Audio>,
        writes: Cell<usize>,
    }
    impl AudioBackend for Fake {
        fn read(&self) -> Option<Audio> {
            Some(self.current.get())
        }
        fn set_volume(&self, _: SinkIdentity, value: u8, permit: &dyn Fn() -> bool) -> bool {
            if !permit() {
                return false;
            }
            self.writes.set(self.writes.get() + 1);
            self.current.set(Audio {
                volume: u16::from(value),
                ..self.current.get()
            });
            true
        }
        fn set_mute(&self, _: SinkIdentity, value: bool, permit: &dyn Fn() -> bool) -> bool {
            if !permit() {
                return false;
            }
            self.writes.set(self.writes.get() + 1);
            self.current.set(Audio {
                muted: value,
                ..self.current.get()
            });
            true
        }
    }
    #[test]
    fn direct_slider_allows_earlier_drag_writes_but_rejects_replaced_sink() {
        let initial = parse_test_audio();
        let fake = Fake {
            current: Cell::new(initial),
            writes: Cell::new(0),
        };
        let first = AudioTarget::merge(
            None,
            AudioAction::Volume {
                expected: initial,
                value: 20,
            },
        )
        .unwrap();
        assert!(first.apply(&fake, &|| true));
        let latest = AudioTarget::merge(
            Some(first),
            AudioAction::Volume {
                expected: initial,
                value: 92,
            },
        )
        .unwrap();
        assert!(latest.apply(&fake, &|| true));
        assert!(latest.confirmed(fake.read()));
        let mute = AudioTarget::merge(
            None,
            AudioAction::Mute {
                expected: initial,
                value: true,
            },
        )
        .unwrap();
        assert!(mute.apply(&fake, &|| true));
        assert_eq!(fake.current.get().volume, 92);
        fake.current.set(Audio {
            sink: Some(SinkIdentity {
                id: 42,
                serial: 102,
            }),
            ..initial
        });
        assert!(!latest.apply(&fake, &|| true));
        assert_eq!(fake.writes.get(), 3);
    }
    #[test]
    fn read_only_and_stale_controls_have_no_effect() {
        let current = Audio {
            volume: 50,
            muted: false,
            sink: Some(SinkIdentity {
                id: 42,
                serial: 101,
            }),
        };
        let fake = Fake {
            current: Cell::new(current),
            writes: Cell::new(0),
        };
        let action = AudioAction::Volume {
            expected: current,
            value: 70,
        };
        assert!(!apply_audio(&fake, false, action, &|| true));
        assert_eq!(fake.writes.get(), 0);
        assert!(apply_audio(&fake, true, action, &|| true));
        assert!(!apply_audio(&fake, true, action, &|| true));
        assert_eq!(fake.writes.get(), 1);
        assert!(!apply_audio(
            &fake,
            true,
            AudioAction::Volume {
                expected: fake.current.get(),
                value: 200
            },
            &|| true
        ));
        assert!(apply_audio(
            &fake,
            true,
            AudioAction::Mute {
                expected: fake.current.get(),
                value: true
            },
            &|| true
        ));
        assert_eq!(fake.writes.get(), 2);
    }
    #[test]
    fn key_changes_are_bounded_and_require_permission_and_identity() {
        let fake = Fake {
            current: Cell::new(Audio {
                volume: 98,
                muted: false,
                sink: Some(SinkIdentity {
                    id: 42,
                    serial: 101,
                }),
            }),
            writes: Cell::new(0),
        };
        let future = Instant::now() + Duration::from_secs(10);
        assert_eq!(
            key_feedback(&fake, false, MediaKey::VolumeUp, future, || true).1,
            Feedback::ReadOnly
        );
        assert_eq!(
            key_feedback(&fake, true, MediaKey::VolumeUp, future, || false).1,
            Feedback::Unconfirmed
        );
        assert_eq!(
            key_feedback(&fake, true, MediaKey::VolumeUp, Instant::now(), || true).1,
            Feedback::Unconfirmed
        );
        assert_eq!(fake.writes.get(), 0);
        assert_eq!(
            key_feedback(&fake, true, MediaKey::VolumeUp, future, || true).1,
            Feedback::Applied
        );
        assert_eq!(fake.current.get().volume, 100);
        assert_eq!(
            key_feedback(&fake, true, MediaKey::VolumeDown, future, || true).1,
            Feedback::Applied
        );
        assert_eq!(fake.current.get().volume, 95);
        assert_eq!(
            key_feedback(&fake, true, MediaKey::VolumeMute, future, || true).1,
            Feedback::Applied
        );
        assert!(fake.current.get().muted);
        fake.current.set(Audio {
            volume: 2,
            ..fake.current.get()
        });
        assert_eq!(
            key_feedback(&fake, true, MediaKey::VolumeDown, future, || true).1,
            Feedback::Applied
        );
        assert_eq!(fake.current.get().volume, 0);
        let reviewed = fake.current.get();
        fake.current.set(Audio {
            sink: Some(SinkIdentity {
                id: 42,
                serial: 102,
            }),
            ..reviewed
        });
        assert!(!apply_audio(
            &fake,
            true,
            AudioAction::Mute {
                expected: reviewed,
                value: false
            },
            &|| true
        ));
        fake.current.set(Audio {
            sink: None,
            ..reviewed
        });
        assert_eq!(
            key_feedback(&fake, true, MediaKey::VolumeMute, future, || true).1,
            Feedback::Unconfirmed
        );
        assert_eq!(fake.writes.get(), 4);
    }
    #[test]
    fn success_exit_without_matching_post_state_is_not_confirmed() {
        struct Ineffective(Audio);
        impl AudioBackend for Ineffective {
            fn read(&self) -> Option<Audio> {
                Some(self.0)
            }
            fn set_volume(&self, _: SinkIdentity, _: u8, permit: &dyn Fn() -> bool) -> bool {
                permit()
            }
            fn set_mute(&self, _: SinkIdentity, _: bool, permit: &dyn Fn() -> bool) -> bool {
                permit()
            }
        }
        let audio = Audio {
            volume: 50,
            muted: false,
            sink: Some(SinkIdentity {
                id: 42,
                serial: 101,
            }),
        };
        let backend = Ineffective(audio);
        assert_eq!(
            key_feedback(
                &backend,
                true,
                MediaKey::VolumeUp,
                Instant::now() + Duration::from_secs(1),
                || true
            ),
            (Some(audio), Feedback::Unconfirmed)
        );
    }
    #[test]
    fn parse_sink_requires_unambiguous_node_serial() {
        let output = "id 42, type PipeWire:Interface:Node\n  * object.serial = \"101\"\n  * media.class = \"Audio/Sink\"\n";
        assert_eq!(
            parse_sink(output),
            Some(SinkIdentity {
                id: 42,
                serial: 101
            })
        );
        assert_eq!(
            parse_sink(&output.replace("Audio/Sink", "Audio/Source")),
            None
        );
        assert_eq!(parse_sink(&output.replace("object.serial", "other")), None);
        assert_eq!(
            parse_sink(&format!("{output} * object.serial = \"102\"\n")),
            None
        );
    }
    #[test]
    fn parse_status_strictly() {
        assert_eq!(
            parse_audio("Volume: 0.42 [MUTED]\n"),
            Some(Audio {
                volume: 42,
                muted: true,
                sink: None,
            })
        );
        assert_eq!(parse_audio("Volume: NaN"), None);
        assert_eq!(parse_audio("Volume: -1"), None);
    }
}
