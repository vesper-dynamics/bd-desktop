//! GPUI shell views. Only the host opens layer surfaces or launches applications.
mod attention;
pub use attention::{AttentionView, open_attention};
mod launcher;
mod panel;
pub use launcher::LauncherView;
pub use panel::{
    open_launcher_window, open_launcher_with_mode, open_panel, open_panel_with_options,
    open_panel_with_tasks, open_preview, open_wallpaper,
};
