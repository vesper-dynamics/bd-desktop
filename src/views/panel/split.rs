//! Split shell presentation and shared service-backed island lifecycle.
use super::*;

pub(super) const TOP_GAP: f32 = 6.;
pub(super) const TOP_HEIGHT: f32 = 40.;

impl Panel {
    pub(super) fn is_top(&self, window: &Window) -> bool {
        self.top_id == Some(window.window_handle().window_id())
    }

    pub(super) fn sync_top(&mut self, cx: &mut Context<Self>) {
        let split = self.layout.presentation == Presentation::Split;
        self.notification_surfaces.set_inline(split, cx);
        if !split {
            self.top_id = None;
            if let Some(handle) = self.top_window.take() {
                let any: gpui::AnyWindowHandle = handle.into();
                let _ = any.update(cx, |_, w, _| {
                    w.set_exclusive_zone(px(0.));
                    w.remove_window();
                });
            }
            return;
        }
        let reserve = self.layout.reserve && !self.layout.auto_hide;
        if let Some(handle) = self.top_window {
            let any: gpui::AnyWindowHandle = handle.into();
            if any
                .update(cx, |_, w, _| {
                    w.set_exclusive_zone(px(if reserve { TOP_GAP + TOP_HEIGHT } else { 0. }))
                })
                .is_ok()
            {
                return;
            }
            self.top_window = None;
            self.top_id = None;
        }
        if self.top_opening {
            return;
        }
        let Some(options) = split_top_options(reserve) else {
            return;
        };
        self.top_opening = true;
        let entity = cx.entity();
        let opening = cx.open_window(options, move |window, cx| {
            entity.update(cx, |panel, _| {
                panel.top_id = Some(window.window_handle().window_id());
            });
            entity
        });
        cx.spawn(async move |weak, cx| {
            let result = opening.await;
            let _ = weak.update(cx, |panel, cx| {
                panel.top_opening = false;
                match result {
                    Ok(handle) if panel.layout.presentation == Presentation::Split => {
                        panel.top_window = Some(handle)
                    }
                    Ok(handle) => {
                        let _ = handle.update(cx, |_, w, _| w.remove_window());
                        panel.top_id = None;
                    }
                    Err(e) => {
                        panel.top_id = None;
                        eprintln!("Top islands unavailable: {e}");
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn refresh_notice_pulse(&mut self) {
        if self.layout.presentation != Presentation::Split {
            self.notice_pulse = None;
            return;
        }
        let Some(snapshot) = self
            .notifications
            .as_ref()
            .map(|service| service.snapshot())
        else {
            return;
        };
        if let Some(notice) = snapshot.active.last()
            && self.last_notice.is_none_or(|seen| notice.revision > seen)
        {
            self.last_notice = Some(notice.revision);
            if !snapshot.dnd {
                let label: String = notice
                    .summary
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(56)
                    .collect();
                self.notice_pulse = Some((label, Instant::now() + Duration::from_secs(5)));
            }
        }
        if snapshot.dnd
            || !snapshot
                .active
                .iter()
                .any(|notice| Some(notice.revision) == self.last_notice)
            || self
                .notice_pulse
                .as_ref()
                .is_some_and(|(_, until)| Instant::now() >= *until)
        {
            self.notice_pulse = None;
        }
    }
}

/// Each split capsule contributes its actual painted bounds to the layer-shell
/// input region. The blank space between islands remains usable by other windows.
type IslandBounds = Rc<std::cell::RefCell<Vec<gpui::Bounds<gpui::Pixels>>>>;

fn split_capsule(bounds: &IslandBounds, content: impl IntoElement) -> gpui::Div {
    let collect = bounds.clone();
    let apply = bounds.clone();
    div()
        .relative()
        .h(px(38.))
        .px_2()
        .flex_none()
        .rounded_full()
        .bg(color(Role::Panel))
        .border_1()
        .border_color(color(Role::Border))
        .flex()
        .items_center()
        .gap_1()
        .child(content)
        .child(
            gpui::canvas(
                move |rect, _, _| collect.borrow_mut().push(rect),
                move |_, (), window, _| window.set_input_region(Some(&apply.borrow())),
            )
            .absolute()
            .size_full(),
        )
}

// Sample the capsule and its bell slot from the same reveal value. The
// clock keeps its full width as the bell arrives and leaves, except when
// the actual output bound requires the body to shrink.
fn information_extent(body: f32, reveal: f32, max: f32) -> (f32, f32) {
    let bell = 36. * reveal.clamp(0., 1.);
    (body.max(84.).min(max - bell) + bell, bell)
}

impl Panel {
    pub(super) fn render_split_top(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        use crate::shell_control::Action;
        use bd_gui::{Icon, icon_button, motion};
        // A layer input region can lose the entire seat pointer before GPUI
        // emits a child hover transition. Its window-level hover state is
        // authoritative when the cursor leaves all top capsules.
        if self.info_hover && !window.is_window_hovered() {
            self.info_hover = false;
        }
        let bounds: IslandBounds = Default::default();
        let mut spaces = row().gap_1().items_center();
        let mut has_spaces = false;
        if let Some(snapshot) = self.control.as_ref().map(|c| c.snapshot()).filter(|s| s.ok) {
            for index in visible_workspaces(self.layout.workspaces, &snapshot) {
                has_spaces = true;
                spaces = spaces.child(div().id(("space", index)).child(action_button(
                    "switch-space",
                    (index + 1).to_string(),
                    if snapshot.workspace == index {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Ghost
                    },
                    ActionAvailability::Ready,
                    cx.listener(move |p, _, _, cx| {
                        p.close_other_popovers(None, cx);
                        if let Some(control) = &p.control {
                            let _ = control.send(Action::Workspace { index });
                        }
                        cx.notify();
                    }),
                )));
            }
            if has_spaces {
                spaces = spaces.child(
                    icon_button(
                        "spaces-overview",
                        Icon::GridView,
                        "Workspace overview",
                        self.overview.is_open(),
                    )
                    .on_click(cx.listener(|p, e, w, cx| {
                        let origin = p.menu_origin(e, w, cx);
                        p.close_other_popovers(None, cx);
                        p.toggle_overview(Some(origin), cx);
                    })),
                );
            }
        }
        let pulse = self.notice_pulse.as_ref().map(|(text, _)| text.clone());
        let clock_label = {
            crate::services::calendar::format_clock(
                self.layout.clock_24h,
                if self.layout.clock_date == crate::panel_layout::DateFormat::None {
                    crate::panel_layout::DateFormat::Short
                } else {
                    self.layout.clock_date
                },
            )
        };
        let label = pulse.clone().unwrap_or_else(|| clock_label.clone());
        let show_bell = self.notifications.is_some()
            && (self.info_hover || self.notification_surfaces.is_history_open());
        let max_center = (f32::from(window.viewport_size().width) * 0.46).max(120.);
        let target = (label.chars().count() as f32 * 7.5 + 28.)
            .max(
                clock_label.chars().count() as f32 * 7.5
                    + 28.
                    + if pulse.is_some() { 36. } else { 0. },
            )
            .max(112.)
            .min(max_center.min(400.));
        let now = Instant::now();
        let reduced = cx.reduce_motion();
        let previous = self.info_width.value(now);
        self.info_width.retarget(
            target,
            if reduced {
                Duration::ZERO
            } else if target > previous {
                motion::MORPH
            } else {
                motion::ENTER
            },
            now,
        );
        // One reveal value drives both the capsule extension and its contents.
        // Inserting the full-size bell at the start used to squeeze the clock
        // before the capsule could catch up; removing it snapped the clock back.
        self.info_bell.retarget(
            if show_bell { 1. } else { 0. },
            if reduced {
                Duration::ZERO
            } else if show_bell {
                motion::MORPH
            } else {
                motion::ENTER
            },
            now,
        );
        if !reduced && (self.info_width.moving(now) || self.info_bell.moving(now)) {
            window.request_animation_frame();
        }
        let bell = self.info_bell.value(now).clamp(0., 1.);
        let (width, bell_width) = information_extent(self.info_width.value(now), bell, max_center);
        let is_notice = pulse.is_some();
        let notice_control = self.notifications.clone();
        let mut info = row().w_full().items_center().min_w(px(0.)).child(
            div()
                .id("information-clock")
                .role(gpui::Role::Button)
                .aria_label(if is_notice {
                    "Open notifications"
                } else {
                    "Date and time; open calendar"
                })
                .tab_index(0)
                .flex_1()
                .min_w(px(0.))
                .cursor_pointer()
                .rounded_full()
                .px_1()
                .h(px(30.))
                .flex()
                .items_center()
                .justify_center()
                .gap_1()
                .hover(|d| d.bg(color(Role::Hover)))
                .focus_visible(|d| d.border_2().border_color(color(Role::Accent)))
                .when(is_notice, |d| {
                    d.child(bd_gui::icon_view(Icon::Bell, 14., Role::Accent))
                })
                .child(div().truncate().text_size(px(12.)).child(label))
                .on_click(cx.listener(move |p, e: &gpui::ClickEvent, w, cx| {
                    let origin = p.origin_at(
                        gpui::point(w.viewport_size().width / 2., e.position().y),
                        w,
                        cx,
                    );
                    if is_notice {
                        if let Some(service) = &notice_control {
                            p.close_other_popovers(Some(PopoverSlot::Notifications), cx);
                            p.notification_surfaces.open_history(service, origin, cx);
                        }
                    } else {
                        p.close_other_popovers(Some(PopoverSlot::Calendar), cx);
                        p.calendar.open(origin, cx);
                    }
                }))
                .on_key_down(cx.listener(|p, e: &gpui::KeyDownEvent, w, cx| {
                    if e.keystroke.key == "n"
                        && !e.is_held
                        && let Some(service) = p.notifications.clone()
                    {
                        let origin =
                            p.origin_at(gpui::point(w.viewport_size().width / 2., px(19.)), w, cx);
                        p.close_other_popovers(Some(PopoverSlot::Notifications), cx);
                        p.notification_surfaces.open_history(&service, origin, cx);
                        w.prevent_default();
                        cx.stop_propagation();
                    }
                })),
        );
        if bell > 0.
            && let Some(service) = self.notifications.clone()
        {
            let unread = service.snapshot().unread;
            info = info.child(
                div()
                    .w(px(bell_width))
                    .h(px(30.))
                    .flex_none()
                    .flex()
                    .overflow_hidden()
                    .items_center()
                    .child(
                        div().ml_1().w(px(32.)).flex_none().opacity(bell).child(
                            icon_button(
                                "information-notifications",
                                Icon::Bell,
                                "Notifications",
                                unread > 0,
                            )
                            .on_click(cx.listener(
                                move |p, e: &gpui::ClickEvent, w, cx| {
                                    let origin = p.origin_at(
                                        gpui::point(w.viewport_size().width / 2., e.position().y),
                                        w,
                                        cx,
                                    );
                                    p.close_other_popovers(Some(PopoverSlot::Notifications), cx);
                                    p.notification_surfaces.open_history(&service, origin, cx);
                                },
                            )),
                        ),
                    ),
            );
        }
        let center = split_capsule(&bounds, info)
            .w(px(width))
            .overflow_hidden()
            .id("information-island")
            .on_hover(cx.listener(|p, hover: &bool, _, cx| {
                if p.info_hover != *hover {
                    p.info_hover = *hover;
                    cx.notify();
                }
            }));
        let mut system = row().gap_1().items_center();
        if let Some(service) = self.services.clone() {
            use super::super::status::StatusTrigger;
            let snapshot = service.snapshot();
            let controls = [
                ("split-wifi", Icon::Network, "Wi-Fi", StatusTrigger::Network),
                (
                    "split-sound",
                    if snapshot.audio.is_some_and(|a| a.muted) {
                        Icon::SpeakerMuted
                    } else {
                        Icon::Speaker
                    },
                    "Sound",
                    StatusTrigger::Sound,
                ),
                (
                    "split-power",
                    Icon::Power,
                    "Session",
                    StatusTrigger::Session,
                ),
            ];
            for (id, icon, hint, section) in controls {
                let service = service.clone();
                system = system.child(
                    icon_button(id, icon, hint, self.status_surface.is_trigger_open(section))
                        .on_click(cx.listener(move |p, e, w, cx| {
                            let origin = p.menu_origin(e, w, cx);
                            if p.close_settings_panel() {
                                return;
                            }
                            p.close_other_popovers(Some(PopoverSlot::Status), cx);
                            p.status_surface.open_for(
                                section,
                                &service,
                                p.notifications.clone(),
                                p.control.clone(),
                                origin,
                                cx,
                            );
                        })),
                );
                if section == StatusTrigger::Sound {
                    system = system.child(
                        icon_button("split-settings", Icon::Settings, "Settings", false)
                            .on_click(cx.listener(|p, e, w, cx| p.open_settings_here(e, w, cx))),
                    );
                }
            }
            if let Some(pct) = snapshot.battery {
                system = system.child(
                    row()
                        .gap_1()
                        .items_center()
                        .child(bd_gui::icon_view(Icon::Battery, 16., Role::Body))
                        .child(format!("{pct}%")),
                );
            }
        } else {
            system = system.child(
                icon_button("split-settings", Icon::Settings, "Settings", false)
                    .on_click(cx.listener(|p, _, _, cx| p.open_settings(cx))),
            );
        }
        keyboard_group(row())
            .id("split-top")
            .on_mouse_exit(super::super::hint::clear_on_exit)
            .size_full()
            .items_center()
            .text_color(color(Role::Body))
            .child(
                row()
                    .flex_1()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .justify_start()
                    .when(has_spaces, |d| d.child(split_capsule(&bounds, spaces))),
            )
            .child(center)
            .child(
                row()
                    .flex_1()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .justify_end()
                    .child(split_capsule(&bounds, system)),
            )
    }

    fn render_media_mini(
        &self,
        player: crate::services::media::Player,
        live: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        use crate::services::media::{Playback, Transport};
        use bd_gui::{Icon, icon_button, icon_view};
        let playing = player.playback == Playback::Playing;
        let mut contents = row()
            .w_full()
            .min_w(px(0.))
            .gap_1()
            .items_center()
            .child(icon_view(Icon::Music, 18., Role::Accent))
            .child(
                div()
                    .id("mini-track")
                    .flex_1()
                    .min_w(px(0.))
                    .truncate()
                    .text_size(px(12.))
                    .child(if player.title.is_empty() {
                        "Now playing".into()
                    } else {
                        player.title.clone()
                    })
                    .when(live, |d| {
                        d.cursor_pointer().on_click(cx.listener(|p, e, w, cx| {
                            let origin = p.menu_origin(e, w, cx);
                            p.open_activity(origin, cx);
                        }))
                    }),
            );
        for (id, icon, label, action) in [
            (
                "mini-previous",
                Icon::SkipPrevious,
                "Previous track",
                Transport::Previous,
            ),
            (
                "mini-play",
                if playing { Icon::Pause } else { Icon::Play },
                if playing { "Pause" } else { "Play" },
                if playing {
                    Transport::Pause
                } else {
                    Transport::Play
                },
            ),
            ("mini-next", Icon::SkipNext, "Next track", Transport::Next),
        ] {
            let expected = player.clone();
            let handle = self.media.clone();
            let enabled = live && action.allowed(&player) && handle.is_some();
            contents = contents.child(if enabled {
                icon_button(id, icon, label, false)
                    .on_click(move |_, _, _| {
                        if let Some(service) = &handle {
                            let _ = service.send(expected.clone(), action);
                        }
                    })
                    .into_any_element()
            } else {
                div()
                    .w(px(28.))
                    .flex()
                    .justify_center()
                    .child(icon_view(icon, 16., Role::Disabled))
                    .into_any_element()
            });
        }
        contents
    }

    pub(super) fn render_split_dock(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let now = Instant::now();
        if self.dock_motion.update(window, cx.reduce_motion(), now) {
            window.request_animation_frame();
        }
        let bounds: IslandBounds = Default::default();
        let mut apps = row().gap_1().items_center();
        for applet in [
            Applet::Applications,
            Applet::Pins,
            Applet::Tasks,
            Applet::ShowDesktop,
        ] {
            if (applet == Applet::Applications || self.layout.applets.contains(&applet))
                && let Some(content) = self.render_applet(applet, cx)
            {
                apps = apps.child(content);
            }
        }
        let player = self
            .media
            .as_ref()
            .and_then(|m| m.snapshot().player)
            .filter(|p| p.playback != crate::services::media::Playback::Stopped);
        let live = player.is_some();
        if let Some(player) = player {
            self.last_mini = Some(player);
        }
        let viewport = f32::from(window.viewport_size().width);
        let max_mini = (viewport * 0.27).min(264.);
        self.media_width.retarget(
            if live { max_mini } else { 0. },
            if cx.reduce_motion() {
                Duration::ZERO
            } else if live {
                bd_gui::motion::MORPH
            } else {
                bd_gui::motion::LEAVE
            },
            now,
        );
        if self.media_width.moving(now) && !cx.reduce_motion() {
            window.request_animation_frame();
        }
        let mini_width = self.media_width.value(now).clamp(0., max_mini);
        if !live && !self.media_width.moving(now) {
            self.last_mini = None;
        }
        let media = self
            .last_mini
            .clone()
            .filter(|_| mini_width > 1.)
            .map(|p| self.render_media_mini(p, live, cx).into_any_element());
        let tray = if self.layout.applets.contains(&Applet::Tray) {
            self.render_applet(Applet::Tray, cx)
        } else {
            None
        };
        let side = mini_width.max(if tray.is_some() {
            (viewport * 0.22).min(140.)
        } else {
            0.
        });
        let dock = split_capsule(&bounds, apps)
            .id("dock-magnification")
            .on_mouse_move(cx.listener(|_, _, _, cx| cx.notify()))
            .on_hover(cx.listener(|_, _, _, cx| cx.notify()))
            .max_w(px((viewport - side * 2. - 16.).max(100.)))
            .overflow_hidden()
            .child(div().w(px(0.)));
        keyboard_group(row())
            .id("split-dock")
            .on_mouse_exit(super::super::hint::clear_on_exit)
            .size_full()
            .items_center()
            .justify_center()
            .gap_2()
            .text_color(color(Role::Body))
            .on_hover(cx.listener(|p, hover: &bool, _, _| {
                p.pointer_over_panel = *hover;
                if *hover {
                    p.last_pointer_seen = Instant::now();
                }
            }))
            .child(
                row()
                    .w(px(side))
                    .min_w(px(0.))
                    .items_center()
                    .justify_end()
                    .overflow_hidden()
                    .when_some(tray, |d, content| d.child(split_capsule(&bounds, content))),
            )
            .child(dock)
            .child(
                row()
                    .w(px(side))
                    .min_w(px(0.))
                    .items_center()
                    .overflow_hidden()
                    .when_some(media, |d, content| {
                        d.child(
                            split_capsule(&bounds, content)
                                .w(px(mini_width))
                                .overflow_hidden()
                                .opacity((mini_width / max_mini.max(1.)).clamp(0., 1.)),
                        )
                    }),
            )
    }
}

fn split_top_options(reserve: bool) -> Option<gpui::WindowOptions> {
    let mut options = DesktopSurface::new(
        "org.babydragon.split-information",
        DesktopRole::Panel {
            edge: Edge::Top,
            thickness: TOP_HEIGHT,
            reserve_space: reserve,
        },
    )
    .ok()?
    .options(None)
    .ok()?;
    options.window_background = WindowBackgroundAppearance::Transparent;
    if let gpui::WindowKind::LayerShell(layer) = &mut options.kind {
        layer.margin = Some((px(TOP_GAP), px(12.), px(0.), px(12.)));
        layer.exclusive_zone = Some(px(if reserve { TOP_GAP + TOP_HEIGHT } else { 0. }));
    }
    Some(options)
}

#[cfg(test)]
mod information_tests {
    use super::*;
    use bd_gui::motion::{ENTER, MORPH, MotionValue};

    #[test]
    fn bell_and_body_move_together_on_hover_and_reversal() {
        let start = Instant::now();
        let mut motion = MotionValue::new(0., start);
        motion.retarget(1., MORPH, start);
        let mid = start + Duration::from_millis(80);
        let (width, bell) = information_extent(150., motion.value(mid), 400.);
        assert!(bell > 0. && bell < 36.);
        assert!((width - bell - 150.).abs() < 0.01);
        motion.retarget(0., ENTER, mid);
        assert_eq!(
            information_extent(150., motion.value(mid), 400.),
            (width, bell)
        );
        assert_eq!(
            information_extent(150., motion.value(mid + ENTER), 400.),
            (150., 0.)
        );
        assert_eq!(information_extent(150., 1., 120.), (120., 36.));
    }
}
