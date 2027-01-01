//! Synthetic ordinary-window reference for service views, without any host adapters.
use super::{calendar::Calendar, status::StatusView};
use bd_gui::ui::{Context, Entity, Window, div, prelude::*, px};
/// Actual media, calendar and status views with fixed sample status, no service I/O.
pub struct ServicePreview {
    calendar: Entity<Calendar>,
    status: Entity<StatusView>,
    media: crate::services::media::Handle,
}
impl ServicePreview {
    /// Construct synthetic view data without starting threads or creating effects.
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            calendar: cx.new(|_| Calendar {
                panel_origin: None,
                focus: None,
                month: jiff::civil::Date::new(2024, 2, 1).unwrap(),
                selected: jiff::civil::Date::new(2024, 2, 14).unwrap(),
            }),
            status: cx.new(|_| StatusView::fixture()),
            media: crate::services::media::Handle::fixture(),
        }
    }
}
impl bd_gui::ui::Render for ServicePreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .p_3()
            .gap_2()
            .bg(bd_gui::canvas_bg())
            .child(
                div()
                    .h(px(44.))
                    .child(super::media::preview_strip(&self.media)),
            )
            .child(
                bd_gui::row()
                    .flex_1()
                    .min_h(px(0.))
                    .child(div().w(px(360.)).h_full().child(self.calendar.clone()))
                    .child(div().flex_1().h_full().child(self.status.clone())),
            )
    }
}
