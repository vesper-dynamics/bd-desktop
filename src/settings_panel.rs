//! How quick settings grows into full Settings. The Settings process draws
//! the growing panel, so its pages can never take the shell down. Both sides
//! use this one description of the panel's place and of their short messages.
use bd_gui::ui::{
    WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, layer_shell::Anchor, px,
    size,
};
use futures_channel::mpsc::{UnboundedReceiver, unbounded};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Read, Write};

/// Settings to shell: the panel covers quick settings, which may now close.
pub const READY: &str = "ready";
/// Settings to shell: shrinking; show quick settings over it, then end it.
pub const BACK: &str = "back";
/// Either way: the panel is, or should become, an ordinary window.
pub const WINDOW: &str = "window";

/// Logical pixels on one output. The surface has its final place and size from
/// the start; only the visible part grows inside it, out of `from`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PanelRequest {
    /// Anchored to the bottom edge instead of the top.
    pub bottom: bool,
    /// Distance from the left edge.
    pub left: f32,
    /// Distance from the anchored edge.
    pub margin: f32,
    /// Final width.
    pub width: f32,
    /// Final height.
    pub height: f32,
    /// Quick settings: left edge inside the surface, width and height.
    pub from: (f32, f32, f32),
}
impl PanelRequest {
    /// The value for `bd-settings --panel`.
    pub fn to_arg(self) -> String {
        serde_json::to_string(&self).expect("plain numbers serialize")
    }
    /// Reject anything that is not a panel around its own starting point.
    pub fn parse(text: &str) -> Option<Self> {
        let r: Self = serde_json::from_str(text).ok()?;
        let (x, w, h) = r.from;
        let place = |v: f32| (0. ..=32768.).contains(&v);
        let extent = |v: f32| (1. ..=32768.).contains(&v);
        ([r.left, r.margin, x].into_iter().all(place)
            && [r.width, r.height, w, h].into_iter().all(extent)
            && x + w <= r.width + 1.
            && h <= r.height + 1.)
            .then_some(r)
    }
    /// Layer surface in the family of quick settings, so a click elsewhere
    /// dismisses it. It takes the keyboard, as a page full of fields should.
    pub fn options(self) -> WindowOptions {
        let mut options = layer_options(
            "org.babydragon.status",
            self.bottom,
            self.left,
            self.margin,
            self.width,
            self.height,
        );
        take_keyboard(&mut options);
        options
    }
}

/// Keys go to this surface while it is open.
pub(crate) fn take_keyboard(options: &mut WindowOptions) {
    if let WindowKind::LayerShell(layer) = &mut options.kind {
        layer.keyboard_interactivity = bd_gui::ui::layer_shell::KeyboardInteractivity::Exclusive;
    }
}

/// Transparent shell popover at a fixed place along one edge.
pub(crate) fn layer_options(
    id: &str,
    bottom: bool,
    left: f32,
    margin: f32,
    w: f32,
    h: f32,
) -> WindowOptions {
    use bd_gui::{DesktopRole, DesktopSurface, LogicalSize};
    let mut options =
        DesktopSurface::new(id, DesktopRole::Launcher(LogicalSize::new(w, h).unwrap()))
            .unwrap()
            .options(None)
            .unwrap();
    if let Some(WindowBounds::Windowed(bounds)) = &mut options.window_bounds {
        bounds.size = size(px(w), px(h));
    }
    if let WindowKind::LayerShell(layer) = &mut options.kind {
        layer.anchor = Anchor::LEFT | if bottom { Anchor::BOTTOM } else { Anchor::TOP };
        layer.margin = Some(if bottom {
            (px(0.), px(0.), px(margin), px(left))
        } else {
            (px(margin), px(0.), px(0.), px(left))
        });
    }
    options.window_background = WindowBackgroundAppearance::Transparent;
    options
}

/// Messages from the other side. The channel closes when that side is gone.
pub fn receive(from: impl Read + Send + 'static) -> UnboundedReceiver<String> {
    let (send, receive) = unbounded();
    std::thread::spawn(move || {
        for line in BufReader::new(from.take(4096)).lines() {
            if line.is_err() || send.unbounded_send(line.unwrap_or_default()).is_err() {
                return;
            }
        }
    });
    receive
}

/// Send one message; a vanished other side is reported by its own channel.
pub fn send(mut to: impl Write, message: &str) {
    let _ = writeln!(to, "{message}").and_then(|()| to.flush());
}

#[cfg(test)]
mod tests {
    use super::*;
    const PANEL: PanelRequest = PanelRequest {
        bottom: false,
        left: 152.,
        margin: 56.,
        width: 1120.,
        height: 720.,
        from: (700., 420., 260.),
    };
    #[test]
    fn request_survives_the_command_line_and_rejects_nonsense() {
        assert_eq!(PanelRequest::parse(&PANEL.to_arg()), Some(PANEL));
        for from in [(900., 420., 260.), (0., 0., 260.), (0., 420., 900.)] {
            assert_eq!(
                PanelRequest::parse(&PanelRequest { from, ..PANEL }.to_arg()),
                None
            );
        }
        assert_eq!(PanelRequest::parse("{}"), None);
    }
    #[test]
    fn messages_arrive_in_order_until_the_other_side_ends() {
        let mut pipe = Vec::new();
        send(&mut pipe, READY);
        send(&mut pipe, BACK);
        let mut lines = receive(std::io::Cursor::new(pipe));
        let mut seen = Vec::new();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while std::time::Instant::now() < until && seen.len() < 2 {
            if let Ok(line) = lines.try_recv() {
                seen.push(line);
            }
        }
        assert_eq!(seen, [READY, BACK]);
    }
}
