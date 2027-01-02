//! Pure launcher state. Search and selection never launch; approval consumes a
//! frozen application identity and command once.
use crate::catalog::{Application, Catalog, LaunchSpec};
use bd_search::{FieldQuery, FieldSpec};

const SEARCH_FIELDS: [FieldSpec<'static>; 6] = [
    FieldSpec {
        name: "name",
        penalty: 0,
    },
    FieldSpec {
        name: "type",
        penalty: 256,
    },
    FieldSpec {
        name: "keyword",
        penalty: 1024,
    },
    FieldSpec {
        name: "category",
        penalty: 4096,
    },
    FieldSpec {
        name: "comment",
        penalty: 4096,
    },
    FieldSpec {
        name: "id",
        penalty: 8192,
    },
];

fn search_values(app: &Application) -> [Option<&str>; 6] {
    [
        app.name.as_str(),
        app.generic_name.as_str(),
        app.keywords.as_str(),
        app.categories.as_str(),
        app.comment.as_str(),
        app.id.as_str(),
    ]
    .map(|text| (!text.is_empty()).then_some(text))
}

/// Typed, explicit launch preview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchPreview {
    /// Stable application ID.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Exact parsed command.
    pub command: LaunchSpec,
}

/// Broad application category derived from Desktop Entry `Categories`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Category {
    /// Pinned applications currently on the taskbar.
    Pinned,
    /// System tools, terminals, file managers, and settings.
    System,
    /// Software development and version control tools.
    Development,
    /// Graphics, viewers, and photography tools.
    Graphics,
    /// Audio, video, and media players.
    Media,
    /// Browsers, mail, chat, and networking.
    Network,
    /// Editors, notes, and office tools.
    Office,
    /// General utilities and accessories.
    Utilities,
    /// Applications without a recognized standard category.
    Other,
}

impl Category {
    /// Human-readable label for the launcher category strip.
    pub fn label(self) -> &'static str {
        match self {
            Self::Pinned => "Pinned",
            Self::System => "System",
            Self::Development => "Development",
            Self::Graphics => "Graphics",
            Self::Media => "Media",
            Self::Network => "Network",
            Self::Office => "Office",
            Self::Utilities => "Utilities",
            Self::Other => "Other",
        }
    }

    /// Classify a Desktop Entry's semicolon-separated `Categories` string.
    pub fn classify(categories: &str) -> Self {
        for raw in categories.split([';', ',', ' ']) {
            match raw.trim() {
                "Development" | "IDE" | "RevisionControl" | "Debugger" => {
                    return Self::Development;
                }
                "AudioVideo" | "Audio" | "Video" | "Music" | "Player" => return Self::Media,
                "Graphics" | "2DGraphics" | "3DGraphics" | "Photography" | "Viewer" => {
                    return Self::Graphics;
                }
                "Network" | "WebBrowser" | "Email" | "Chat" | "FileTransfer" => {
                    return Self::Network;
                }
                "Office" | "WordProcessor" | "Spreadsheet" | "Calendar" | "TextEditor" => {
                    return Self::Office;
                }
                "System" | "Settings" | "Monitor" | "FileManager" | "TerminalEmulator" => {
                    return Self::System;
                }
                "Utility" | "Accessories" | "Archiving" | "Calculator" | "Clock" => {
                    return Self::Utilities;
                }
                _ => {}
            }
        }
        Self::Other
    }
}

/// Headless launcher model.
pub struct Launcher {
    /// Read-only installed application descriptions.
    pub catalog: Catalog,
    /// Visible result indices in ranking order.
    pub visible: Vec<usize>,
    /// Invalid query reason, if any.
    pub error: Option<String>,
    /// Awaiting explicit Launch action.
    pub pending: Option<LaunchPreview>,
    /// Selected result row; never an approval.
    pub selected: Option<usize>,
    /// Active category filter; `None` shows all applications.
    pub category: Option<Category>,
    /// Pinned desktop entry IDs for badge display and the `Pinned` category.
    pub pinned: Vec<String>,
    last_query: String,
}

impl Launcher {
    /// Initialize an unselected catalog.
    pub fn new(catalog: Catalog) -> Self {
        let mut this = Self {
            catalog,
            visible: Vec::new(),
            error: None,
            pending: None,
            selected: None,
            category: None,
            pinned: Vec::new(),
            last_query: String::new(),
        };
        this.search("");
        this
    }

    /// Supply the current pinned desktop IDs for the `Pinned` filter and badges.
    pub fn set_pinned(&mut self, pinned: Vec<String>) {
        self.pinned = pinned;
        if self.category == Some(Category::Pinned) && self.pinned.is_empty() {
            self.category = None;
        }
        let query = self.last_query.clone();
        self.search(&query);
    }

    /// Return only categories that contain at least one application in the catalog.
    pub fn available_categories(&self) -> Vec<Category> {
        let mut present = std::collections::BTreeSet::new();
        if self
            .catalog
            .applications
            .iter()
            .any(|a| self.pinned.contains(&a.id))
        {
            present.insert(Category::Pinned);
        }
        for app in &self.catalog.applications {
            present.insert(Category::classify(&app.categories));
        }
        // Only show category tabs when the catalog actually spans multiple groups.
        if present.len() <= 1 {
            return Vec::new();
        }
        present.into_iter().collect()
    }

    /// Switch the active category filter and re-apply the current search query.
    pub fn set_category(&mut self, category: Option<Category>) {
        self.category = category;
        let query = self.last_query.clone();
        self.search(&query);
    }

    fn matches_category(&self, app: &Application) -> bool {
        match self.category {
            None => true,
            Some(Category::Pinned) => self.pinned.contains(&app.id),
            Some(cat) => Category::classify(&app.categories) == cat,
        }
    }

    /// Rank structured desktop metadata with the shared field-aware search engine.
    pub fn search(&mut self, filter: &str) {
        self.last_query = filter.to_owned();
        self.pending = None;
        self.selected = None;
        self.error = None;
        self.visible.clear();
        let query = match FieldQuery::parse(filter, &SEARCH_FIELDS) {
            Ok(q) => q,
            Err(e) => {
                self.error = Some(e.to_string());
                return;
            }
        };
        let mut hits = self
            .catalog
            .applications
            .iter()
            .enumerate()
            .filter(|(_, a)| self.matches_category(a))
            .filter_map(|(i, a)| query.find(&search_values(a)).map(|m| (m.cost, i)))
            .collect::<Vec<_>>();
        hits.sort_unstable();
        self.visible = hits.into_iter().map(|(_, i)| i).collect();
        self.selected = self
            .visible
            .iter()
            .position(|&index| self.catalog.applications[index].launch.is_ok());
    }
    /// Preview only an application actually shown in the current result set.
    pub fn preview(&mut self, index: usize) {
        self.pending = None;
        let Some(row) = self
            .visible
            .iter()
            .position(|&candidate| candidate == index)
        else {
            return;
        };
        self.selected = Some(row);
        if let Some(Application {
            id,
            name,
            launch: Ok(command),
            ..
        }) = self.catalog.applications.get(index)
        {
            self.pending = Some(LaunchPreview {
                id: id.clone(),
                name: name.clone(),
                command: command.clone(),
            });
        }
    }
    /// Navigate enabled rows without previewing or executing a command.
    pub fn navigate(&mut self, forward: bool) -> Option<usize> {
        self.pending = None;
        let enabled: Vec<_> = self
            .visible
            .iter()
            .enumerate()
            .filter_map(|(row, &index)| {
                self.catalog.applications[index]
                    .launch
                    .is_ok()
                    .then_some(row)
            })
            .collect();
        if enabled.is_empty() {
            self.selected = None;
            return None;
        }
        let next = self
            .selected
            .and_then(|row| enabled.iter().position(|&candidate| candidate == row))
            .map_or(0, |i| {
                if forward {
                    (i + 1) % enabled.len()
                } else {
                    (i + enabled.len() - 1) % enabled.len()
                }
            });
        self.selected = Some(enabled[next]);
        self.selected
    }
    /// Jump selection to the first or last enabled row without launching.
    pub fn select_edge(&mut self, first: bool) -> Option<usize> {
        self.pending = None;
        let enabled = self.visible.iter().enumerate().filter_map(|(row, &index)| {
            self.catalog.applications[index]
                .launch
                .is_ok()
                .then_some(row)
        });
        self.selected = if first { enabled.min() } else { enabled.max() };
        self.selected
    }
    /// Jump selection forward or backward by `step` enabled rows (PageUp/PageDown).
    pub fn navigate_page(&mut self, forward: bool, step: usize) -> Option<usize> {
        self.pending = None;
        let enabled: Vec<_> = self
            .visible
            .iter()
            .enumerate()
            .filter_map(|(row, &index)| {
                self.catalog.applications[index]
                    .launch
                    .is_ok()
                    .then_some(row)
            })
            .collect();
        if enabled.is_empty() {
            self.selected = None;
            return None;
        }
        let current = self
            .selected
            .and_then(|row| enabled.iter().position(|&c| c == row))
            .unwrap_or(0);
        let next = if forward {
            current.saturating_add(step).min(enabled.len() - 1)
        } else {
            current.saturating_sub(step)
        };
        self.selected = Some(enabled[next]);
        self.selected
    }
    /// Enter previews the selected command; a second distinct Enter approves
    /// it. Single-enter mode must be explicitly configured by the host.
    pub fn enter(&mut self, single_enter: bool) -> bool {
        if self.pending.is_some() {
            return true;
        }
        if let Some(index) = self.selected.and_then(|row| self.visible.get(row)).copied() {
            self.preview(index);
        }
        single_enter && self.pending.is_some()
    }
    /// Consume approval a single time. The model itself never executes.
    pub fn take_launch(&mut self) -> Option<LaunchPreview> {
        self.pending.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_app(id: &str, name: &str, categories: &str) -> Application {
        Application {
            id: id.into(),
            name: name.into(),
            comment: String::new(),
            generic_name: String::new(),
            keywords: String::new(),
            categories: categories.into(),
            source: Default::default(),
            icon: None,
            launch: Ok(LaunchSpec {
                program: id.into(),
                args: vec![],
                cwd: None,
            }),
        }
    }

    #[test]
    fn categories_and_keyboard_page_navigation_stay_pure() {
        let catalog = Catalog {
            applications: vec![
                sample_app("a.desktop", "Files", "System;FileManager;"),
                sample_app("b.desktop", "Vesper Edit", "Development;TextEditor;"),
                sample_app("c.desktop", "Player", "AudioVideo;Music;"),
                sample_app("d.desktop", "Calculator", "Utility;"),
            ],
            skipped: 0,
        };
        let mut launcher = Launcher::new(catalog);
        launcher.set_pinned(vec!["a.desktop".into()]);
        let cats = launcher.available_categories();
        assert!(cats.contains(&Category::Pinned));
        assert!(cats.contains(&Category::System));
        assert!(cats.contains(&Category::Development));
        assert!(cats.contains(&Category::Media));
        assert!(cats.contains(&Category::Utilities));

        launcher.set_category(Some(Category::Media));
        assert_eq!(launcher.visible, vec![2]);
        launcher.set_category(Some(Category::Pinned));
        assert_eq!(launcher.visible, vec![0]);
        launcher.set_category(None);
        assert_eq!(launcher.visible.len(), 4);

        assert_eq!(launcher.select_edge(false), Some(3));
        assert_eq!(launcher.select_edge(true), Some(0));
        assert_eq!(launcher.navigate_page(true, 2), Some(2));
        assert_eq!(launcher.navigate_page(false, 5), Some(0));
        assert!(launcher.pending.is_none());
    }
}
