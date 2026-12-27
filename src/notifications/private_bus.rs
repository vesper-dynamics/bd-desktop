//! Accept only an explicit per-nested-session bus socket under the runtime
//! directory, never the ordinary user session bus. Same-UID cooperative boundary.
use std::{
    fs,
    os::unix::fs::{FileTypeExt, MetadataExt},
    path::{Path, PathBuf},
};

pub(crate) struct PrivateBus(String);
impl PrivateBus {
    pub(crate) fn environment() -> Result<Self, &'static str> {
        if !crate::live_tasks::nested_display_selected() {
            return Err("Private services require the nested Baby Dragon display");
        }
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").ok_or("Missing runtime directory")?;
        let socket = std::env::var_os("BD_PRIVATE_BUS")
            .ok_or("Use the private-session launcher for services")?;
        let address =
            std::env::var("DBUS_SESSION_BUS_ADDRESS").map_err(|_| "Missing private session bus")?;
        Self::validate(Path::new(&runtime), Path::new(&socket), &address)
    }
    pub(crate) fn validate(
        runtime: &Path,
        socket: &Path,
        address: &str,
    ) -> Result<Self, &'static str> {
        if !runtime.is_absolute() || socket.file_name().is_none_or(|p| p != "bus") {
            return Err("Invalid private bus path");
        }
        let expected = format!("unix:path={}", socket.display());
        if address != expected {
            return Err("Private and actual session bus addresses differ");
        }
        let parent = socket.parent().ok_or("Missing private bus directory")?;
        if parent.parent() != Some(runtime)
            || !parent
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| {
                    n.strip_prefix("bd-session.").is_some_and(|s| {
                        s.len() >= 6 && s.bytes().all(|b| b.is_ascii_alphanumeric())
                    })
                })
        {
            return Err("Not a private Baby Dragon bus directory");
        }
        if expected.contains([',', ';', '%']) {
            return Err("Unsupported encoded bus path");
        }
        let runtime_meta = fs::metadata(runtime).map_err(|_| "Runtime directory unavailable")?;
        let parent_meta =
            fs::symlink_metadata(parent).map_err(|_| "Private bus directory unavailable")?;
        let socket_meta =
            fs::symlink_metadata(socket).map_err(|_| "Private bus socket unavailable")?;
        if !parent_meta.is_dir()
            || parent_meta.mode() & 0o777 != 0o700
            || parent_meta.uid() != runtime_meta.uid()
            || !socket_meta.file_type().is_socket()
            || socket_meta.uid() != parent_meta.uid()
            || fs::canonicalize(parent).ok() != Some(PathBuf::from(parent))
        {
            return Err("Private bus isolation checks failed");
        }
        Ok(Self(expected))
    }
    pub(crate) fn address(&self) -> &str {
        &self.0
    }
}
