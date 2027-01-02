//! Panel-origin geometry and restrained, one-shot presentation.
//! All sizes and anchor offsets are logical pixels on the panel's output.
use bd_gui::ui::{
    Animation, AnimationExt, App, IntoElement, Styled, Window, WindowHandle, div, prelude::*, px,
};
use bd_gui::{Role, color, presence};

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
        position: bd_gui::ui::Point<bd_gui::ui::Pixels>,
        window: &Window,
        cx: &App,
    ) -> Self {
        let viewport = window.viewport_size();
        let display = bd_gui::runtime::window_display(window, cx).map(|d| d.logical_size);
        let (width, height) = output.map_or_else(
            || {
                display.map_or((f32::from(viewport.width), 800.), |s| {
                    (s.width(), s.height())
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

    pub fn options(self, id: &str, width: f32, height: f32) -> bd_gui::ui::WindowOptions {
        self.options_with_keyboard(id, width, height, bd_gui::LayerKeyboard::OnDemand)
    }

    pub fn options_with_keyboard(
        self,
        id: &str,
        width: f32,
        height: f32,
        keyboard: bd_gui::LayerKeyboard,
    ) -> bd_gui::ui::WindowOptions {
        let (w, h, left, margin) = self.geometry(width, height);
        crate::settings_panel::layer_options(id, self.bottom, left, margin, w, h, keyboard)
    }
    /// Full Settings around quick settings of this size, sharing its edges.
    pub fn grown(self, (width, height): (f32, f32)) -> crate::settings_panel::PanelRequest {
        let (from_w, from_h, from_left, margin) = self.geometry(width, height);
        let (w, h, left, _) = self.geometry(1120., 720.);
        crate::settings_panel::PanelRequest {
            bottom: self.bottom,
            left,
            margin,
            width: w,
            height: h,
            from: (from_left - left, from_w, from_h),
        }
    }
}

/// A short slide away from the panel plus opacity. GPUI honours reduce-motion
/// and stops requesting frames after the one-shot animation.
pub(super) fn reveal(
    content: impl IntoElement,
    bottom: Option<bool>,
    dismiss: bool,
) -> bd_gui::ui::AnyElement {
    let Some(bottom) = bottom else {
        return content.into_any_element();
    };
    closing(dismiss)
        .child(surface(content).with_animation(
            "panel-popover-enter",
            Animation::new(bd_gui::motion::ENTER).with_easing(bd_gui::ui::ease_out_quint()),
            move |d, progress| d.top(px(slide(bottom) * (1. - progress))).opacity(progress),
        ))
        .into_any_element()
}

/// A popover that opens out of its bar and returns to it, or fades in place when
/// `slide` is zero. Without one this is an ordinary window, drawn as it is.
/// Close it with `presence::dismiss`.
pub(super) fn present(
    content: impl IntoElement,
    slide: Option<f32>,
    escape: bool,
    window: &mut Window,
    cx: &mut App,
) -> bd_gui::ui::AnyElement {
    let Some(slide) = slide else {
        return content.into_any_element();
    };
    let moving = presence::present(surface(content), slide, window, cx);
    closing(escape).child(moving).into_any_element()
}

/// The start of that movement, just inside the bar.
pub(super) fn slide(bottom: bool) -> f32 {
    if bottom { 10. } else { -10. }
}

/// Close the popover behind this handle, if there is one.
pub(super) fn dismiss<V: bd_gui::ui::Render>(handle: Option<WindowHandle<V>>, cx: &mut App) {
    bd_gui::runtime::dismiss_surface(handle, cx);
}

/// Close an open popover or bring a leaving one back. False if it has gone.
pub(super) fn toggle<V: bd_gui::ui::Render>(handle: Option<WindowHandle<V>>, cx: &mut App) -> bool {
    bd_gui::runtime::toggle_surface(handle, cx)
}

/// Whether the popover behind this handle is there and staying.
pub(super) fn is_open<V: bd_gui::ui::Render>(
    handle: Option<WindowHandle<V>>,
    cx: &mut App,
) -> bool {
    bd_gui::runtime::is_surface_open(handle, cx)
}

fn surface(content: impl IntoElement) -> bd_gui::ui::Div {
    div()
        .relative()
        .size_full()
        .rounded(px(16.))
        .bg(bd_gui::canvas_bg())
        .overflow_hidden()
        .border_1()
        .border_color(color(Role::Border).opacity(0.75))
        .child(content)
}

fn closing(dismiss: bool) -> bd_gui::ui::Div {
    div().size_full().overflow_hidden().when(dismiss, |d| {
        d.on_key_down(|event, window, cx| {
            if event.keystroke.key == "escape" && !window.default_prevented() {
                window.prevent_default();
                cx.stop_propagation();
                presence::dismiss(window, cx);
            }
        })
    })
}

/// A stable element number for a device or service object, so that a replaced
/// one starts with fresh interaction state.
pub(super) fn identity(of: impl std::hash::Hash) -> u64 {
    use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
    BuildHasherDefault::<DefaultHasher>::default().hash_one(of)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bd_gui::ui::{WindowKind, layer_shell::Anchor};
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
        // On an ultrawide screen it stays under the icon, not across the desk.
        let wide = Origin {
            width: 3440.,
            height: 1440.,
            x: 3370.,
            ..origin
        };
        assert_eq!(wide.grown((420., 280.)).left, 3440. - 1120. - INSET);
        // Growing keeps quick settings exactly where it was, inside the panel.
        for x in [60., 640., 1240.] {
            origin.x = x;
            let grown = origin.grown((420., 260.));
            assert_eq!(grown.left + grown.from.0, origin.geometry(420., 260.).2);
            assert_eq!(
                crate::settings_panel::PanelRequest::parse(&grown.to_arg()),
                Some(grown)
            );
        }
        origin.x = 1240.;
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
