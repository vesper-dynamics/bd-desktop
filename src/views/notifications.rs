//! GPUI notification toast and grouped notification center with unread tracking
//! and Do Not Disturb. Rendering alone cannot invoke actions.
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

/// Group active notifications by application name, ordered by most recent arrival.
fn group_by_app(active: &[Notice]) -> Vec<(String, Vec<&Notice>)> {
    let mut groups: Vec<(String, Vec<&Notice>)> = Vec::new();
    for notice in active.iter().rev() {
        let app = if notice.app.is_empty() {
            "System".to_owned()
        } else {
            notice.app.clone()
        };
        if let Some((_, list)) = groups.iter_mut().find(|(name, _)| *name == app) {
            list.push(notice);
        } else {
            groups.push((app, vec![notice]));
        }
    }
    groups
}

pub(super) struct HistoryView {
    bottom: bool,
    inline: bool,
    pub service: Handle,
}
impl gpui::Render for HistoryView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let snapshot = self.service.snapshot();
        let dnd = snapshot.dnd;
        let groups = group_by_app(&snapshot.active);
        let dnd_service = self.service.clone();
        let dismiss_all_service = self.service.clone();
        let clear_history_service = self.service.clone();

        let mut list = div()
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
            .child(
                row()
                    .justify_between()
                    .items_center()
                    .child(section_label(if snapshot.active.is_empty() {
                        "Active"
                    } else {
                        "Active notifications"
                    }))
                    .when(!snapshot.active.is_empty(), |r| {
                        r.child(action_button(
                            "dismiss-all",
                            "Dismiss all",
                            ButtonVariant::Ghost,
                            ActionAvailability::Ready,
                            move |_, _, _| {
                                dismiss_all_service.send(Action::DismissAll);
                            },
                        ))
                    }),
            )
            .when(snapshot.active.is_empty(), |d| {
                d.child(
                    div()
                        .text_size(px(12.))
                        .text_color(color(Role::Muted))
                        .child("No active notifications"),
                )
            });

        for (group_idx, (app, notices)) in groups.into_iter().enumerate() {
            let group_count = notices.len();
            let raw_app = notices[0].app.clone();
            let group_service = self.service.clone();
            let mut group_box = col().id(("notice-group", group_idx)).gap_1();
            if group_count > 1 {
                group_box = group_box.child(
                    row()
                        .justify_between()
                        .items_center()
                        .px_1()
                        .child(
                            div()
                                .text_size(px(11.))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(color(Role::Muted))
                                .child(format!("{app} · {group_count}")),
                        )
                        .child(action_button(
                            "dismiss-group",
                            "Dismiss group",
                            ButtonVariant::Ghost,
                            ActionAvailability::Ready,
                            move |_, _, _| {
                                group_service.send(Action::DismissApp(raw_app.clone()));
                            },
                        )),
                );
            }
            for notice in notices {
                group_box = group_box.child(notice_card(notice, &self.service, false));
            }
            list = list.child(group_box);
        }

        list = list
            .child(
                row()
                    .justify_between()
                    .items_center()
                    .child(section_label("History · session only"))
                    .when(!snapshot.history.is_empty(), |r| {
                        r.child(action_button(
                            "clear-history",
                            "Clear history",
                            ButtonVariant::Ghost,
                            ActionAvailability::Ready,
                            move |_, _, _| {
                                clear_history_service.send(Action::ClearHistory);
                            },
                        ))
                    }),
            )
            .when(snapshot.history.is_empty(), |d| {
                d.child(
                    div()
                        .text_size(px(12.))
                        .text_color(color(Role::Muted))
                        .child("No notification history"),
                )
            })
            .children(snapshot.history.iter().rev().map(|h| {
                card()
                    .p_2()
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(color(Role::Muted))
                            .child(format!("{} · {:?}", h.notice.app, h.reason)),
                    )
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(h.notice.summary.clone()),
                    )
                    .when(!h.notice.body.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(px(12.))
                                .text_color(color(Role::Muted))
                                .child(h.notice.body.clone()),
                        )
                    })
            }));

        let content = keyboard_group(col())
            .size_full()
            .p_3()
            .gap_2()
            .text_color(color(Role::Body))
            .child(
                row()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .child(section_label("Notifications"))
                    .child(
                        row()
                            .gap_1()
                            .when(!self.inline, |r| {
                                r.child(action_button(
                                    "toggle-dnd",
                                    "Do Not Disturb",
                                    if dnd {
                                        ButtonVariant::Primary
                                    } else {
                                        ButtonVariant::Secondary
                                    },
                                    ActionAvailability::Ready,
                                    move |_, _, _| {
                                        dnd_service.send(Action::SetDnd(!dnd));
                                    },
                                ))
                            })
                            .child(
                                bd_gui::icon_button(
                                    "close-history",
                                    bd_gui::Icon::Close,
                                    "Close",
                                    false,
                                )
                                .on_click(|_, w, _| w.remove_window()),
                            ),
                    ),
            )
            .when(dnd, |d| {
                d.child(
                    div()
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .bg(color(Role::Raised))
                        .text_size(px(11.))
                        .text_color(color(Role::Muted))
                        .child("Do Not Disturb is on. Popup banners are silenced."),
                )
            })
            .child(list);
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
    inline: bool,
    failed_revision: Option<u64>,
}
impl Surfaces {
    pub(super) fn is_history_open(&self) -> bool {
        self.history.is_some() || self.opening_history
    }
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
    pub(super) fn set_inline(&mut self, inline: bool, cx: &mut Context<super::panel::Panel>) {
        if self.inline == inline {
            return;
        }
        self.inline = inline;
        self.failed_revision = None;
        if let Some(handle) = self.toast.take() {
            let _ = handle.update(cx, |_, w, _| w.remove_window());
        }
    }
    pub(super) fn refresh(&mut self, service: &Handle, cx: &mut Context<super::panel::Panel>) {
        let snapshot = service.snapshot();
        let revision = snapshot.active.last().map(|n| n.revision);
        // Do Not Disturb suppresses popup banners while keeping notifications in the center.
        let show_toast = revision.is_some() && !snapshot.dnd && !self.inline;
        if let Some(handle) = self.toast.take() {
            if show_toast {
                if handle.update(cx, |_, _, cx| cx.notify()).is_ok() {
                    self.toast = Some(handle);
                }
            } else {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            }
        }
        if show_toast
            && self.toast.is_none()
            && !self.opening_toast
            && self.failed_revision != revision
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
                        Ok(handle)
                            if panel.notification_surfaces.bottom_panel == bottom
                                && !panel.notification_surfaces.inline =>
                        {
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
    pub(super) fn close_history(&mut self, cx: &mut Context<super::panel::Panel>) {
        if let Some(handle) = self.history.take() {
            let _ = handle.update(cx, |_, w, _| w.remove_window());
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
        service.send(Action::MarkRead);
        let snapshot = service.snapshot();
        let height = if self.inline {
            (140. + 112. * snapshot.active.len() as f32 + 70. * snapshot.history.len() as f32)
                .clamp(190., 560.)
        } else {
            560.
        };
        let options = origin.options("org.babydragon.notifications", 460., height);
        let service = service.clone();
        let inline = self.inline;
        self.opening_history = true;
        let opening = cx.open_window(options, move |_, cx| {
            cx.new(|_| HistoryView {
                service,
                bottom: origin.bottom,
                inline,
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
