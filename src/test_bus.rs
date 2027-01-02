//! Disposable test-only D-Bus; never uses the real host session/system bus.
use std::time::Duration;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    process::{Child, Command, Stdio},
};
pub(crate) struct TestBus {
    pub(crate) root: tempfile::TempDir,
    pub(crate) socket: PathBuf,
    daemon: Child,
    pub(crate) address: String,
}
impl TestBus {
    pub(crate) fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let dir = root.path().join("bd-session.fixture");
        fs::create_dir(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        let socket = dir.join("bus");
        let address = format!("unix:path={}", socket.display());
        let config = dir.join("config.xml");
        fs::write(&config,format!("<busconfig><type>session</type><listen>{address}</listen><auth>EXTERNAL</auth><policy context=\"default\"><allow send_destination=\"*\"/><allow receive_sender=\"*\"/><allow own=\"*\"/></policy></busconfig>")).unwrap();
        let mut daemon = Command::new("dbus-daemon")
            .arg("--nofork")
            .arg("--nopidfile")
            .arg(format!("--config-file={}", config.display()))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        for _ in 0..100 {
            if socket.exists() {
                break;
            }
            assert!(daemon.try_wait().unwrap().is_none());
            std::thread::sleep(Duration::from_millis(10));
        }
        let bus = Self {
            root,
            socket,
            daemon,
            address,
        };
        assert!(bus.socket.exists());
        bus
    }
    pub(crate) fn connection(&self) -> zbus::blocking::Connection {
        zbus::blocking::connection::Builder::address(self.address.as_str())
            .unwrap()
            .build()
            .unwrap()
    }
}
impl Drop for TestBus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}
