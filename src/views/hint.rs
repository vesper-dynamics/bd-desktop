//! The shell's one text tooltip, and clearing it when the pointer leaves.
use bd_gui::ui::{App, Context, MouseExitEvent, SharedString, Window, div, prelude::*, px};
use bd_gui::{Role, color};

pub(super) struct Hint {
    title: SharedString,
    detail: SharedString,
}
impl Hint {
    pub(super) fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            detail: Default::default(),
        }
    }
    /// Full identity of an app whose tile or row may be cut short.
    pub(super) fn app(app: &crate::catalog::Application) -> Self {
        let mut detail: Vec<&str> = Vec::new();
        for text in [app.generic_name.trim(), app.comment.trim()] {
            if !text.is_empty() && text != app.name && !detail.contains(&text) {
                detail.push(text);
            }
        }
        Self {
            title: app.name.clone().into(),
            detail: detail.join(" · ").into(),
        }
    }
}
impl bd_gui::ui::Render for Hint {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(320.))
            .px_2()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(color(Role::Border))
            .bg(color(Role::Panel))
            .text_color(color(Role::Body))
            .text_size(px(13.))
            .child(self.title.clone())
            .when(!self.detail.is_empty(), |d| {
                d.child(
                    div()
                        .text_size(px(11.))
                        .text_color(color(Role::Muted))
                        .child(self.detail.clone()),
                )
            })
    }
}

/// GPUI tooltips follow pointer motion only, so one shown as the pointer leaves
/// a layer surface would stay over its neighbours. End with motion outside.
pub(super) fn clear_on_exit(event: &MouseExitEvent, window: &mut Window, cx: &mut App) {
    let event = bd_gui::ui::MouseMoveEvent {
        position: bd_gui::ui::point(px(-1.), px(-1.)),
        pressed_button: event.pressed_button,
        modifiers: event.modifiers,
    };
    window.defer(cx, move |window, cx| {
        window.dispatch_event(bd_gui::ui::PlatformInput::MouseMove(event), cx);
    });
}
