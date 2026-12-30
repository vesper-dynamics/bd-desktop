//! Bounded private tray view; each click produces one typed activation intent.
use super::popover::Origin;
use crate::services::tray::{Entry, Handle};
use bd_gui::{
    ActionAvailability, ButtonVariant, Role, action_button, col, color, keyboard_group, row,
    section_label,
};
use gpui::{Context, Div, Window, WindowHandle, div, prelude::*, px};
fn icon(entry: &Entry) -> impl IntoElement {
    if let Some(path) = &entry.icon {
        gpui::img(path.clone()).size(px(18.)).into_any_element()
    } else {
        div()
            .text_color(color(Role::Accent))
            .child("◇")
            .into_any_element()
    }
}
struct TrayTooltip(String);
impl gpui::Render for TrayTooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(color(Role::Border))
            .bg(color(Role::Panel))
            .text_color(color(Role::Body))
            .child(self.0.clone())
    }
}
pub(super) fn strip(handle: &Handle, cx: &mut Context<super::panel::Panel>) -> Div {
    let snapshot = handle.snapshot();
    let mut strip = row().gap_1().items_center();
    for (i, item) in snapshot.entries.iter().take(3).enumerate() {
        let client = handle.clone();
        let id = item.id.clone();
        let title = item.title.clone();
        strip = strip.child(
            div()
                .id(("tray-item", i))
                .role(gpui::Role::Button)
                .aria_label(item.title.clone())
                .tab_index(0)
                .w(px(28.))
                .h(px(28.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_md()
                .cursor_pointer()
                .hover(|d| d.bg(color(Role::Hover)))
                .focus_visible(|d| d.bg(color(Role::Focus)))
                .tooltip(move |_, cx| cx.new(|_| TrayTooltip(title.clone())).into())
                .child(icon(item))
                .on_click(move |_, _, _| {
                    client.activate(id.clone());
                }),
        );
    }
    if snapshot.entries.len() <= 3 {
        return strip;
    }
    let service = handle.clone();
    strip.child(action_button(
        "tray",
        if snapshot.status.is_empty() {
            format!("+{}", snapshot.entries.len() - 3)
        } else {
            "More".into()
        },
        ButtonVariant::Ghost,
        ActionAvailability::Ready,
        cx.listener(move |p, e, w, cx| {
            let origin = p.menu_origin(e, w, cx);
            p.close_for_tray(cx);
            p.tray_surface.open(&service, origin, cx)
        }),
    ))
}
struct TrayView {
    bottom: bool,
    service: Handle,
}
impl gpui::Render for TrayView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let snapshot = self.service.snapshot();
        let content = keyboard_group(col())
            .size_full()
            .p_3()
            .bg(bd_gui::canvas_bg())
            .text_color(color(Role::Body))
            .child(
                row()
                    .justify_between()
                    .child(section_label("Background apps"))
                    .child(action_button(
                        "close-tray",
                        "Close",
                        ButtonVariant::Secondary,
                        ActionAvailability::Ready,
                        |_, w, _| w.remove_window(),
                    )),
            )
            .when(!snapshot.status.is_empty(), |d| {
                d.child(snapshot.status.clone())
            })
            .when(snapshot.entries.is_empty(), |d| {
                d.child("No registered tray items")
            })
            .child(
                div()
                    .id("tray-items")
                    .flex_1()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(snapshot.entries.iter().enumerate().map(|(i, item)| {
                        let service = self.service.clone();
                        let id = item.id.clone();
                        row()
                            .id(("tray-row", i))
                            .child(icon(item))
                            .child(div().flex_1().child(item.title.clone()))
                            .child(action_button(
                                "activate",
                                "Open",
                                ButtonVariant::Secondary,
                                ActionAvailability::Ready,
                                move |_, _, _| {
                                    service.activate(id.clone());
                                },
                            ))
                    })),
            );
        super::popover::reveal(content, Some(self.bottom), true)
    }
}
#[derive(Default)]
pub(super) struct TraySurface {
    handle: Option<WindowHandle<TrayView>>,
    opening: bool,
}
impl TraySurface {
    pub(super) fn is_open(&self) -> bool {
        self.handle.is_some() || self.opening
    }
    pub(super) fn close(&mut self, cx: &mut Context<super::panel::Panel>) {
        if let Some(h) = self.handle.take() {
            let _ = h.update(cx, |_, w, _| w.remove_window());
        }
    }
    pub(super) fn refresh(&mut self, cx: &mut Context<super::panel::Panel>) {
        if let Some(h) = self.handle.take()
            && h.update(cx, |_, _, cx| cx.notify()).is_ok()
        {
            self.handle = Some(h);
        }
    }
    pub(super) fn open(
        &mut self,
        service: &Handle,
        origin: Origin,
        cx: &mut Context<super::panel::Panel>,
    ) {
        if self.opening {
            return;
        }
        if let Some(h) = self.handle.take()
            && h.update(cx, |_, w, _| w.remove_window()).is_ok()
        {
            return;
        }
        let options = origin.options("org.babydragon.tray", 360., 420.);
        let service = service.clone();
        self.opening = true;
        let opening = cx.open_window(options, move |_, cx| {
            cx.new(|_| TrayView {
                service,
                bottom: origin.bottom,
            })
        });
        cx.spawn(async move |weak, cx| {
            let result = opening.await;
            let _ = weak.update(cx, |p, cx| {
                p.tray_surface.opening = false;
                if let Ok(h) = result {
                    p.tray_surface.handle = Some(h);
                }
                cx.notify();
            });
        })
        .detach();
    }
}
