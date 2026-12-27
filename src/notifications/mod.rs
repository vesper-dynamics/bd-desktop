//! Opt-in notification daemon and bounded UI handle for a private nested session.
mod model;
mod private_bus;
mod service;

pub(crate) use model::Notice;
pub(crate) use private_bus::PrivateBus;
pub(crate) use service::{Action, Handle};

/// Verify that notification activation names an isolated nested session bus.
pub fn validate_environment() -> Result<(), &'static str> {
    private_bus::PrivateBus::environment().map(|_| ())
}
