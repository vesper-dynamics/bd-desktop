//! GPUI shell views. Only the host opens layer surfaces or launches applications.
mod activity_book;
mod attention;
pub use activity_book::open_activity_book;
mod calendar;
mod hint;
pub use attention::{AttentionView, open_attention};
mod launcher;
mod layout_editor;
pub use layout_editor::LayoutView;
mod media;
mod notifications;
mod panel;
mod popover;
mod service_preview;
mod status;
pub use service_preview::ServicePreview;
mod osd;
mod overview;
mod overview_model;
mod task_menu;
mod tray;
mod wallpaper;
pub use launcher::LauncherView;
pub use panel::{
    PanelOptions, open_launcher_window, open_launcher_with_mode, open_panel,
    open_panel_with_options, open_panel_with_services, open_panel_with_tasks, open_preview,
};
pub use wallpaper::open_wallpaper;
