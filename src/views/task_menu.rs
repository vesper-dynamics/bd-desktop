//! Taskbar hover metadata preview, grouped window picker, and right-click context menu.
//! Displays accurate compositor metadata (never fake thumbnails) and routes all window
//! operations through typed [`crate::shell_control::Action`] requests.
use super::popover::Origin;
use crate::{
    shell_control::{Action, ShellControl},
    taskbar::TaskEntry,
};
use bd_gui::{
    ActionAvailability, ButtonVariant, Role, action_button, card, col, color, keyboard_group, row,
    section_label,
};
use gpui::{Context, SharedString, WeakEntity, Window, WindowHandle, div, prelude::*, px};
use std::path::PathBuf;

/// Hover tooltip showing accurate window metadata for a unified taskbar entry.
pub(super) struct TaskTooltip {
    entry: TaskEntry,
    icon: Option<PathBuf>,
}

impl TaskTooltip {
    pub(super) fn new(entry: TaskEntry, icon: Option<PathBuf>) -> Self {
        Self { entry, icon }
    }
}

impl gpui::Render for TaskTooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let count = self.entry.windows.len();
        let mut root = col()
            .max_w(px(300.))
            .p_2()
            .gap_1()
            .rounded_md()
            .border_1()
            .border_color(color(Role::Border))
            .bg(color(Role::Panel))
            .text_color(color(Role::Body))
            .child(
                row()
                    .gap_2()
                    .items_center()
                    .when_some(self.icon.as_ref(), |d, path| {
                        d.child(gpui::img(path.clone()).size(px(18.)))
                    })
                    .child(
                        div()
                            .flex_1()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .truncate()
                            .child(SharedString::from(self.entry.label.clone())),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(color(Role::Muted))
                            .child(if count == 0 {
                                "Pinned".into()
                            } else if count == 1 {
                                "1 window".into()
                            } else {
                                format!("{count} windows")
                            }),
                    ),
            );

        for win in self.entry.windows.iter().take(4) {
            let mut meta = Vec::new();
            if let Some(ws) = win.workspace {
                meta.push(format!("WS {}", ws + 1));
            }
            meta.push(win.status_label().into());
            if let Some(g) = win.geometry {
                meta.push(format!("{}×{}", g.width, g.height));
            }
            root = root.child(
                div()
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .bg(color(Role::Raised))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(12.))
                            .truncate()
                            .child(SharedString::from(win.display_title())),
                    )
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(color(Role::Muted))
                            .child(meta.join(" · ")),
                    ),
            );
        }
        if count > 4 {
            root = root.child(
                div()
                    .text_size(px(11.))
                    .text_color(color(Role::Muted))
                    .child(format!("+{} more windows", count - 4)),
            );
        }
        root.child(
            div()
                .text_size(px(10.))
                .text_color(color(Role::Muted))
                .child(if count > 1 {
                    "Click to choose window · Right-click for menu"
                } else {
                    "Right-click for actions"
                }),
        )
    }
}

/// Anchored popover for a taskbar entry's window list and context actions.
pub(super) struct TaskMenu {
    panel: WeakEntity<super::panel::Panel>,
    entry: TaskEntry,
    icon: Option<PathBuf>,
    control: Option<ShellControl>,
    origin: Origin,
    can_move_earlier: bool,
    can_move_later: bool,
    can_pin: bool,
}

impl gpui::Render for TaskMenu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.entry.windows.len();
        let control_ready = self.control.as_ref().is_some_and(|c| c.snapshot().ok);
        let mut body = keyboard_group(col())
            .size_full()
            .p_3()
            .gap_2()
            .bg(bd_gui::canvas_bg())
            .text_color(color(Role::Body))
            .child(
                row()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .child(
                        row()
                            .flex_1()
                            .min_w(px(0.))
                            .gap_2()
                            .items_center()
                            .when_some(self.icon.as_ref(), |d, path| {
                                d.child(gpui::img(path.clone()).size(px(20.)))
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .truncate()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(SharedString::from(self.entry.label.clone())),
                            ),
                    )
                    .child(action_button(
                        "close-task-menu",
                        "Close",
                        ButtonVariant::Secondary,
                        ActionAvailability::Ready,
                        |_, w, _| w.remove_window(),
                    )),
            );

        // Stage 1: Running windows list (focus/minimize, move workspace, close).
        if count > 0 {
            body = body.child(section_label(if count == 1 {
                "Open window"
            } else {
                "Open windows"
            }));
            let mut list = div()
                .id("task-menu-windows")
                .flex_1()
                .min_h(px(0.))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap_2();
            for (idx, win) in self.entry.windows.iter().enumerate() {
                let id_focus = win.id.clone();
                let id_close = win.id.clone();
                let active = win.active;
                let ctrl_focus = self.control.clone();
                let ctrl_close = self.control.clone();
                let mut meta = Vec::new();
                if let Some(ws) = win.workspace {
                    meta.push(format!("Workspace {}", ws + 1));
                }
                meta.push(win.status_label().into());
                if let Some(g) = win.geometry {
                    meta.push(format!("{}×{}", g.width, g.height));
                }

                let mut ws_row = row().gap_1().items_center().child(
                    div()
                        .text_size(px(11.))
                        .text_color(color(Role::Muted))
                        .child("Move to:"),
                );
                for ws in 0..4usize {
                    let ctrl_ws = self.control.clone();
                    let id_ws = win.id.clone();
                    let on_ws = win.workspace == Some(ws);
                    ws_row =
                        ws_row.child(div().id(("move-ws", idx * 8 + ws)).child(action_button(
                            "ws",
                            format!("{}", ws + 1),
                            if on_ws {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Ghost
                            },
                            if control_ready && !on_ws {
                                ActionAvailability::Ready
                            } else {
                                ActionAvailability::Disabled
                            },
                            move |_, w, _| {
                                if let Some(ctrl) = &ctrl_ws {
                                    ctrl.send(Action::MoveWindow {
                                        id: id_ws.clone(),
                                        workspace: ws,
                                    });
                                }
                                w.remove_window();
                            },
                        )));
                }

                list = list.child(
                    card()
                        .id(("task-win", idx))
                        .p_2()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            row()
                                .justify_between()
                                .items_center()
                                .gap_1()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.))
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .truncate()
                                                .font_weight(if active {
                                                    gpui::FontWeight::SEMIBOLD
                                                } else {
                                                    gpui::FontWeight::NORMAL
                                                })
                                                .child(SharedString::from(win.display_title())),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.))
                                                .text_color(color(Role::Muted))
                                                .child(meta.join(" · ")),
                                        ),
                                )
                                .child(action_button(
                                    "toggle-win",
                                    if active { "Minimize" } else { "Focus" },
                                    if active {
                                        ButtonVariant::Secondary
                                    } else {
                                        ButtonVariant::Primary
                                    },
                                    if control_ready {
                                        ActionAvailability::Ready
                                    } else {
                                        ActionAvailability::Disabled
                                    },
                                    move |_, w, _| {
                                        if let Some(ctrl) = &ctrl_focus {
                                            ctrl.send(if active {
                                                Action::Minimize {
                                                    id: id_focus.clone(),
                                                }
                                            } else {
                                                Action::Activate {
                                                    id: id_focus.clone(),
                                                }
                                            });
                                        }
                                        w.remove_window();
                                    },
                                ))
                                .child(action_button(
                                    "close-win",
                                    "×",
                                    ButtonVariant::Ghost,
                                    if control_ready {
                                        ActionAvailability::Ready
                                    } else {
                                        ActionAvailability::Disabled
                                    },
                                    move |_, w, _| {
                                        if let Some(ctrl) = &ctrl_close {
                                            ctrl.send(Action::Close {
                                                id: id_close.clone(),
                                            });
                                        }
                                        w.remove_window();
                                    },
                                )),
                        )
                        .child(ws_row),
                );
            }
            body = body.child(list);
        }

        // Stage 2: Application & taskbar actions (new instance, pin/unpin, reorder, close all).
        let mut actions = row().flex_wrap().gap_1();
        if self.entry.launchable
            && let Some(desktop_id) = self.entry.desktop_id.clone()
        {
            let panel = self.panel.clone();
            let origin = self.origin;
            actions = actions.child(action_button(
                "new-instance",
                "New window…",
                ButtonVariant::Secondary,
                ActionAvailability::Ready,
                move |_, w, cx| {
                    let _ = panel.update(cx, |p, cx| {
                        p.open_app_review(&desktop_id, origin, cx);
                    });
                    w.remove_window();
                },
            ));
        }

        if let Some(desktop_id) = self.entry.desktop_id.clone() {
            let panel = self.panel.clone();
            let pinned = self.entry.pinned;
            actions = actions.child(action_button(
                "pin-toggle",
                if pinned { "Unpin" } else { "Pin to taskbar" },
                ButtonVariant::Secondary,
                if pinned || self.can_pin {
                    ActionAvailability::Ready
                } else {
                    ActionAvailability::Disabled
                },
                move |_, w, cx| {
                    let _ = panel.update(cx, |p, cx| {
                        p.toggle_pin(&desktop_id, cx);
                    });
                    w.remove_window();
                },
            ));
        }

        if self.can_move_earlier || self.can_move_later {
            let panel_left = self.panel.clone();
            let panel_right = self.panel.clone();
            let key_left = self.entry.key.clone();
            let key_right = self.entry.key.clone();
            let pinned = self.entry.pinned;
            actions = actions
                .child(action_button(
                    "move-left",
                    "← Move",
                    ButtonVariant::Ghost,
                    if self.can_move_earlier {
                        ActionAvailability::Ready
                    } else {
                        ActionAvailability::Disabled
                    },
                    move |_, w, cx| {
                        let _ = panel_left.update(cx, |p, cx| {
                            p.nudge_task_entry(&key_left, pinned, false, cx);
                        });
                        w.remove_window();
                    },
                ))
                .child(action_button(
                    "move-right",
                    "Move →",
                    ButtonVariant::Ghost,
                    if self.can_move_later {
                        ActionAvailability::Ready
                    } else {
                        ActionAvailability::Disabled
                    },
                    move |_, w, cx| {
                        let _ = panel_right.update(cx, |p, cx| {
                            p.nudge_task_entry(&key_right, pinned, true, cx);
                        });
                        w.remove_window();
                    },
                ));
        }

        if count > 1 {
            let ids: Vec<String> = self.entry.windows.iter().map(|w| w.id.clone()).collect();
            let ctrl = self.control.clone();
            actions = actions.child(action_button(
                "close-all",
                "Close all",
                ButtonVariant::Secondary,
                if control_ready {
                    ActionAvailability::Ready
                } else {
                    ActionAvailability::Disabled
                },
                move |_, w, _| {
                    if let Some(ctrl) = &ctrl {
                        for id in &ids {
                            ctrl.send(Action::Close { id: id.clone() });
                        }
                    }
                    w.remove_window();
                },
            ));
        }

        let _ = cx;
        let content = body.child(section_label("Actions")).child(actions);
        super::popover::reveal(content, Some(self.origin.bottom), true)
    }
}

/// Panel-owned lifecycle for the taskbar context menu / grouped window picker.
#[derive(Default)]
pub(super) struct TaskMenuSurface {
    handle: Option<WindowHandle<TaskMenu>>,
    opening: bool,
    active_key: Option<String>,
}

impl TaskMenuSurface {
    pub(super) fn is_open(&self) -> bool {
        self.handle.is_some() || self.opening
    }

    pub(super) fn close(&mut self, cx: &mut Context<super::panel::Panel>) {
        self.active_key = None;
        if let Some(handle) = self.handle.take() {
            let _ = handle.update(cx, |_, w, _| w.remove_window());
        }
    }

    pub(super) fn prune(&mut self, cx: &mut Context<super::panel::Panel>) {
        if let Some(handle) = self.handle
            && handle.update(cx, |_, _, _| {}).is_err()
        {
            self.handle = None;
            self.active_key = None;
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn open(
        &mut self,
        entry: TaskEntry,
        icon: Option<PathBuf>,
        control: Option<ShellControl>,
        origin: Origin,
        can_move_earlier: bool,
        can_move_later: bool,
        can_pin: bool,
        cx: &mut Context<super::panel::Panel>,
    ) {
        if self.opening {
            return;
        }
        let same_key = self.active_key.as_deref() == Some(entry.key.as_str());
        if let Some(handle) = self.handle.take()
            && handle.update(cx, |_, w, _| w.remove_window()).is_ok()
            && same_key
        {
            self.active_key = None;
            return;
        }
        let height = (205. + (entry.windows.len().min(4) as f32) * 112.).min(540.);
        let options = origin.options("org.babydragon.task-menu", 370., height);
        let panel = cx.entity().downgrade();
        let key = entry.key.clone();
        self.active_key = Some(key);
        self.opening = true;
        let opening = cx.open_window(options, move |_, cx| {
            cx.new(|_| TaskMenu {
                panel,
                entry,
                icon,
                control,
                origin,
                can_move_earlier,
                can_move_later,
                can_pin,
            })
        });
        cx.spawn(async move |weak, cx| {
            let result = opening.await;
            let _ = weak.update(cx, |panel, cx| {
                panel.task_menu.opening = false;
                if let Ok(handle) = result {
                    panel.task_menu.handle = Some(handle);
                } else {
                    panel.task_menu.active_key = None;
                }
                cx.notify();
            });
        })
        .detach();
    }
}
