//! Pure unified taskbar model: merges pinned applications and live running
//! windows into shared taskbar entries, groups multiple windows per app,
//! and tracks session drag-to-reorder order without performing any side effects.
use crate::{
    catalog::{Application, Catalog},
    live_tasks::LiveTask,
    shell_control::{ControlSnapshot, Geometry, WindowState},
};
use std::collections::BTreeMap;

/// One live window belonging to a grouped [`TaskEntry`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TaskWindow {
    /// Stable compositor foreign-toplevel identifier.
    pub id: String,
    /// Bounded display title reported by the compositor.
    pub title: String,
    /// Wayland app_id reported by the compositor.
    pub app_id: String,
    /// Zero-based workspace index when reported by compositor control.
    pub workspace: Option<usize>,
    /// Whether this window is currently focused on the active workspace.
    pub active: bool,
    /// Whether this window is minimized.
    pub minimized: bool,
    /// Whether this window is currently placed by workspace tiling.
    pub tiled: bool,
    /// Compositor placement label (floating, maximized, fullscreen, left, right).
    pub placement: Option<String>,
    /// Best-known compositor logical geometry (metadata only; not a screenshot).
    pub geometry: Option<Geometry>,
}

impl TaskWindow {
    /// Human-readable title with fallback to app_id or generic label.
    pub(crate) fn display_title(&self) -> String {
        if !self.title.is_empty() {
            self.title.clone()
        } else if !self.app_id.is_empty() {
            self.app_id.clone()
        } else {
            "Window".into()
        }
    }

    /// Short state summary for tooltips and window pickers.
    pub(crate) fn status_label(&self) -> &'static str {
        if self.placement.as_deref() == Some("fullscreen") && !self.minimized {
            "Fullscreen"
        } else if self.active {
            "Active"
        } else if self.minimized {
            "Minimized"
        } else if self.tiled {
            "Tiled"
        } else {
            "Open"
        }
    }
}

/// Unified taskbar item representing a pinned app, one or more running windows,
/// or both sharing a single slot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TaskEntry {
    /// Stable identity key for grouping and drag-to-reorder.
    pub key: String,
    /// Backing Desktop Entry ID if matched to the catalog or pinned list.
    pub desktop_id: Option<String>,
    /// Display name for the application or window group.
    pub label: String,
    /// Icon name from the matched Desktop Entry, if any.
    pub icon_name: Option<String>,
    /// Whether this entry is pinned in the user's panel layout.
    pub pinned: bool,
    /// Whether a new instance can be reviewed/launched from the catalog.
    pub launchable: bool,
    /// Live windows currently grouped under this entry.
    pub windows: Vec<TaskWindow>,
}

/// Deterministic intent produced by primary-clicking a [`TaskEntry`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ClickIntent {
    /// No running windows; open the explicit launch review for this desktop ID.
    ReviewLaunch(String),
    /// Single active window; minimize it.
    Minimize(String),
    /// Single inactive or minimized window; restore and focus it.
    Activate(String),
    /// Multiple running windows; open the compact window picker popover.
    ShowGroup,
    /// Neither launchable nor controllable.
    None,
}

impl TaskEntry {
    /// Whether at least one window is currently running for this entry.
    pub(crate) fn is_running(&self) -> bool {
        !self.windows.is_empty()
    }

    /// Whether any window in this group is the active focused window.
    pub(crate) fn is_active(&self) -> bool {
        self.windows.iter().any(|w| w.active)
    }

    /// Whether all running windows in this group are minimized.
    pub(crate) fn all_minimized(&self) -> bool {
        !self.windows.is_empty() && self.windows.iter().all(|w| w.minimized)
    }

    /// Determine the conventional taskbar primary-click behavior.
    pub(crate) fn primary_click(&self, control_available: bool) -> ClickIntent {
        match self.windows.as_slice() {
            [] => {
                if self.launchable
                    && let Some(id) = &self.desktop_id
                {
                    ClickIntent::ReviewLaunch(id.clone())
                } else {
                    ClickIntent::None
                }
            }
            [only] if control_available => {
                if only.active {
                    ClickIntent::Minimize(only.id.clone())
                } else {
                    ClickIntent::Activate(only.id.clone())
                }
            }
            [..] if self.windows.len() > 1 && control_available => ClickIntent::ShowGroup,
            _ => ClickIntent::None,
        }
    }

    /// Compact label for the taskbar button.
    pub(crate) fn button_label(&self, max_chars: usize) -> String {
        let base = if self.windows.len() == 1 && !self.pinned && !self.windows[0].title.is_empty() {
            &self.windows[0].title
        } else {
            &self.label
        };
        base.chars().take(max_chars).collect()
    }
}

/// Normalize a desktop ID or Wayland app_id for case-insensitive matching.
fn normalize_id(raw: &str) -> String {
    let trimmed = raw.trim();
    let stripped = trimmed
        .strip_suffix(".desktop")
        .or_else(|| trimmed.strip_suffix(".DESKTOP"))
        .unwrap_or(trimmed);
    stripped.to_ascii_lowercase()
}

/// Attempt to match a live window's `app_id` against an installed Desktop Entry.
pub(crate) fn match_catalog<'a>(task: &LiveTask, catalog: &'a Catalog) -> Option<&'a Application> {
    if task.app_id.is_empty() {
        return None;
    }
    let needle = normalize_id(&task.app_id);
    if needle.is_empty() {
        return None;
    }
    // 1. Exact desktop ID match (with or without .desktop suffix).
    if let Some(app) = catalog
        .applications
        .iter()
        .find(|app| normalize_id(&app.id) == needle)
    {
        return Some(app);
    }
    // 2. Match against the trailing reverse-DNS segment (e.g. `files` -> `org.babydragon.files.desktop`)
    //    or launch executable basename when unambiguous.
    let mut candidates = catalog.applications.iter().filter(|app| {
        let id_norm = normalize_id(&app.id);
        let tail_match = id_norm.rsplit('.').next() == Some(needle.as_str());
        let prog_match = app.launch.as_ref().ok().is_some_and(|spec| {
            std::path::Path::new(&spec.program)
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|name| name.eq_ignore_ascii_case(&needle))
        });
        tail_match || prog_match
    });
    let first = candidates.next()?;
    if candidates.next().is_none() {
        Some(first)
    } else {
        None
    }
}

/// Build the unified list of pinned and running taskbar entries.
///
/// Pinned entries appear first in `pins` order (even with zero running windows),
/// and any running windows matching a pinned entry are merged into that entry.
/// Remaining unpinned running windows are grouped by application identity and
/// ordered according to `running_order`, with newly opened apps appended.
pub(crate) fn build_entries(
    pins: &[String],
    catalog: &Catalog,
    tasks: &[LiveTask],
    control: Option<&ControlSnapshot>,
    running_order: &[String],
) -> Vec<TaskEntry> {
    let available = control.filter(|s| s.ok);
    let state_by_id: BTreeMap<&str, &WindowState> = available
        .map(|s| s.windows.iter().map(|w| (w.id.as_str(), w)).collect())
        .unwrap_or_default();

    let mut entries: Vec<TaskEntry> = Vec::new();
    let mut index_by_key: BTreeMap<String, usize> = BTreeMap::new();

    // Stage 1: Seed entries for all pinned desktop IDs in saved order.
    for pin_id in pins {
        let app = catalog.applications.iter().find(|a| a.id == *pin_id);
        let label = app
            .map(|a| a.name.clone())
            .unwrap_or_else(|| normalize_id(pin_id));
        let idx = entries.len();
        index_by_key.insert(pin_id.clone(), idx);
        entries.push(TaskEntry {
            key: pin_id.clone(),
            desktop_id: Some(pin_id.clone()),
            label,
            icon_name: app.and_then(|a| a.icon.clone()),
            pinned: true,
            launchable: app.is_some_and(|a| a.launch.is_ok()),
            windows: Vec::new(),
        });
    }

    // Stage 2: Group live running windows into pinned entries or unpinned groups.
    let mut unpinned: BTreeMap<String, TaskEntry> = BTreeMap::new();
    for task in tasks {
        let matched = match_catalog(task, catalog);
        let ws = state_by_id.get(task.identifier.as_str()).copied();
        let window = TaskWindow {
            id: task.identifier.clone(),
            title: task.title.clone(),
            app_id: task.app_id.clone(),
            workspace: ws.map(|w| w.workspace),
            active: ws.is_some_and(|w| w.active),
            minimized: ws.is_some_and(|w| w.minimized),
            tiled: ws.is_some_and(|w| w.tiled),
            placement: ws.and_then(|w| w.placement.clone()),
            geometry: ws.and_then(|w| w.committed_geometry.or(w.geometry)),
        };

        let key = if let Some(app) = matched {
            app.id.clone()
        } else if !task.app_id.is_empty() {
            format!("app:{}", normalize_id(&task.app_id))
        } else {
            format!("win:{}", task.identifier)
        };

        if let Some(&idx) = index_by_key.get(&key) {
            entries[idx].windows.push(window);
            continue;
        }

        unpinned
            .entry(key.clone())
            .or_insert_with(|| TaskEntry {
                key,
                desktop_id: matched.map(|a| a.id.clone()),
                label: matched.map(|a| a.name.clone()).unwrap_or_else(|| {
                    if !task.app_id.is_empty() {
                        task.app_id.clone()
                    } else if !task.title.is_empty() {
                        task.title.clone()
                    } else {
                        "Application".into()
                    }
                }),
                icon_name: matched.and_then(|a| a.icon.clone()),
                pinned: false,
                launchable: matched.is_some_and(|a| a.launch.is_ok()),
                windows: Vec::new(),
            })
            .windows
            .push(window);
    }

    // Stage 3: Emit unpinned running groups honoring session drag order first.
    for ordered_key in running_order {
        if let Some(entry) = unpinned.remove(ordered_key) {
            entries.push(entry);
        }
    }
    entries.extend(unpinned.into_values());
    entries
}

/// Move `source` to `target`'s position inside a list of keys (for drag-to-reorder).
pub(crate) fn reorder_keys(keys: &mut Vec<String>, source: &str, target: &str) -> bool {
    if source == target {
        return false;
    }
    let (Some(from), Some(to)) = (
        keys.iter().position(|k| k == source),
        keys.iter().position(|k| k == target),
    ) else {
        return false;
    };
    let item = keys.remove(from);
    keys.insert(to, item);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::LaunchSpec;

    fn app(id: &str, name: &str, program: &str) -> Application {
        Application {
            id: id.into(),
            name: name.into(),
            comment: String::new(),
            generic_name: String::new(),
            keywords: String::new(),
            categories: String::new(),
            source: Default::default(),
            icon: Some(program.into()),
            launch: Ok(LaunchSpec {
                program: program.into(),
                args: vec![],
                cwd: None,
            }),
        }
    }

    fn live(id: &str, app_id: &str, title: &str) -> LiveTask {
        LiveTask {
            identifier: id.into(),
            app_id: app_id.into(),
            title: title.into(),
        }
    }

    fn win_state(id: &str, workspace: usize, active: bool, minimized: bool) -> WindowState {
        WindowState {
            id: id.into(),
            workspace,
            minimized,
            active,
            tiled: false,
            placement: Some("floating".into()),
            geometry: None,
            committed_geometry: None,
        }
    }

    #[test]
    fn pinned_and_running_windows_unify_and_group() {
        let catalog = Catalog {
            applications: vec![
                app("org.babydragon.files.desktop", "Files", "bd-files"),
                app("org.babydragon.edit.desktop", "Vesper Edit", "bd-edit"),
            ],
            skipped: 0,
        };
        let pins = vec!["org.babydragon.files.desktop".into()];
        let tasks = vec![
            live("w1", "org.babydragon.files", "Home — Files"),
            live("w2", "org.babydragon.files", "Downloads — Files"),
            live("w3", "org.babydragon.edit", "main.rs"),
        ];
        let control = ControlSnapshot {
            ok: true,
            workspace: 0,
            windows: vec![
                win_state("w1", 0, true, false),
                win_state("w2", 0, false, false),
                win_state("w3", 1, false, true),
            ],
            ..Default::default()
        };

        let entries = build_entries(&pins, &catalog, &tasks, Some(&control), &[]);
        assert_eq!(entries.len(), 2);

        // Files is pinned and groups both running windows under one entry.
        assert_eq!(entries[0].key, "org.babydragon.files.desktop");
        assert!(entries[0].pinned);
        assert_eq!(entries[0].windows.len(), 2);
        assert!(entries[0].is_active());
        assert_eq!(entries[0].primary_click(true), ClickIntent::ShowGroup);

        // Vesper Edit is unpinned, single minimized window -> Activate on click.
        assert_eq!(entries[1].key, "org.babydragon.edit.desktop");
        assert!(!entries[1].pinned);
        assert_eq!(entries[1].windows.len(), 1);
        assert!(entries[1].all_minimized());
        assert_eq!(
            entries[1].primary_click(true),
            ClickIntent::Activate("w3".into())
        );
    }

    #[test]
    fn single_active_window_minimizes_and_unrunning_pin_reviews_launch() {
        let catalog = Catalog {
            applications: vec![app("org.babydragon.files.desktop", "Files", "bd-files")],
            skipped: 0,
        };
        let pins = vec!["org.babydragon.files.desktop".into()];
        let idle = build_entries(&pins, &catalog, &[], None, &[]);
        assert_eq!(
            idle[0].primary_click(true),
            ClickIntent::ReviewLaunch("org.babydragon.files.desktop".into())
        );

        let control = ControlSnapshot {
            ok: true,
            windows: vec![win_state("w1", 0, true, false)],
            ..Default::default()
        };
        let running = build_entries(
            &pins,
            &catalog,
            &[live("w1", "org.babydragon.files", "Home")],
            Some(&control),
            &[],
        );
        assert_eq!(
            running[0].primary_click(true),
            ClickIntent::Minimize("w1".into())
        );
    }

    #[test]
    fn reorder_keys_moves_items_cleanly() {
        let mut keys = vec!["a".into(), "b".into(), "c".into()];
        assert!(reorder_keys(&mut keys, "c", "a"));
        assert_eq!(keys, ["c", "a", "b"]);
        assert!(!reorder_keys(&mut keys, "a", "a"));
        assert!(!reorder_keys(&mut keys, "missing", "a"));
    }
}
