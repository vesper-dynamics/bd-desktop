//! Panel-origin geometry and restrained, one-shot presentation.
//! All sizes and anchor offsets are logical pixels on the panel's output.
use bd_gui::{DesktopRole, DesktopSurface, LogicalSize, Role, color};
use gpui::{
    Animation, AnimationExt, App, IntoElement, Styled, Window, WindowBackgroundAppearance,
    WindowBounds, WindowKind, div, layer_shell::Anchor, prelude::*, px, size,
};

const GAP: f32 = 4.;
const INSET: f32 = 8.;

#[derive(Clone, Copy, Debug)]
pub(super) struct Origin {
    pub bottom: bool,
    reserve: bool,
    /// How far the panel reaches in from its edge, including any floating gap.
    depth: f32,
    width: f32,
    height: f32,
    x: f32,
}

impl Origin {
    /// The same output-centered palette anchor for keyboard and dock invocation.
    pub fn centered(bottom: bool, reserve: bool, depth: f32, width: i32, height: i32) -> Self {
        let width = width.max(1) as f32;
        Self {
            bottom,
            reserve,
            depth,
            width,
            height: height.max(1) as f32,
            x: width / 2.,
        }
    }

    pub fn at_center(mut self) -> Self {
        self.x = self.width / 2.;
        self
    }

    pub fn from_position(
        bottom: bool,
        reserve: bool,
        depth: f32,
        output: Option<(i32, i32)>,
        position: gpui::Point<gpui::Pixels>,
        window: &Window,
        cx: &App,
    ) -> Self {
        let viewport = window.viewport_size();
        let display = window
            .display(cx)
            .or_else(|| cx.primary_display())
            .map(|d| d.bounds().size);
        let (width, height) = output.map_or_else(
            || {
                display.map_or((f32::from(viewport.width), 800.), |s| {
                    (f32::from(s.width), f32::from(s.height))
                })
            },
            |(w, h)| (w as f32, h as f32),
        );
        // Full-width panels begin at zero; the dock is centered by layer-shell.
        let panel_offset = ((width - f32::from(viewport.width)) / 2.).max(0.);
        let (width, height) = (width.max(1.), height.max(1.));
        Self {
            bottom,
            reserve,
            depth,
            width,
            height,
            x: (panel_offset + f32::from(position.x)).clamp(0., width),
        }
    }

    fn geometry(self, desired_w: f32, desired_h: f32) -> (f32, f32, f32, f32) {
        let width = desired_w.min((self.width - 2. * INSET).max(1.));
        let height = desired_h.min((self.height - self.depth - 2. * GAP).max(1.));
        let max_left = (self.width - width - INSET).max(0.);
        let min_left = INSET.min(max_left);
        let left = (self.x - width / 2.).clamp(min_left, max_left);
        // Zero exclusive-zone surfaces already respect the reserved work area.
        let margin = GAP + if self.reserve { 0. } else { self.depth };
        (width, height, left, margin)
    }

    pub fn options(self, id: &str, width: f32, height: f32) -> gpui::WindowOptions {
        let (w, h, left, margin) = self.geometry(width, height);
        let mut options =
            DesktopSurface::new(id, DesktopRole::Launcher(LogicalSize::new(w, h).unwrap()))
                .unwrap()
                .options(None)
                .unwrap();
        if let Some(WindowBounds::Windowed(bounds)) = &mut options.window_bounds {
            bounds.size = size(px(w), px(h));
        }
        if let WindowKind::LayerShell(layer) = &mut options.kind {
            layer.anchor = Anchor::LEFT
                | if self.bottom {
                    Anchor::BOTTOM
                } else {
                    Anchor::TOP
                };
            layer.margin = Some(if self.bottom {
                (px(0.), px(0.), px(margin), px(left))
            } else {
                (px(margin), px(0.), px(0.), px(left))
            });
        }
        options.window_background = WindowBackgroundAppearance::Transparent;
        options
    }
}

/// A short slide away from the panel plus opacity. GPUI honours reduce-motion
/// and stops requesting frames after the one-shot animation.
pub(super) fn reveal(
    content: impl IntoElement,
    bottom: Option<bool>,
    dismiss: bool,
) -> gpui::AnyElement {
    let Some(bottom) = bottom else {
        return content.into_any_element();
    };
    div()
        .size_full()
        .overflow_hidden()
        .when(dismiss, |d| {
            d.on_key_down(|event, window, cx| {
                if event.keystroke.key == "escape" && !window.default_prevented() {
                    window.prevent_default();
                    cx.stop_propagation();
                    window.remove_window();
                }
            })
        })
        .child(
            div()
                .relative()
                .size_full()
                .rounded(px(16.))
                .bg(bd_gui::canvas_bg())
                .overflow_hidden()
                .border_1()
                .border_color(color(Role::Border).opacity(0.75))
                .child(content)
                .with_animation(
                    "panel-popover-enter",
                    Animation::new(bd_gui::motion::ENTER).with_easing(gpui::ease_out_quint()),
                    move |d, progress| {
                        d.top(px(if bottom { 10. } else { -10. } * (1. - progress)))
                            .opacity(progress)
                    },
                ),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edge_and_click_geometry_are_clamped() {
        let mut origin = Origin {
            bottom: false,
            reserve: true,
            depth: 44.,
            width: 1280.,
            height: 800.,
            x: 60.,
        };
        assert_eq!(origin.geometry(540., 460.), (540., 460., 8., 4.));
        origin.x = 1240.;
        assert_eq!(origin.geometry(540., 460.), (540., 460., 732., 4.));
        origin.bottom = true;
        origin.reserve = false;
        let options = origin.options("org.babydragon.test", 540., 460.);
        let WindowKind::LayerShell(layer) = options.kind else {
            panic!()
        };
        assert_eq!(layer.anchor, Anchor::LEFT | Anchor::BOTTOM);
        assert_eq!(layer.margin, Some((px(0.), px(0.), px(48.), px(732.))));
        assert_eq!(layer.exclusive_zone, Some(px(0.)));
        origin.depth = 54.;
        assert_eq!(
            origin.geometry(540., 460.).3,
            58.,
            "clear of a floating dock"
        );
        origin.depth = 44.;
        origin.width = 400.;
        origin.height = 300.;
        assert_eq!(origin.geometry(540., 460.), (384., 248., 8., 48.));
    }
}
