//! Bounded read-only systemd adapter; no journal text, process details,
//! activation, privileged calls, or arbitrary unit enumeration.
use bd_collaboration::book::{BookEvent, Service};
use std::{collections::BTreeMap, time::Duration};
use zbus::blocking::{Connection, Proxy, fdo::DBusProxy};
const UNITS: [(&str, Service); 3] = [
    ("NetworkManager.service", Service::Network),
    ("bluetooth.service", Service::Bluetooth),
    ("cups.service", Service::Printing),
];
pub(super) struct Probe {
    enabled: bool,
    prior: BTreeMap<&'static str, bool>,
}
impl Probe {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            prior: BTreeMap::new(),
        }
    }
    pub fn reset(&mut self) {
        self.prior.clear();
    }
    pub fn sample(&mut self) -> Vec<BookEvent> {
        if !self.enabled {
            return vec![];
        }
        let Ok(conn) = zbus::blocking::connection::Builder::system()
            .and_then(|b| b.method_timeout(Duration::from_millis(350)).build())
        else {
            return vec![];
        };
        self.sample_connection(&conn)
    }
    fn sample_connection(&mut self, conn: &Connection) -> Vec<BookEvent> {
        let name = "org.freedesktop.systemd1";
        let owned = DBusProxy::new(conn)
            .ok()
            .and_then(|p| p.name_has_owner(name.try_into().ok()?).ok())
            .unwrap_or(false);
        if !owned {
            return vec![];
        }
        // Pin calls to the actual owner so the service cannot be activated by races.
        let Ok(bus) = DBusProxy::new(conn) else {
            return vec![];
        };
        let Ok(owner) = bus.get_name_owner(name.try_into().unwrap()) else {
            return vec![];
        };
        let Ok(manager) = Proxy::new(
            conn,
            owner.as_str(),
            "/org/freedesktop/systemd1",
            "org.freedesktop.systemd1.Manager",
        ) else {
            return vec![];
        };
        let mut events = vec![];
        for (unit, service) in UNITS {
            if let Some(state) = active_state(conn, &manager, owner.as_str(), unit)
                && let Some(event) = self.transition(unit, service, &state)
            {
                events.push(event);
            }
        }
        events
    }
    fn transition(
        &mut self,
        unit: &'static str,
        service: Service,
        state: &str,
    ) -> Option<BookEvent> {
        match state {
            "failed" if self.prior.insert(unit, true) != Some(true) => {
                Some(BookEvent::ServiceFailed { service })
            }
            "active" if self.prior.insert(unit, false) == Some(true) => {
                Some(BookEvent::ServiceRecovered { service })
            }
            _ => None,
        }
    }
}
fn active_state(conn: &Connection, manager: &Proxy<'_>, owner: &str, unit: &str) -> Option<String> {
    let path: zbus::zvariant::OwnedObjectPath = manager.call("GetUnit", &(unit,)).ok()?;
    let p = Proxy::new(
        conn,
        owner,
        path.as_str(),
        "org.freedesktop.DBus.Properties",
    )
    .ok()?;
    let value: zbus::zvariant::OwnedValue = p
        .call("Get", &("org.freedesktop.systemd1.Unit", "ActiveState"))
        .ok()?;
    String::try_from(value).ok()
}
#[cfg(test)]
mod tests {
    use super::*;
    struct Manager;
    #[zbus::interface(name = "org.freedesktop.systemd1.Manager")]
    impl Manager {
        fn get_unit(&self, unit: &str) -> zbus::fdo::Result<zbus::zvariant::OwnedObjectPath> {
            if unit != "NetworkManager.service" {
                return Err(zbus::fdo::Error::Failed("not loaded".into()));
            }
            Ok(zbus::zvariant::OwnedObjectPath::try_from("/fixture/network").unwrap())
        }
    }
    struct Network(std::sync::Arc<std::sync::atomic::AtomicBool>);
    #[zbus::interface(name = "org.freedesktop.systemd1.Unit")]
    impl Network {
        #[zbus(property)]
        fn active_state(&self) -> &str {
            if self.0.load(std::sync::atomic::Ordering::Relaxed) {
                "failed"
            } else {
                "active"
            }
        }
    }
    #[test]
    fn private_systemd_adapter_reads_actual_property() {
        let bus = crate::test_bus::TestBus::new();
        let client = bus.connection();
        let failed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let _service = zbus::blocking::connection::Builder::address(bus.address.as_str())
            .unwrap()
            .serve_at("/org/freedesktop/systemd1", Manager)
            .unwrap()
            .serve_at("/fixture/network", Network(failed.clone()))
            .unwrap()
            .name("org.freedesktop.systemd1")
            .unwrap()
            .build()
            .unwrap();
        let mut probe = Probe::new(true);
        assert_eq!(
            probe.sample_connection(&client),
            [BookEvent::ServiceFailed {
                service: Service::Network
            }]
        );
        assert!(probe.sample_connection(&client).is_empty());
        failed.store(false, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(
            probe.sample_connection(&client),
            [BookEvent::ServiceRecovered {
                service: Service::Network
            }]
        );
    }
    #[test]
    fn failure_is_an_observation_not_a_crash_claim() {
        let mut p = Probe::new(false);
        assert!(p.sample().is_empty());
        assert_eq!(
            p.transition("fixture", Service::Network, "failed"),
            Some(BookEvent::ServiceFailed {
                service: Service::Network
            })
        );
        assert_eq!(p.transition("fixture", Service::Network, "failed"), None);
        assert_eq!(p.transition("fixture", Service::Network, "inactive"), None);
        assert_eq!(
            p.transition("fixture", Service::Network, "active"),
            Some(BookEvent::ServiceRecovered {
                service: Service::Network
            })
        );
    }
}
