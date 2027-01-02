//! The banner for a new notification, and the grouped notification center with unread tracking
//! and Do Not Disturb. Rendering alone cannot invoke actions.
use super::popover::{self, Origin};
use crate::notifications::{Action, Handle, Notice};
use bd_gui::ui::{Context, Div, Window, WindowHandle, div, prelude::*, px};
use bd_gui::{
    ActionAvailability, ButtonVariant, Corner, DesktopRole, DesktopSurface, LogicalSize, Role,
    action_button, card, col, color, keyboard_group, presence, row, section_label,
};
use std::time::{Duration, Instant};

/// Longest a banner stays without being pointed at, unless it is critical.
const BANNER: Duration = Duration::from_secs(10);
/// How long it waits after the pointer leaves.
const LINGER: Duration = Duration::from_secs(2);
const BANNER_SIZE: (f32, f32) = (420., 260.);

/// The newest notification, briefly. It never takes the keyboard.
pub(super) struct Banner {
    service: Handle,
    notice: Notice,
    /// Others nobody has looked at yet.
    more: usize,
    place: Place,
    clock_24h: bool,
    hovered: bool,
}
/// Where banners appear: under the clock island, or in a corner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Place {
    Clock,
    TopCorner,
    #[default]
    BottomCorner,
}
impl bd_gui::ui::Render for Banner {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let card = notice_card(&self.notice, &self.service, true, self.clock_24h)
            .when(self.more > 0, |d| {
                d.child(
                    div()
                        .text_size(px(12.))
                        .text_color(color(Role::Muted))
                        .child(format!("and {} more", self.more)),
                )
            })
            .on_hover(cx.listener(|view, hovered: &bool, _, _| view.hovered = *hovered))
            // Only the card itself takes clicks, and none while it leaves.
            .child(
                bd_gui::ui::canvas(
                    |_, _, _| (),
                    |card, (), window, cx| {
                        if presence::is_open(window, cx) {
                            bd_gui::runtime::set_input_bounds(window, &[card]);
                        }
                    },
                )
                .absolute()
                .inset_0(),
            );
        let bottom = self.place == Place::BottomCorner;
        let content = col()
            .size_full()
            .when(bottom, |d| d.justify_end())
            .child(card);
        presence::present(content, popover::slide(bottom), window, cx)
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
    clock_24h: bool,
    focus: bd_gui::ui::FocusHandle,
    pub service: Handle,
}
impl bd_gui::ui::Render for HistoryView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
                                .font_weight(bd_gui::ui::FontWeight::SEMIBOLD)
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
                group_box =
                    group_box.child(notice_card(notice, &self.service, false, self.clock_24h));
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
                            .child(source(&h.notice, self.clock_24h)),
                    )
                    .child(
                        div()
                            .font_weight(bd_gui::ui::FontWeight::MEDIUM)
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
            .track_focus(&self.focus)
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
                                .on_click(|_, w, cx| presence::dismiss(w, cx)),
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
        popover::present(content, Some(popover::slide(self.bottom)), true, window, cx)
    }
}

/// Who sent it and when.
fn source(notice: &Notice, clock_24h: bool) -> String {
    let time = crate::services::calendar::format_time_and_date(
        notice.at.hour(),
        notice.at.minute(),
        notice.at.date(),
        clock_24h,
        crate::panel_layout::DateFormat::None,
    );
    let app = match notice.app.as_str() {
        "" => "System",
        app => app,
    };
    format!("{app} · {time}")
}

fn notice_card(
    notice: &Notice,
    service: &Handle,
    banner: bool,
    clock_24h: bool,
) -> bd_gui::ui::Stateful<Div> {
    let id = notice.id;
    let revision = notice.revision;
    let invoke = |key: &str| {
        let (client, key) = (service.clone(), key.to_owned());
        move |_: &bd_gui::ui::ClickEvent, _: &mut Window, cx: &mut bd_gui::ui::App| {
            cx.stop_propagation();
            client.send(Action::Invoke {
                id,
                revision,
                key: key.clone(),
            });
        }
    };
    let buttons: Vec<_> = notice
        .buttons()
        .take(if banner { 2 } else { 8 })
        .enumerate()
        .map(|(i, button)| {
            div().id(("notice-action", i)).child(action_button(
                "invoke",
                button.label.clone(),
                ButtonVariant::Secondary,
                ActionAvailability::Ready,
                invoke(&button.key),
            ))
        })
        .collect();
    let dismiss = service.clone();
    card()
        .id(("notice", id as usize))
        .relative()
        .p_3()
        .flex()
        .flex_col()
        .gap_1()
        .text_color(color(Role::Body))
        .when(banner, |d| {
            d.bg(bd_gui::canvas_bg())
                .rounded(px(16.))
                .border_1()
                .border_color(color(if notice.critical {
                    Role::Alert
                } else {
                    Role::Border
                }))
        })
        .when_some(notice.main_action(), |d, key| {
            d.cursor_pointer().on_click(invoke(key))
        })
        .child(
            row()
                .justify_between()
                .items_center()
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(color(Role::Muted))
                        .child(source(notice, clock_24h)),
                )
                .child(
                    bd_gui::icon_button("dismiss", bd_gui::Icon::Close, "Dismiss", false).on_click(
                        move |_, _, cx| {
                            cx.stop_propagation();
                            dismiss.send(Action::Dismiss { id, revision });
                        },
                    ),
                ),
        )
        .child(
            div()
                .text_size(px(15.))
                .font_weight(bd_gui::ui::FontWeight::SEMIBOLD)
                .child(notice.summary.clone()),
        )
        .when(!notice.body.is_empty(), |d| {
            d.child(
                div()
                    .text_size(px(13.))
                    .max_h(px(if banner { 80. } else { 180. }))
                    .overflow_hidden()
                    .child(notice.body.clone()),
            )
        })
        .when(!buttons.is_empty(), |d| {
            d.child(row().flex_wrap().gap_1().children(buttons))
        })
}

/// Panel-owned surface lifecycle. A banner never reserves work area.
#[derive(Default)]
pub(super) struct Surfaces {
    banner: Option<WindowHandle<Banner>>,
    opening_banner: bool,
    /// What the banner shows, and until when. Critical ones have no end.
    showing: Option<(Notice, Option<Instant>)>,
    /// Each notification is announced once.
    announced: u64,
    history: Option<WindowHandle<HistoryView>>,
    opening_history: bool,
    place: Place,
    clock_24h: bool,
}
impl Surfaces {
    pub(super) fn is_history_open(&self) -> bool {
        self.history.is_some() || self.opening_history
    }
    /// Follow the saved bar layout.
    pub(super) fn arrange(
        &mut self,
        split: bool,
        bottom_bar: bool,
        clock_24h: bool,
        cx: &mut Context<super::panel::Panel>,
    ) {
        let place = match (split, bottom_bar) {
            (true, _) => Place::Clock,
            (false, true) => Place::TopCorner,
            (false, false) => Place::BottomCorner,
        };
        self.clock_24h = clock_24h;
        if self.place != place {
            self.place = place;
            if let Some(handle) = self.banner.take() {
                let _ = handle.update(cx, |_, w, _| w.remove_window());
            }
        }
    }
    pub(super) fn refresh(&mut self, service: &Handle, cx: &mut Context<super::panel::Panel>) {
        let snapshot = service.snapshot();
        let now = Instant::now();
        if let Some(handle) = self.history
            && handle.update(cx, |_, _, cx| cx.notify()).is_err()
        {
            self.history = None;
        }
        // With history open, a new notification is already in view.
        let reading = popover::is_open(self.history, cx);
        if reading && snapshot.unread > 0 {
            service.send(Action::MarkRead);
        }
        if let Some(newest) = snapshot.active.last()
            && newest.revision > self.announced
        {
            self.announced = newest.revision;
            let end = newest
                .expires
                .map_or(now + BANNER, |at| at.min(now + BANNER));
            self.showing = Some((newest.clone(), (!newest.critical).then_some(end)));
        }
        let hovered = self.banner.is_some_and(|handle| {
            handle
                .update(cx, |view, window, cx| {
                    // Leaving the whole surface is not reported to the card.
                    view.hovered &= window.is_window_hovered();
                    view.hovered && presence::is_open(window, cx)
                })
                .unwrap_or(false)
        });
        if hovered && let Some((notice, end)) = &mut self.showing {
            *end = end.map(|at| at.max(now + LINGER));
            service.send(Action::Hold {
                revision: notice.revision,
                until: now + LINGER,
            });
        }
        let quiet = snapshot.dnd || reading;
        self.showing = self.showing.take().filter(|(notice, end)| {
            !quiet
                && end.is_none_or(|at| now < at)
                && snapshot
                    .active
                    .iter()
                    .any(|n| n.revision == notice.revision)
        });
        let Some((notice, _)) = self.showing.clone() else {
            popover::dismiss(self.banner, cx);
            return;
        };
        let more = snapshot.unread.saturating_sub(1);
        let shown = self.banner.is_some_and(|handle| {
            handle
                .update(cx, |view, window, cx| {
                    if view.notice != notice || view.more != more {
                        (view.notice, view.more) = (notice.clone(), more);
                        cx.notify();
                    }
                    presence::recall(window, cx);
                })
                .is_ok()
        });
        if !shown && !self.opening_banner {
            self.open_banner(service, notice, more, cx);
        }
    }
    fn open_banner(
        &mut self,
        service: &Handle,
        notice: Notice,
        more: usize,
        cx: &mut Context<super::panel::Panel>,
    ) {
        let (place, clock_24h) = (self.place, self.clock_24h);
        let Some(options) = banner_options(place) else {
            return;
        };
        let service = service.clone();
        self.opening_banner = true;
        let opening = cx.open_window(options, move |_, cx| {
            cx.new(|_| Banner {
                service,
                notice,
                more,
                place,
                clock_24h,
                hovered: false,
            })
        });
        cx.spawn(async move |weak, cx| {
            let result = opening.await;
            let _ = weak.update(cx, |panel, cx| {
                let surfaces = &mut panel.notification_surfaces;
                surfaces.opening_banner = false;
                match result {
                    Ok(handle) if surfaces.place == place => surfaces.banner = Some(handle),
                    Ok(handle) => {
                        let _ = handle.update(cx, |_, w, _| w.remove_window());
                    }
                    Err(error) => {
                        surfaces.showing = None;
                        eprintln!("Could not show a notification: {error}");
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn close_history(&mut self, cx: &mut Context<super::panel::Panel>) {
        popover::dismiss(self.history, cx);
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
        if popover::toggle(self.history, cx) {
            return;
        }
        service.send(Action::MarkRead);
        let snapshot = service.snapshot();
        let inline = self.place == Place::Clock;
        let height = if inline {
            (140. + 112. * snapshot.active.len() as f32 + 70. * snapshot.history.len() as f32)
                .clamp(190., 560.)
        } else {
            560.
        };
        let options = origin.options_with_keyboard(
            "org.babydragon.notifications",
            460.,
            height,
            bd_gui::LayerKeyboard::Exclusive,
        );
        let service = service.clone();
        let clock_24h = self.clock_24h;
        self.opening_history = true;
        let opening = cx.open_window(options, move |window, cx| {
            cx.new(|cx| {
                let focus = cx.focus_handle();
                window.focus(&focus, cx);
                presence::leave_with_focus(window, cx, |_, _| true);
                HistoryView {
                    service,
                    bottom: origin.bottom,
                    inline,
                    clock_24h,
                    focus,
                }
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

fn banner_options(place: Place) -> Option<bd_gui::ui::WindowOptions> {
    let size = LogicalSize::try_new(BANNER_SIZE.0, BANNER_SIZE.1).ok()?;
    let surface = if place == Place::Clock {
        // Centred below the clock, wherever windows are allowed to go.
        DesktopSurface::try_new(
            "org.babydragon.toast",
            DesktopRole::EdgeOverlay {
                edge: bd_gui::Edge::Top,
                margin: super::panel::BELOW_CLOCK,
                size,
            },
        )
        .ok()?
        .with_transparent(true)
        .with_exclusive_zone(-1.)
        .ok()?
    } else {
        DesktopSurface::try_new(
            "org.babydragon.toast",
            DesktopRole::Notification {
                corner: if place == Place::BottomCorner {
                    Corner::BottomRight
                } else {
                    Corner::TopRight
                },
                size,
            },
        )
        .ok()?
        .with_transparent(true)
        .with_margins(bd_gui::LayerMargins::try_new(12., 12., 12., 12.).ok()?)
    };
    surface.options(None).ok()
}
