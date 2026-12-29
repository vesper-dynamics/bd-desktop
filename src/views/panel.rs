//! Named desktop surfaces and explicit shell controls. No session or display settings are changed.
use super::{LauncherView, popover::Origin};
use crate::catalog::{Application, Catalog, IconResolver, LaunchSpec, xdg_roots};
use crate::panel_layout::{
    Applet, Layout, Placement, Presentation,
    store::{Review, Store},
};
use bd_gui::{
    ActionAvailability, AppWindowSpec, ButtonVariant, DesktopRole, DesktopSurface, Edge, Role,
    action_button, color, keyboard_group, row,
};
use gpui::{App, Context, Window, WindowHandle, div, prelude::*, px};
use std::{rc::Rc, time::Duration};

pub(super) struct Panel {
    catalog: Rc<Catalog>,
    activity_book: Option<crate::activity_book::Recorder>,
    layout: Layout,
    defaults: Layout,
    layout_store: Option<Store>,
    layout_review: Review,
    panel_window: Option<WindowHandle<Panel>>,
    surface_layout: (Placement, Presentation),
    replacing: bool,
    pin_theme: String,
    pin_ids: Vec<String>,
    pin_checked: Option<std::time::Instant>,
    pin_icons: std::collections::BTreeMap<String, std::path::PathBuf>,
    launcher: Option<WindowHandle<LauncherView>>,
    opening: bool,
    tasks: Option<crate::live_tasks::LiveTasks>,
    single_enter: bool,
    control: Option<crate::shell_control::ShellControl>,
    notifications: Option<crate::notifications::Handle>,
    pub(super) notification_surfaces: super::notifications::Surfaces,
    pub(super) calendar: super::calendar::CalendarSurface,
    services: Option<crate::services::status::Handle>,
    media: Option<crate::services::media::Handle>,
    pub(super) status_surface: super::status::StatusSurface,
    tray: Option<crate::services::tray::Handle>,
    pub(super) tray_surface: super::tray::TraySurface,
    pub(super) osd: super::osd::Surface,
    pub(super) overview: super::overview::Surface,
}
fn visible_workspaces(count: usize, state: &crate::shell_control::ControlSnapshot) -> Vec<usize> {
    let mut slots: Vec<_> = (0..count.clamp(1, 4)).collect();
    slots.extend(
        std::iter::once(state.workspace)
            .chain(state.windows.iter().map(|w| w.workspace))
            .filter(|i| *i < 4),
    );
    slots.sort_unstable();
    slots.dedup();
    if slots.len() == 1 {
        slots.clear();
    }
    slots
}
#[cfg(test)]
mod workspace_tests {
    use super::*;
    #[test]
    fn show_only_enabled_or_in_use_slots() {
        let mut state = crate::shell_control::ControlSnapshot::default();
        assert!(visible_workspaces(1, &state).is_empty());
        assert_eq!(visible_workspaces(3, &state), vec![0, 1, 2]);
        state.workspace = 3;
        assert_eq!(visible_workspaces(1, &state), vec![0, 3]);
    }
}
impl Panel {
    pub(super) fn menu_origin(
        &self,
        event: &gpui::ClickEvent,
        window: &Window,
        cx: &App,
    ) -> Origin {
        let output = self
            .control
            .as_ref()
            .map(|control| control.snapshot())
            .filter(|s| s.ok)
            .map(|s| (s.output_width, s.output_height));
        Origin::from_panel(
            self.layout.edge.bottom(),
            self.layout.reserve,
            output,
            event,
            window,
            cx,
        )
    }
    fn refresh_pin_icons(&mut self) {
        let now = std::time::Instant::now();
        let changed = self.pin_ids != self.layout.pins;
        if !changed
            && self
                .pin_checked
                .is_some_and(|last| now.duration_since(last) < Duration::from_secs(1))
        {
            return;
        }
        self.pin_checked = Some(now);
        let theme = IconResolver::selected_theme();
        if theme != self.pin_theme || changed {
            self.pin_ids = self.layout.pins.clone();
            self.pin_theme = theme;
            let resolver = IconResolver::for_theme(&self.pin_theme);
            self.pin_icons = self
                .layout
                .pins
                .iter()
                .filter_map(|id| {
                    let app = self.catalog.applications.iter().find(|a| &a.id == id)?;
                    resolver
                        .lookup(app.icon.as_deref()?)
                        .map(|path| (id.clone(), path))
                })
                .collect();
        }
    }
    fn open_pin(&mut self, id: &str, origin: Origin, cx: &mut Context<Self>) {
        if self.opening || !self.layout.pins.iter().any(|pin| pin == id) {
            return;
        }
        let Some(app) = self
            .catalog
            .applications
            .iter()
            .find(|a| a.id == id && a.launch.is_ok())
            .cloned()
        else {
            return;
        };
        if let Some(existing) = self.launcher.take() {
            let _ = existing.update(cx, |_, w, _| w.remove_window());
        }
        let options = origin.options("org.babydragon.launcher", 540., 460.);
        self.opening = true;
        let opening = cx.open_window(options, move |w, cx| {
            cx.new(|cx| LauncherView::new_pinned(app, w, cx).with_panel_origin(origin.bottom))
        });
        cx.spawn(async move |weak, cx| {
            let result = opening.await;
            let _ = weak.update(cx, |panel, cx| {
                panel.opening = false;
                match result {
                    Ok(handle) => panel.launcher = Some(handle),
                    Err(e) => eprintln!("Pin review unavailable: {e}"),
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn refresh_layout(&mut self, cx: &mut Context<Self>) {
        if self.replacing {
            return;
        }
        let Some(store) = self.layout_store.as_ref() else {
            return;
        };
        let loaded = store.load(self.defaults.clone());
        if loaded.review == self.layout_review {
            return;
        }
        self.layout_review = loaded.review;
        if !loaded.notice.is_empty() {
            return;
        }
        let _ = self.apply_layout(loaded.layout, cx);
    }
    fn apply_layout(&mut self, draft: Layout, cx: &mut Context<Self>) -> Result<(), String> {
        let options = panel_options(&draft, false, cx).ok_or("Invalid panel geometry")?;
        let reanchor =
            (draft.edge, draft.presentation) != self.surface_layout || self.panel_window.is_none();
        self.layout = draft;
        self.refresh_pin_icons();
        if !reanchor {
            if let Some(handle) = self.panel_window {
                let reserve = self.layout.reserve;
                let any: gpui::AnyWindowHandle = handle.into();
                let _ = any.update(cx, |_, w, _| {
                    w.set_exclusive_zone(px(if reserve { 44. } else { 0. }))
                });
            }
            cx.notify();
            return Ok(());
        }
        // Keep the old layer and services alive until the replacement exists.
        // The replacement begins non-reserving, so there is no double work-area deduction.
        self.replacing = true;
        let entity = cx.entity();
        let opening = cx.open_window(options, move |_, _| entity);
        cx.spawn(async move |weak, cx| {
            let result = opening.await;
            let _ = weak.update(cx, |panel, cx| {
                panel.replacing = false;
                match result {
                    Ok(handle) => {
                        if let Some(old) = panel.panel_window.take() {
                            let any: gpui::AnyWindowHandle = old.into();
                            let _ = any.update(cx, |_, w, _| {
                                w.set_exclusive_zone(px(0.));
                                w.remove_window();
                            });
                        }
                        let any: gpui::AnyWindowHandle = handle.into();
                        let reserve = panel.layout.reserve;
                        let _ = any.update(cx, |_, w, _| {
                            w.set_exclusive_zone(px(if reserve { 44. } else { 0. }))
                        });
                        panel.panel_window = Some(handle);
                        panel.surface_layout = (panel.layout.edge, panel.layout.presentation);
                        panel
                            .notification_surfaces
                            .set_edge(panel.layout.edge.bottom(), cx);
                        panel.osd.set_edge(panel.layout.edge.bottom(), cx);
                    }
                    Err(error) => eprintln!("Could not move saved taskbar: {error}"),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
        Ok(())
    }
    fn open_launcher(&mut self, origin: Origin, cx: &mut Context<Self>) {
        if self.opening {
            return;
        }
        if let Some(existing) = self.launcher.take()
            && existing
                .update(cx, |_, window, _| window.remove_window())
                .is_ok()
        {
            return;
        }
        let catalog = (*self.catalog).clone();
        let single_enter = self.single_enter;
        let options = origin.options("org.babydragon.launcher", 540., 460.);
        self.opening = true;
        let opening = cx.open_window(options, move |window, cx| {
            window.set_window_title("Baby Dragon launcher");
            cx.new(|cx| {
                LauncherView::new_with_mode(catalog, true, single_enter, window, cx)
                    .with_panel_origin(origin.bottom)
            })
        });
        cx.spawn(async move |weak, cx| {
            let result = opening.await;
            let _ = weak.update(cx, |panel: &mut Panel, cx| {
                panel.opening = false;
                match result {
                    Ok(handle) => panel.launcher = Some(handle),
                    Err(e) => eprintln!("Launcher unavailable: {e}"),
                };
                cx.notify();
            });
        })
        .detach();
    }
    fn toggle_overview(&mut self, origin: Option<Origin>, cx: &mut Context<Self>) {
        let tasks = self
            .tasks
            .as_ref()
            .map(|t| t.snapshot())
            .unwrap_or_default();
        self.overview
            .toggle(self.control.as_ref(), &tasks, origin, cx);
    }
    fn task_strip(&self, cx: &mut Context<Self>) -> impl IntoElement {
        use crate::shell_control::Action;
        let Some(tasks) = &self.tasks else {
            return div().flex_1().overflow_hidden();
        };
        let snapshot = tasks.snapshot();
        if !snapshot.status.is_empty() {
            return div().flex_1().overflow_hidden();
        }
        let control = self.control.as_ref().map(|client| client.snapshot());
        let available = control.as_ref().filter(|state| state.ok);
        let mut strip = row().flex_1().overflow_hidden().gap_1();
        if let Some(state) = available {
            let visible = visible_workspaces(self.layout.workspaces, state);
            for index in visible {
                strip = strip.child(div().id(("workspace", index)).child(action_button(
                    "switch",
                    format!("{}", index + 1),
                    if state.workspace == index {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Secondary
                    },
                    ActionAvailability::Ready,
                    cx.listener(move |panel, _, _, cx| {
                        if let Some(control) = &panel.control
                            && !control.send(Action::Workspace { index })
                        {
                            eprintln!("Control busy");
                        }
                        cx.notify();
                    }),
                )));
            }
        }
        let count = snapshot.tasks.len();
        let shown = count.min(5);
        for (index, task) in snapshot.tasks.into_iter().take(shown).enumerate() {
            let state = available.and_then(|snapshot| {
                snapshot
                    .windows
                    .iter()
                    .find(|window| window.id == task.identifier)
            });
            let title: String = if task.title.is_empty() {
                task.app_id
            } else {
                task.title
            }
            .chars()
            .take(24)
            .collect();
            let active = state.is_some_and(|state| state.active);
            let id = task.identifier;
            strip = strip.child(div().id(("task", index)).child(action_button(
                "window",
                title,
                if active {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Secondary
                },
                if state.is_some() {
                    ActionAvailability::Ready
                } else {
                    ActionAvailability::Disabled
                },
                cx.listener(move |panel, _, _, cx| {
                    if let Some(control) = &panel.control
                        && !control.send(if active {
                            Action::Minimize { id: id.clone() }
                        } else {
                            Action::Activate { id: id.clone() }
                        })
                    {
                        eprintln!("Control busy");
                    }
                    cx.notify();
                }),
            )));
        }
        if count > shown {
            strip = strip.child(format!("+{}", count - shown));
        }
        if snapshot.limited {
            strip = strip.child("…");
        }
        div().flex_1().overflow_hidden().child(strip)
    }
}
impl Panel {
    fn render_applet(&self, applet: Applet, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        use gpui::IntoElement;
        Some(match applet {
            Applet::Applications => action_button(
                "launcher",
                "Apps",
                ButtonVariant::Primary,
                if self.opening {
                    ActionAvailability::Busy
                } else {
                    ActionAvailability::Ready
                },
                cx.listener(|panel, e, w, cx| {
                    let origin = panel.menu_origin(e, w, cx);
                    panel.open_launcher(origin, cx)
                }),
            )
            .into_any_element(),
            Applet::Tasks => self.task_strip(cx).into_any_element(),
            Applet::Pins if !self.layout.pins.is_empty() => row()
                .gap_1()
                .children(self.layout.pins.iter().enumerate().map(|(index, id)| {
                    let app = self.catalog.applications.iter().find(|a| a.id == *id);
                    let label = app.map(|a| a.name.clone()).unwrap_or_else(|| id.clone());
                    let short = label.chars().take(14).collect::<String>();
                    let enabled = app.is_some_and(|a| a.launch.is_ok());
                    let id = id.clone();
                    div()
                        .id(("pin-launch", index))
                        .role(gpui::Role::Button)
                        .aria_label(format!("Review launch {label}"))
                        .flex_none()
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .border_1()
                        .border_color(color(Role::Border))
                        .flex()
                        .gap_1()
                        .items_center()
                        .when_some(self.pin_icons.get(&id), |d, path| {
                            d.child(gpui::img(path.clone()).size(px(22.)))
                        })
                        .when(
                            self.layout.presentation != Presentation::Dock
                                || !self.pin_icons.contains_key(&id),
                            |d| d.child(short),
                        )
                        .tooltip(move |_, cx| cx.new(|_| PinHint(label.clone())).into())
                        .when(enabled, |d| {
                            d.tab_index(0)
                                .cursor_pointer()
                                .hover(|d| d.bg(color(Role::Hover)))
                                .focus_visible(|d| d.border_color(color(Role::Accent)))
                                .on_click(cx.listener(move |p, e, w, cx| {
                                    let origin = p.menu_origin(e, w, cx);
                                    p.open_pin(&id, origin, cx)
                                }))
                        })
                        .when(!enabled, |d| {
                            d.text_color(color(Role::Disabled))
                                .a11y_synthetic_children(|builder| {
                                    builder.parent_node().set_disabled()
                                })
                        })
                }))
                .into_any_element(),
            Applet::Media => {
                let service = self.media.as_ref()?;
                service.snapshot().player.as_ref()?;
                super::media::strip(service).into_any_element()
            }
            Applet::Notifications => {
                let service = self.notifications.clone()?;
                let snapshot = service.snapshot();
                row()
                    .gap_1()
                    .child(
                        bd_gui::icon_button(
                            "notifications",
                            bd_gui::Icon::Bell,
                            "Notifications",
                            !snapshot.active.is_empty(),
                        )
                        .on_click(cx.listener(move |p, e, w, cx| {
                            let origin = p.menu_origin(e, w, cx);
                            p.notification_surfaces.open_history(&service, origin, cx)
                        })),
                    )
                    .when(!snapshot.active.is_empty(), |d| {
                        d.child(snapshot.active.len().to_string())
                    })
                    .into_any_element()
            }
            Applet::Status => {
                let service = self.services.clone()?;
                let snapshot = service.snapshot();
                if snapshot.audio.is_none()
                    && snapshot.network.is_none()
                    && snapshot.battery.is_none()
                {
                    return None;
                }
                let network_problem = snapshot
                    .network
                    .is_some_and(|n| n != "Internet connected" && n != "Connected");
                let muted = snapshot.audio.is_some_and(|a| a.muted);
                let mut status = row().gap_1().child(
                    bd_gui::icon_button(
                        "system-status",
                        if muted {
                            bd_gui::Icon::SpeakerMuted
                        } else if snapshot.audio.is_some() {
                            bd_gui::Icon::Speaker
                        } else {
                            bd_gui::Icon::Network
                        },
                        "Sound, network & power",
                        network_problem,
                    )
                    .on_click(cx.listener(move |p, e, w, cx| {
                        let origin = p.menu_origin(e, w, cx);
                        p.status_surface.open(&service, origin, cx)
                    })),
                );
                if network_problem && snapshot.audio.is_some() {
                    let network = snapshot.network.unwrap_or("Network unavailable");
                    let service = self.services.clone()?;
                    status = status.child(
                        bd_gui::icon_button("network-status", bd_gui::Icon::Network, network, true)
                            .on_click(cx.listener(move |p, e, w, cx| {
                                let origin = p.menu_origin(e, w, cx);
                                p.status_surface.open(&service, origin, cx)
                            })),
                    );
                }
                if let Some(battery) = snapshot.battery {
                    status = status.child(format!("{battery}%"));
                }
                status.into_any_element()
            }
            Applet::Tray => {
                let tray = self.tray.as_ref()?;
                if tray.snapshot().entries.is_empty() {
                    return None;
                }
                super::tray::strip(tray, cx).into_any_element()
            }
            Applet::Clock => action_button(
                "clock",
                crate::services::calendar::clock(),
                ButtonVariant::Ghost,
                ActionAvailability::Ready,
                cx.listener(|p, e, w, cx| {
                    let origin = p.menu_origin(e, w, cx);
                    p.calendar.open(origin, cx)
                }),
            )
            .into_any_element(),
            _ => return None,
        })
    }
}
impl gpui::Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut applets = row().flex_1().min_w(px(0.)).gap_2();
        for (index, applet) in self.layout.applets.iter().copied().enumerate() {
            if let Some(content) = self.render_applet(applet, cx) {
                applets = applets.child(
                    div()
                        .id(("panel-applet", index))
                        .when(applet == Applet::Tasks, |d| {
                            d.flex_1().min_w(px(80.)).overflow_hidden()
                        })
                        .when(applet != Applet::Tasks, |d| d.flex_none())
                        .child(content),
                );
            }
        }
        keyboard_group(row())
            .size_full()
            .px_3()
            .bg(color(Role::Panel))
            .text_color(color(Role::Body))
            .child(
                div()
                    .id("panel-scroll")
                    .flex_1()
                    .min_w(px(0.))
                    .overflow_x_scroll()
                    .child(applets),
            )
    }
}

struct PinHint(String);
impl gpui::Render for PinHint {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .bg(color(Role::Panel))
            .text_color(color(Role::Body))
            .child(self.0.clone())
    }
}
fn panel_options(layout: &Layout, reserve: bool, cx: &App) -> Option<gpui::WindowOptions> {
    let mut options = DesktopSurface::new(
        "org.babydragon.panel",
        DesktopRole::Panel {
            edge: if layout.edge.bottom() {
                Edge::Bottom
            } else {
                Edge::Top
            },
            thickness: 44.,
            reserve_space: reserve,
        },
    )
    .ok()?
    .options(None)
    .ok()?;
    if layout.presentation == Presentation::Dock {
        let width = cx
            .primary_display()
            .map(|d| f32::from(d.bounds().size.width))
            .unwrap_or(800.);
        let width = (width - 24.).clamp(300., 920.);
        options.window_bounds = Some(gpui::WindowBounds::Windowed(gpui::Bounds {
            origin: gpui::point(px(0.), px(0.)),
            size: gpui::size(px(width), px(44.)),
        }));
        if let gpui::WindowKind::LayerShell(layer) = &mut options.kind {
            layer.anchor = if layout.edge.bottom() {
                gpui::layer_shell::Anchor::BOTTOM
            } else {
                gpui::layer_shell::Anchor::TOP
            };
        }
    }
    Some(options)
}
/// Ordinary preview window over synthetic applications. It cannot launch processes.
pub fn open_preview(cx: &mut App) {
    let catalog = Catalog {
        applications: ["Synweft", "Weft", "Spool", "MP3 Diags"]
            .into_iter()
            .map(|name| Application {
                id: name.into(),
                name: name.into(),
                comment: "Synthetic preview".into(),
                generic_name: String::new(),
                keywords: String::new(),
                categories: String::new(),
                source: Default::default(),
                icon: None,
                launch: Ok(LaunchSpec {
                    program: name.to_lowercase(),
                    args: Vec::new(),
                    cwd: None,
                }),
            })
            .collect(),
        skipped: 0,
    };
    let opening = cx.open_window(
        AppWindowSpec::standard("org.babydragon.desktop.preview")
            .unwrap()
            .options(cx, None),
        move |window, cx| {
            window.set_window_title("Baby Dragon desktop preview");
            cx.new(|cx| LauncherView::new(catalog, false, window, cx))
        },
    );
    cx.spawn(async move |cx| match opening.await {
        Ok(_) => cx.update(|cx| cx.activate(true)),
        Err(e) => {
            eprintln!("{e}");
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
}

/// Explicit request for an actual panel on the currently selected Wayland output.
/// Reserves space only when the caller explicitly asks.
pub fn open_panel(cx: &mut App, reserve: bool) {
    open_panel_with_tasks(cx, reserve, false);
}

/// Open the panel with an optional explicitly nested read-only window list.
pub fn open_panel_with_tasks(cx: &mut App, reserve: bool, live_tasks: bool) {
    open_panel_with_options(cx, reserve, live_tasks, false, None);
}

/// Open panel with an explicitly configured launcher confirmation mode.
pub fn open_panel_with_options(
    cx: &mut App,
    reserve: bool,
    live_tasks: bool,
    single_enter: bool,
    terminal: Option<crate::catalog::TerminalCommand>,
) {
    open_panel_with_services(
        cx,
        PanelOptions {
            reserve,
            reserve_override: Some(reserve),
            live_tasks,
            single_enter,
            terminal,
            ..Default::default()
        },
    )
}

/// Explicit desktop shell configuration. Effects stay disabled unless opted in.
#[derive(Default)]
pub struct PanelOptions {
    /// Reserve the edge from maximized windows.
    pub reserve: bool,
    /// Read cooperating nested window metadata.
    pub live_tasks: bool,
    /// Direct Enter instead of separate launch confirmation.
    pub single_enter: bool,
    /// Literal configured terminal wrapper.
    pub terminal: Option<crate::catalog::TerminalCommand>,
    /// Anchor the startbar at the bottom instead of the top.
    pub bottom: bool,
    /// Deliberate edge override for this session only.
    pub edge_override: Option<bool>,
    /// Deliberate reservation override for this session only.
    pub reserve_override: Option<bool>,
    /// Private-session notification daemon.
    pub notifications: bool,
    /// Read-only host audio, network and power status.
    pub system_status: bool,
    /// Allow explicit changes to the shared default audio sink.
    pub audio_controls: bool,
    /// Read and explicitly control bd-player on the isolated session bus.
    pub media_controls: bool,
    /// Private-session StatusNotifierWatcher and tray.
    pub tray: bool,
}
/// Open a cooperating panel with explicit service options.
pub fn open_panel_with_services(cx: &mut App, config: PanelOptions) {
    let PanelOptions {
        reserve,
        live_tasks,
        single_enter,
        terminal,
        bottom,
        edge_override,
        reserve_override,
        notifications,
        system_status,
        audio_controls,
        media_controls,
        tray,
    } = config;
    let catalog = Rc::new(crate::catalog::discover_with_terminal(
        &xdg_roots(),
        terminal.as_ref(),
    ));
    let defaults = Layout::defaults(bottom, reserve);
    let layout_store = crate::live_tasks::nested_display_selected()
        .then(Store::user)
        .flatten();
    let loaded = layout_store
        .as_ref()
        .map(|store| store.load(defaults.clone()));
    let (mut layout, layout_review) = loaded
        .map_or((defaults.clone(), Review::Unreadable), |loaded| {
            (loaded.layout, loaded.review)
        });
    if let Some(bottom) = edge_override {
        layout.edge = if bottom {
            Placement::Bottom
        } else {
            Placement::Top
        };
    }
    if let Some(reserve) = reserve_override {
        layout.reserve = reserve;
    }
    let bottom = layout.edge.bottom();
    let options = panel_options(&layout, layout.reserve, cx).unwrap();
    let opening = cx.open_window(options, move |window, cx| {
        let panel_window = window.window_handle().downcast::<Panel>();
        cx.new(|cx| {
            let tasks = if live_tasks {
                match crate::live_tasks::LiveTasks::connect() {
                    Ok(tasks) => Some(tasks),
                    Err(error) => {
                        eprintln!("Open apps unavailable: {error}");
                        None
                    }
                }
            } else {
                None
            };
            let notifications = if notifications {
                crate::notifications::Handle::start().ok()
            } else {
                None
            };
            let services = if system_status {
                crate::services::status::Handle::start(audio_controls)
            } else {
                None
            };
            let tray = if tray {
                crate::services::tray::Handle::start()
            } else {
                None
            };
            let media = if media_controls {
                crate::services::media::Handle::start()
            } else {
                None
            };
            let volume_osd =
                services.is_some() && crate::notifications::PrivateBus::environment().is_ok();
            let poll_services =
                notifications.is_some() || services.is_some() || tray.is_some() || media.is_some();
            cx.spawn(async move |weak, cx| {
                loop {
                    cx.background_executor()
                        .timer(if live_tasks || poll_services {
                            Duration::from_millis(250)
                        } else {
                            Duration::from_secs(15)
                        })
                        .await;
                    if weak
                        .update(cx, |panel: &mut Panel, cx| {
                            if let Some(service) = panel.notifications.clone() {
                                panel.notification_surfaces.refresh(&service, cx);
                            }
                            panel.status_surface.refresh(cx);
                            let snapshot = panel.control.as_ref().map(|control| control.snapshot());
                            let volume_key = panel
                                .control
                                .as_ref()
                                .and_then(|control| control.take_volume_event());
                            let task_snapshot = panel
                                .tasks
                                .as_ref()
                                .map(|t| t.snapshot())
                                .unwrap_or_default();
                            if let Some(book) = &mut panel.activity_book {
                                book.observe(&task_snapshot, snapshot.as_ref(), &panel.catalog);
                            }
                            let tasks = task_snapshot;
                            panel.overview.refresh(snapshot.as_ref(), &tasks, cx);
                            if panel.control.as_ref().is_some_and(
                                crate::shell_control::ShellControl::take_overview_event,
                            ) {
                                panel.toggle_overview(None, cx);
                            }
                            panel.osd.refresh(
                                snapshot.as_ref(),
                                volume_key,
                                panel.services.as_ref(),
                                cx,
                            );
                            panel.tray_surface.refresh(cx);
                            panel.refresh_layout(cx);
                            panel.refresh_pin_icons();
                            cx.notify();
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
            let control = if live_tasks || media.is_some() || volume_osd {
                crate::shell_control::ShellControl::with_services(
                    media.clone(),
                    volume_osd,
                    live_tasks,
                )
            } else {
                None
            };
            let activity_book = if tasks.is_some() && control.is_some() {
                crate::activity_book::Recorder::start(system_status)
            } else {
                None
            };
            let mut panel = Panel {
                catalog,
                activity_book,
                surface_layout: (layout.edge, layout.presentation),
                layout,
                defaults,
                layout_store,
                layout_review,
                panel_window,
                replacing: false,
                pin_theme: String::new(),
                pin_ids: Vec::new(),
                pin_checked: None,
                pin_icons: Default::default(),
                launcher: None,
                opening: false,
                tasks,
                single_enter,
                notifications,
                notification_surfaces: super::notifications::Surfaces::new(bottom),
                calendar: Default::default(),
                services,
                media,
                status_surface: Default::default(),
                tray,
                tray_surface: Default::default(),
                osd: super::osd::Surface::new(bottom),
                overview: Default::default(),
                control,
            };
            panel.refresh_pin_icons();
            panel
        })
    });
    cx.spawn(async move |cx| {
        if let Err(e) = opening.await {
            eprintln!("Panel unavailable: {e}");
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
}

/// Open the real installed-application launcher in an ordinary window.
pub fn open_launcher_window(cx: &mut App) {
    open_launcher_with_mode(cx, false, None);
}

/// Open the installed launcher with configured confirmation behavior.
pub fn open_launcher_with_mode(
    cx: &mut App,
    single_enter: bool,
    terminal: Option<crate::catalog::TerminalCommand>,
) {
    let catalog = crate::catalog::discover_with_terminal(&xdg_roots(), terminal.as_ref());
    let opening = cx.open_window(
        AppWindowSpec::standard("org.babydragon.launcher.window")
            .unwrap()
            .options(cx, None),
        move |window, cx| {
            window.set_window_title("Baby Dragon applications");
            cx.new(|cx| LauncherView::new_with_mode(catalog, true, single_enter, window, cx))
        },
    );
    cx.spawn(async move |cx| match opening.await {
        Ok(_) => cx.update(|cx| cx.activate(true)),
        Err(e) => {
            eprintln!("{e}");
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
}
