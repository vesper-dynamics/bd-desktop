//! Synthetic ordinary-window reference for service views, without any host adapters.
use super::{calendar::Calendar, status::StatusView};
use gpui::{Context, Entity, Window, div, prelude::*, px};
/// Actual calendar and status views with fixed sample status, no service I/O.
pub struct ServicePreview {
    calendar: Entity<Calendar>,
    status: Entity<StatusView>,
}
impl ServicePreview {
    /// Construct synthetic view data without starting threads or creating effects.
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            calendar: cx.new(|_| Calendar {
                month: jiff::civil::Date::new(2024, 2, 1).unwrap(),
            }),
            status: cx.new(|_| StatusView::fixture()),
        }
    }
}
impl gpui::Render for ServicePreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        bd_gui::row()
            .size_full()
            .p_3()
            .bg(bd_gui::canvas_bg())
            .child(div().w(px(360.)).h_full().child(self.calendar.clone()))
            .child(div().flex_1().h_full().child(self.status.clone()))
    }
}
