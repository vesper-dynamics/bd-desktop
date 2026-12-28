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
        };
        this.search("");
        this
    }
    /// Rank structured desktop metadata with the shared field-aware search engine.
    pub fn search(&mut self, filter: &str) {
        self.pending = None;
        self.selected = None;
        self.error = None;
        self.visible.clear();
        let query = match FieldQuery::parse(filter, &SEARCH_FIELDS) {
            Ok(q) => q,
            Err(e) => {
                self.error = Some(e.into());
                return;
            }
        };
        let mut hits = self
            .catalog
            .applications
            .iter()
            .enumerate()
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
