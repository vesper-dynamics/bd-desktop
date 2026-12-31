//! Deliberate native-session power actions through the existing logind policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SessionAction {
    Logout,
    Restart,
    Shutdown,
}
impl SessionAction {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Logout => "Log out",
            Self::Restart => "Restart",
            Self::Shutdown => "Shut down",
        }
    }
    pub(crate) fn requires_confirmation(self) -> bool {
        self != Self::Logout
    }
    fn logind_methods(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Logout => None,
            Self::Restart => Some(("CanReboot", "Reboot")),
            Self::Shutdown => Some(("CanPowerOff", "PowerOff")),
        }
    }
}
pub(crate) fn power_request(action: SessionAction) -> Result<(), &'static str> {
    use zbus::blocking::connection::Builder;
    let conn = Builder::system()
        .and_then(|b| b.method_timeout(std::time::Duration::from_secs(60)).build())
        .map_err(|_| "System power service unavailable")?;
    power_request_on(&conn, action)
}
fn power_request_on(
    conn: &zbus::blocking::Connection,
    action: SessionAction,
) -> Result<(), &'static str> {
    use zbus::blocking::{Proxy, fdo::DBusProxy};
    let Some((can, method)) = action.logind_methods() else {
        return Err("Invalid power action");
    };
    let bus = DBusProxy::new(conn).map_err(|_| "System power service unavailable")?;
    let owner = bus
        .get_name_owner("org.freedesktop.login1".try_into().unwrap())
        .map_err(|_| "System power service unavailable")?;
    let proxy = Proxy::new(
        conn,
        owner.as_str(),
        "/org/freedesktop/login1",
        "org.freedesktop.login1.Manager",
    )
    .map_err(|_| "System power service unavailable")?;
    let available: String = proxy
        .call(can, &())
        .map_err(|_| "Could not check system power permission")?;
    if !matches!(available.as_str(), "yes" | "challenge") {
        return Err("System policy does not allow this power action");
    }
    proxy
        .call::<_, _, ()>(method, &(true,))
        .map_err(|_| "Power action denied or cancelled")
}
#[cfg(test)]
mod session_tests {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    struct LogindMock(Arc<AtomicUsize>);
    #[zbus::interface(name = "org.freedesktop.login1.Manager")]
    impl LogindMock {
        fn can_power_off(&self) -> &str {
            "yes"
        }
        fn can_reboot(&self) -> &str {
            "no"
        }
        fn power_off(&self, interactive: bool) {
            assert!(interactive);
            self.0.fetch_add(1, Ordering::SeqCst);
        }
        fn reboot(&self, _interactive: bool) {
            panic!("unpermitted reboot");
        }
    }
    #[test]
    fn logout_is_direct_but_machine_power_actions_require_confirmation() {
        assert!(!SessionAction::Logout.requires_confirmation());
        assert!(SessionAction::Restart.requires_confirmation());
        assert!(SessionAction::Shutdown.requires_confirmation());
    }
    #[test]
    fn private_power_backend_honors_permission_and_exact_action() {
        let bus = crate::test_bus::TestBus::new();
        let client = bus.connection();
        let calls = Arc::new(AtomicUsize::new(0));
        let _fixture = zbus::blocking::connection::Builder::address(bus.address.as_str())
            .unwrap()
            .name("org.freedesktop.login1")
            .unwrap()
            .serve_at("/org/freedesktop/login1", LogindMock(calls.clone()))
            .unwrap()
            .build()
            .unwrap();
        assert!(power_request_on(&client, SessionAction::Restart).is_err());
        assert!(power_request_on(&client, SessionAction::Logout).is_err());
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert_eq!(power_request_on(&client, SessionAction::Shutdown), Ok(()));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }
}
