//! Network, power supply and drives, followed through bd-system.
use super::{Reading, Snapshot, drives};
use bd_system::{
    Change, System, Watch,
    network::{self, Connectivity, State},
    power::{self, SupplyState},
    storage,
};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

/// How long to wait before looking for a lost system bus again.
const RETRY: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Network {
    pub label: &'static str,
    /// The user may want to do something about it.
    pub is_problem: bool,
    pub is_wifi_enabled: bool,
}
impl Network {
    pub(super) fn of(state: State, connectivity: Connectivity, is_wifi_enabled: bool) -> Self {
        let (label, is_problem) = match (state, connectivity) {
            (State::Off, _) => ("Network asleep", true),
            (State::Disconnected, _) => ("Disconnected", true),
            (State::Connecting, _) => ("Connecting", true),
            (State::Disconnecting, _) => ("Disconnecting", true),
            (State::Unknown, _) => ("Network unknown", true),
            (State::Connected, Connectivity::Full) => ("Internet connected", false),
            (State::Connected, Connectivity::Limited) => ("Limited", true),
            (State::Connected, Connectivity::Portal) => ("Sign-in needed", true),
            (State::Connected, Connectivity::None) => ("No internet", true),
            (State::Connected, Connectivity::Unknown) => ("Connected", false),
        };
        Self {
            label,
            is_problem,
            is_wifi_enabled,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Supply {
    pub is_on_battery: bool,
    /// The charge of all batteries together, if there are any.
    pub battery: Option<u8>,
}
impl From<SupplyState> for Supply {
    fn from(state: SupplyState) -> Self {
        let charge = state.battery.and_then(|battery| battery.charge_percent);
        Self {
            is_on_battery: state.is_on_battery,
            battery: charge.map(|percent| percent.round() as u8),
        }
    }
}

/// Keep `state` current for as long as this runs.
pub(super) async fn follow<F>(connect: impl Fn() -> F, state: Arc<Mutex<Snapshot>>)
where
    F: Future<Output = bd_system::Result<System>>,
{
    loop {
        let result = async { follow_once(&connect().await?, &state).await }.await;
        let reason = match result {
            Ok(()) => "the system bus was lost".to_owned(),
            Err(error) => error.to_string(),
        };
        {
            let mut shown = state.lock().unwrap();
            shown.network = Reading::Unavailable(reason.clone());
            shown.supply = Reading::Unavailable(reason);
            shown.drives.clear();
        }
        tokio::time::sleep(RETRY).await;
    }
}

/// Until the bus is lost.
async fn follow_once(system: &System, state: &Mutex<Snapshot>) -> bd_system::Result<()> {
    let network = network::Network::new(system).watch().await?;
    let supply = power::Supply::new(system).watch().await?;
    let drives = storage::Storage::new(system).watch().await?;
    tokio::select! {
        () = show(network, |now| {
            let of = |now: network::Snapshot| {
                Network::of(now.state, now.connectivity, now.is_wifi_enabled)
            };
            state.lock().unwrap().network = Reading::from(now).map(of);
        }) => {}
        () = show(supply, |now| {
            state.lock().unwrap().supply = Reading::from(now).map(Supply::from);
        }) => {}
        () = show(drives, |now| {
            // Without UDisks there is nothing to offer, and nothing to say.
            state.lock().unwrap().drives = match now {
                Change::Now(now) => drives::of(now),
                Change::Unavailable(_) => Vec::new(),
            };
        }) => {}
    }
    Ok(())
}

async fn show<T>(mut watch: Watch<T>, mut put: impl FnMut(Change<T>))
where
    T: Clone + PartialEq + Send + Sync + 'static,
{
    while let Some(change) = watch.next().await {
        put(change);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_bus::TestBus;

    #[test]
    fn labels_say_how_far_the_network_reaches() {
        let of = |state, reach| Network::of(state, reach, true);
        let full = of(State::Connected, Connectivity::Full);
        assert_eq!((full.label, full.is_problem), ("Internet connected", false));
        // What NetworkManager last knew about the internet says nothing now.
        let none = of(State::Disconnected, Connectivity::Full);
        assert_eq!((none.label, none.is_problem), ("Disconnected", true));
        assert!(of(State::Connected, Connectivity::Portal).is_problem);
    }

    struct UPower;
    #[zbus::interface(name = "org.freedesktop.UPower")]
    impl UPower {
        #[zbus(property)]
        fn on_battery(&self) -> bool {
            true
        }
        fn enumerate_devices(&self) -> Vec<zbus::zvariant::OwnedObjectPath> {
            Vec::new()
        }
    }
    struct Battery;
    #[zbus::interface(name = "org.freedesktop.UPower.Device")]
    impl Battery {
        #[zbus(property, name = "Type")]
        fn kind(&self) -> u32 {
            2
        }
        #[zbus(property)]
        fn is_present(&self) -> bool {
            true
        }
        #[zbus(property)]
        fn percentage(&self) -> f64 {
            77.6
        }
    }

    #[tokio::test]
    async fn services_are_followed_as_they_come_and_go() {
        let bus = TestBus::new();
        let state = Arc::new(Mutex::new(Snapshot::default()));
        let address = bus.address.clone();
        let connect = move || {
            let address = address.clone();
            async move { System::connect_to(&address).await }
        };
        let task = tokio::spawn(follow(connect, state.clone()));
        let until = async |test: &dyn Fn(&Snapshot) -> bool| {
            let wait = async {
                while !test(&state.lock().unwrap()) {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            };
            tokio::time::timeout(Duration::from_secs(8), wait)
                .await
                .unwrap_or_else(|_| panic!("stuck at {:?}", state.lock().unwrap()));
        };
        assert!(matches!(state.lock().unwrap().supply, Reading::Waiting));
        until(&|s| {
            matches!(s.supply, Reading::Unavailable(_))
                && matches!(s.network, Reading::Unavailable(_))
        })
        .await;
        let upower = zbus::connection::Builder::address(bus.address.as_str())
            .unwrap()
            .serve_at("/org/freedesktop/UPower", UPower)
            .unwrap()
            .serve_at("/org/freedesktop/UPower/devices/DisplayDevice", Battery)
            .unwrap()
            .name("org.freedesktop.UPower")
            .unwrap()
            .build()
            .await
            .unwrap();
        let expected = Supply {
            is_on_battery: true,
            battery: Some(78),
        };
        until(&|s| s.supply.now() == Some(&expected)).await;
        upower.close().await.unwrap();
        until(&|s| matches!(s.supply, Reading::Unavailable(_))).await;
        task.abort();
    }
}
