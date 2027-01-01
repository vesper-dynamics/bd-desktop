//! Contextual activity pill and expandable popover: Now Playing media controls
//! and a lightweight focus timer. Only deliberate clicks send MPRIS transport
//! commands to the projected player.
use super::popover::Origin;
use crate::services::media::{Handle, Playback, Transport};
use bd_gui::ui::{Context, SharedString, Window, WindowHandle, div, prelude::*, px};
use bd_gui::{
    ActionAvailability, ButtonVariant, Icon, Role, Shape, action_button, card, col, color,
    icon_button, icon_view, keyboard_group, row, section_label,
};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Default)]
struct TimerInner {
    remaining: Duration,
    started_at: Option<Instant>,
}

/// Shared, thread-safe focus timer state surfaced in the bar pill and activity popover.
#[derive(Clone, Default)]
pub(super) struct FocusTimer {
    inner: Arc<Mutex<TimerInner>>,
}

impl FocusTimer {
    pub(super) fn remaining(&self) -> Duration {
        let Ok(guard) = self.inner.lock() else {
            return Duration::ZERO;
        };
        match guard.started_at {
            Some(since) => guard.remaining.saturating_sub(since.elapsed()),
            None => guard.remaining,
        }
    }

    pub(super) fn is_running(&self) -> bool {
        let Ok(guard) = self.inner.lock() else {
            return false;
        };
        guard.started_at.is_some()
            && guard
                .started_at
                .is_some_and(|s| s.elapsed() < guard.remaining)
    }

    pub(super) fn is_active(&self) -> bool {
        !self.remaining().is_zero()
    }

    pub(super) fn start(&self, minutes: u64) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.remaining = Duration::from_secs(minutes * 60);
            guard.started_at = Some(Instant::now());
        }
    }

    pub(super) fn toggle_pause(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            if let Some(since) = guard.started_at.take() {
                guard.remaining = guard.remaining.saturating_sub(since.elapsed());
            } else if !guard.remaining.is_zero() {
                guard.started_at = Some(Instant::now());
            }
        }
    }

    pub(super) fn reset(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.remaining = Duration::ZERO;
            guard.started_at = None;
        }
    }

    pub(super) fn formatted(&self) -> String {
        format_duration(self.remaining())
    }
}

fn format_duration(duration: Duration) -> String {
    let total = duration.as_secs();
    let mins = total / 60;
    let secs = total % 60;
    format!("{mins:02}:{secs:02}")
}

/// Read-only preview strip used by the headless synthetic service preview.
pub(super) fn preview_strip(service: &Handle) -> impl IntoElement {
    let snapshot = service.snapshot();
    let label = match snapshot.player {
        Some(player) => {
            if player.title.is_empty() {
                "Now Playing".to_owned()
            } else {
                player.title
            }
        }
        None => snapshot.notice,
    };
    row()
        .gap_1()
        .items_center()
        .child(icon_view(Icon::Play, 15., Role::Accent))
        .child(div().text_size(px(12.)).child(label))
}

/// Compact contextual activity pill rendered directly on the bar.
pub(super) fn strip(
    service: Option<&Handle>,
    timer: &FocusTimer,
    open: bool,
    cx: &mut Context<super::panel::Panel>,
) -> Option<impl IntoElement> {
    let snapshot = service.map(Handle::snapshot);
    let player = snapshot.as_ref().and_then(|s| s.player.clone());
    let notice = snapshot
        .as_ref()
        .map(|s| s.notice.clone())
        .unwrap_or_default();
    let timer_active = timer.is_active();
    let timer_running = timer.is_running();

    if player.is_none() && notice.is_empty() && !timer_active {
        return Some(
            div()
                .id("activity-pill")
                .role(bd_gui::ui::A11yRole::Button)
                .aria_label("Activity & focus timer")
                .tab_index(0)
                .focus_visible(|d| d.border_2().border_color(color(Role::Accent)))
                .h(px(30.))
                .px_2()
                .rounded(Shape::full())
                .border_1()
                .border_color(if open {
                    color(Role::Accent).opacity(0.6)
                } else {
                    color(Role::Border).opacity(0.45)
                })
                .when(open, |d| d.bg(color(Role::Focus)))
                .hover(|d| d.bg(color(Role::Hover)))
                .cursor_pointer()
                .flex()
                .items_center()
                .gap_1()
                .child(icon_view(
                    Icon::Sparkle,
                    15.,
                    if open { Role::Accent } else { Role::Muted },
                ))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(color(if open { Role::Accent } else { Role::Muted }))
                        .child("Focus"),
                )
                .on_click(cx.listener(|panel, e, w, cx| {
                    let origin = panel.menu_origin(e, w, cx);
                    panel.open_activity(origin, cx);
                })),
        );
    }

    let mut pill = div()
        .id("activity-pill")
        .role(bd_gui::ui::A11yRole::Button)
        .aria_label("Contextual activity: media and focus timer")
        .tab_index(0)
        .focus_visible(|d| d.border_2().border_color(color(Role::Accent)))
        .h(px(30.))
        .px_2()
        .rounded(Shape::full())
        .border_1()
        .border_color(if open || timer_running {
            color(Role::Accent).opacity(0.65)
        } else {
            color(Role::Border).opacity(0.5)
        })
        .when(open || timer_running, |d| {
            d.bg(color(Role::Focus).opacity(0.85))
        })
        .when(!open && !timer_running, |d| {
            d.bg(color(Role::Raised).opacity(0.65))
        })
        .hover(|d| d.bg(color(Role::Hover)))
        .cursor_pointer()
        .flex()
        .items_center()
        .gap_2()
        .on_click(cx.listener(|panel, e, w, cx| {
            let origin = panel.menu_origin(e, w, cx);
            panel.open_activity(origin, cx);
        }));

    if timer_active {
        pill = pill.child(
            div()
                .text_size(px(12.))
                .font_weight(bd_gui::ui::FontWeight::SEMIBOLD)
                .text_color(color(if timer_running {
                    Role::Accent
                } else {
                    Role::Body
                }))
                .child(SharedString::from(timer.formatted())),
        );
    }

    if let Some(player) = player {
        let playing = player.playback == Playback::Playing;
        let title: String = if player.title.is_empty() {
            "Now Playing".into()
        } else {
            player.title.chars().take(24).collect()
        };
        let action = if playing {
            Transport::Pause
        } else {
            Transport::Play
        };
        let can_toggle = action.allowed(&player);
        let expected = player.clone();
        let handle = service.cloned();
        pill = pill
            .child(
                div()
                    .id("activity-play-toggle")
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(22.))
                    .rounded(Shape::full())
                    .hover(|d| d.bg(color(Role::Focus)))
                    .child(icon_view(
                        if playing { Icon::Pause } else { Icon::Play },
                        15.,
                        if playing { Role::Accent } else { Role::Body },
                    ))
                    .when(can_toggle, |d| {
                        d.on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            if let Some(svc) = &handle {
                                let _ = svc.send(expected.clone(), action);
                            }
                        })
                    }),
            )
            .child(
                div()
                    .max_w(px(160.))
                    .truncate()
                    .text_size(px(12.))
                    .text_color(color(Role::Body))
                    .child(SharedString::from(if notice.is_empty() {
                        title
                    } else {
                        notice
                    })),
            );
    } else if !notice.is_empty() {
        pill = pill.child(
            div()
                .max_w(px(160.))
                .truncate()
                .text_size(px(11.))
                .text_color(color(Role::Muted))
                .child(notice),
        );
    }

    Some(pill)
}

struct ActivityView {
    media: Option<Handle>,
    timer: FocusTimer,
    bottom: bool,
}

impl bd_gui::ui::Render for ActivityView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let timer_text = self.timer.formatted();
        let timer_active = self.timer.is_active();
        let timer_running = self.timer.is_running();
        let media_snap = self.media.as_ref().map(Handle::snapshot);
        let player = media_snap.as_ref().and_then(|s| s.player.clone());

        let mut root = keyboard_group(col())
            .size_full()
            .p_3()
            .gap_3()
            .text_color(color(Role::Body))
            .child(
                row()
                    .justify_between()
                    .items_center()
                    .child(section_label("Activity"))
                    .child(
                        icon_button("close-activity", Icon::Close, "Close", false)
                            .on_click(|_, w, _| w.remove_window()),
                    ),
            );

        if let (Some(svc), Some(player)) = (self.media.clone(), player) {
            let playing = player.playback == Playback::Playing;
            let title = if player.title.is_empty() {
                "Baby Dragon Player".to_owned()
            } else {
                player.title.clone()
            };
            let status_label = match player.playback {
                Playback::Playing => "Playing",
                Playback::Paused => "Paused",
                Playback::Stopped => "Stopped",
            };
            let prev_svc = svc.clone();
            let prev_player = player.clone();
            let toggle_svc = svc.clone();
            let toggle_player = player.clone();
            let toggle_action = if playing {
                Transport::Pause
            } else {
                Transport::Play
            };
            let next_svc = svc;
            let next_player = player.clone();
            root = root.child(
                card().p_3().flex().flex_col().gap_2().child(
                    row()
                        .justify_between()
                        .items_center()
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .font_weight(bd_gui::ui::FontWeight::SEMIBOLD)
                                        .truncate()
                                        .child(title),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(color(Role::Muted))
                                        .child(status_label),
                                ),
                        )
                        .child(
                            row()
                                .gap_1()
                                .child(
                                    icon_button(
                                        "activity-prev",
                                        Icon::SkipPrevious,
                                        "Previous track",
                                        false,
                                    )
                                    .when(
                                        Transport::Previous.allowed(&player),
                                        |d| {
                                            d.on_click(move |_, _, _| {
                                                let _ = prev_svc
                                                    .send(prev_player.clone(), Transport::Previous);
                                            })
                                        },
                                    ),
                                )
                                .child(
                                    icon_button(
                                        "activity-play-pause",
                                        if playing { Icon::Pause } else { Icon::Play },
                                        if playing { "Pause" } else { "Play" },
                                        playing,
                                    )
                                    .when(
                                        toggle_action.allowed(&player),
                                        |d| {
                                            d.on_click(move |_, _, _| {
                                                let _ = toggle_svc
                                                    .send(toggle_player.clone(), toggle_action);
                                            })
                                        },
                                    ),
                                )
                                .child(
                                    icon_button(
                                        "activity-next",
                                        Icon::SkipNext,
                                        "Next track",
                                        false,
                                    )
                                    .when(
                                        Transport::Next.allowed(&player),
                                        |d| {
                                            d.on_click(move |_, _, _| {
                                                let _ = next_svc
                                                    .send(next_player.clone(), Transport::Next);
                                            })
                                        },
                                    ),
                                ),
                        ),
                ),
            );
        }

        let timer_5 = self.timer.clone();
        let timer_15 = self.timer.clone();
        let timer_25 = self.timer.clone();
        let timer_pause = self.timer.clone();
        let timer_reset = self.timer.clone();
        root = root.child(
            card()
                .p_3()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    row()
                        .justify_between()
                        .items_center()
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_weight(bd_gui::ui::FontWeight::SEMIBOLD)
                                .child("Focus timer"),
                        )
                        .child(
                            div()
                                .text_size(px(20.))
                                .font_weight(bd_gui::ui::FontWeight::SEMIBOLD)
                                .text_color(color(if timer_running {
                                    Role::Accent
                                } else {
                                    Role::Body
                                }))
                                .child(timer_text),
                        ),
                )
                .child(
                    row()
                        .gap_1()
                        .child(action_button(
                            "timer-5",
                            "5 min",
                            ButtonVariant::Secondary,
                            ActionAvailability::Ready,
                            cx.listener(move |_, _, _, cx| {
                                timer_5.start(5);
                                cx.notify();
                            }),
                        ))
                        .child(action_button(
                            "timer-15",
                            "15 min",
                            ButtonVariant::Secondary,
                            ActionAvailability::Ready,
                            cx.listener(move |_, _, _, cx| {
                                timer_15.start(15);
                                cx.notify();
                            }),
                        ))
                        .child(action_button(
                            "timer-25",
                            "Focus 25",
                            ButtonVariant::Primary,
                            ActionAvailability::Ready,
                            cx.listener(move |_, _, _, cx| {
                                timer_25.start(25);
                                cx.notify();
                            }),
                        )),
                )
                .when(timer_active, |d| {
                    d.child(
                        row()
                            .gap_1()
                            .child(action_button(
                                "timer-pause",
                                if timer_running { "Pause" } else { "Resume" },
                                ButtonVariant::Secondary,
                                ActionAvailability::Ready,
                                cx.listener(move |_, _, _, cx| {
                                    timer_pause.toggle_pause();
                                    cx.notify();
                                }),
                            ))
                            .child(action_button(
                                "timer-reset",
                                "Reset",
                                ButtonVariant::Ghost,
                                ActionAvailability::Ready,
                                cx.listener(move |_, _, _, cx| {
                                    timer_reset.reset();
                                    cx.notify();
                                }),
                            )),
                    )
                }),
        );

        super::popover::reveal(root, Some(self.bottom), true)
    }
}

#[derive(Default)]
pub(super) struct ActivitySurface {
    handle: Option<WindowHandle<ActivityView>>,
    opening: bool,
    pub(super) timer: FocusTimer,
}

impl ActivitySurface {
    pub(super) fn is_open(&self) -> bool {
        self.handle.is_some() || self.opening
    }

    pub(super) fn close(&mut self, cx: &mut Context<super::panel::Panel>) {
        if let Some(handle) = self.handle.take() {
            let _ = handle.update(cx, |_, w, _| w.remove_window());
        }
    }

    pub(super) fn refresh(&mut self, cx: &mut Context<super::panel::Panel>) {
        if let Some(handle) = self.handle.take()
            && handle.update(cx, |_, _, cx| cx.notify()).is_ok()
        {
            self.handle = Some(handle);
        }
    }

    pub(super) fn open(
        &mut self,
        media: Option<Handle>,
        origin: Origin,
        cx: &mut Context<super::panel::Panel>,
    ) {
        if self.opening {
            return;
        }
        if let Some(handle) = self.handle.take()
            && handle.update(cx, |_, w, _| w.remove_window()).is_ok()
        {
            return;
        }
        let has_player = media
            .as_ref()
            .is_some_and(|m| m.snapshot().player.is_some());
        let height = if has_player { 275. } else { 195. };
        let options = origin.options("org.babydragon.activity-pill", 360., height);
        let timer = self.timer.clone();
        self.opening = true;
        let opening = cx.open_window(options, move |_, cx| {
            cx.new(|_| ActivityView {
                media,
                timer,
                bottom: origin.bottom,
            })
        });
        cx.spawn(async move |weak, cx| {
            let result = opening.await;
            let _ = weak.update(cx, |panel, cx| {
                panel.activity_surface.opening = false;
                if let Ok(handle) = result {
                    panel.activity_surface.handle = Some(handle);
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_timer_starts_pauses_and_resets() {
        let timer = FocusTimer::default();
        assert!(!timer.is_active());
        assert_eq!(timer.formatted(), "00:00");
        timer.start(25);
        assert!(timer.is_active());
        assert!(timer.is_running());
        timer.toggle_pause();
        assert!(!timer.is_running());
        assert!(timer.is_active());
        timer.reset();
        assert!(!timer.is_active());
        assert_eq!(timer.formatted(), "00:00");
    }
}
