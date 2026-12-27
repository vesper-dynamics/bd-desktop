//! On-demand, read-only local calendar surface.
use crate::services::calendar::{month_grid, month_title, move_month};
use bd_gui::{
    ActionAvailability, ButtonVariant, DesktopRole, DesktopSurface, LogicalSize, Role,
    action_button, col, color, keyboard_group, row,
};
use gpui::{Context, Window, WindowHandle, div, prelude::*, px};
use jiff::{Zoned, civil::Date};

pub(super) struct Calendar {
    pub(super) month: Date,
}
impl gpui::Render for Calendar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let today = Zoned::now().date();
        let same = self.month.year() == today.year() && self.month.month() == today.month();
        let mut content = keyboard_group(col())
            .size_full()
            .p_3()
            .bg(bd_gui::canvas_bg())
            .text_color(color(Role::Body))
            .child(
                row()
                    .justify_between()
                    .child(action_button(
                        "prev",
                        "‹",
                        ButtonVariant::Secondary,
                        ActionAvailability::Ready,
                        cx.listener(|this, _, _, cx| {
                            this.month = move_month(this.month, -1);
                            cx.notify();
                        }),
                    ))
                    .child(div().text_size(px(17.)).child(month_title(self.month)))
                    .child(action_button(
                        "next",
                        "›",
                        ButtonVariant::Secondary,
                        ActionAvailability::Ready,
                        cx.listener(|this, _, _, cx| {
                            this.month = move_month(this.month, 1);
                            cx.notify();
                        }),
                    )),
            )
            .child(
                row()
                    .gap_1()
                    .children(["M", "T", "W", "T", "F", "S", "S"].map(|day| {
                        div()
                            .flex_1()
                            .text_center()
                            .text_color(color(Role::Muted))
                            .child(day)
                    })),
            );
        for week in month_grid(self.month).as_chunks::<7>().0 {
            content = content.child(row().gap_1().children(week.iter().map(|day| {
                div()
                    .flex_1()
                    .h(px(34.))
                    .text_center()
                    .rounded_md()
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(same && *day == Some(today.day()), |d| {
                        d.bg(color(Role::Focus)).text_color(color(Role::Accent))
                    })
                    .child(day.map_or(String::new(), |d| d.to_string()))
            })));
        }
        content.child(
            row()
                .justify_between()
                .child(action_button(
                    "today",
                    "Today",
                    ButtonVariant::Primary,
                    ActionAvailability::Ready,
                    cx.listener(|this, _, _, cx| {
                        this.month = Zoned::now().date();
                        cx.notify();
                    }),
                ))
                .child(action_button(
                    "close-calendar",
                    "Close",
                    ButtonVariant::Secondary,
                    ActionAvailability::Ready,
                    |_, w, _| w.remove_window(),
                )),
        )
    }
}
#[derive(Default)]
pub(super) struct CalendarSurface {
    handle: Option<WindowHandle<Calendar>>,
    opening: bool,
}
impl CalendarSurface {
    pub(super) fn open(&mut self, cx: &mut Context<super::panel::Panel>) {
        if self.opening {
            return;
        }
        if let Some(handle) = self.handle.take()
            && handle.update(cx, |_, w, _| w.activate_window()).is_ok()
        {
            self.handle = Some(handle);
            return;
        }
        let options = DesktopSurface::new(
            "org.babydragon.calendar",
            DesktopRole::Launcher(LogicalSize::new(360., 370.).unwrap()),
        )
        .unwrap()
        .options(None)
        .unwrap();
        self.opening = true;
        let opening = cx.open_window(options, |_, cx| {
            cx.new(|_| Calendar {
                month: Zoned::now().date(),
            })
        });
        cx.spawn(async move |weak, cx| {
            let result = opening.await;
            let _ = weak.update(cx, |panel, cx| {
                panel.calendar.opening = false;
                if let Ok(handle) = result {
                    panel.calendar.handle = Some(handle);
                }
                cx.notify();
            });
        })
        .detach();
    }
}
