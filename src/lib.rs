//! Modular Baby Dragon shell: read-only discovery, explicit launch policy,
//! separate GPUI surfaces. No compositor or login-session setup here.
#![deny(missing_docs)]
mod activity_book;
pub mod attention;
pub mod catalog;
pub mod default_terminal;
pub mod live_tasks;
pub mod notifications;
mod panel_layout;
mod services;
pub mod settings_panel;
pub mod shell_control;
pub mod state;
mod taskbar;
#[cfg(test)]
mod test_bus;
pub mod views;

/// Build a bounded local activity packet for an explicitly authorized caller.
/// This does not submit it to a model or include any boot identifier.
pub fn activity_context_packet() -> Result<Vec<u8>, &'static str> {
    activity_book::context_packet()
}
