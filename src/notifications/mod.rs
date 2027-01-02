//! Opt-in notification daemon and bounded UI handle for a private nested session.
mod model;
mod service;

pub(crate) use bd_session::private_bus::PrivateBus;
pub(crate) use model::Notice;
pub(crate) use service::{Action, Handle};

/// Verify that notification activation names an isolated nested session bus.
pub fn validate_environment() -> Result<(), String> {
    private_bus().map(|_| ())
}

/// The session's own bus, on a Baby Dragon display only.
pub(crate) fn private_bus() -> Result<PrivateBus, String> {
    if !crate::live_tasks::nested_display_selected() {
        return Err("Private services require the nested Baby Dragon display".into());
    }
    PrivateBus::from_environment().map_err(|error| error.to_string())
}
