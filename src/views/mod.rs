//! GPUI shell views. Only the host opens layer surfaces or launches applications.
mod launcher;
mod panel;
pub use launcher::LauncherView;
pub use panel::{open_launcher_window, open_panel, open_preview, open_wallpaper};
