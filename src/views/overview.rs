//! Interactive workspace overview, backed only by compositor metadata/geometry.
use super::{
    overview_model::{Intent, Projection, Workspace, clipped},
    panel::Panel,
    popover::Origin,
};
use crate::{
    live_tasks::TaskSnapshot,
    shell_control::{ControlSnapshot, ShellControl},
};
use bd_gui::ui::{Context, FocusHandle, Window, WindowHandle, div, prelude::*, px};
use bd_gui::{
    ActionAvailability, ButtonVariant, DesktopRole, DesktopSurface, LogicalSize, Role,
    action_button, card, col, color, keyboard_group, row,
};
use std::time::{Duration, Instant};

struct View {
    projection: Projection,
    panel_origin: Option<bool>,
    control: ShellControl,
    focus: FocusHandle,
    selected: Option<String>,
    pending: Option<(Intent, Instant)>,
    notice: String,
}
impl View {
    fn new(
        projection: Projection,
        control: ShellControl,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self {
            projection,
            panel_origin: None,
            control,
            focus,
            selected: None,
            pending: None,
            notice: String::new(),
        }
    }
    fn submit(&mut self, intent: Intent, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending.is_some() {
            return;
        }
        let snapshot = self.control.snapshot();
        let Some(action) = intent.action(&snapshot) else {
            self.notice = "Workspace or window changed. Review the updated state.".into();
            cx.notify();
            return;
        };
        if intent.closes() && intent.observed(&snapshot) {
            window.remove_window();
            return;
        }
        if self.control.send(action) {
            // Busy controls may lose their native tab stop during the pending
            // render (or become disabled after a move). Retain Escape on the
            // overview root instead of leaving GPUI without a focus anchor.
            window.focus(&self.focus, cx);
            self.pending = Some((intent, Instant::now() + Duration::from_secs(3)));
            self.notice = "Waiting for compositor…".into();
        } else {
            self.notice = "Control busy; try again.".into();
        }
        cx.notify();
    }
    fn refresh(
        &mut self,
        snapshot: &ControlSnapshot,
        tasks: &TaskSnapshot,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(projection) = Projection::new(snapshot, tasks) else {
            w.remove_window();
            return;
        };
        let changed = self.projection != projection;
        self.projection = projection;
        if self
            .selected
            .as_ref()
            .is_some_and(|id| self.projection.entry(id).is_none())
        {
            self.selected = None;
        }
        if let Some((intent, deadline)) = &self.pending {
            if intent.observed(snapshot) {
                if intent.closes() {
                    w.remove_window();
                    return;
                }
                self.notice = "Updated by compositor.".into();
                self.pending = None;
            } else if Instant::now() >= *deadline {
                self.notice = "Change not confirmed; showing current state.".into();
                self.pending = None;
            }
            cx.notify();
        } else if changed {
            cx.notify();
        }
    }
    fn workspace_card(
        &self,
        workspace: &Workspace,
        map_width: f32,
        map_height: f32,
        cx: &mut Context<Self>,
    ) -> bd_gui::ui::Stateful<bd_gui::ui::Div> {
        let index = workspace.index;
        let active = workspace.active;
        let available = if self.pending.is_some() {
            ActionAvailability::Busy
        } else {
            ActionAvailability::Ready
        };
        let count = workspace.windows.len();
        let mut tile = card()
            .id(("overview-workspace", index))
            .role(bd_gui::ui::A11yRole::Group)
            .aria_label(format!("Workspace {}", index + 1))
            .flex_1()
            .min_w(px(0.))
            .min_h(px(0.))
            .p_2()
            .gap_1()
            .flex()
            .flex_col()
            .border_1()
            .border_color(color(if active { Role::Accent } else { Role::Border }))
            .child(
                row()
                    .justify_between()
                    .child(div().flex_1().text_size(px(16.)).child(format!(
                        "Workspace {}{}",
                        index + 1,
                        if active { " · Active" } else { "" }
                    )))
                    .child(
                        div()
                            .text_color(color(Role::Muted))
                            .text_size(px(12.))
                            .child(format!(
                                "{count} window{}",
                                if count == 1 { "" } else { "s" }
                            )),
                    ),
            )
            .child(
                row()
                    .justify_between()
                    .child(action_button(
                        "switch-space",
                        format!("{} {}", if active { "Return" } else { "Switch" }, index + 1),
                        if active {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Secondary
                        },
                        available,
                        cx.listener(move |this, _, w, cx| {
                            this.submit(Intent::Switch(index), w, cx)
                        }),
                    ))
                    .when_some(workspace.tiling, |d, tiling| {
                        d.child(
                            action_button(
                                "tile-space",
                                if tiling { "Tiling on" } else { "Tiling off" },
                                if tiling {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Secondary
                                },
                                available,
                                cx.listener(move |this, _, w, cx| {
                                    this.submit(
                                        Intent::Tiling {
                                            workspace: index,
                                            from: tiling,
                                        },
                                        w,
                                        cx,
                                    )
                                }),
                            )
                            .aria_description(if tiling {
                                "Disable tiling and restore floating positions"
                            } else {
                                "Enable automatic tiling in this workspace"
                            }),
                        )
                    }),
            )
            .child(self.schematic(workspace, map_width, map_height));
        if workspace.windows.is_empty() {
            tile = tile.child(
                div()
                    .text_color(color(Role::Muted))
                    .text_size(px(13.))
                    .child("Empty workspace"),
            );
        } else {
            tile = tile.child(
                div()
                    .id(("workspace-windows", index))
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(workspace.windows.iter().enumerate().map(|(n, entry)| {
                        let id = entry.state.id.clone();
                        let selected = self.selected.as_deref() == Some(id.as_str());
                        let status = if entry.state.minimized {
                            "Minimized"
                        } else if entry.state.tiled {
                            "Tiled"
                        } else {
                            match entry.state.placement.as_deref() {
                                Some("floating") => "Floating",
                                Some("maximized") => "Maximized",
                                Some("fullscreen") => "Fullscreen",
                                Some("left") => "Snapped left",
                                Some("right") => "Snapped right",
                                _ => "Window",
                            }
                        };
                        let title: String = entry.title.chars().take(32).collect();
                        div().id(("overview-window", n)).child(
                            action_button(
                                "select-window",
                                format!("{title} · {status}"),
                                if selected {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Secondary
                                },
                                ActionAvailability::Ready,
                                cx.listener(move |this, _, _, cx| {
                                    this.selected = Some(id.clone());
                                    this.notice.clear();
                                    cx.notify();
                                }),
                            )
                            .aria_description(if selected {
                                "Selected window"
                            } else {
                                "Select this window to focus or move"
                            }),
                        )
                    })),
            );
        }
        tile
    }
    fn schematic(&self, workspace: &Workspace, width: f32, height: f32) -> bd_gui::ui::Div {
        let Some(output) = self.projection.output else {
            return div()
                .h(px(height))
                .flex_none()
                .bg(color(Role::Panel))
                .rounded_md()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .text_color(color(Role::Muted))
                        .text_size(px(12.))
                        .child("Window geometry unavailable"),
                );
        };
        let scale = (width / output.0 as f32).min(height / output.1 as f32);
        let (w, h) = (output.0 as f32 * scale, output.1 as f32 * scale);
        div()
            .h(px(height))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .relative()
                    .w(px(w))
                    .h(px(h))
                    .overflow_hidden()
                    .rounded_sm()
                    .border_1()
                    .border_color(color(Role::Border))
                    .bg(color(Role::Panel))
                    .children(
                        workspace
                            .windows
                            .iter()
                            .filter(|window| !window.state.minimized)
                            .filter_map(|entry| {
                                let geometry = if workspace.active {
                                    entry.state.committed_geometry.or(entry.state.geometry)
                                } else {
                                    entry.state.geometry
                                };
                                let [x, y, ww, hh] = clipped(geometry?, output)?;
                                let active = entry.state.active;
                                let selected =
                                    self.selected.as_deref() == Some(entry.state.id.as_str());
                                Some(
                                    div()
                                        .absolute()
                                        .left(px(x * w))
                                        .top(px(y * h))
                                        .w(px(ww * w))
                                        .h(px(hh * h))
                                        .overflow_hidden()
                                        .border_1()
                                        .border_color(color(if active || selected {
                                            Role::Accent
                                        } else {
                                            Role::Muted
                                        }))
                                        .bg(color(if active || selected {
                                            Role::Raised
                                        } else {
                                            Role::Panel
                                        }))
                                        .child(
                                            div()
                                                .px_1()
                                                .text_size(px(10.))
                                                .text_color(color(Role::Body))
                                                .child(entry.title.clone()),
                                        ),
                                )
                            }),
                    ),
            )
    }
}
impl bd_gui::ui::Render for View {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let size = window.viewport_size();
        let map_width = (f32::from(size.width) / 2. - 36.).max(80.);
        let map_height = (f32::from(size.height) * 0.19).clamp(35., 138.);
        let selected = self
            .selected
            .as_ref()
            .and_then(|id| self.projection.entry(id));
        let available = if self.pending.is_some() {
            ActionAvailability::Busy
        } else {
            ActionAvailability::Ready
        };
        let mut footer = row().flex_none().min_h(px(36.)).gap_2().child(
            div()
                .flex_1()
                .overflow_hidden()
                .text_color(color(Role::Muted))
                .child(if self.notice.is_empty() {
                    selected.map_or_else(
                        || "Select a window to focus or move.".into(),
                        |entry| format!("Selected: {}", entry.title),
                    )
                } else {
                    self.notice.clone()
                }),
        );
        if let Some(entry) = selected {
            let id = entry.state.id.clone();
            let workspace = entry.state.workspace;
            let focus_id = id.clone();
            footer = footer
                .child(
                    div()
                        .text_color(color(Role::Body))
                        .text_size(px(13.))
                        .child(format!("Workspace {}", workspace + 1)),
                )
                .child(action_button(
                    "focus-window",
                    "Focus",
                    ButtonVariant::Primary,
                    available,
                    cx.listener(move |this, _, w, cx| {
                        this.submit(
                            Intent::Focus {
                                id: focus_id.clone(),
                                workspace,
                            },
                            w,
                            cx,
                        )
                    }),
                ))
                .when(self.projection.workspaces[0].tiling.is_some(), |footer| {
                    footer.child("Move to").children((0..4).map(|to| {
                        let id = id.clone();
                        div().id(("move-to", to)).child(action_button(
                            "move",
                            format!("{}", to + 1),
                            ButtonVariant::Secondary,
                            if workspace == to {
                                ActionAvailability::Disabled
                            } else {
                                available
                            },
                            cx.listener(move |this, _, w, cx| {
                                this.submit(
                                    Intent::Move {
                                        id: id.clone(),
                                        from: workspace,
                                        to,
                                    },
                                    w,
                                    cx,
                                )
                            }),
                        ))
                    }))
                });
        }
        let content = keyboard_group(col())
            .size_full()
            .p_3()
            .gap_2()
            .when(self.panel_origin.is_none(), |d| d.bg(bd_gui::canvas_bg()))
            .text_color(color(Role::Body))
            .id("workspace-overview-root")
            .role(bd_gui::ui::A11yRole::Dialog)
            .aria_label("Workspace overview")
            .track_focus(&self.focus)
            .on_key_down(|event, w, cx| {
                if event.keystroke.key == "escape" && !event.is_held && !w.default_prevented() {
                    w.prevent_default();
                    cx.stop_propagation();
                    w.remove_window();
                }
            })
            .child(
                row()
                    .justify_between()
                    .child(
                        col()
                            .gap_1()
                            .child(div().text_size(px(22.)).child("Workspace overview"))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(color(Role::Muted))
                                    .child("Choose a workspace or window"),
                            ),
                    )
                    .child(action_button(
                        "close-overview",
                        "Close · Esc",
                        ButtonVariant::Secondary,
                        ActionAvailability::Ready,
                        |_, w, _| w.remove_window(),
                    )),
            )
            .child(
                row()
                    .flex_1()
                    .min_h(px(0.))
                    .items_stretch()
                    .gap_2()
                    .children(
                        self.projection.workspaces[..2]
                            .iter()
                            .map(|space| self.workspace_card(space, map_width, map_height, cx)),
                    ),
            )
            .child(
                row()
                    .flex_1()
                    .min_h(px(0.))
                    .items_stretch()
                    .gap_2()
                    .children(
                        self.projection.workspaces[2..]
                            .iter()
                            .map(|space| self.workspace_card(space, map_width, map_height, cx)),
                    ),
            )
            .child(footer);
        super::popover::reveal(content, self.panel_origin, false)
    }
}

#[derive(Default)]
pub(super) struct Surface {
    opening: bool,
    wanted: bool,
    window: Option<WindowHandle<View>>,
}
impl Surface {
    pub(super) fn is_open(&self) -> bool {
        self.window.is_some() || self.opening
    }
    pub fn toggle(
        &mut self,
        control: Option<&ShellControl>,
        tasks: &TaskSnapshot,
        origin: Option<Origin>,
        cx: &mut Context<Panel>,
    ) {
        if let Some(handle) = self.window.take() {
            if handle.update(cx, |_, w, _| w.remove_window()).is_ok() {
                self.wanted = false;
                return;
            }
            self.wanted = false;
        }
        if self.opening {
            self.wanted = !self.wanted;
            return;
        }
        let Some(control) = control else { return };
        let Some(projection) = Projection::new(&control.snapshot(), tasks) else {
            return;
        };
        let Some(options) = options_at(projection.output, origin) else {
            return;
        };
        let control = control.clone();
        self.opening = true;
        self.wanted = true;
        let opening = cx.open_window(options, move |w, cx| {
            cx.new(|cx| {
                let mut view = View::new(projection, control, w, cx);
                view.panel_origin = origin.map(|o| o.bottom);
                view
            })
        });
        cx.spawn(async move |weak, cx| {
            let result = opening.await;
            let _ = weak.update(cx, |panel, cx| {
                panel.overview.opening = false;
                if let Ok(handle) = result {
                    if panel.overview.wanted {
                        panel.overview.window = Some(handle)
                    } else {
                        let _ = handle.update(cx, |_, w, _| w.remove_window());
                    }
                } else {
                    panel.overview.wanted = false;
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub fn refresh(
        &mut self,
        snapshot: Option<&ControlSnapshot>,
        tasks: &TaskSnapshot,
        cx: &mut Context<Panel>,
    ) {
        let valid = snapshot.filter(|s| s.ok && s.workspace < 4);
        if valid.is_none() {
            self.wanted = false;
        }
        if let Some(handle) = self.window.take() {
            if let Some(snapshot) = valid {
                if handle
                    .update(cx, |view, w, cx| view.refresh(snapshot, tasks, w, cx))
                    .is_ok()
                {
                    self.window = Some(handle);
                    return;
                }
            } else {
                let _ = handle.update(cx, |_, w, _| w.remove_window());
            }
            self.wanted = false;
        }
    }
}
fn options_at(
    output: Option<(i32, i32)>,
    origin: Option<Origin>,
) -> Option<bd_gui::ui::WindowOptions> {
    let (w, h) = output.unwrap_or((1000, 700));
    let width = (w - 24).clamp(360, 1100) as f32;
    let height = (h - 24).clamp(360, 720) as f32;
    if let Some(origin) = origin {
        Some(origin.options_with_keyboard(
            "org.babydragon.overview",
            width,
            height,
            bd_gui::LayerKeyboard::Exclusive,
        ))
    } else {
        DesktopSurface::try_new(
            "org.babydragon.overview",
            DesktopRole::Launcher(LogicalSize::try_new(width, height).ok()?),
        )
        .ok()?
        .with_keyboard(bd_gui::LayerKeyboard::Exclusive)
        .options(None)
        .ok()
    }
}

#[test]
fn overview_is_overlay_nonreserving_and_keyboard_scope() {
    use bd_gui::ui::{WindowKind, layer_shell::KeyboardInteractivity};
    let options = options_at(Some((1280, 800)), None).unwrap();
    let WindowKind::LayerShell(layer) = options.kind else {
        panic!("not layer shell")
    };
    assert_eq!(layer.layer, bd_gui::ui::layer_shell::Layer::Overlay);
    assert_eq!(layer.exclusive_zone, Some(px(0.)));
    assert_eq!(
        layer.keyboard_interactivity,
        KeyboardInteractivity::Exclusive
    );
}
