//! Bounded local XDG icon-theme lookup. No URLs or image collection.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
};

/// Resolve PNG/SVG application icons across explicitly selected theme roots.
pub struct IconResolver {
    directories: Vec<PathBuf>,
}
impl IconResolver {
    /// Resolve the shared icon-theme choice; deliberate valid environment overrides win.
    pub fn selected_theme() -> String {
        std::env::var("BD_ICON_THEME")
            .ok()
            .filter(|name| valid_theme(name))
            .or_else(|| {
                bd_theme::settings::ThemeStore::user()
                    .and_then(|store| store.read_icon_theme().ok().flatten())
                    .filter(|name| valid_theme(name))
            })
            .unwrap_or_else(|| "hicolor".into())
    }
    /// Use XDG data roots, shared selection and optional BD_ICON_THEME.
    pub fn current() -> Self {
        Self::for_theme(&Self::selected_theme())
    }
    /// Resolve a named theme in the local XDG roots.
    pub fn for_theme(theme: &str) -> Self {
        let data: Vec<_> = super::xdg_roots()
            .into_iter()
            .filter_map(|root| root.parent().map(Path::to_path_buf))
            .collect();
        let mut roots = Vec::new();
        if let Some(home) = std::env::var_os("HOME") {
            roots.push(PathBuf::from(home).join(".icons"));
        }
        roots.extend(data.iter().map(|dir| dir.join("icons")));
        let pixmaps = data.iter().map(|dir| dir.join("pixmaps")).collect();
        Self::new(roots, pixmaps, theme)
    }
    /// Build the search path once from supplied roots and theme inheritance.
    pub fn new(roots: Vec<PathBuf>, pixmaps: Vec<PathBuf>, theme: &str) -> Self {
        let mut themes = vec![
            "hicolor".to_owned(),
            if simple(theme) {
                theme.into()
            } else {
                "hicolor".into()
            },
        ];
        let mut visited = BTreeSet::new();
        let mut result = Vec::new();
        for _ in 0..8 {
            let Some(theme) = themes.pop() else {
                break;
            };
            if !visited.insert(theme.clone()) {
                continue;
            }
            let mut directories = BTreeSet::new();
            let mut parents = Vec::new();
            for root in &roots {
                let index = read_index(&root.join(&theme).join("index.theme"));
                if let Some(fields) = index.get("Icon Theme") {
                    for key in ["Directories", "ScaledDirectories"] {
                        if let Some(value) = fields.get(key) {
                            directories.extend(
                                value
                                    .split(',')
                                    .filter(|d| relative(d))
                                    .take(256)
                                    .map(str::to_owned),
                            );
                        }
                    }
                    if let Some(inherits) = fields.get("Inherits") {
                        parents.extend(
                            inherits
                                .split(',')
                                .filter(|name| simple(name))
                                .take(8)
                                .map(str::to_owned),
                        );
                    }
                }
            }
            directories.extend(
                [
                    "32x32/apps",
                    "48x48/apps",
                    "scalable/apps",
                    "24x24/apps",
                    "64x64/apps",
                ]
                .map(str::to_owned),
            );
            let mut directories: Vec<_> = directories.into_iter().collect();
            directories.sort_by_key(|dir| {
                let size = dir
                    .split('/')
                    .next()
                    .and_then(|s| s.split('x').next())
                    .and_then(|s| s.parse::<i32>().ok())
                    .unwrap_or(32);
                (i64::from(size).abs_diff(32), !dir.ends_with("/apps"))
            });
            for dir in directories {
                for root in &roots {
                    let path = root.join(&theme).join(&dir);
                    if result.len() < 1024 && path.is_dir() {
                        result.push(path);
                    }
                }
            }
            themes.extend(parents.into_iter().rev());
        }
        result.extend(pixmaps.into_iter().filter(|path| path.is_dir()));
        Self {
            directories: result,
        }
    }
    /// Resolve one icon to a local bounded file. Invalid or missing names use a glyph.
    pub fn lookup(&self, icon: &str) -> Option<PathBuf> {
        let path = Path::new(icon);
        if path.is_absolute() {
            return valid_image(path).then(|| path.to_path_buf());
        }
        if !simple(icon) {
            return None;
        }
        self.directories
            .iter()
            .find_map(|root| candidate(root, icon))
    }
}
fn valid_theme(value: &str) -> bool {
    (1..=64).contains(&value.len())
        && value.as_bytes()[0].is_ascii_alphanumeric()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}
fn simple(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 256
        && value != "."
        && value != ".."
        && !value.contains(['/', '\\'])
        && !value.chars().any(char::is_control)
}
fn relative(value: &str) -> bool {
    value.len() <= 256
        && !value.is_empty()
        && Path::new(value)
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
}
fn valid_image(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|ext| ext.to_str()),
        Some("png" | "svg")
    ) && fs::metadata(path).is_ok_and(|meta| meta.is_file() && meta.len() <= 2 * 1024 * 1024)
}
fn candidate(root: &Path, icon: &str) -> Option<PathBuf> {
    [
        root.join(icon),
        root.join(format!("{icon}.png")),
        root.join(format!("{icon}.svg")),
    ]
    .into_iter()
    .find(|path| valid_image(path))
}
fn read_index(path: &Path) -> BTreeMap<String, BTreeMap<String, String>> {
    let mut content = String::new();
    if fs::File::open(path)
        .and_then(|file| file.take(65536).read_to_string(&mut content))
        .is_err()
    {
        return BTreeMap::new();
    }
    let mut sections = BTreeMap::<String, BTreeMap<String, String>>::new();
    let mut section = String::new();
    for line in content.lines() {
        if let Some(name) = line
            .trim()
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
        {
            section = name.into();
        } else if let Some((key, value)) = line.split_once('=') {
            sections
                .entry(section.clone())
                .or_default()
                .insert(key.trim().into(), value.trim().into());
        }
    }
    sections
}
#[test]
fn inherited_theme_and_fallback_are_local() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("icons");
    fs::create_dir_all(root.join("custom")).unwrap();
    fs::create_dir_all(root.join("hicolor/32x32/apps")).unwrap();
    fs::write(
        root.join("custom/index.theme"),
        "[Icon Theme]\nInherits=hicolor\nDirectories=../escape\n",
    )
    .unwrap();
    let icon = root.join("hicolor/32x32/apps/example.svg");
    fs::write(&icon, "<svg/>").unwrap();
    let resolver = IconResolver::new(vec![root], vec![], "custom");
    assert_eq!(resolver.lookup("example"), Some(icon));
    assert!(resolver.lookup("../example").is_none());
    assert!(resolver.lookup("https://example.com/a.svg").is_none());
}
