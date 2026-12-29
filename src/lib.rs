//! Modular Baby Dragon shell: read-only discovery, explicit launch policy,
//! separate GPUI surfaces. No compositor or login-session setup here.
#![deny(missing_docs)]
pub mod attention;
pub mod catalog;
pub mod live_tasks;
pub mod notifications;
mod panel_layout;
mod services;
pub mod shell_control;
pub mod state;
#[cfg(test)]
mod test_bus;
pub mod views;
