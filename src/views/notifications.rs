//! GPUI notification toast and history drawer. Rendering alone cannot invoke actions.
use super::popover::Origin;
use crate::notifications::{Action, Handle, Notice};
use bd_gui::{
    ActionAvailability, ButtonVariant, Corner, DesktopRole, DesktopSurface, LogicalSize, Role,
    action_button, card, col, color, keyboard_group, row, section_label,
};
use gpui::{Context, Div, Window, WindowHandle, div, prelude::*, px};

pub(super) struct Toast {
    pub service: Handle,
}
impl gpui::Render for Toast {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let snapshot = self.service.snapshot();
        let mut toast = col().size_full().p_2().bg(bd_gui::canvas_bg());
        if let Some(notice) = snapshot.active.last() {
            toast = toast.child(notice_card(notice, &self.service, true)).child(
                div()
                    .text_size(px(11.))
                    .text_color(color(Role::Muted))
                    .child(format!(
                        "{} active · open Notifications for history",
                        snapshot.active.len()
                    )),
            );
        }
        let _ = cx;
        toast
    }
}

pub(super) struct HistoryView {
    bottom: bool,
    pub service: Handle,
}
impl gpui::Render for HistoryView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let snapshot = self.service.snapshot();
        let content = keyboard_group(col())
            .size_full()
            .p_3()
            .bg(bd_gui::canvas_bg())
            .text_color(color(Role::Body))
            .child(
                row()
                    .justify_between()
                    .child(section_label("Notifications"))
                    .child(action_button(
                        "close-history",
                        "Close",
                        ButtonVariant::Secondary,
                        ActionAvailability::Ready,
                        |_, w, _| w.remove_window(),
                    )),
            )
            .child(
                div()
                    .id("notification-list")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .when(!snapshot.status.is_empty(), |d| {
                        d.child(snapshot.status.clone())
                    })
                    .child(section_label("Active"))
                    .when(snapshot.active.is_empty(), |d| {
                        d.child("No active notifications")
                    })
                    .children(
                        snapshot
                            .active
                            .iter()
                            .rev()
                            .map(|n| notice_card(n, &self.service, false)),
                    )
                    .child(section_label("History · session only"))
                    .when(snapshot.history.is_empty(), |d| {
                        d.child("No notification history")
                    })
                    .children(snapshot.history.iter().rev().map(|h| {
                        card()
                            .p_2()
                            .child(
                                div()
                                    .text_color(color(Role::Muted))
                                    .child(format!("{} · {:?}", h.notice.app, h.reason)),
                            )
                            .child(h.notice.summary.clone())
                            .child(h.notice.body.clone())
                    })),
            );
        super::popover::reveal(content, Some(self.bottom), true)
    }
}

fn notice_card(notice: &Notice, service: &Handle, toast: bool) -> gpui::Stateful<Div> {
    let id = notice.id;
    let revision = notice.revision;
    let dismiss = service.clone();
    let mut actions = row().flex_wrap().gap_1();
    for (i, button) in notice
        .actions
        .iter()
        .take(if toast { 2 } else { 8 })
        .enumerate()
    {
        let client = service.clone();
        let key = button.key.clone();
        actions = actions.child(div().id(("notice-action", i)).child(action_button(
            "invoke",
            button.label.clone(),
            ButtonVariant::Secondary,
            ActionAvailability::Ready,
            move |_, _, _| {
                client.send(Action::Invoke {
                    id,
                    revision,
                    key: key.clone(),
                });
            },
        )));
    }
    card()
        .id(("notice", id as usize))
        .p_2()
        .flex()
        .flex_col()
        .gap_1()
        .text_color(color(Role::Body))
        .child(
            row()
                .justify_between()
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(color(Role::Muted))
                        .child(notice.app.clone()),
                )
                .child(action_button(
                    "dismiss",
                    "Dismiss",
                    ButtonVariant::Ghost,
                    ActionAvailability::Ready,
                    move |_, _, _| {
                        dismiss.send(Action::Dismiss { id, revision });
                    },
                )),
        )
        .child(
            div()
                .text_size(px(15.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(notice.summary.clone()),
        )
        .child(
            div()
                .max_h(px(if toast { 72. } else { 180. }))
                .overflow_hidden()
                .child(notice.body.clone()),
        )
        .child(actions)
}

/// Panel-owned surface lifecycle. No toast reserves work area or requests keyboard focus.
#[derive(Default)]
pub(super) struct Surfaces {
    toast: Option<WindowHandle<Toast>>,
    opening_toast: bool,
    history: Option<WindowHandle<HistoryView>>,
    opening_history: bool,
    bottom_panel: bool,
    failed_revision: Option<u64>,
}
impl Surfaces {
    pub(super) fn new(bottom_panel: bool) -> Self {
        Self {
            bottom_panel,
            ..Default::default()
        }
    }
    pub(super) fn set_edge(&mut self, bottom: bool, cx: &mut Context<super::panel::Panel>) {
        if self.bottom_panel == bottom {
            return;
        }
        self.bottom_panel = bottom;
        self.failed_revision = None;
        if let Some(handle) = self.toast.take() {
            let _ = handle.update(cx, |_, w, _| w.remove_window());
        }
    }
    pub(super) fn refresh(&mut self, service: &Handle, cx: &mut Context<super::panel::Panel>) {
        let revision = service.snapshot().active.last().map(|n| n.revision);
        let active = revision.is_some();
        if let Some(handle) = self.toast.take() {
            if active {
                if handle.update(cx, |_, _, cx| cx.notify()).is_ok() {
                    self.toast = Some(handle);
                }
            } else {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            }
        }
        if active && self.toast.is_none() && !self.opening_toast && self.failed_revision != revision
        {
            let Ok(surface) = DesktopSurface::new(
                "org.babydragon.toast",
                DesktopRole::Notification {
                    corner: if self.bottom_panel {
                        Corner::TopRight
                    } else {
                        Corner::BottomRight
                    },
                    size: LogicalSize::new(400., 200.).unwrap(),
                },
            ) else {
                return;
            };
            let Ok(options) = surface.options(None) else {
                return;
            };
            let service = service.clone();
            let bottom = self.bottom_panel;
            self.opening_toast = true;
            let opening = cx.open_window(options, move |_, cx| cx.new(|_| Toast { service }));
            cx.spawn(async move |weak, cx| {
                let result = opening.await;
                let _ = weak.update(cx, |panel, cx| {
                    panel.notification_surfaces.opening_toast = false;
                    match result {
                        Ok(handle) if panel.notification_surfaces.bottom_panel == bottom => {
                            panel.notification_surfaces.toast = Some(handle)
                        }
                        Ok(handle) => {
                            let _ = handle.update(cx, |_, w, _| w.remove_window());
                        }
                        Err(_) => panel.notification_surfaces.failed_revision = revision,
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        if let Some(handle) = self.history.take()
            && handle.update(cx, |_, _, cx| cx.notify()).is_ok()
        {
            self.history = Some(handle);
        }
    }
    pub(super) fn open_history(
        &mut self,
        service: &Handle,
        origin: Origin,
        cx: &mut Context<super::panel::Panel>,
    ) {
        if self.opening_history {
            return;
        }
        if let Some(handle) = self.history.take()
            && handle.update(cx, |_, w, _| w.remove_window()).is_ok()
        {
            return;
        }
        let options = origin.options("org.babydragon.notifications", 460., 560.);
        let service = service.clone();
        self.opening_history = true;
        let opening = cx.open_window(options, move |_, cx| {
            cx.new(|_| HistoryView {
                service,
                bottom: origin.bottom,
            })
        });
        cx.spawn(async move |weak, cx| {
            let result = opening.await;
            let _ = weak.update(cx, |panel, cx| {
                panel.notification_surfaces.opening_history = false;
                if let Ok(handle) = result {
                    panel.notification_surfaces.history = Some(handle);
                }
                cx.notify();
            });
        })
        .detach();
    }
}
