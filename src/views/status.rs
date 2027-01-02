//! Cohesive quick settings: read-only host status, explicitly enabled shared audio
//! controls, and live session quick toggles backed by real services only.
use super::popover::{self, Origin};
use crate::{
    notifications::{Action as NoticeAction, Handle as NoticeHandle},
    services::{
        session::{SessionAction, SystemRequest, explain},
        status::{Audio, AudioAction, Handle, Removable, Snapshot},
    },
    shell_control::Action,
};
use bd_gui::ui::{Context, WeakEntity, Window, WindowHandle, div, prelude::*, px};
use bd_gui::{
    ActionAvailability, ButtonVariant, Icon, Role, action_button, col, color, icon_view,
    keyboard_group, presence, progress_bar, row, section_label, slider, tile, tile_title,
};
use bd_system::{Authorization, Error};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StatusTrigger {
    Combined,
    Sound,
    Network,
    Session,
}
pub(super) struct StatusView {
    panel: Option<WeakEntity<super::panel::Panel>>,
    service: Handle,
    notifications: Option<NoticeHandle>,
    origin: Option<Origin>,
    /// Took over from the shrunken Settings panel, so it is already in place.
    settled: bool,
    /// Held from the start in the shell, so Escape closes the popover.
    focus: Option<bd_gui::ui::FocusHandle>,
    control: Option<crate::shell_control::ShellControl>,
    pending_power: Option<SessionAction>,
    /// One request to the system at a time.
    system_busy: bool,
    power_notice: String,
}
/// Quick settings with everything it shows in this session.
pub(super) fn popover_size(
    notifications: bool,
    control: Option<&crate::shell_control::ShellControl>,
    now: &Snapshot,
) -> (f32, f32) {
    let state = control.map(|c| c.snapshot()).unwrap_or_default();
    let session = match (state.native_session, state.logout_pending) {
        _ if !state.can_log_out() => 0.,
        // Room to confirm turning off the computer.
        (true, _) => 130.,
        (false, true) => 106.,
        (false, false) => 78.,
    };
    let drives = now.drives.len().min(DRIVES) as f32;
    let height = if notifications { 280. } else { 240. }
        + session
        + if drives > 0. { 46. + 36. * drives } else { 0. }
        + if now.notice.is_empty() { 0. } else { 26. };
    (420., height)
}
/// Drives shown at once; quick settings stays quick.
const DRIVES: usize = 3;
impl StatusView {
    pub(super) fn fixture() -> Self {
        Self {
            panel: None,
            service: Handle::fixture(),
            notifications: None,
            origin: None,
            settled: false,
            focus: None,
            control: None,
            pending_power: None,
            system_busy: false,
            power_notice: String::new(),
        }
    }

    fn volume(&self, expected: Audio, value: u8, cx: &mut Context<Self>) {
        if let Some(audio) = self
            .service
            .snapshot()
            .audio
            .filter(|a| a.sink == expected.sink)
            && audio.volume != u16::from(value)
            && self.service.send(AudioAction::Volume {
                expected: audio,
                value,
            })
        {
            cx.notify();
        }
    }
}
impl StatusView {
    /// Become full Settings, starting from exactly this popover.
    fn grow(&self, page: &'static str, w: &Window, cx: &mut Context<Self>) {
        if let (Some(panel), Some(origin)) = (&self.panel, self.origin) {
            let size = w.viewport_size();
            let size = (f32::from(size.width), f32::from(size.height));
            let _ = panel.update(cx, |p, cx| p.grow_settings(page, origin, size, cx));
        }
    }
    fn session_action(&mut self, action: SessionAction, cx: &mut Context<Self>) {
        let Some(control) = &self.control else {
            return;
        };
        let state = control.snapshot();
        self.pending_power = None;
        let Some(machine) = action.machine() else {
            if state.can_log_out() {
                self.ask(control.request(Action::Logout), "log out", cx);
            }
            return;
        };
        // Never the computer around a preview.
        if !(state.ok && state.native_session) {
            return;
        }
        self.ask_system(SystemRequest::Power(machine), cx);
    }
    /// Ask once. Only if the system wants the user to authenticate, leave first,
    /// because nothing else can be typed into while this holds the keyboard.
    fn ask_system(&mut self, request: SystemRequest, cx: &mut Context<Self>) {
        if self.system_busy {
            return;
        }
        self.system_busy = true;
        let service = self.service.clone();
        service.say(String::new());
        cx.spawn(async move |weak, cx| {
            let mut result = service
                .request(request.clone(), Authorization::Silent)
                .await;
            if result == Err(Error::AuthenticationRequired) {
                let panel = weak.update(cx, |v, _| v.panel.clone()).ok().flatten();
                if let Some(panel) = panel {
                    let _ = panel.update(cx, |panel, cx| panel.close_quick_settings(cx));
                }
                result = service
                    .request(request.clone(), Authorization::Interactive)
                    .await;
            }
            service.say(match result {
                Ok(()) => request.done(),
                Err(error) => explain(&error),
            });
            let _ = weak.update(cx, |v, cx| {
                v.system_busy = false;
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    /// Show if the compositor refuses. What it accepted shows by itself.
    fn ask(
        &mut self,
        request: impl Future<Output = Result<(), String>> + 'static,
        what: &'static str,
        cx: &mut Context<Self>,
    ) {
        self.power_notice.clear();
        cx.spawn(async move |weak, cx| {
            if let Err(reason) = request.await {
                let _ = weak.update(cx, |v, cx| {
                    v.power_notice = format!("Could not {what}: {reason}.");
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }
}

impl StatusView {
    fn drive_row(
        &self,
        index: usize,
        drive: &Removable,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (action, label) = if drive.is_mounted {
            ("Eject", format!("Eject {}", drive.name))
        } else {
            ("Mount", format!("Mount {}", drive.name))
        };
        let availability = if drive.is_locked {
            ActionAvailability::Disabled
        } else if self.system_busy {
            ActionAvailability::Busy
        } else {
            ActionAvailability::Ready
        };
        let request = SystemRequest::Drive(Box::new(drive.clone()));
        row()
            .id(("drive", index))
            .h(px(32.))
            .items_center()
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .truncate()
                    .text_size(px(13.))
                    .child(if drive.is_locked {
                        format!("{} · encrypted", drive.name)
                    } else {
                        drive.name.clone()
                    }),
            )
            .child(
                action_button(
                    "switch-drive",
                    action,
                    ButtonVariant::Secondary,
                    availability,
                    cx.listener(move |v, _, _, cx| v.ask_system(request.clone(), cx)),
                )
                .aria_label(label),
            )
    }
}

impl bd_gui::ui::Render for StatusView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = self.service.snapshot();
        let network_text = match s.network.now() {
            Some(network) if !network.is_wifi_enabled && network.is_problem => "Wi-Fi off",
            Some(network) => network.label,
            None => s.network.absence(),
        };
        let battery = s.supply.now().and_then(|supply| supply.battery);
        let power_text = match s.supply.now() {
            Some(supply) => {
                let source = if supply.is_on_battery {
                    "Battery"
                } else {
                    "AC power"
                };
                battery.map_or(source.into(), |charge| format!("{source} · {charge}%"))
            }
            None => s.supply.absence().into(),
        };

        let mut root = keyboard_group(col())
            .id("quick-settings-content")
            .when_some(self.focus.as_ref(), |d, focus| d.track_focus(focus))
            .size_full()
            .p_3()
            .gap_2()
            .when(self.origin.is_none(), |d| d.bg(bd_gui::canvas_bg()))
            .text_color(color(Role::Body))
            .child(
                row()
                    .justify_between()
                    .items_center()
                    .child(section_label("Quick settings"))
                    .child(
                        bd_gui::icon_button("close-status", Icon::Close, "Close", false)
                            .on_click(|_, w, cx| presence::dismiss(w, cx)),
                    ),
            );
        // Keep connectivity, sound and session actions together.
        root = root.child(
            row()
                .gap_2()
                .items_stretch()
                .child(
                    tile()
                        .flex_1()
                        .child(tile_title(Icon::Network, "Network"))
                        .child(div().text_size(px(12.)).child(network_text))
                        .id("network-open-settings")
                        .when(self.panel.is_some(), |d| {
                            d.role(bd_gui::ui::A11yRole::Button)
                                .aria_label("Wi-Fi settings")
                                .tab_index(0)
                                .focus_visible(|d| d.border_2().border_color(color(Role::Accent)))
                                .cursor_pointer()
                                .hover(|d| d.bg(color(Role::Hover)))
                                .on_click(cx.listener(|v, _, w, cx| v.grow("Connectivity", w, cx)))
                        }),
                )
                .child(
                    tile()
                        .flex_1()
                        .child(tile_title(Icon::Battery, "Power"))
                        .child(div().text_size(px(12.)).child(power_text))
                        .when_some(battery, |d, pct| {
                            d.child(progress_bar(f32::from(pct) / 100., Role::Accent))
                        }),
                ),
        );
        // Real-functionality session quick toggles (only shown when the service is active).
        if let Some(notifications) = self.notifications.clone() {
            let dnd = notifications.snapshot().dnd;
            root = root.child(
                bd_gui::toggle_row("quick-dnd", "Do Not Disturb", dnd).on_click(move |_, _, _| {
                    notifications.send(NoticeAction::SetDnd(!dnd));
                }),
            );
        }

        // Sound section: interactive when --audio-controls is enabled, read-only otherwise.
        let mut sound_card = tile();
        if let Some(audio) = s.audio {
            let enabled = self.service.controls() && audio.sink.is_some();
            sound_card = sound_card
                .child(
                    row()
                        .items_center()
                        .gap_2()
                        .child(if enabled {
                            bd_gui::icon_button(
                                "mute-output",
                                if audio.muted {
                                    Icon::SpeakerMuted
                                } else {
                                    Icon::Speaker
                                },
                                if audio.muted { "Unmute" } else { "Mute" },
                                audio.muted,
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(current) = this
                                    .service
                                    .snapshot()
                                    .audio
                                    .filter(|a| a.sink == audio.sink)
                                    && this.service.send(AudioAction::Mute {
                                        expected: current,
                                        value: !current.muted,
                                    })
                                {
                                    cx.notify();
                                }
                            }))
                            .into_any_element()
                        } else {
                            icon_view(
                                if audio.muted {
                                    Icon::SpeakerMuted
                                } else {
                                    Icon::Speaker
                                },
                                18.,
                                Role::Muted,
                            )
                            .into_any_element()
                        })
                        .child(
                            slider(
                                ("volume", popover::identity(audio.sink)),
                                "Volume",
                                audio.volume.min(100) as u8,
                                0..=100,
                            )
                            .ink(if audio.muted {
                                Role::Muted
                            } else {
                                Role::Accent
                            })
                            .when(enabled, |s| {
                                s.on_change(cx.processor(move |this: &mut Self, value, _, cx| {
                                    this.volume(audio, value, cx)
                                }))
                            }),
                        )
                        .child(
                            div()
                                .w(px(44.))
                                .text_right()
                                .text_size(px(12.))
                                .child(format!("{}%", audio.volume)),
                        )
                        .when(self.panel.is_some(), |d| {
                            d.child(
                                bd_gui::icon_button(
                                    "sound-settings",
                                    Icon::ChevronRight,
                                    "Sound settings",
                                    false,
                                )
                                .on_click(cx.listener(|v, _, w, cx| v.grow("Audio", w, cx))),
                            )
                        }),
                )
                .when(!enabled, |d| {
                    d.child(
                        div()
                            .text_size(px(11.))
                            .text_color(color(Role::Muted))
                            .child(if self.service.controls() {
                                "Audio output unavailable"
                            } else {
                                "Audio controls unavailable"
                            }),
                    )
                });
        } else {
            sound_card = sound_card
                .child(section_label("Sound"))
                .child("Sound status unavailable");
        }

        root = root.child(sound_card);
        if !s.drives.is_empty() {
            let mut drives = tile().child(tile_title(Icon::Files, "Drives"));
            for (index, drive) in s.drives.iter().take(DRIVES).enumerate() {
                drives = drives.child(self.drive_row(index, drive, cx));
            }
            root = root.child(drives);
        }
        if let Some(control) = self.control.as_ref().filter(|c| c.snapshot().can_log_out()) {
            let state = control.snapshot();
            let mut power = tile().child(tile_title(Icon::Power, "Session"));
            if state.logout_pending {
                power = power
                    .child("Waiting for open apps to close.")
                    .child(action_button(
                        "cancel-logout",
                        "Cancel logout",
                        ButtonVariant::Secondary,
                        ActionAvailability::Ready,
                        cx.listener(|v, _, _, cx| {
                            if let Some(request) =
                                v.control.as_ref().map(|c| c.request(Action::CancelLogout))
                            {
                                v.ask(request, "stay logged in", cx);
                            }
                        }),
                    ));
            } else if let Some(pending) = self.pending_power {
                power = power
                    .child(format!(
                        "{} the computer? Save your work first.",
                        pending.label()
                    ))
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
                            if let Some(request) =
                                v.control.as_ref().map(|c| c.request(Action::Lock))
                            {
                                v.ask(request, "lock the screen", cx);
                            }
                        }),
                    ));
                }
                for (id, action) in [
                    ("logout", SessionAction::Logout),
                    ("restart", SessionAction::Restart),
                    ("shutdown", SessionAction::Shutdown),
                ] {
                    if action.machine().is_some() && !state.native_session {
                        continue;
                    }
                    actions = actions.child(action_button(
                        id,
                        action.label(),
                        ButtonVariant::Secondary,
                        if self.system_busy {
                            ActionAvailability::Busy
                        } else {
                            ActionAvailability::Ready
                        },
                        cx.listener(move |v, _, _, cx| {
                            if action.machine().is_none() {
                                v.session_action(action, cx);
                            } else {
                                v.pending_power = Some(action);
                                cx.notify();
                            }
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
        if self.panel.is_some() {
            root = root.child(
                bd_gui::list_row("all-settings", false)
                    .aria_label("All settings")
                    .child(
                        row()
                            .child(icon_view(Icon::Settings, 15., Role::Accent))
                            .child(div().flex_1().text_size(px(13.)).child("All settings"))
                            .child(icon_view(Icon::ChevronRight, 18., Role::Muted)),
                    )
                    .on_click(cx.listener(|v, _, w, cx| v.grow("Appearance", w, cx))),
            );
        }
        let content = root.when(!s.notice.is_empty(), |d| {
            d.child(
                div()
                    .text_size(px(12.))
                    .text_color(color(Role::Muted))
                    .truncate()
                    .child(s.notice),
            )
        });
        let slide = self.origin.map(|origin| {
            if self.settled {
                0.
            } else {
                popover::slide(origin.bottom)
            }
        });
        popover::present(content, slide, true, window, cx)
    }
}
#[derive(Default)]
pub(super) struct StatusSurface {
    handle: Option<WindowHandle<StatusView>>,
    opening: bool,
    active: Option<StatusTrigger>,
}
impl StatusSurface {
    pub(super) fn is_trigger_open(&self, section: StatusTrigger) -> bool {
        self.active == Some(section)
    }
    pub(super) fn section(&self) -> StatusTrigger {
        self.active.unwrap_or(StatusTrigger::Combined)
    }
    pub(super) fn is_open(&self) -> bool {
        self.handle.is_some() || self.opening
    }
    pub(super) fn close(&mut self, cx: &mut Context<super::panel::Panel>) {
        self.active = None;
        popover::dismiss(self.handle, cx);
    }
    /// Leave without a sign, once full Settings covers this popover.
    pub(super) fn close_covered(&mut self, cx: &mut Context<super::panel::Panel>) {
        self.active = None;
        if let Some(h) = self.handle.take() {
            let _ = h.update(cx, |_, w, _| w.remove_window());
        }
    }
    /// Open and not already on its way out.
    pub(super) fn is_staying(&self, cx: &mut Context<super::panel::Panel>) -> bool {
        self.opening || popover::is_open(self.handle, cx)
    }
    pub(super) fn refresh(&mut self, cx: &mut Context<super::panel::Panel>) {
        if let Some(h) = self.handle.take()
            && h.update(cx, |view, window, cx| {
                // A drive or a message can come while this is open.
                let (width, height) = popover_size(
                    view.notifications.is_some(),
                    view.control.as_ref(),
                    &view.service.snapshot(),
                );
                if f32::from(window.viewport_size().height) != height {
                    window.resize(bd_gui::ui::size(px(width), px(height)));
                }
                cx.notify();
            })
            .is_ok()
        {
            self.handle = Some(h);
        } else if !self.opening {
            self.active = None;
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
        self.open_for(
            StatusTrigger::Combined,
            service,
            notifications,
            control,
            origin,
            cx,
        );
    }
    pub(super) fn open_for(
        &mut self,
        section: StatusTrigger,
        service: &Handle,
        notifications: Option<NoticeHandle>,
        control: Option<crate::shell_control::ShellControl>,
        origin: Origin,
        cx: &mut Context<super::panel::Panel>,
    ) {
        if self.opening {
            return;
        }
        if self.active == Some(section) && self.is_staying(cx) {
            self.close(cx);
            cx.notify();
            return;
        }
        if let Some(h) = self.handle
            && h.update(cx, |_, w, cx| {
                presence::recall(w, cx);
                cx.notify();
            })
            .is_ok()
        {
            self.active = Some(section);
            cx.notify();
            return;
        }
        self.show(section, service, notifications, control, origin, false, cx);
    }
    /// Take over, in place, from the Settings panel that shrank back.
    pub(super) fn reopen(
        &mut self,
        section: StatusTrigger,
        service: Option<Handle>,
        notifications: Option<NoticeHandle>,
        control: Option<crate::shell_control::ShellControl>,
        origin: Origin,
        cx: &mut Context<super::panel::Panel>,
    ) {
        if let Some(service) = service
            && !self.is_open()
        {
            self.show(section, &service, notifications, control, origin, true, cx);
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn show(
        &mut self,
        section: StatusTrigger,
        service: &Handle,
        notifications: Option<NoticeHandle>,
        control: Option<crate::shell_control::ShellControl>,
        origin: Origin,
        settled: bool,
        cx: &mut Context<super::panel::Panel>,
    ) {
        let (width, height) = popover_size(
            notifications.is_some(),
            control.as_ref(),
            &service.snapshot(),
        );
        let options = origin.options_with_keyboard(
            "org.babydragon.status",
            width,
            height,
            bd_gui::LayerKeyboard::Exclusive,
        );
        let panel = cx.entity().downgrade();
        self.active = Some(section);
        let service = service.clone();
        self.opening = true;
        let opening = cx.open_window(options, move |w, cx| {
            let focus = cx.focus_handle();
            w.focus(&focus, cx);
            cx.new(|cx| {
                // Growing into Settings also takes the keyboard, but this stays
                // underneath until Settings covers it.
                presence::leave_with_focus(w, cx, |view: &StatusView, cx| {
                    view.panel
                        .as_ref()
                        .and_then(|panel| panel.upgrade())
                        .is_none_or(|panel| !panel.read(cx).settings_growing())
                });
                StatusView {
                    panel: Some(panel),
                    service,
                    notifications,
                    origin: Some(origin),
                    settled,
                    focus: Some(focus),
                    control,
                    pending_power: None,
                    system_busy: false,
                    power_notice: String::new(),
                }
            })
        });
        cx.spawn(async move |weak, cx| {
            let result = opening.await;
            let _ = weak.update(cx, |panel, cx| {
                panel.status_surface.opening = false;
                if let Ok(h) = result {
                    if panel.status_surface.active == Some(section) {
                        if settled {
                            // Settings leaves once quick settings has faded in and
                            // the panel beneath has finished shrinking.
                            cx.spawn(async move |weak, cx| {
                                cx.background_executor().timer(bd_gui::motion::MORPH).await;
                                let _ = weak.update(cx, |p, _| p.close_settings_panel());
                            })
                            .detach();
                        }
                        panel.status_surface.handle = Some(h);
                    } else {
                        let _ = h.update(cx, |_, w, _| w.remove_window());
                    }
                } else {
                    panel.status_surface.active = None;
                }
                cx.notify();
            });
        })
        .detach();
    }
}
