//! Ordinary local Activity Book app. No automatic opening, taskbar applet,
//! network, model, or system effects. User explicitly pauses or erases history.
use crate::activity_book::{now_ms, user_store};
use bd_collaboration::book::{Book, BookEvent, BookStore, Observation, Service};
use bd_gui::{
    ActionAvailability, AppWindowSpec, ButtonVariant, Role, TextField, action_button, col, color,
    keyboard_group, row,
};
use gpui::{App, AppContext, Context, Entity, Window, div, prelude::*, px};
use std::time::Duration;

struct BookView {
    store: Option<BookStore>,
    book: Book,
    search: Entity<TextField>,
    notice: String,
    confirm_clear: bool,
    busy: bool,
}
impl BookView {
    fn new(fixture: bool, cx: &mut Context<Self>) -> Self {
        let store = if fixture { None } else { user_store() };
        let search = cx.new(|cx| {
            TextField::new(
                "Search activity",
                "Find apps, workspaces or events…",
                "",
                128,
                cx,
            )
            .unwrap()
        });
        cx.observe(&search, |_, _, cx| cx.notify()).detach();
        let mut book = Book::default();
        if fixture {
            let at = now_ms().saturating_sub(180_000);
            let _ = book.append(&[
                Observation {
                    at_ms: at,
                    event: BookEvent::BootObserved,
                },
                Observation {
                    at_ms: at + 10,
                    event: BookEvent::DesktopStarted,
                },
                Observation {
                    at_ms: at + 1_000,
                    event: BookEvent::AppOpened {
                        app: "Files".into(),
                    },
                },
                Observation {
                    at_ms: at + 20_000,
                    event: BookEvent::AppOpened { app: "Edit".into() },
                },
                Observation {
                    at_ms: at + 30_000,
                    event: BookEvent::AppFocused { app: "Edit".into() },
                },
                Observation {
                    at_ms: at + 50_000,
                    event: BookEvent::Workspace { number: 2 },
                },
                Observation {
                    at_ms: at + 80_000,
                    event: BookEvent::ServiceFailed {
                        service: Service::Network,
                    },
                },
                Observation {
                    at_ms: at + 85_000,
                    event: BookEvent::ServiceRecovered {
                        service: Service::Network,
                    },
                },
            ]);
        }
        let result = store.as_ref().map(BookStore::load);
        let mut notice = String::new();
        if let Some(result) = result {
            match result {
                Ok(saved) => book = saved,
                Err(_) => notice = "Activity could not be read. No history was changed.".into(),
            }
        }
        if let Some(store) = store.clone() {
            cx.spawn(async move |weak, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    let s = store.clone();
                    let result = cx
                        .background_executor()
                        .spawn(async move { s.load() })
                        .await;
                    if weak
                        .update(cx, |v, cx| {
                            if !v.busy {
                                match result {
                                    Ok(book) => {
                                        if book != v.book {
                                            v.book = book;
                                            cx.notify()
                                        }
                                    }
                                    Err(_) => {
                                        v.notice = "Activity could not be read.".into();
                                        cx.notify()
                                    }
                                }
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        Self {
            store,
            book,
            search,
            notice,
            confirm_clear: false,
            busy: false,
        }
    }
    fn apply(&mut self, clear: bool, cx: &mut Context<Self>) {
        if self.busy || (clear && !self.confirm_clear) {
            return;
        }
        let Some(store) = self.store.clone() else {
            return;
        };
        let paused = !self.book.paused();
        self.busy = true;
        self.confirm_clear = false;
        cx.spawn(async move |weak, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    store.update(|b| {
                        if clear {
                            b.clear(now_ms());
                        } else {
                            b.set_paused(paused, now_ms());
                        }
                        Ok(())
                    })
                })
                .await;
            let _ = weak.update(cx, |v, cx| {
                v.busy = false;
                match result {
                    Ok(book) => {
                        v.book = book;
                        v.notice = if clear {
                            "Activity cleared.".into()
                        } else {
                            String::new()
                        };
                    }
                    Err(_) => v.notice = "Could not save the change. Try again.".into(),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
fn stamp(ms: u64) -> String {
    jiff::Timestamp::from_millisecond(i64::try_from(ms).unwrap_or(i64::MAX))
        .map(|t| {
            t.to_zoned(jiff::tz::TimeZone::system())
                .strftime("%Y-%m-%d  %H:%M")
                .to_string()
        })
        .unwrap_or_else(|_| "Time unknown".into())
}
fn chrome(w: &Window) -> gpui::Div {
    use bd_gui::{Icon, drag_spacer, icon_button, icon_view, titlebar_shell};
    let client = matches!(w.window_decorations(), gpui::Decorations::Client { .. });
    let controls = w.window_controls();
    let maximized = w.is_maximized();
    titlebar_shell()
        .child(
            row()
                .gap_2()
                .h_full()
                .px_2()
                .child(icon_view(Icon::Review, 18., Role::Accent))
                .child("Activity")
                .when(client, |d| {
                    d.on_mouse_down(gpui::MouseButton::Left, |e, w, _| {
                        if e.click_count == 2 {
                            w.zoom_window()
                        } else {
                            w.start_window_move()
                        }
                    })
                    .on_mouse_down(gpui::MouseButton::Right, |e, w, _| {
                        w.show_window_menu(e.position)
                    })
                }),
        )
        .child(drag_spacer(client))
        .when(client, |d| {
            d.when(controls.minimize, |d| {
                d.child(
                    icon_button("minimize", Icon::Minimize, "Minimize", false)
                        .on_click(|_, w, _| w.minimize_window()),
                )
            })
            .when(controls.maximize, |d| {
                d.child(
                    icon_button(
                        "maximize",
                        if maximized {
                            Icon::Restore
                        } else {
                            Icon::Maximize
                        },
                        "Maximize or restore",
                        false,
                    )
                    .on_click(|_, w, _| w.zoom_window()),
                )
            })
            .child(
                icon_button("close-window", Icon::Close, "Close", false)
                    .on_click(|_, w, _| w.remove_window()),
            )
        })
}
impl gpui::Render for BookView {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let query = self.search.read(cx).text().to_lowercase();
        let matches: Vec<_> = self
            .book
            .rows()
            .iter()
            .rev()
            .filter(|r| r.event.summary().to_lowercase().contains(&query))
            .collect();
        let count = matches.len();
        let shown = count.min(200);
        let can_write = if self.store.is_some() && !self.busy {
            ActionAvailability::Ready
        } else {
            ActionAvailability::Disabled
        };
        let today = stamp(now_ms())
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_owned();
        let mut last_day = String::new();
        let mut timeline = div()
            .id("book-timeline")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_1()
            .when(matches.is_empty(), |d| {
                d.child(
                    div()
                        .text_color(color(Role::Muted))
                        .child("No matching activity yet."),
                )
            });
        for (index, event) in matches.into_iter().take(shown).enumerate() {
            let time = stamp(event.last_ms);
            let (day, hour) = time.split_once("  ").unwrap_or(("Time unknown", ""));
            if day != last_day {
                last_day = day.into();
                timeline = timeline.child(
                    div()
                        .text_size(px(14.))
                        .text_color(color(Role::Accent))
                        .pt_3()
                        .pb_1()
                        .child(if day == today {
                            "Today".to_owned()
                        } else {
                            day.to_owned()
                        }),
                );
            }
            timeline = timeline.child(
                row()
                    .id(("activity-entry", index))
                    .p_2()
                    .gap_3()
                    .bg(color(Role::Panel))
                    .rounded_md()
                    .child(
                        div()
                            .w(px(72.))
                            .flex_none()
                            .text_size(px(13.))
                            .text_color(color(Role::Muted))
                            .child(hour.to_owned()),
                    )
                    .child(div().flex_1().child(event.event.summary()))
                    .when(event.count > 1, |d| {
                        d.child(
                            div()
                                .text_size(px(12.))
                                .text_color(color(Role::Muted))
                                .child(format!(
                                    "{} times · since {}",
                                    event.count,
                                    stamp(event.first_ms)
                                )),
                        )
                    }),
            );
        }
        let body = col()
            .flex_1()
            .min_h(px(0.))
            .p_4()
            .gap_3()
            .child(
                row()
                    .justify_between()
                    .child(div().text_size(px(26.)).child("Your activity"))
                    .child(
                        row()
                            .gap_2()
                            .child(action_button(
                                "pause",
                                if self.book.paused() {
                                    "Resume recording"
                                } else {
                                    "Pause recording"
                                },
                                ButtonVariant::Secondary,
                                can_write,
                                cx.listener(|v, _, _, cx| v.apply(false, cx)),
                            ))
                            .child(action_button(
                                "clear",
                                "Clear history",
                                ButtonVariant::Secondary,
                                can_write,
                                cx.listener(|v, _, _, cx| {
                                    v.confirm_clear = true;
                                    cx.notify()
                                }),
                            )),
                    ),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(color(Role::Muted))
                    .child(if self.book.paused() {
                        "Recording paused"
                    } else {
                        "A private record of your desktop activity"
                    }),
            )
            .child(self.search.clone())
            .when(self.confirm_clear, |d| {
                d.child(
                    bd_gui::card().p_3().child(
                        col()
                            .gap_2()
                            .child("Clear this local activity book? This cannot be undone.")
                            .child(
                                row()
                                    .justify_end()
                                    .child(action_button(
                                        "cancel-clear",
                                        "Cancel",
                                        ButtonVariant::Secondary,
                                        ActionAvailability::Ready,
                                        cx.listener(|v, _, _, cx| {
                                            v.confirm_clear = false;
                                            cx.notify()
                                        }),
                                    ))
                                    .child(action_button(
                                        "confirm-clear",
                                        "Clear activity",
                                        ButtonVariant::Primary,
                                        can_write,
                                        cx.listener(|v, _, _, cx| v.apply(true, cx)),
                                    )),
                            ),
                    ),
                )
            })
            .child(timeline)
            .child(
                row()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(color(Role::Muted))
                            .child("Keeps the last 30 days on this computer"),
                    )
                    .when(count > shown, |d| {
                        d.child(format!("Showing {shown} of {count} entries"))
                    })
                    .when(self.book.omitted() > 0, |d| {
                        d.child(format!(
                            "{} older observations removed",
                            self.book.omitted()
                        ))
                    }),
            )
            .when(!self.notice.is_empty(), |d| d.child(self.notice.clone()));
        keyboard_group(div().relative())
            .size_full()
            .flex()
            .flex_col()
            .bg(bd_gui::canvas_bg())
            .text_color(color(Role::Body))
            .child(chrome(w))
            .child(bd_gui::divider_h())
            .child(body)
            .children(bd_gui::resize_grips(w))
    }
}

/// Open the real locally persisted activity book, or a synthetic read-only preview.
pub fn open_activity_book(cx: &mut App, fixture: bool) {
    let opening = cx.open_window(
        AppWindowSpec::standard("org.babydragon.activity")
            .unwrap()
            .options(cx, None),
        move |w, cx| {
            w.set_window_title("Activity");
            cx.new(|cx| BookView::new(fixture, cx))
        },
    );
    cx.spawn(async move |cx| match opening.await {
        Ok(_) => cx.update(|cx| cx.activate(true)),
        Err(e) => {
            eprintln!("Activity unavailable: {e}");
            cx.update(|cx| cx.quit())
        }
    })
    .detach();
}
