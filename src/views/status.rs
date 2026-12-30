//! Cohesive quick settings: read-only host status, explicitly enabled shared audio
//! controls, and live session quick toggles backed by real services only.
use super::popover::Origin;
use crate::{
    notifications::{Action as NoticeAction, Handle as NoticeHandle},
    services::{
        session::{SessionAction, power_request},
        status::{Audio, AudioAction, Handle},
    },
};
use bd_gui::{
    ActionAvailability, ButtonVariant, Icon, Role, action_button, card, col, color, icon_view,
    keyboard_group, progress_bar, row, section_label,
};
use gpui::{
    Bounds, Context, MouseButton, Pixels, Window, WindowHandle, canvas, div, prelude::*, px,
};
use std::{cell::Cell, rc::Rc};

pub(super) struct StatusView {
    service: Handle,
    notifications: Option<NoticeHandle>,
    panel_origin: Option<bool>,
    track: Rc<Cell<Bounds<Pixels>>>,
    armed: Option<Audio>,
    control: Option<crate::shell_control::ShellControl>,
    pending_power: Option<SessionAction>,
    power_busy: bool,
    power_notice: String,
}
impl StatusView {
    pub(super) fn fixture() -> Self {
        Self {
            service: Handle::fixture(),
            notifications: None,
            panel_origin: None,
            track: Default::default(),
            armed: None,
            control: None,
            pending_power: None,
            power_busy: false,
            power_notice: String::new(),
        }
    }

    fn volume(&self, audio: Audio, value: u8) {
        self.service.send(AudioAction::Volume {
            expected: audio,
            value,
        });
    }
}
impl StatusView {
    fn session_action(&mut self, action: SessionAction, cx: &mut Context<Self>) {
        let Some(control) = self.control.as_ref().filter(|c| {
            let s = c.snapshot();
            s.ok && s.native_session
        }) else {
            return;
        };
        self.pending_power = None;
        if action == SessionAction::Logout {
            self.power_notice = if control.send(crate::shell_control::Action::Logout) {
                "Close or save your open apps to finish logging out.".into()
            } else {
                "Session control unavailable.".into()
            };
            cx.notify();
            return;
        }
        self.power_busy = true;
        cx.spawn(async move |weak, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { power_request(action) })
                .await;
            let _ = weak.update(cx, |v, cx| {
                v.power_busy = false;
                v.power_notice = match result {
                    Ok(()) => "Power request accepted.".into(),
                    Err(e) => e.into(),
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

impl gpui::Render for StatusView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = self.service.snapshot();
        let network_text = s.network.unwrap_or("Unavailable");
        let power_text = match (s.on_battery, s.battery) {
            (Some(true), Some(p)) => format!("Battery · {p}%"),
            (Some(false), Some(p)) => format!("AC power · {p}%"),
            (Some(false), None) => "AC power".into(),
            (Some(true), None) => "Battery".into(),
            _ => "Unavailable".into(),
        };

        let mut root = keyboard_group(col())
            .size_full()
            .p_3()
            .gap_2()
            .when(self.panel_origin.is_none(), |d| d.bg(bd_gui::canvas_bg()))
            .text_color(color(Role::Body))
            .child(
                row()
                    .justify_between()
                    .items_center()
                    .child(section_label("Quick settings"))
                    .child(
                        bd_gui::icon_button("close-status", Icon::Close, "Close", false)
                            .on_click(|_, w, _| w.remove_window()),
                    ),
            )
            // Cohesive status cards for network and power (read-only observations).
            .child(
                row()
                    .gap_2()
                    .items_stretch()
                    .child(
                        card()
                            .flex_1()
                            .p_2()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                row()
                                    .gap_1()
                                    .items_center()
                                    .child(icon_view(Icon::Network, 15., Role::Accent))
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .child("Network"),
                                    ),
                            )
                            .child(div().text_size(px(12.)).child(network_text)),
                    )
                    .child(
                        card()
                            .flex_1()
                            .p_2()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                row()
                                    .gap_1()
                                    .items_center()
                                    .child(icon_view(Icon::Battery, 15., Role::Accent))
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .child("Power"),
                                    ),
                            )
                            .child(div().text_size(px(12.)).child(power_text))
                            .when_some(s.battery, |d, pct| {
                                d.child(progress_bar(f32::from(pct) / 100., Role::Accent))
                            }),
                    ),
            );

        // Real-functionality session quick toggles (only shown when the service is active).
        if let Some(notifications) = self.notifications.clone() {
            let dnd = notifications.snapshot().dnd;
            root = root.child(row().gap_2().child(action_button(
                "quick-dnd",
                if dnd {
                    "Do Not Disturb: On"
                } else {
                    "Do Not Disturb: Off"
                },
                if dnd {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Secondary
                },
                ActionAvailability::Ready,
                move |_, _, _| {
                    notifications.send(NoticeAction::SetDnd(!dnd));
                },
            )));
        }

        // Sound section: interactive when --audio-controls is enabled, read-only otherwise.
        let mut sound_card = card().p_2().flex().flex_col().gap_2();
        if let Some(audio) = s.audio {
            let capture = self.track.clone();
            let enabled = self.service.controls() && audio.sink.is_some();
            let available = if enabled {
                ActionAvailability::Ready
            } else {
                ActionAvailability::Disabled
            };
            sound_card = sound_card
                .child(
                    row()
                        .justify_between()
                        .items_center()
                        .child(
                            row()
                                .gap_1()
                                .items_center()
                                .child(icon_view(
                                    if audio.muted {
                                        Icon::SpeakerMuted
                                    } else {
                                        Icon::Speaker
                                    },
                                    15.,
                                    if audio.muted {
                                        Role::Muted
                                    } else {
                                        Role::Accent
                                    },
                                ))
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .child("Sound"),
                                ),
                        )
                        .child(div().text_size(px(12.)).child(format!(
                            "{}%{}",
                            audio.volume,
                            if audio.muted { " · Muted" } else { "" }
                        ))),
                )
                .child(
                    div()
                        .id("volume-track")
                        .relative()
                        .w_full()
                        .h(px(24.))
                        .flex()
                        .items_center()
                        .child(
                            div()
                                .w_full()
                                .h(px(20.))
                                .rounded_full()
                                .bg(color(Role::Raised))
                                .child(
                                    div()
                                        .h_full()
                                        .rounded_full()
                                        .w(gpui::relative(f32::from(audio.volume.min(100)) / 100.))
                                        .bg(color(Role::Accent)),
                                ),
                        )
                        .child(
                            canvas(move |b, _, _| capture.set(b), |_, (), _, _| {})
                                .absolute()
                                .inset_0(),
                        )
                        .when(enabled, |d| {
                            d.cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, event: &gpui::MouseDownEvent, _, _| {
                                        this.armed = this
                                            .track
                                            .get()
                                            .contains(&event.position)
                                            .then_some(audio);
                                    }),
                                )
                                .on_mouse_up_out(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, _| this.armed = None),
                                )
                                .on_mouse_up(
                                    MouseButton::Left,
                                    cx.listener(move |this, event: &gpui::MouseUpEvent, _, _| {
                                        let b = this.track.get();
                                        let width = f32::from(b.size.width);
                                        let Some(expected) = this.armed.take() else {
                                            return;
                                        };
                                        if width > 0. && b.contains(&event.position) {
                                            let value = ((f32::from(event.position.x - b.left())
                                                / width)
                                                * 100.)
                                                .round()
                                                .clamp(0., 100.)
                                                as u8;
                                            this.volume(expected, value);
                                        }
                                    }),
                                )
                        }),
                )
                .child(
                    row()
                        .gap_1()
                        .child(action_button(
                            "down",
                            "− 5",
                            ButtonVariant::Secondary,
                            available,
                            cx.listener(move |this, _, _, _| {
                                this.volume(audio, audio.volume.saturating_sub(5).min(100) as u8)
                            }),
                        ))
                        .child(action_button(
                            "up",
                            "+ 5",
                            ButtonVariant::Secondary,
                            available,
                            cx.listener(move |this, _, _, _| {
                                this.volume(audio, audio.volume.saturating_add(5).min(100) as u8)
                            }),
                        ))
                        .child(action_button(
                            "mute",
                            if audio.muted { "Unmute" } else { "Mute" },
                            ButtonVariant::Secondary,
                            available,
                            cx.listener(move |this, _, _, _| {
                                this.service.send(AudioAction::Mute {
                                    expected: audio,
                                    value: !audio.muted,
                                });
                            }),
                        )),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(color(Role::Muted))
                        .child(if enabled {
                            "Volume changes affect the shared default audio sink."
                        } else if self.service.controls() {
                            "Audio output is unavailable; controls disabled."
                        } else {
                            "Audio controls unavailable in this session."
                        }),
                );
        } else {
            sound_card = sound_card
                .child(section_label("Sound"))
                .child("Sound status unavailable");
        }

        root = root.child(sound_card);
        if let Some(control) = self.control.as_ref().filter(|c| {
            let s = c.snapshot();
            s.ok && s.native_session
        }) {
            let state = control.snapshot();
            let mut power = card().p_2().flex().flex_col().gap_1().child(
                row()
                    .items_center()
                    .gap_1()
                    .child(icon_view(Icon::Power, 15., Role::Accent))
                    .child("Session"),
            );
            if state.logout_pending {
                power = power
                    .child("Waiting for open apps to close.")
                    .child(action_button(
                        "cancel-logout",
                        "Cancel logout",
                        ButtonVariant::Secondary,
                        ActionAvailability::Ready,
                        cx.listener(|v, _, _, cx| {
                            if let Some(c) = &v.control {
                                c.send(crate::shell_control::Action::CancelLogout);
                            }
                            v.power_notice = "Logout cancelled.".into();
                            cx.notify();
                        }),
                    ));
            } else if let Some(pending) = self.pending_power {
                power = power
                    .child(if pending == SessionAction::Logout {
                        "Close open apps and end the session?".to_owned()
                    } else {
                        format!("{} the computer? Save your work first.", pending.label())
                    })
                    .child(
                        row()
                            .gap_2()
                            .child(action_button(
                                "cancel-power",
                                "Cancel",
                                ButtonVariant::Secondary,
                                ActionAvailability::Ready,
                                cx.listener(|v, _, _, cx| {
                                    v.pending_power = None;
                                    cx.notify();
                                }),
                            ))
                            .child(action_button(
                                "confirm-power",
                                pending.label(),
                                ButtonVariant::Primary,
                                ActionAvailability::Ready,
                                cx.listener(move |v, _, _, cx| v.session_action(pending, cx)),
                            )),
                    );
            } else {
                let mut actions = row().gap_1();
                if state.lock_available {
                    actions = actions.child(action_button(
                        "lock-session",
                        if state.lock_starting {
                            "Locking…"
                        } else {
                            "Lock"
                        },
                        ButtonVariant::Secondary,
                        if state.lock_starting {
                            ActionAvailability::Busy
                        } else {
                            ActionAvailability::Ready
                        },
                        cx.listener(|v, _, _, cx| {
                            if let Some(c) = &v.control
                                && !c.send(crate::shell_control::Action::Lock)
                            {
                                v.power_notice = "Lock request unavailable.".into();
                            }
                            cx.notify();
                        }),
                    ));
                }
                for (id, action) in [
                    ("logout", SessionAction::Logout),
                    ("restart", SessionAction::Restart),
                    ("shutdown", SessionAction::Shutdown),
                ] {
                    actions = actions.child(action_button(
                        id,
                        action.label(),
                        ButtonVariant::Secondary,
                        if self.power_busy {
                            ActionAvailability::Busy
                        } else {
                            ActionAvailability::Ready
                        },
                        cx.listener(move |v, _, _, cx| {
                            v.pending_power = Some(action);
                            cx.notify();
                        }),
                    ));
                }
                power = power.child(actions);
            }
            if let Some(notice) = state.lock_notice {
                power = power.child(
                    div()
                        .text_size(px(11.))
                        .text_color(color(Role::Alert))
                        .child(notice),
                );
            }
            if !self.power_notice.is_empty() {
                power = power.child(
                    div()
                        .text_size(px(11.))
                        .text_color(color(Role::Muted))
                        .child(self.power_notice.clone()),
                );
            }
            root = root.child(power);
        }
        let content = root.when(!s.notice.is_empty(), |d| d.child(s.notice));
        super::popover::reveal(content, self.panel_origin, true)
    }
}
#[derive(Default)]
pub(super) struct StatusSurface {
    handle: Option<WindowHandle<StatusView>>,
    opening: bool,
}
impl StatusSurface {
    pub(super) fn is_open(&self) -> bool {
        self.handle.is_some() || self.opening
    }
    pub(super) fn close(&mut self, cx: &mut Context<super::panel::Panel>) {
        if let Some(h) = self.handle.take() {
            let _ = h.update(cx, |_, w, _| w.remove_window());
        }
    }
    pub(super) fn refresh(&mut self, cx: &mut Context<super::panel::Panel>) {
        if let Some(h) = self.handle.take()
            && h.update(cx, |_, _, cx| cx.notify()).is_ok()
        {
            self.handle = Some(h);
        }
    }
    pub(super) fn open(
        &mut self,
        service: &Handle,
        notifications: Option<NoticeHandle>,
        control: Option<crate::shell_control::ShellControl>,
        origin: Origin,
        cx: &mut Context<super::panel::Panel>,
    ) {
        if self.opening {
            return;
        }
        if let Some(h) = self.handle.take()
            && h.update(cx, |_, w, _| w.remove_window()).is_ok()
        {
            return;
        }
        let height = if notifications.is_some() { 300. } else { 260. }
            + if control
                .as_ref()
                .is_some_and(|c| c.snapshot().native_session)
            {
                130.
            } else {
                0.
            };
        let options = origin.options("org.babydragon.status", 420., height);
        let service = service.clone();
        self.opening = true;
        let opening = cx.open_window(options, move |_, cx| {
            cx.new(|_| StatusView {
                service,
                notifications,
                panel_origin: Some(origin.bottom),
                track: Default::default(),
                armed: None,
                control,
                pending_power: None,
                power_busy: false,
                power_notice: String::new(),
            })
        });
        cx.spawn(async move |weak, cx| {
            let result = opening.await;
            let _ = weak.update(cx, |panel, cx| {
                panel.status_surface.opening = false;
                if let Ok(h) = result {
                    panel.status_surface.handle = Some(h);
                }
                cx.notify();
            });
        })
        .detach();
    }
}
