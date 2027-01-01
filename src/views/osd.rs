//! Short-lived passive overlay for observed workspace changes and fresh
//! hardware volume feedback. No OSD requests keyboard or pointer focus.
use super::panel::Panel;
use crate::{
    services::status::{Audio, AudioSample, Feedback, Handle},
    shell_control::{ControlSnapshot, MediaKey},
};
use bd_gui::ui::{
    Context, Window, WindowHandle, WindowKind, div, layer_shell::Anchor, prelude::*, px,
};
use bd_gui::{
    Corner, DesktopRole, DesktopSurface, LogicalSize, Role, card, col, color, progress_bar, row,
};
use std::time::{Duration, Instant};

const LIFETIME: Duration = Duration::from_millis(1600);
const SAMPLE_DEADLINE: Duration = Duration::from_secs(5);
#[derive(Clone, Copy, Debug, PartialEq)]
enum Content {
    Workspace(usize),
    Audio {
        key: MediaKey,
        status: Option<Audio>,
        feedback: Feedback,
    },
}
struct Displayed {
    content: Content,
    until: Instant,
}
#[derive(Default)]
struct Tracker {
    workspace: Option<usize>,
    serial: u64,
    pending: Option<(u64, MediaKey, Instant)>,
}
impl Tracker {
    fn workspace(&mut self, snapshot: Option<&ControlSnapshot>) -> Option<Content> {
        let current = snapshot
            .filter(|s| s.ok && s.workspace < 4)
            .map(|s| s.workspace);
        let previous = std::mem::replace(&mut self.workspace, current);
        match (previous, current) {
            (Some(old), Some(new)) if old != new => Some(Content::Workspace(new)),
            _ => None,
        }
    }
    fn begin_sample(&mut self, key: MediaKey, now: Instant) -> u64 {
        self.serial = self.serial.wrapping_add(1);
        self.pending = Some((self.serial, key, now + SAMPLE_DEADLINE));
        self.serial
    }
    fn sampled(&mut self, sample: Option<AudioSample>, now: Instant) -> Option<Content> {
        let (serial, key, until) = self.pending?;
        if now >= until {
            self.pending = None;
            return Some(Content::Audio {
                key,
                status: None,
                feedback: Feedback::Unconfirmed,
            });
        }
        if let Some(sample) = sample.filter(|s| s.serial == serial) {
            self.pending = None;
            return Some(Content::Audio {
                key,
                status: sample.audio,
                feedback: sample.feedback,
            });
        }
        None
    }
    fn unavailable(&mut self, key: MediaKey) -> Content {
        self.pending = None;
        Content::Audio {
            key,
            status: None,
            feedback: Feedback::Unconfirmed,
        }
    }
}

struct Overlay {
    content: Content,
}
impl bd_gui::ui::Render for Overlay {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let content = match self.content {
            Content::Workspace(index) => col()
                .gap_2()
                .items_center()
                .child(
                    div()
                        .text_size(px(22.))
                        .child(format!("Workspace {}", index + 1)),
                )
                .child(row().gap_2().children((0..4).map(move |n| {
                    div()
                        .w(px(24.))
                        .h(px(5.))
                        .rounded_full()
                        .bg(color(if n == index {
                            Role::Accent
                        } else {
                            Role::Border
                        }))
                }))),
            Content::Audio {
                key,
                status,
                feedback,
            } => {
                let label = if key == MediaKey::VolumeMute {
                    "Mute key"
                } else {
                    "Volume key"
                };
                let mut root = col().gap_2().child(
                    row().justify_between().child(label).child(
                        div()
                            .text_size(px(12.))
                            .text_color(color(Role::Muted))
                            .child(match feedback {
                                Feedback::ReadOnly => "Read-only feedback",
                                Feedback::Applied => "Confirmed",
                                Feedback::Unconfirmed => "Not confirmed",
                            }),
                    ),
                );
                if let Some(audio) = status {
                    root = root
                        .child(
                            row()
                                .justify_between()
                                .child(if audio.muted {
                                    "Muted"
                                } else {
                                    "Current volume"
                                })
                                .child(
                                    div().text_size(px(20.)).child(format!("{}%", audio.volume)),
                                ),
                        )
                        .child(progress_bar(f32::from(audio.volume) / 100., Role::Accent));
                } else {
                    root = root.child(
                        div()
                            .text_color(color(Role::Muted))
                            .child("Audio status unavailable"),
                    );
                }
                root
            }
        };
        div()
            .size_full()
            .p_2()
            .text_color(color(Role::Body))
            .child(card().size_full().p_3().justify_center().child(content))
    }
}

#[derive(Default)]
pub(super) struct Surface {
    tracker: Tracker,
    visible: Option<Displayed>,
    window: Option<WindowHandle<Overlay>>,
    opening: bool,
    bottom_panel: bool,
}
impl Surface {
    pub(super) fn new(bottom_panel: bool) -> Self {
        Self {
            bottom_panel,
            ..Default::default()
        }
    }
    pub(super) fn set_edge(&mut self, bottom: bool, cx: &mut Context<Panel>) {
        if self.bottom_panel == bottom {
            return;
        }
        self.bottom_panel = bottom;
        if let Some(handle) = self.window.take() {
            let _ = handle.update(cx, |_, w, _| w.remove_window());
        }
    }
    fn show(&mut self, content: Content, now: Instant) {
        self.visible = Some(Displayed {
            content,
            until: now + LIFETIME,
        });
    }
    pub(super) fn refresh(
        &mut self,
        snapshot: Option<&ControlSnapshot>,
        key: Option<MediaKey>,
        audio: Option<&Handle>,
        cx: &mut Context<Panel>,
    ) {
        let now = Instant::now();
        if let Some(content) = self.tracker.workspace(snapshot) {
            self.show(content, now);
        }
        if let Some(key) = key {
            // At most one outstanding fresh sample; repeated observations
            // coalesce without replaying the command.
            if self.tracker.pending.is_none() {
                let serial = self.tracker.begin_sample(key, now);
                if !audio.is_some_and(|a| a.request_sample(serial, key, now + SAMPLE_DEADLINE)) {
                    let content = self.tracker.unavailable(key);
                    self.show(content, now);
                }
            }
        }
        if let Some(content) = self.tracker.sampled(audio.and_then(Handle::sample), now) {
            self.show(content, now);
        }
        if self.visible.as_ref().is_some_and(|v| v.until <= now) {
            self.visible = None;
        }
        self.sync_window(cx);
    }
    fn sync_window(&mut self, cx: &mut Context<Panel>) {
        if let Some(handle) = self.window.take() {
            if let Some(visible) = &self.visible {
                if handle
                    .update(cx, |view, _, cx| {
                        view.content = visible.content;
                        cx.notify();
                    })
                    .is_ok()
                {
                    self.window = Some(handle);
                }
            } else {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            }
        }
        let Some(visible) = &self.visible else { return };
        if self.window.is_some() || self.opening {
            return;
        }
        let content = visible.content;
        let Some(options) = options(self.bottom_panel) else {
            return;
        };
        self.opening = true;
        let bottom = self.bottom_panel;
        let opening = cx.open_window(options, move |window, cx| {
            window.set_input_region(Some(&[]));
            cx.new(|_| Overlay { content })
        });
        cx.spawn(async move |weak, cx| {
            let result = opening.await;
            let _ = weak.update(cx, |panel, cx| {
                panel.osd.opening = false;
                match result {
                    Ok(handle) => {
                        if panel.osd.bottom_panel == bottom
                            && panel
                                .osd
                                .visible
                                .as_ref()
                                .is_some_and(|v| v.until > Instant::now())
                        {
                            panel.osd.window = Some(handle);
                        } else {
                            let _ = handle.update(cx, |_, window, _| window.remove_window());
                        }
                    }
                    Err(_) => {
                        panel.osd.visible = None;
                    }
                }
            });
        })
        .detach();
    }
}

fn options(bottom_panel: bool) -> Option<bd_gui::ui::WindowOptions> {
    let mut options = DesktopSurface::new(
        "org.babydragon.osd",
        DesktopRole::Notification {
            corner: Corner::BottomRight,
            size: LogicalSize::new(300., 120.).ok()?,
        },
    )
    .ok()?
    .options(None)
    .ok()?;
    if let WindowKind::LayerShell(layer) = &mut options.kind {
        layer.anchor = Anchor::BOTTOM;
        layer.margin = Some((
            px(0.),
            px(0.),
            px(if bottom_panel { 64. } else { 20. }),
            px(0.),
        ));
    }
    Some(options)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn actual_workspace_updates_only_after_initial_valid_snapshot() {
        let mut tracker = Tracker::default();
        let mut snapshot = ControlSnapshot {
            ok: true,
            workspace: 0,
            ..Default::default()
        };
        assert!(tracker.workspace(Some(&snapshot)).is_none());
        snapshot.workspace = 2;
        assert_eq!(
            tracker.workspace(Some(&snapshot)),
            Some(Content::Workspace(2))
        );
        assert!(tracker.workspace(Some(&snapshot)).is_none());
        snapshot.ok = false;
        assert!(tracker.workspace(Some(&snapshot)).is_none());
        snapshot.ok = true;
        snapshot.workspace = 1;
        assert!(tracker.workspace(Some(&snapshot)).is_none());
    }
    #[test]
    fn audio_requires_the_matching_fresh_sample_and_times_out() {
        let mut tracker = Tracker::default();
        let now = Instant::now();
        let serial = tracker.begin_sample(MediaKey::VolumeUp, now);
        let a = Audio {
            volume: 63,
            muted: true,
            sink: None,
        };
        assert!(
            tracker
                .sampled(
                    Some(AudioSample {
                        serial: serial + 1,
                        audio: Some(a),
                        feedback: Feedback::ReadOnly,
                    }),
                    now
                )
                .is_none()
        );
        assert_eq!(
            tracker.sampled(
                Some(AudioSample {
                    serial,
                    audio: Some(a),
                    feedback: Feedback::ReadOnly,
                }),
                now
            ),
            Some(Content::Audio {
                key: MediaKey::VolumeUp,
                status: Some(a),
                feedback: Feedback::ReadOnly,
            })
        );
        assert!(tracker.sampled(None, now).is_none());
        tracker.begin_sample(MediaKey::VolumeMute, now);
        assert_eq!(
            tracker.sampled(None, now + SAMPLE_DEADLINE),
            Some(Content::Audio {
                key: MediaKey::VolumeMute,
                status: None,
                feedback: Feedback::Unconfirmed,
            })
        );
    }
    #[test]
    fn overlay_is_nonreserving_and_does_not_grab_keyboard() {
        let window = options(true).unwrap();
        let WindowKind::LayerShell(layer) = window.kind else {
            panic!("not a layer")
        };
        assert!(!window.focus);
        assert_eq!(layer.anchor, Anchor::BOTTOM);
        assert_eq!(layer.exclusive_zone, Some(px(0.)));
        assert_eq!(
            layer.keyboard_interactivity,
            bd_gui::ui::layer_shell::KeyboardInteractivity::None
        );
    }
}
