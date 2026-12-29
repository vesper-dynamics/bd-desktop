//! Read-only host status and explicitly enabled shared audio controls.
use super::popover::Origin;
use crate::services::status::{Audio, AudioAction, Handle};
use bd_gui::{
    ActionAvailability, ButtonVariant, Role, action_button, col, color, keyboard_group,
    progress_bar, row, section_label,
};
use gpui::{
    Bounds, Context, MouseButton, Pixels, Window, WindowHandle, canvas, div, prelude::*, px,
};
use std::{cell::Cell, rc::Rc};

pub(super) struct StatusView {
    service: Handle,
    panel_origin: Option<bool>,
    track: Rc<Cell<Bounds<Pixels>>>,
    armed: Option<Audio>,
}
impl StatusView {
    pub(super) fn fixture() -> Self {
        Self {
            service: Handle::fixture(),
            panel_origin: None,
            track: Default::default(),
            armed: None,
        }
    }

    fn volume(&self, audio: Audio, value: u8) {
        self.service.send(AudioAction::Volume {
            expected: audio,
            value,
        });
    }
}
impl gpui::Render for StatusView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = self.service.snapshot();
        let mut root = keyboard_group(col())
            .size_full()
            .p_3()
            .bg(bd_gui::canvas_bg())
            .text_color(color(Role::Body))
            .child(
                row()
                    .justify_between()
                    .child(section_label("System status"))
                    .child(action_button(
                        "close-status",
                        "Close",
                        ButtonVariant::Secondary,
                        ActionAvailability::Ready,
                        |_, w, _| w.remove_window(),
                    )),
            )
            .child(format!("Network · {}", s.network.unwrap_or("Unavailable")))
            .child(format!(
                "Power · {}",
                match (s.on_battery, s.battery) {
                    (Some(true), Some(p)) => format!("Battery {p}%"),
                    (Some(false), Some(p)) => format!("AC · {p}%"),
                    (Some(false), None) => "AC power".into(),
                    (Some(true), None) => "Battery".into(),
                    _ => "Unavailable".into(),
                }
            ))
            .child(section_label("Sound"));
        if let Some(audio) = s.audio {
            let capture = self.track.clone();
            let enabled = self.service.controls() && audio.sink.is_some();
            let available = if enabled {
                ActionAvailability::Ready
            } else {
                ActionAvailability::Disabled
            };
            root = root
                .child(format!(
                    "Default output · {}%{}",
                    audio.volume,
                    if audio.muted { " · Muted" } else { "" }
                ))
                .child(
                    div()
                        .id("volume-track")
                        .relative()
                        .w_full()
                        .h(px(24.))
                        .flex()
                        .items_center()
                        .child(progress_bar(f32::from(audio.volume) / 100., Role::Accent))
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
                .child(div().text_color(color(Role::Muted)).child(if enabled {
                    "Volume changes also affect your existing desktop."
                } else if self.service.controls() {
                    "Audio output is unavailable; controls disabled."
                } else {
                    "Volume controls are disabled in this preview."
                }));
        } else {
            root = root.child("Sound status unavailable");
        }
        let content = root
            .when(!s.notice.is_empty(), |d| d.child(s.notice))
            .child(
                div()
                    .text_color(color(Role::Muted))
                    .child("Power and network settings are unavailable in this session."),
            );
        super::popover::reveal(content, self.panel_origin, true)
    }
}
#[derive(Default)]
pub(super) struct StatusSurface {
    handle: Option<WindowHandle<StatusView>>,
    opening: bool,
}
impl StatusSurface {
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
        let options = origin.options("org.babydragon.status", 410., 330.);
        let service = service.clone();
        self.opening = true;
        let opening = cx.open_window(options, move |_, cx| {
            cx.new(|_| StatusView {
                service,
                panel_origin: Some(origin.bottom),
                track: Default::default(),
                armed: None,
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
