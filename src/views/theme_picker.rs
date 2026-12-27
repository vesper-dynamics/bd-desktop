//! Explicit palette chooser; preview swatches never change appearance.
use bd_gui::{
    ActionAvailability, ButtonVariant, DesktopRole, DesktopSurface, DesktopTheme, LogicalSize,
    Role, action_button, col, color, keyboard_group, row, section_label,
};
use gpui::{Context, Window, WindowHandle, div, prelude::*, px};

struct ThemeView;
impl gpui::Render for ThemeView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let current = bd_gui::active_theme();
        keyboard_group(col())
            .size_full()
            .p_3()
            .bg(bd_gui::canvas_bg())
            .text_color(color(Role::Body))
            .child(
                row()
                    .justify_between()
                    .child(section_label("Baby Dragon appearance"))
                    .child(action_button(
                        "close-theme",
                        "Close",
                        ButtonVariant::Secondary,
                        ActionAvailability::Ready,
                        |_, w, _| w.remove_window(),
                    )),
            )
            .child("Select a palette to update all running Baby Dragon GUI apps.")
            .when_some(bd_gui::theme_sync_error(cx), |d, error| {
                d.child(div().text_color(color(Role::Error)).child(error))
            })
            .child(
                div()
                    .id("themes")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(DesktopTheme::ALL.into_iter().enumerate().map(|(i, theme)| {
                        let p = theme.palette();
                        row()
                            .id(("palette-row", i))
                            .child(
                                div()
                                    .w(px(80.))
                                    .h(px(25.))
                                    .rounded_md()
                                    .bg(p.canvas)
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .px_2()
                                    .border_1()
                                    .border_color(p.border)
                                    .children(
                                        [p.panel, p.accent, p.success, p.error]
                                            .map(|ink| div().size(px(12.)).rounded_sm().bg(ink)),
                                    ),
                            )
                            .child(action_button(
                                "select",
                                theme.label(),
                                if theme == current {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Secondary
                                },
                                ActionAvailability::Ready,
                                move |_, _, app| {
                                    bd_gui::choose_shared_theme(app, theme);
                                },
                            ))
                    })),
            )
    }
}
#[derive(Default)]
pub(super) struct ThemeSurface {
    handle: Option<WindowHandle<ThemeView>>,
    opening: bool,
}
impl ThemeSurface {
    pub(super) fn refresh(&mut self, cx: &mut Context<super::panel::Panel>) {
        if let Some(h) = self.handle.take()
            && h.update(cx, |_, _, cx| cx.notify()).is_ok()
        {
            self.handle = Some(h);
        }
    }
    pub(super) fn open(&mut self, cx: &mut Context<super::panel::Panel>) {
        if self.opening {
            return;
        }
        if let Some(h) = self.handle.take()
            && h.update(cx, |_, w, _| w.activate_window()).is_ok()
        {
            self.handle = Some(h);
            return;
        }
        let options = DesktopSurface::new(
            "org.babydragon.appearance",
            DesktopRole::Launcher(LogicalSize::new(410., 540.).unwrap()),
        )
        .unwrap()
        .options(None)
        .unwrap();
        self.opening = true;
        let opening = cx.open_window(options, |_, cx| cx.new(|_| ThemeView));
        cx.spawn(async move |weak, cx| {
            let result = opening.await;
            let _ = weak.update(cx, |panel, cx| {
                panel.theme_surface.opening = false;
                if let Ok(h) = result {
                    panel.theme_surface.handle = Some(h);
                }
                cx.notify();
            });
        })
        .detach();
    }
}
