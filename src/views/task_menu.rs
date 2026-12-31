//! Taskbar hover metadata preview, grouped window picker, and right-click context menu.
//! Displays accurate compositor metadata (never fake thumbnails) and routes all window
//! operations through typed [`crate::shell_control::Action`] requests.
use super::popover::Origin;
use crate::{
    shell_control::{Action, ShellControl},
    taskbar::{TaskEntry, TaskWindow},
};
use bd_gui::{
    ActionAvailability, ButtonVariant, Icon, Role, action_button, card, col, color, icon_button,
    icon_view, keyboard_group, row, section_label,
};
use gpui::{Context, SharedString, WeakEntity, Window, WindowHandle, div, prelude::*, px};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    time::{Duration, Instant},
};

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

/// Every preview is actual window metadata. Application icons identify the
/// source; no desktop screenshot, fake thumbnail or synthetic window content.
fn app_icon(icon: Option<&PathBuf>, size: f32) -> impl IntoElement {
    div()
        .flex_none()
        .size(px(size))
        .flex()
        .items_center()
        .justify_center()
        .when_some(icon, |d, path| {
            d.child(gpui::img(path.clone()).size(px(size)))
        })
        .when(icon.is_none(), |d| {
            d.child(icon_view(Icon::Apps, size - 3., Role::Muted))
        })
}

fn window_caption(win: &TaskWindow, workspace: Option<usize>) -> String {
    let status = if win.active && win.placement.as_deref() == Some("fullscreen") && !win.minimized {
        "Active · Fullscreen"
    } else {
        win.status_label()
    };
    if let Some(ws) = win.workspace
        && workspace.is_some_and(|current| current != ws)
    {
        format!("{status} · Workspace {}", ws + 1)
    } else {
        status.into()
    }
}

fn window_identity(win: &TaskWindow, icon: Option<&PathBuf>, caption: String) -> impl IntoElement {
    row()
        .flex_1()
        .min_w(px(0.))
        .gap_2()
        .child(app_icon(icon, 25.))
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(px(13.))
                        .truncate()
                        .font_weight(if win.active {
                            gpui::FontWeight::SEMIBOLD
                        } else {
                            gpui::FontWeight::NORMAL
                        })
                        .child(SharedString::from(win.display_title())),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(color(if win.active {
                            Role::Accent
                        } else {
                            Role::Muted
                        }))
                        .truncate()
                        .child(caption),
                ),
        )
}

impl gpui::Render for TaskTooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let count = self.entry.windows.len();
        let mut root = col()
            .w(px(300.))
            .p_2()
            .gap_1()
            .rounded(px(12.))
            .border_1()
            .border_color(color(Role::Border))
            .bg(color(Role::Panel))
            .text_color(color(Role::Body));
        if count == 0 {
            return root.child(
                row()
                    .child(app_icon(self.icon.as_ref(), 25.))
                    .child(
                        div()
                            .min_w(px(0.))
                            .flex_1()
                            .truncate()
                            .child(SharedString::from(self.entry.label.clone())),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(color(Role::Muted))
                            .child("Pinned"),
                    ),
            );
        }
        if count > 1 {
            root = root.child(
                div()
                    .px_2()
                    .text_size(px(12.))
                    .text_color(color(Role::Muted))
                    .truncate()
                    .child(SharedString::from(self.entry.label.clone())),
            );
        }
        for win in self.entry.windows.iter().take(5) {
            root = root.child(
                div()
                    .p_2()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(
                        color(if win.active {
                            Role::Accent
                        } else {
                            Role::Border
                        })
                        .opacity(0.4),
                    )
                    .when(win.active, |d| d.bg(color(Role::Focus)))
                    .when(!win.active, |d| d.bg(color(Role::Raised)))
                    .child(window_identity(
                        win,
                        self.icon.as_ref(),
                        window_caption(win, None),
                    )),
            );
        }
        if count > 5 {
            root = root.child(
                div()
                    .px_2()
                    .text_size(px(11.))
                    .text_color(color(Role::Muted))
                    .child(format!("{} more · click to choose", count - 5)),
            );
        }
        root
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MenuMode {
    Context,
    Picker,
    Hover,
}

const PICKER_WIDTH: f32 = 352.;
fn picker_height(count: usize) -> f32 {
    // Compact for two windows, with bounded scroll for larger groups.
    48. + (count.clamp(1, 6) as f32) * 57.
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
    mode: MenuMode,
    focus: gpui::FocusHandle,
    pending_close: BTreeMap<String, Instant>,
    last_hover_contact: Instant,
}

impl TaskMenu {
    fn refresh_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.mode == MenuMode::Context {
            return false;
        }
        let Some(snapshot) = self
            .control
            .as_ref()
            .map(ShellControl::snapshot)
            .filter(|state| state.ok)
        else {
            return false;
        };
        if self.mode == MenuMode::Hover
            && let Some(on_preview) = snapshot.pointer_on_task_menu
        {
            // Surface-local hover can remain stale across Wayland layer
            // boundaries. Keep the preview when the actual pointer is in
            // either area, and expire after a short transit grace elsewhere.
            if on_preview || snapshot.pointer_on_panel {
                self.last_hover_contact = Instant::now();
            } else if self.last_hover_contact.elapsed() >= Duration::from_millis(450) {
                window.remove_window();
                return true;
            }
        }
        let previous = self.entry.windows.clone();
        let before_pending = self.pending_close.len();
        self.entry.windows.retain_mut(|win| {
            if let Some(state) = snapshot.windows.iter().find(|state| state.id == win.id) {
                win.active = state.active;
                win.minimized = state.minimized;
                win.workspace = Some(state.workspace);
                win.tiled = state.tiled;
                win.placement = state.placement.clone();
                win.geometry = state.committed_geometry.or(state.geometry);
                true
            } else {
                // A known window disappearing is confirmation, not an assumed
                // success. A newly observed foreign handle can precede control.
                win.workspace.is_none() && !self.pending_close.contains_key(&win.id)
            }
        });
        self.pending_close.retain(|id, age| {
            self.entry.windows.iter().any(|window| &window.id == id)
                && age.elapsed() < Duration::from_secs(3)
        });
        if self.entry.windows.is_empty() {
            window.remove_window();
            return true;
        } else if previous != self.entry.windows || before_pending != self.pending_close.len() {
            if previous.len() != self.entry.windows.len() {
                let width = window.viewport_size().width;
                window.resize(gpui::size(
                    width,
                    px(picker_height(self.entry.windows.len())),
                ));
            }
            cx.notify();
        }
        false
    }

    fn close_member(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.pending_close.contains_key(id) {
            return;
        }
        if let Some(control) = &self.control
            && control.send(Action::Close { id: id.into() })
        {
            self.pending_close.insert(id.into(), Instant::now());
            cx.notify();
        }
    }

    fn render_picker(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let snapshot = self
            .control
            .as_ref()
            .map(ShellControl::snapshot)
            .filter(|state| state.ok);
        let workspace = snapshot.as_ref().map(|state| state.workspace);
        let mut list = div()
            .id("grouped-windows")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(5.));
        for (index, win) in self.entry.windows.iter().enumerate() {
            let pending = self.pending_close.contains_key(&win.id);
            let ready = !pending
                && snapshot
                    .as_ref()
                    .is_some_and(|s| s.windows.iter().any(|state| state.id == win.id));
            let title = win.display_title();
            let focus_id = win.id.clone();
            let close_id = win.id.clone();
            let control = self.control.clone();
            let caption = if pending {
                "Closing…".into()
            } else {
                window_caption(win, workspace)
            };
            let focus = div()
                .id(("focus-group-member", index))
                .role(gpui::Role::Button)
                .aria_label(format!("Focus {title}"))
                .flex_1()
                .h_full()
                .min_w(px(0.))
                .px_2()
                .flex()
                .items_center()
                .rounded(px(8.))
                .child(window_identity(win, self.icon.as_ref(), caption))
                .when(ready, |d| {
                    d.tab_index(0)
                        .cursor_pointer()
                        .hover(|d| d.bg(color(Role::Hover)))
                        .focus_visible(|d| d.border_2().border_color(color(Role::Accent)))
                        .on_click(move |_, window, _| {
                            if control.as_ref().is_some_and(|c| {
                                c.send(Action::Activate {
                                    id: focus_id.clone(),
                                })
                            }) {
                                window.remove_window();
                            }
                        })
                });
            let close = div()
                .id(("close-group-member", index))
                .role(gpui::Role::Button)
                .aria_label(format!("Close {title}"))
                .flex_none()
                .size(px(30.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8.))
                .child(icon_view(
                    Icon::Close,
                    17.,
                    if ready { Role::Muted } else { Role::Disabled },
                ))
                .when(ready, |d| {
                    d.tab_index(0)
                        .cursor_pointer()
                        .hover(|d| d.bg(color(Role::Hover)))
                        .focus_visible(|d| d.border_2().border_color(color(Role::Accent)))
                        .on_click(
                            cx.listener(move |menu, _, _, cx| menu.close_member(&close_id, cx)),
                        )
                });
            list = list.child(
                row()
                    .id(("group-member", index))
                    .flex_none()
                    .h(px(52.))
                    .gap_1()
                    .pr_1()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(
                        color(if win.active {
                            Role::Accent
                        } else {
                            Role::Border
                        })
                        .opacity(0.5),
                    )
                    .bg(color(if win.active {
                        Role::Focus
                    } else {
                        Role::Raised
                    }))
                    .child(focus)
                    .child(close),
            );
        }
        let panel = self.panel.clone();
        let key = self.entry.key.clone();
        let body = keyboard_group(col())
            .id("window-picker")
            .track_focus(&self.focus)
            .when(self.mode == MenuMode::Hover, |d| {
                d.on_hover(move |inside: &bool, _, cx| {
                    let _ = panel.update(cx, |panel, cx| {
                        panel.task_menu.preview_hover(&key, *inside, cx)
                    });
                })
            })
            .size_full()
            .p_2()
            .gap_1()
            .text_color(color(Role::Body))
            .child(
                row()
                    .h(px(30.))
                    .px_1()
                    .gap_1()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(px(13.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(SharedString::from(self.entry.label.clone())),
                    )
                    .child(
                        icon_button("dismiss-group", Icon::Close, "Close picker", false)
                            .on_click(|_, w, _| w.remove_window()),
                    ),
            )
            .child(list);
        super::popover::reveal(body, Some(self.origin.bottom), true).into_any_element()
    }
}

impl gpui::Render for TaskMenu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.mode != MenuMode::Context {
            return self.render_picker(cx);
        }
        let count = self.entry.windows.len();
        let control_ready = self.control.as_ref().is_some_and(|c| c.snapshot().ok);
        let mut body = keyboard_group(col())
            .size_full()
            .p_3()
            .gap_2()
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
                        p.open_app_review(&desktop_id, origin, String::new(), cx);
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
        super::popover::reveal(content, Some(self.origin.bottom), true).into_any_element()
    }
}

/// One panel-owned slot, with distinct ordinary-click window picker and
/// right-click context actions. Async generations prevent stale popovers.
#[derive(Default)]
pub(super) struct TaskMenuSurface {
    handle: Option<WindowHandle<TaskMenu>>,
    opening: bool,
    active: Option<(String, MenuMode)>,
    generation: u64,
    hover_trigger: Option<String>,
    hover_inside: bool,
    hover_revision: u64,
}

impl TaskMenuSurface {
    pub(super) fn is_open(&self) -> bool {
        self.handle.is_some() || self.opening
    }

    pub(super) fn preview_is_open(&self) -> bool {
        self.active
            .as_ref()
            .is_some_and(|(_, mode)| *mode == MenuMode::Hover)
    }

    fn clear_hover(&mut self) {
        self.hover_trigger = None;
        self.hover_inside = false;
        self.hover_revision = self.hover_revision.wrapping_add(1);
    }

    pub(super) fn close(&mut self, cx: &mut Context<super::panel::Panel>) {
        self.clear_hover();
        self.close_surface(cx);
    }

    fn close_surface(&mut self, cx: &mut Context<super::panel::Panel>) {
        self.active = None;
        self.hover_inside = false;
        self.generation = self.generation.wrapping_add(1);
        self.opening = false;
        if let Some(handle) = self.handle.take() {
            let _ = handle.update(cx, |_, w, _| w.remove_window());
        }
    }

    pub(super) fn prune(&mut self, cx: &mut Context<super::panel::Panel>) {
        if let Some(handle) = self.handle
            && handle
                .update(cx, |menu, w, cx| menu.refresh_picker(w, cx))
                .unwrap_or(true)
        {
            self.handle = None;
            self.active = None;
            self.clear_hover();
        }
    }

    /// Deliberate short hover dwell. A passive preview must never steal
    /// application keyboard focus, stack over another menu, or open after
    /// the pointer has moved to a different dock entry.
    pub(super) fn hover_entry(
        &mut self,
        entry: TaskEntry,
        icon: Option<PathBuf>,
        control: Option<ShellControl>,
        origin: Origin,
        cx: &mut Context<super::panel::Panel>,
    ) {
        if self.hover_trigger.as_deref() == Some(entry.key.as_str()) {
            return;
        }
        self.hover_trigger = Some(entry.key.clone());
        self.hover_revision = self.hover_revision.wrapping_add(1);
        let revision = self.hover_revision;
        cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(350))
                .await;
            let _ = weak.update(cx, |panel, cx| {
                if panel.task_menu.hover_revision == revision
                    && panel.task_menu.hover_trigger.as_deref() == Some(entry.key.as_str())
                    && panel.group_preview_allowed()
                    && control.as_ref().is_some_and(|control| {
                        let snapshot = control.snapshot();
                        snapshot.ok && snapshot.pointer_on_panel
                    })
                {
                    panel.task_menu.open_mode(
                        entry,
                        icon,
                        control,
                        origin,
                        false,
                        false,
                        false,
                        MenuMode::Hover,
                        cx,
                    );
                }
            });
        })
        .detach();
    }

    pub(super) fn leave_hover(&mut self, key: &str, cx: &mut Context<super::panel::Panel>) {
        if self.hover_trigger.as_deref() != Some(key) {
            return;
        }
        self.hover_trigger = None;
        self.schedule_hover_close(cx);
    }

    fn preview_hover(&mut self, key: &str, inside: bool, cx: &mut Context<super::panel::Panel>) {
        if self
            .active
            .as_ref()
            .is_none_or(|(active, mode)| active != key || *mode != MenuMode::Hover)
        {
            return;
        }
        if self.hover_inside == inside {
            return;
        }
        self.hover_inside = inside;
        self.schedule_hover_close(cx);
    }

    fn schedule_hover_close(&mut self, cx: &mut Context<super::panel::Panel>) {
        self.hover_revision = self.hover_revision.wrapping_add(1);
        if !self.preview_is_open() || self.hover_inside || self.hover_trigger.is_some() {
            return;
        }
        let revision = self.hover_revision;
        cx.spawn(async move |weak, cx| {
            // Allow the pointer to travel across the small panel-to-preview gap.
            cx.background_executor()
                .timer(Duration::from_millis(350))
                .await;
            let _ = weak.update(cx, |panel, cx| {
                if panel.task_menu.hover_revision == revision
                    && panel.task_menu.preview_is_open()
                    && panel.task_menu.hover_trigger.is_none()
                    && !panel.task_menu.hover_inside
                {
                    let inside = panel.task_menu.handle.and_then(|handle| {
                        handle
                            .update(cx, |menu, _, _| {
                                menu.control
                                    .as_ref()
                                    .map(ShellControl::snapshot)
                                    .and_then(|state| state.pointer_on_task_menu)
                            })
                            .ok()
                            .flatten()
                    });
                    if inside != Some(true) {
                        panel.task_menu.close(cx);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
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
        self.open_mode(
            entry,
            icon,
            control,
            origin,
            can_move_earlier,
            can_move_later,
            can_pin,
            MenuMode::Context,
            cx,
        );
    }

    pub(super) fn open_group(
        &mut self,
        entry: TaskEntry,
        icon: Option<PathBuf>,
        control: Option<ShellControl>,
        origin: Origin,
        cx: &mut Context<super::panel::Panel>,
    ) {
        if entry.windows.len() > 1 {
            self.open_mode(
                entry,
                icon,
                control,
                origin,
                false,
                false,
                false,
                MenuMode::Picker,
                cx,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn open_mode(
        &mut self,
        entry: TaskEntry,
        icon: Option<PathBuf>,
        control: Option<ShellControl>,
        origin: Origin,
        can_move_earlier: bool,
        can_move_later: bool,
        can_pin: bool,
        mode: MenuMode,
        cx: &mut Context<super::panel::Panel>,
    ) {
        self.prune(cx);
        let identity = (entry.key.clone(), mode);
        let same = self.active.as_ref() == Some(&identity) && self.is_open();
        if same && mode == MenuMode::Hover {
            return;
        }
        if mode != MenuMode::Hover {
            self.clear_hover();
        }
        self.close_surface(cx);
        if same {
            return;
        }
        let (width, height) = match mode {
            MenuMode::Context => (
                370.,
                (205. + (entry.windows.len().min(4) as f32) * 112.).min(540.),
            ),
            MenuMode::Picker | MenuMode::Hover => {
                (PICKER_WIDTH, picker_height(entry.windows.len()))
            }
        };
        let mut options = origin.options("org.babydragon.task-menu", width, height);
        if let gpui::WindowKind::LayerShell(layer) = &mut options.kind {
            layer.keyboard_interactivity = match mode {
                MenuMode::Picker => gpui::layer_shell::KeyboardInteractivity::Exclusive,
                MenuMode::Hover => gpui::layer_shell::KeyboardInteractivity::None,
                MenuMode::Context => layer.keyboard_interactivity,
            };
        }
        let panel = cx.entity().downgrade();
        self.active = Some(identity);
        self.opening = true;
        let generation = self.generation;
        let opening = cx.open_window(options, move |window, cx| {
            cx.new(|cx| {
                let focus = cx.focus_handle();
                if mode == MenuMode::Picker {
                    window.focus(&focus, cx);
                }
                TaskMenu {
                    panel,
                    entry,
                    icon,
                    control,
                    origin,
                    can_move_earlier,
                    can_move_later,
                    can_pin,
                    mode,
                    focus,
                    pending_close: Default::default(),
                    last_hover_contact: Instant::now(),
                }
            })
        });
        cx.spawn(async move |weak, cx| {
            let result = opening.await;
            let _ = weak.update(cx, |panel, cx| {
                if panel.task_menu.generation != generation {
                    if let Ok(handle) = result {
                        let _ = handle.update(cx, |_, w, _| w.remove_window());
                    }
                    return;
                }
                panel.task_menu.opening = false;
                if let Ok(handle) = result {
                    panel.task_menu.handle = Some(handle);
                } else {
                    panel.task_menu.active = None;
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
    fn picker_has_compact_bounded_height() {
        assert_eq!(picker_height(2), 162.);
        assert_eq!(picker_height(1), 105.);
        assert_eq!(picker_height(100), picker_height(6));
    }
}
