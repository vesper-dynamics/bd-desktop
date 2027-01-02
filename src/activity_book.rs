//! Cooperating-desktop activity adapter. Only installed app labels, workspace
//! transitions and a fixed set of systemd service states reach the local book.
mod systemd;
use crate::{catalog::Catalog, live_tasks::TaskSnapshot, shell_control::ControlSnapshot};
use bd_collaboration::book::{BookEvent, BookStore, Observation};
use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::mpsc::{self, SyncSender, TrySendError},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(u128::from(u64::MAX)) as u64
}
pub(crate) fn user_store() -> Option<BookStore> {
    let state = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .map(|p| p.join(".local/state"))
        })?;
    BookStore::try_new(state.join("baby-dragon/activity-book")).ok()
}

/// The trusted catalog supplies labels. Never use the actual window title,
/// browser URL, process argv, path or compositor identifier as history.
fn app_label(catalog: &Catalog, id: &str) -> Option<String> {
    if id.is_empty() {
        return None;
    }
    let id = id.strip_suffix(".desktop").unwrap_or(id);
    catalog
        .applications
        .iter()
        .find(|a| {
            a.id.strip_suffix(".desktop")
                .unwrap_or(&a.id)
                .eq_ignore_ascii_case(id)
        })
        .map(|a| {
            a.name
                .chars()
                .filter(|c| !c.is_control() && !matches!(c, '/' | '\\'))
                .take(60)
                .collect::<String>()
        })
        .filter(|s| !s.is_empty() && s.len() <= 120)
}
#[derive(Default)]
struct Tracker {
    apps: Option<BTreeSet<String>>,
    focus: Option<String>,
    workspace: Option<usize>,
    unavailable: bool,
}
impl Tracker {
    fn observe(
        &mut self,
        tasks: &TaskSnapshot,
        control: Option<&ControlSnapshot>,
        catalog: &Catalog,
    ) -> Vec<BookEvent> {
        let mut events = vec![];
        if !tasks.status.is_empty() || tasks.limited || control.is_none_or(|s| !s.ok) {
            if self.apps.is_some() && !self.unavailable {
                events.push(BookEvent::FeedGap);
            }
            self.apps = None;
            self.focus = None;
            self.workspace = None;
            self.unavailable = true;
            return events;
        }
        self.unavailable = false;
        let control = control.unwrap();
        let apps: BTreeSet<_> = tasks
            .tasks
            .iter()
            .filter_map(|t| app_label(catalog, &t.app_id))
            .collect();
        // Baseline/reconnect is not evidence of an app opening or closing.
        if let Some(previous) = &self.apps {
            for app in apps.difference(previous) {
                events.push(BookEvent::AppOpened { app: app.clone() });
            }
            for app in previous.difference(&apps) {
                events.push(BookEvent::AppClosed { app: app.clone() });
            }
        }
        let focus = control
            .windows
            .iter()
            .find(|w| w.active)
            .and_then(|w| tasks.tasks.iter().find(|t| t.identifier == w.id))
            .and_then(|t| app_label(catalog, &t.app_id));
        if self.apps.is_some()
            && self.focus != focus
            && let Some(app) = &focus
        {
            events.push(BookEvent::AppFocused { app: app.clone() });
        }
        let workspace = control
            .workspace
            .checked_add(1)
            .filter(|n| (1..=4).contains(n));
        if self.workspace.is_some()
            && self.workspace != workspace
            && let Some(number) = workspace
        {
            events.push(BookEvent::Workspace { number });
        }
        self.apps = Some(apps);
        self.focus = focus;
        self.workspace = workspace;
        // Fixed protocol limits bound events; expose overflow explicitly.
        if events.len() > 127 {
            events.truncate(127);
            events.push(BookEvent::FeedGap);
        }
        events
    }
}

pub(crate) struct Recorder {
    tracker: Tracker,
    send: SyncSender<Vec<Observation>>,
    gap: bool,
}
impl Recorder {
    pub fn start(system_status: bool) -> Option<Self> {
        let store = user_store()?;
        let (send, receive) = mpsc::sync_channel::<Vec<Observation>>(16);
        std::thread::Builder::new()
            .name("bd-activity-book".into())
            .spawn(move || {
                let at = now_ms();
                let boot = std::fs::read_to_string("/proc/sys/kernel/random/boot_id")
                    .ok()
                    .map(|s| s.trim().to_owned());
                let _ = store.update(|b| {
                    if let Some(boot) = boot.as_deref() {
                        let _ = b.observe_boot(boot, at);
                    }
                    b.append(&[Observation {
                        at_ms: at,
                        event: BookEvent::DesktopStarted,
                    }])
                });
                let mut probe = systemd::Probe::new(system_status);
                let mut next_probe = Instant::now();
                let mut pending_gap = false;
                loop {
                    let received = receive.recv_timeout(Duration::from_secs(2));
                    let mut observations = match received {
                        Ok(batch) => batch,
                        Err(mpsc::RecvTimeoutError::Timeout) => vec![],
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    };
                    if Instant::now() >= next_probe {
                        next_probe = Instant::now() + Duration::from_secs(15);
                        // While paused, no system adapter samples need to be taken.
                        if let Ok(book) = store.load() {
                            let mut compacted = book.clone();
                            compacted.compact(now_ms());
                            if compacted != book {
                                let _ = store.update(|b| {
                                    b.compact(now_ms());
                                    Ok(())
                                });
                            }
                        }
                        if store.load().is_ok_and(|b| !b.is_paused()) {
                            observations.extend(probe.sample().into_iter().map(|event| {
                                Observation {
                                    at_ms: now_ms(),
                                    event,
                                }
                            }));
                        } else {
                            probe.reset();
                        }
                    }
                    if pending_gap {
                        observations.push(Observation {
                            at_ms: now_ms(),
                            event: BookEvent::FeedGap,
                        });
                    }
                    if observations.len() > 128 {
                        observations.truncate(127);
                        observations.push(Observation {
                            at_ms: now_ms(),
                            event: BookEvent::FeedGap,
                        });
                    }
                    if observations.is_empty() {
                        continue;
                    }
                    pending_gap = store.update(|b| b.append(&observations)).is_err();
                }
            })
            .ok()?;
        Some(Self {
            tracker: Tracker::default(),
            send,
            gap: false,
        })
    }

    pub fn observe(
        &mut self,
        tasks: &TaskSnapshot,
        control: Option<&ControlSnapshot>,
        catalog: &Catalog,
    ) {
        let mut events = self.tracker.observe(tasks, control, catalog);
        if self.gap {
            events.push(BookEvent::FeedGap);
        }
        if events.is_empty() {
            return;
        }
        if events.len() > 128 {
            events.truncate(127);
            events.push(BookEvent::FeedGap);
        }
        let at_ms = now_ms();
        let observations = events
            .into_iter()
            .map(|event| Observation { at_ms, event })
            .collect();
        self.gap = match self.send.try_send(observations) {
            Ok(()) => false,
            Err(TrySendError::Full(_)) => true,
            Err(TrySendError::Disconnected(_)) => false,
        };
    }
}

pub(crate) fn context_packet() -> Result<Vec<u8>, &'static str> {
    let book = user_store()
        .ok_or("No activity store")?
        .load()
        .map_err(|_| "Activity could not be read")?;
    let mut rows: Vec<_> = book.rows().iter().rev().collect();
    rows.sort_by_key(|row| std::cmp::Reverse(row.last_ms));
    // Rank by recent observation time (ingestion order breaks ties), never
    // split a typed observation; report both view omission and source retention.
    let view = bd_context::working::compact_ranked(&rows, 0, 15 * 1024)
        .map_err(|_| "Invalid projection")?;
    let packet: serde_json::Value =
        serde_json::from_slice(&view.packet).map_err(|_| "Invalid projection")?;
    serde_json::to_vec(
        &serde_json::json!({"activity":packet,"expired_observations":book.omitted()}),
    )
    .map_err(|_| "Invalid projection")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::Application, live_tasks::LiveTask};
    #[test]
    fn baseline_and_disconnected_feed_never_invent_app_closes() {
        let catalog = Catalog {
            applications: vec![Application {
                id: "org.fixture.Editor.desktop".into(),
                name: "Editor".into(),
                comment: String::new(),
                generic_name: String::new(),
                keywords: String::new(),
                categories: String::new(),
                source: Default::default(),
                icon: None,
                launch: Err("fixture"),
            }],
            skipped: 0,
        };
        let mut tracker = Tracker::default();
        let snapshot = ControlSnapshot {
            ok: true,
            ..Default::default()
        };
        let mut tasks = TaskSnapshot::default();
        assert!(
            tracker
                .observe(&tasks, Some(&snapshot), &catalog)
                .is_empty()
        );
        tasks.tasks.push(LiveTask {
            identifier: "never persisted".into(),
            title: "private document".into(),
            app_id: "org.fixture.Editor".into(),
        });
        assert_eq!(
            tracker.observe(&tasks, Some(&snapshot), &catalog),
            [BookEvent::AppOpened {
                app: "Editor".into()
            }]
        );
        tasks.status = "disconnected".into();
        assert_eq!(
            tracker.observe(&tasks, Some(&snapshot), &catalog),
            [BookEvent::FeedGap]
        );
        tasks.status.clear();
        tasks.tasks.clear();
        assert!(
            tracker
                .observe(&tasks, Some(&snapshot), &catalog)
                .is_empty()
        );
    }
}
