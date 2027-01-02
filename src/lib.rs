//! Modular Baby Dragon shell: read-only discovery, explicit launch policy,
//! separate GPUI surfaces. No compositor or login-session setup here.
//!
//! [`catalog`], [`default_terminal`] and [`file_associations`] find, start and
//! choose applications. They know nothing of the shell: other programs use them
//! without the `shell` feature, and then build no user interface.
#![deny(missing_docs)]
pub mod catalog;
pub mod default_terminal;
pub mod file_associations;

#[cfg(feature = "shell")]
mod activity_book;
#[cfg(feature = "shell")]
pub mod attention;
#[cfg(feature = "shell")]
pub mod live_tasks;
#[cfg(feature = "shell")]
pub mod notifications;
#[cfg(feature = "shell")]
mod panel_layout;
#[cfg(feature = "shell")]
mod services;
#[cfg(feature = "shell")]
pub mod settings_panel;
#[cfg(feature = "shell")]
pub mod shell_control;
#[cfg(feature = "shell")]
pub mod state;
#[cfg(feature = "shell")]
mod taskbar;
#[cfg(all(test, feature = "shell"))]
mod test_bus;
#[cfg(feature = "shell")]
pub mod views;

/// Build a bounded local activity packet for an explicitly authorized caller.
/// This does not submit it to a model or include any boot identifier.
#[cfg(feature = "shell")]
pub fn activity_context_packet() -> Result<Vec<u8>, &'static str> {
    activity_book::context_packet()
}
