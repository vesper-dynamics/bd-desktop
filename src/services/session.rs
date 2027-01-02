//! Deliberate actions for the whole computer, through bd-system. Logging out
//! belongs to the compositor.
use super::status::{Removable, switch};
use bd_system::{
    Authorization, Error, Result, System,
    power::{Action, Machine},
};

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
    /// What the computer is asked to do, which needs confirmation first.
    pub(crate) fn machine(self) -> Option<Action> {
        match self {
            Self::Logout => None,
            Self::Restart => Some(Action::Reboot),
            Self::Shutdown => Some(Action::PowerOff),
        }
    }
}

/// Something that the system may allow only after authentication.
#[derive(Clone, Debug)]
pub(crate) enum SystemRequest {
    Power(Action),
    /// Mount a drive, or unmount it and turn it off.
    Drive(Box<Removable>),
}
impl SystemRequest {
    pub(crate) async fn perform(&self, system: &System, by: Authorization) -> Result<()> {
        match self {
            Self::Power(action) => Machine::new(system).request(*action, by).await,
            Self::Drive(drive) => switch(system, drive, by).await,
        }
    }
    /// What to say when it worked.
    pub(crate) fn done(&self) -> String {
        match self {
            Self::Power(Action::Reboot) => "Restarting…".into(),
            Self::Power(_) => "Shutting down…".into(),
            Self::Drive(drive) if drive.is_mounted => {
                format!("{} can be unplugged.", drive.name)
            }
            Self::Drive(drive) => format!("{} is ready in Files.", drive.name),
        }
    }
}

/// What to tell the user about a request that did not work.
pub(crate) fn explain(error: &Error) -> String {
    match error {
        Error::Denied(_) => "System policy does not allow this.".into(),
        Error::AuthenticationRequired | Error::Cancelled => "Authentication was cancelled.".into(),
        Error::Conflict(reason) => format!("Blocked: {reason}."),
        error => format!("It did not work: {error}."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_bus::TestBus;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Logind {
        asked: Arc<Mutex<Vec<&'static str>>>,
        blocked: bool,
    }
    type Inhibitor = (String, String, String, String, u32, u32);
    #[zbus::interface(name = "org.freedesktop.login1.Manager")]
    impl Logind {
        #[zbus(property)]
        fn preparing_for_sleep(&self) -> bool {
            false
        }
        #[zbus(property)]
        fn preparing_for_shutdown(&self) -> bool {
            false
        }
        fn list_inhibitors(&self) -> Vec<Inhibitor> {
            let text = ["shutdown", "Updater", "installing", "block"].map(String::from);
            let [what, who, why, mode] = text;
            let inhibitor = (what, who, why, mode, 1000, 1);
            self.blocked.then_some(inhibitor).into_iter().collect()
        }
        fn can_power_off(&self) -> &str {
            "yes"
        }
        fn can_reboot(&self) -> &str {
            "no"
        }
        fn power_off(&self, interactive: bool) {
            assert!(interactive);
            self.asked.lock().unwrap().push("PowerOff");
        }
        fn reboot(&self, _interactive: bool) -> zbus::fdo::Result<()> {
            Err(zbus::fdo::Error::AccessDenied("by policy".into()))
        }
    }

    #[test]
    fn only_actions_for_the_whole_computer_need_confirmation() {
        assert_eq!(SessionAction::Logout.machine(), None);
        assert_eq!(SessionAction::Restart.machine(), Some(Action::Reboot));
        assert_eq!(SessionAction::Shutdown.machine(), Some(Action::PowerOff));
    }

    #[tokio::test]
    async fn refusals_are_told_and_only_the_exact_action_happens() {
        let bus = TestBus::new();
        let system = System::connect_to(&bus.address).await.unwrap();
        let ask = async |action| {
            let request = SystemRequest::Power(action);
            let result = request.perform(&system, Authorization::Interactive).await;
            result.map_err(|error| explain(&error))
        };
        let missing = ask(Action::PowerOff).await.unwrap_err();
        assert!(missing.contains("not available"), "{missing}");

        let serve = async |logind: Logind| {
            zbus::connection::Builder::address(bus.address.as_str())
                .unwrap()
                .serve_at("/org/freedesktop/login1", logind)
                .unwrap()
                .name("org.freedesktop.login1")
                .unwrap()
                .build()
                .await
                .unwrap()
        };
        let logind = Logind {
            blocked: true,
            ..Logind::default()
        };
        let service = serve(logind.clone()).await;
        let blocked = ask(Action::PowerOff).await.unwrap_err();
        assert_eq!(blocked, "Blocked: Updater holds it up: installing.");
        assert!(logind.asked.lock().unwrap().is_empty());
        service.close().await.unwrap();

        let logind = Logind::default();
        let _service = serve(logind.clone()).await;
        let denied = ask(Action::Reboot).await.unwrap_err();
        assert_eq!(denied, "System policy does not allow this.");
        assert!(logind.asked.lock().unwrap().is_empty());
        ask(Action::PowerOff).await.unwrap();
        assert_eq!(*logind.asked.lock().unwrap(), ["PowerOff"]);
    }
}
