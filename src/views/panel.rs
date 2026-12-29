//! Named desktop surfaces and explicit shell controls. No session or display settings are changed.
use super::LauncherView;
use crate::catalog::{Application, Catalog, LaunchSpec, xdg_roots};
use bd_gui::{
    ActionAvailability, AppWindowSpec, ButtonVariant, DesktopRole, DesktopSurface, Edge,
    LogicalSize, Role, action_button, color, keyboard_group, row,
};
use gpui::{App, Context, Window, WindowHandle, div, prelude::*};
use std::{rc::Rc, time::Duration};

pub(super) struct Panel {
    catalog: Rc<Catalog>,
    launcher: Option<WindowHandle<LauncherView>>,
    opening: bool,
    status: String,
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
    pub(super) theme_surface: super::theme_picker::ThemeSurface,
    pub(super) osd: super::osd::Surface,
    pub(super) overview: super::overview::Surface,
}
impl Panel {
    fn open_launcher(&mut self, cx: &mut Context<Self>) {
        if self.opening {
            return;
        }
        if let Some(existing) = self.launcher.take()
            && existing
                .update(cx, |_, window, _| window.activate_window())
                .is_ok()
        {
            self.launcher = Some(existing);
            return;
        }
        let catalog = (*self.catalog).clone();
        let single_enter = self.single_enter;
        let options = DesktopSurface::new(
            "org.babydragon.launcher",
            DesktopRole::Launcher(LogicalSize::new(540., 460.).unwrap()),
        )
        .unwrap()
        .options(None)
        .unwrap();
        self.opening = true;
        let opening = cx.open_window(options, move |window, cx| {
            window.set_window_title("Baby Dragon launcher");
            cx.new(|cx| LauncherView::new_with_mode(catalog, true, single_enter, window, cx))
        });
        cx.spawn(async move |weak, cx| {
            let result = opening.await;
            let _ = weak.update(cx, |panel: &mut Panel, cx| {
                panel.opening = false;
                match result {
                    Ok(handle) => panel.launcher = Some(handle),
                    Err(e) => panel.status = format!("Launcher unavailable: {e}"),
                };
                cx.notify();
            });
        })
        .detach();
    }
    fn toggle_overview(&mut self, cx: &mut Context<Self>) {
        let tasks = self
            .tasks
            .as_ref()
            .map(|t| t.snapshot())
            .unwrap_or_default();
        self.overview.toggle(self.control.as_ref(), &tasks, cx);
    }
    fn task_strip(&self, cx: &mut Context<Self>) -> impl IntoElement {
        use crate::shell_control::Action;
        let Some(tasks) = &self.tasks else {
            return div()
                .flex_1()
                .overflow_hidden()
                .child(if self.status.is_empty() {
                    "Baby Dragon".into()
                } else {
                    self.status.clone()
                });
        };
        let snapshot = tasks.snapshot();
        if !snapshot.status.is_empty() {
            return div().flex_1().overflow_hidden().child(snapshot.status);
        }
        let control = self.control.as_ref().map(|client| client.snapshot());
        let available = control.as_ref().filter(|state| state.ok);
        let mut strip = row().flex_1().overflow_hidden().gap_1();
        if let Some(state) = available {
            for index in 0..4 {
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
                            panel.status = "Control busy".into();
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
                        panel.status = "Control busy".into();
                    }
                    cx.notify();
                }),
            )));
        }
        if shown == 0 {
            strip = strip.child("No open windows");
        }
        if count > shown {
            strip = strip.child(format!("+{}", count - shown));
        }
        if snapshot.limited {
            strip = strip.child("…");
        }
        if let Some(error) = control.and_then(|state| state.error) {
            strip = strip.child(error);
        }
        if !self.status.is_empty() {
            strip = strip.child(self.status.clone());
        }
        div().flex_1().overflow_hidden().child(strip)
    }
}
impl gpui::Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        keyboard_group(row())
            .size_full()
            .px_3()
            .bg(color(Role::Panel))
            .text_color(color(Role::Body))
            .child(action_button(
                "launcher",
                "Applications",
                ButtonVariant::Primary,
                if self.opening {
                    ActionAvailability::Busy
                } else {
                    ActionAvailability::Ready
                },
                cx.listener(|panel, _, _, cx| panel.open_launcher(cx)),
            ))
            .when(self.control.is_some(), |d| {
                d.child(action_button(
                    "workspace-overview",
                    "Workspaces",
                    ButtonVariant::Secondary,
                    if self
                        .control
                        .as_ref()
                        .is_some_and(|control| control.snapshot().ok)
                    {
                        ActionAvailability::Ready
                    } else {
                        ActionAvailability::Disabled
                    },
                    cx.listener(|panel, _, _, cx| panel.toggle_overview(cx)),
                ))
            })
            .child(self.task_strip(cx))
            .when_some(self.media.as_ref(), |root, service| {
                root.child(super::media::strip(service))
            })
            .when_some(self.notifications.clone(), |root, service| {
                let snapshot = service.snapshot();
                root.child(action_button(
                    "notifications",
                    if snapshot.status.is_empty() {
                        format!("Notifications ({})", snapshot.active.len())
                    } else {
                        snapshot.status
                    },
                    ButtonVariant::Secondary,
                    ActionAvailability::Ready,
                    cx.listener(move |panel, _, _, cx| {
                        panel.notification_surfaces.open_history(&service, cx)
                    }),
                ))
            })
            .when_some(self.services.clone(), |root, service| {
                let snapshot = service.snapshot();
                let label = format!(
                    "{} · {}",
                    snapshot.network.unwrap_or("Status"),
                    snapshot.audio.map_or("Audio".to_owned(), |a| if a.muted {
                        "Muted".into()
                    } else {
                        format!("{}%", a.volume)
                    })
                );
                root.child(action_button(
                    "system-status",
                    label,
                    ButtonVariant::Ghost,
                    ActionAvailability::Ready,
                    cx.listener(move |panel, _, _, cx| panel.status_surface.open(&service, cx)),
                ))
            })
            .when_some(self.tray.as_ref(), |root, tray| {
                root.child(super::tray::strip(tray, cx))
            })
            .child(action_button(
                "shared-theme",
                if bd_gui::theme_sync_error(cx).is_some() {
                    "Theme settings!"
                } else {
                    bd_gui::active_theme().label()
                },
                ButtonVariant::Ghost,
                ActionAvailability::Ready,
                cx.listener(|panel, _, _, cx| panel.theme_surface.open(cx)),
            ))
            .child(action_button(
                "clock",
                crate::services::calendar::clock(),
                ButtonVariant::Ghost,
                ActionAvailability::Ready,
                cx.listener(|panel, _, _, cx| panel.calendar.open(cx)),
            ))
            .child(action_button(
                "close-panel",
                "Quit shell",
                ButtonVariant::Secondary,
                ActionAvailability::Ready,
                |_, _, cx| cx.quit(),
            ))
    }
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
    let options = DesktopSurface::new(
        "org.babydragon.panel",
        DesktopRole::Panel {
            edge: if bottom { Edge::Bottom } else { Edge::Top },
            thickness: 44.,
            reserve_space: reserve,
        },
    )
    .unwrap()
    .options(None)
    .unwrap();
    let opening = cx.open_window(options, move |_, cx| {
        cx.new(|cx| {
            let (tasks, status) = if live_tasks {
                match crate::live_tasks::LiveTasks::connect() {
                    Ok(tasks) => (Some(tasks), String::new()),
                    Err(error) => (None, error),
                }
            } else {
                (None, String::new())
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
                            let tasks = panel
                                .tasks
                                .as_ref()
                                .map(|t| t.snapshot())
                                .unwrap_or_default();
                            panel.overview.refresh(snapshot.as_ref(), &tasks, cx);
                            if panel.control.as_ref().is_some_and(
                                crate::shell_control::ShellControl::take_overview_event,
                            ) {
                                panel.toggle_overview(cx);
                            }
                            panel.osd.refresh(
                                snapshot.as_ref(),
                                volume_key,
                                panel.services.as_ref(),
                                cx,
                            );
                            panel.tray_surface.refresh(cx);
                            panel.theme_surface.refresh(cx);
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
            Panel {
                catalog,
                launcher: None,
                opening: false,
                status,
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
                theme_surface: Default::default(),
                osd: super::osd::Surface::new(bottom),
                overview: Default::default(),
                control,
            }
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
