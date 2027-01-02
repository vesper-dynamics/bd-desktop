//! Explicit compare-and-replace persistence for the app-owned layout only.
use super::Layout;
use std::{
    fs::{self, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};
const LIMIT: usize = 32 * 1024;
static SEQUENCE: AtomicU64 = AtomicU64::new(0);
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Review {
    Missing,
    Bytes(Vec<u8>),
    Unreadable,
}
#[derive(Clone)]
pub(crate) struct Store {
    path: PathBuf,
}
pub(crate) struct Loaded {
    pub layout: Layout,
    pub review: Review,
    pub notice: String,
}
impl Store {
    pub fn user() -> Option<Self> {
        let root = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .filter(|p| p.is_absolute())
                    .map(|p| p.join(".config"))
            })?;
        Some(Self {
            path: root.join("baby-dragon/panel.json"),
        })
    }
    pub fn load(&self, fallback: Layout) -> Loaded {
        let review = self.read().unwrap_or(Review::Unreadable);
        let state = match &review {
            Review::Missing => None,
            Review::Bytes(bytes) => serde_json::from_slice::<Layout>(bytes)
                .ok()
                .filter(Layout::validate),
            Review::Unreadable => None,
        };
        let notice = if state.is_none() && review != Review::Missing {
            "Saved layout unavailable or malformed; using safe defaults.".into()
        } else {
            String::new()
        };
        Loaded {
            layout: {
                let mut layout = state.unwrap_or(fallback);
                for legacy in [
                    super::Applet::Quit,
                    super::Applet::Overview,
                    super::Applet::Theme,
                ] {
                    layout.remove(legacy);
                }
                layout
            },
            review,
            notice,
        }
    }
    fn read(&self) -> io::Result<Review> {
        let parent = self
            .path
            .parent()
            .ok_or_else(|| io::Error::other("No layout directory"))?;
        match fs::symlink_metadata(parent) {
            Ok(meta) if !meta.is_dir() => return Err(io::Error::other("Unsafe layout directory")),
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Review::Missing),
            Err(e) => return Err(e),
        }
        match fs::symlink_metadata(&self.path) {
            Ok(meta) if meta.is_file() && meta.len() <= LIMIT as u64 => {}
            Ok(_) => {
                return Err(io::Error::other(
                    "Layout file is not a bounded regular file",
                ));
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Review::Missing),
            Err(e) => return Err(e),
        }
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&self.path)?;
        let meta = file.metadata()?;
        if !meta.is_file() || meta.len() > LIMIT as u64 {
            return Err(io::Error::other("Layout file changed or is unsafe"));
        }
        let mut data = Vec::new();
        file.take((LIMIT + 1) as u64).read_to_end(&mut data)?;
        if data.len() > LIMIT {
            return Err(io::Error::other("Layout too large"));
        }
        Ok(Review::Bytes(data))
    }
    pub fn save(&self, review: &Review, layout: &Layout) -> io::Result<Review> {
        if !layout.validate() || *review == Review::Unreadable {
            return Err(io::Error::other(
                "Invalid or unreadable layout; review again",
            ));
        }
        let mut bytes = serde_json::to_vec_pretty(layout)?;
        bytes.push(b'\n');
        let parent = self
            .path
            .parent()
            .ok_or_else(|| io::Error::other("No layout directory"))?;
        // A stale or unsafe existing layout must not be replaced.
        if self.read()? != *review {
            return Err(io::Error::other("Layout changed; reopen editor to review"));
        }
        fs::create_dir_all(parent)?;
        if !fs::symlink_metadata(parent)?.is_dir() {
            return Err(io::Error::other("Unsafe layout directory"));
        }
        let lock = parent.join("panel.json.lock");
        match fs::symlink_metadata(&lock) {
            Ok(meta) if !meta.is_file() => return Err(io::Error::other("Unsafe layout lock")),
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let guard = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .mode(0o600)
            .open(&lock)?;
        if !guard.metadata()?.is_file() {
            return Err(io::Error::other("Unsafe layout lock"));
        }
        guard
            .try_lock()
            .map_err(|e| io::Error::other(e.to_string()))?;
        let guard = Locked(guard);
        if self.read()? != *review {
            return Err(io::Error::other("Layout changed; reopen editor to review"));
        }
        if *review == Review::Bytes(bytes.clone()) {
            return Ok(Review::Bytes(bytes));
        }
        let temp = parent.join(format!(
            ".panel.json.{}.{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)?;
        let temp_cleanup = Cleanup(temp.clone());
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        if self.read()? != *review {
            return Err(io::Error::other("Layout changed; reopen editor to review"));
        }
        fs::rename(&temp, &self.path)?;
        drop(temp_cleanup);
        drop(guard);
        Ok(Review::Bytes(bytes))
    }
    #[cfg(test)]
    fn at(path: &std::path::Path) -> Self {
        Self {
            path: path.to_path_buf(),
        }
    }
}
/// Unlocks when dropped. Closing the file is not enough: a helper that is being
/// started at that moment holds a copy of it, and with it the lock.
struct Locked(fs::File);
impl Drop for Locked {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}
struct Cleanup(PathBuf);
impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_read_creates_nothing_and_explicit_save_reloads() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("baby-dragon/panel.json");
        let store = Store::at(&path);
        let defaults = Layout::defaults(false, true);
        let loaded = store.load(defaults.clone());
        assert_eq!(loaded.review, Review::Missing);
        assert!(!path.parent().unwrap().exists());
        let mut next = defaults.clone();
        next.edge = crate::panel_layout::Placement::Bottom;
        let saved = store.save(&loaded.review, &next).unwrap();
        assert_eq!(store.load(defaults.clone()).layout, next);
        assert!(store.save(&loaded.review, &defaults).is_err());
        assert!(store.save(&saved, &defaults).is_ok());
    }
    #[test]
    fn a_copy_of_the_lock_in_a_starting_helper_does_not_hold_it() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("lock");
        let file = fs::File::create(&path).unwrap();
        file.try_lock().unwrap();
        // What a child process has between its start and its program.
        let _inherited = file.try_clone().unwrap();
        drop(Locked(file));
        assert!(fs::File::open(&path).unwrap().try_lock().is_ok());
    }
    #[test]
    fn legacy_quit_applet_is_hidden_without_rewriting_user_settings() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("panel.json");
        let store = Store::at(&path);
        let defaults = Layout::defaults(true, true);
        let mut legacy = defaults.clone();
        legacy.applets.extend([
            super::super::Applet::Quit,
            super::super::Applet::Overview,
            super::super::Applet::Theme,
        ]);
        let mut legacy_value = serde_json::to_value(&legacy).unwrap();
        legacy_value.as_object_mut().unwrap().remove("workspaces");
        let bytes = serde_json::to_vec(&legacy_value).unwrap();
        fs::write(&path, &bytes).unwrap();
        let loaded = store.load(defaults.clone());
        assert_eq!(loaded.layout, defaults);
        assert!(loaded.notice.is_empty());
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
    #[test]
    fn malformed_fallback_and_symlink_refusal() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("panel.json");
        fs::write(&path, b"bad").unwrap();
        let store = Store::at(&path);
        let fallback = Layout::defaults(false, false);
        let loaded = store.load(fallback.clone());
        assert!(!loaded.notice.is_empty());
        assert_eq!(loaded.layout, fallback);
        assert_eq!(fs::read(&path).unwrap(), b"bad");
        let actual = tmp.path().join("real");
        fs::write(&actual, b"unchanged").unwrap();
        fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(&actual, &path).unwrap();
        let loaded = store.load(fallback.clone());
        assert_eq!(loaded.review, Review::Unreadable);
        assert!(store.save(&loaded.review, &fallback).is_err());
        assert_eq!(fs::read(actual).unwrap(), b"unchanged");
    }
}
