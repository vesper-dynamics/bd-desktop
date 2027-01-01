//! On-demand, read-only local calendar surface with month/year navigation,
//! selectable dates, relative date summary, and full keyboard navigation.
use super::popover::{self, Origin};
use crate::services::calendar::{month_grid, month_title, move_days, move_month, selected_summary};
use bd_gui::ui::{Context, Window, WindowHandle, div, prelude::*, px};
use bd_gui::{
    ActionAvailability, ButtonVariant, Role, action_button, col, color, keyboard_group, presence,
    row,
};
use jiff::{Zoned, civil::Date};

pub(super) struct Calendar {
    pub(super) month: Date,
    pub(super) selected: Date,
    pub(super) panel_origin: Option<bool>,
    /// Held from the start in the shell, so Escape closes the popover.
    pub(super) focus: Option<bd_gui::ui::FocusHandle>,
}

impl Calendar {
    fn select(&mut self, date: Date, cx: &mut Context<Self>) {
        self.selected = date;
        self.month = date.first_of_month();
        cx.notify();
    }

    fn key(
        &mut self,
        event: &bd_gui::ui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.default_prevented() {
            return;
        }
        let mods = &event.keystroke.modifiers;
        if mods.control || mods.alt || mods.platform || mods.function {
            return;
        }
        let next = match event.keystroke.key.as_str() {
            "left" => Some(move_days(self.selected, -1)),
            "right" => Some(move_days(self.selected, 1)),
            "up" => Some(move_days(self.selected, -7)),
            "down" => Some(move_days(self.selected, 7)),
            "pageup" => Some(move_month(self.month, -1)),
            "pagedown" => Some(move_month(self.month, 1)),
            "t" => Some(Zoned::now().date()),
            _ => None,
        };
        if let Some(date) = next {
            window.prevent_default();
            cx.stop_propagation();
            self.select(date, cx);
        }
    }
}

impl bd_gui::ui::Render for Calendar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let today = Zoned::now().date();
        let same_today = self.month.year() == today.year() && self.month.month() == today.month();
        let same_selected = self.month.year() == self.selected.year()
            && self.month.month() == self.selected.month();
        let mut content = keyboard_group(col())
            .when_some(self.focus.as_ref(), |d, focus| d.track_focus(focus))
            .on_key_down(cx.listener(Self::key))
            .size_full()
            .p_3()
            .gap_1()
            .when(self.panel_origin.is_none(), |d| d.bg(bd_gui::canvas_bg()))
            .text_color(color(Role::Body))
            .child(
                row()
                    .justify_between()
                    .items_center()
                    .child(
                        row()
                            .gap_1()
                            .child(action_button(
                                "prev-year",
                                "«",
                                ButtonVariant::Ghost,
                                ActionAvailability::Ready,
                                cx.listener(|this, _, _, cx| {
                                    this.month = move_month(this.month, -12);
                                    cx.notify();
                                }),
                            ))
                            .child(action_button(
                                "prev",
                                "‹",
                                ButtonVariant::Secondary,
                                ActionAvailability::Ready,
                                cx.listener(|this, _, _, cx| {
                                    this.month = move_month(this.month, -1);
                                    cx.notify();
                                }),
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(bd_gui::ui::FontWeight::SEMIBOLD)
                            .child(month_title(self.month)),
                    )
                    .child(
                        row()
                            .gap_1()
                            .child(action_button(
                                "next",
                                "›",
                                ButtonVariant::Secondary,
                                ActionAvailability::Ready,
                                cx.listener(|this, _, _, cx| {
                                    this.month = move_month(this.month, 1);
                                    cx.notify();
                                }),
                            ))
                            .child(action_button(
                                "next-year",
                                "»",
                                ButtonVariant::Ghost,
                                ActionAvailability::Ready,
                                cx.listener(|this, _, _, cx| {
                                    this.month = move_month(this.month, 12);
                                    cx.notify();
                                }),
                            )),
                    ),
            )
            .child(
                row()
                    .gap_1()
                    .children(["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"].map(|day| {
                        div()
                            .flex_1()
                            .text_center()
                            .text_size(px(11.))
                            .text_color(color(Role::Muted))
                            .child(day)
                    })),
            );
        let year = self.month.year();
        let month = self.month.month();
        for (week_idx, week) in month_grid(self.month).as_chunks::<7>().0.iter().enumerate() {
            let mut week_row = row().gap_1();
            for (day_idx, day) in week.iter().enumerate() {
                let is_today = same_today && *day == Some(today.day());
                let is_selected = same_selected && *day == Some(self.selected.day());
                let cell_id = ("cal-day", week_idx * 7 + day_idx);
                if let Some(d) = *day
                    && let Ok(date) = Date::new(year, month, d)
                {
                    week_row = week_row.child(
                        div()
                            .id(cell_id)
                            .role(bd_gui::ui::A11yRole::Button)
                            .aria_label(selected_summary(date, today))
                            .tab_index(0)
                            .flex_1()
                            .h(px(32.))
                            .rounded_md()
                            .border_1()
                            .border_color(if is_selected {
                                color(Role::Accent)
                            } else {
                                bd_gui::ui::transparent_black()
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|el| el.bg(color(Role::Hover)))
                            .focus_visible(|el| el.border_color(color(Role::Accent)))
                            .when(is_today, |el| {
                                el.bg(color(Role::Focus))
                                    .text_color(color(Role::Accent))
                                    .font_weight(bd_gui::ui::FontWeight::SEMIBOLD)
                            })
                            .when(is_selected && !is_today, |el| el.bg(color(Role::Raised)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.select(date, cx);
                            }))
                            .child(d.to_string()),
                    );
                } else {
                    week_row = week_row.child(div().flex_1().h(px(32.)));
                }
            }
            content = content.child(week_row);
        }
        let content = content
            .child(
                div()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(color(Role::Raised))
                    .text_size(px(12.))
                    .text_color(color(Role::Body))
                    .child(selected_summary(self.selected, today)),
            )
            .child(
                row()
                    .justify_between()
                    .child(action_button(
                        "today",
                        "Today",
                        ButtonVariant::Primary,
                        ActionAvailability::Ready,
                        cx.listener(|this, _, _, cx| {
                            let now = Zoned::now().date();
                            this.select(now, cx);
                        }),
                    ))
                    .child(
                        bd_gui::icon_button("close-calendar", bd_gui::Icon::Close, "Close", false)
                            .on_click(|_, w, cx| presence::dismiss(w, cx)),
                    ),
            );
        popover::present(
            content,
            self.panel_origin.map(popover::slide),
            true,
            window,
            cx,
        )
    }
}

#[derive(Default)]
pub(super) struct CalendarSurface {
    handle: Option<WindowHandle<Calendar>>,
    opening: bool,
}

impl CalendarSurface {
    pub(super) fn is_open(&self) -> bool {
        self.handle.is_some() || self.opening
    }

    pub(super) fn close(&mut self, cx: &mut Context<super::panel::Panel>) {
        popover::dismiss(self.handle, cx);
    }

    pub(super) fn prune(&mut self, cx: &mut Context<super::panel::Panel>) {
        if let Some(handle) = self.handle
            && handle.update(cx, |_, _, _| {}).is_err()
        {
            self.handle = None;
        }
    }

    pub(super) fn open(&mut self, origin: Origin, cx: &mut Context<super::panel::Panel>) {
        if self.opening {
            return;
        }
        if popover::toggle(self.handle, cx) {
            return;
        }
        let options = origin.options_with_keyboard(
            "org.babydragon.calendar",
            360.,
            390.,
            bd_gui::LayerKeyboard::Exclusive,
        );
        self.opening = true;
        let opening = cx.open_window(options, move |window, cx| {
            let today = Zoned::now().date();
            cx.new(|cx| {
                let focus = cx.focus_handle();
                window.focus(&focus, cx);
                presence::leave_with_focus(window, cx, |_, _| true);
                Calendar {
                    month: today.first_of_month(),
                    selected: today,
                    panel_origin: Some(origin.bottom),
                    focus: Some(focus),
                }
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
