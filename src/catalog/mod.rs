//! Bounded, read-only application discovery. XDG paths are the only sources.
mod exec;
mod icons;
mod terminal;
pub use exec::LaunchSpec;
pub use icons::IconResolver;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};
pub use terminal::TerminalCommand;

/// A launcher's display row; unsupported entries are visible but not executable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Application {
    /// Stable Desktop Entry file ID.
    pub id: String,
    /// Default (unlocalized) display label.
    pub name: String,
    /// Optional generic comment.
    pub comment: String,
    /// Generic application type from the Desktop Entry.
    pub generic_name: String,
    /// Search keywords from bounded semicolon-separated Desktop Entry metadata.
    pub keywords: String,
    /// Desktop Entry categories, searchable separately from labels.
    pub categories: String,
    /// Entry source used for explicit launch preview.
    pub source: PathBuf,
    /// Optional XDG icon name or local image path.
    pub icon: Option<String>,
    /// Parsed command or the reason it is unavailable.
    pub launch: Result<LaunchSpec, &'static str>,
}

/// Catalog of entries sorted deterministically; lower XDG precedence is suppressed.
#[derive(Debug, Clone, Default)]
pub struct Catalog {
    /// Visible application rows.
    pub applications: Vec<Application>,
    /// Number of entries skipped because reading or parsing was not possible.
    pub skipped: usize,
}

const MAX_ENTRIES: usize = 8192;
const MAX_BYTES: u64 = 64 * 1024;

/// Resolve the user's XDG application roots, in precedence order.
pub fn xdg_roots() -> Vec<PathBuf> {
    let home = std::env::var_os("XDG_DATA_HOME")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".local/share")));
    let system = std::env::var_os("XDG_DATA_DIRS")
        .filter(|p| !p.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    home.into_iter()
        .chain(std::env::split_paths(&system).filter(|p| p.is_absolute()))
        .map(|path| path.join("applications"))
        .collect()
}

/// Read only bounded Desktop Entry files under the supplied roots. Never execute them.
pub fn discover(roots: &[PathBuf]) -> Catalog {
    discover_with_terminal(roots, None)
}

/// Discover entries with an optional explicitly configured terminal wrapper.
pub fn discover_with_terminal(roots: &[PathBuf], terminal: Option<&TerminalCommand>) -> Catalog {
    let mut catalog = Catalog::default();
    let mut seen = BTreeSet::new();
    let mut inspected = 0usize;
    for root in roots {
        let mut pending = vec![(root.clone(), 0usize)];
        while let Some((dir, depth)) = pending.pop() {
            if seen.len() >= MAX_ENTRIES || inspected >= MAX_ENTRIES * 4 {
                break;
            }
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            let mut entries: Vec<_> = entries.flatten().take(MAX_ENTRIES).collect();
            entries.sort_by_key(|entry| entry.file_name());
            for entry in entries {
                inspected += 1;
                if seen.len() >= MAX_ENTRIES || inspected >= MAX_ENTRIES * 4 {
                    break;
                }
                let path = entry.path();
                let Ok(kind) = entry.file_type() else {
                    catalog.skipped += 1;
                    continue;
                };
                if kind.is_symlink() {
                    continue;
                }
                if kind.is_dir() && depth < 8 {
                    pending.push((path, depth + 1));
                    continue;
                }
                if !kind.is_file() || path.extension().and_then(|e| e.to_str()) != Some("desktop") {
                    continue;
                }
                let Some(id) = path
                    .strip_prefix(root)
                    .ok()
                    .and_then(|p| p.to_str())
                    .map(|p| p.replace('/', "-"))
                else {
                    catalog.skipped += 1;
                    continue;
                };
                if !seen.insert(id.clone()) {
                    continue;
                }
                let read = (|| -> io::Result<String> {
                    let mut content = String::new();
                    fs::File::open(&path)?
                        .take(MAX_BYTES + 1)
                        .read_to_string(&mut content)?;
                    if content.len() as u64 > MAX_BYTES {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "entry too large",
                        ));
                    }
                    Ok(content)
                })();
                match read {
                    Ok(content) => {
                        if let Some(app) = parse_entry_with_terminal(&id, &path, &content, terminal)
                        {
                            catalog.applications.push(app);
                        }
                    }
                    Err(_) => catalog.skipped += 1,
                }
            }
        }
    }
    catalog.applications.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then(a.id.cmp(&b.id))
    });
    catalog
}

/// The first value of every key in a Desktop Entry's main section.
fn fields(content: &str) -> BTreeMap<&str, &str> {
    let mut fields = BTreeMap::new();
    let mut in_entry = false;
    for line in content.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            if in_entry {
                break;
            }
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if in_entry
            && !line.starts_with('#')
            && let Some((key, value)) = line.split_once('=')
        {
            fields.entry(key).or_insert(value);
        }
    }
    fields
}

/// One value of an entry's main section, for keys an [`Application`] leaves out.
pub fn entry_value(source: &Path, key: &str) -> Option<String> {
    let mut content = String::new();
    let file = fs::File::open(source).ok()?;
    file.take(MAX_BYTES).read_to_string(&mut content).ok()?;
    fields(&content).get(key).copied().and_then(decode)
}

/// Parse a single entry. Hidden entries and non-application types are omitted.
pub fn parse_entry(id: &str, source: &Path, content: &str) -> Option<Application> {
    parse_entry_with_terminal(id, source, content, None)
}

/// Parse a single entry with an optional configured terminal wrapper.
pub fn parse_entry_with_terminal(
    id: &str,
    source: &Path,
    content: &str,
    terminal: Option<&TerminalCommand>,
) -> Option<Application> {
    let fields = fields(content);
    let get = |key: &str| fields.get(key).copied();
    if get("Type") != Some("Application")
        || get("Hidden") == Some("true")
        || get("NoDisplay") == Some("true")
    {
        return None;
    }
    if get("OnlyShowIn").is_some_and(|v| !v.split(';').any(|s| s == "BabyDragon"))
        || get("NotShowIn").is_some_and(|v| v.split(';').any(|s| s == "BabyDragon"))
    {
        return None;
    }
    let name = decode(get("Name")?)?;
    if name.trim().is_empty() || name.len() > 256 {
        return None;
    }
    let comment = get("Comment")
        .and_then(decode)
        .filter(|s| s.len() <= 1024)
        .unwrap_or_default();
    let generic_name = get("GenericName")
        .and_then(decode)
        .filter(|s| s.len() <= 256)
        .unwrap_or_default();
    let keywords = get("Keywords")
        .and_then(decode_search_list)
        .unwrap_or_default();
    let categories = get("Categories")
        .and_then(decode_search_list)
        .unwrap_or_default();
    let needs_terminal = get("Terminal") == Some("true");
    let launch = if needs_terminal && terminal.is_none() {
        Err("Terminal launch is not configured")
    } else {
        get("Exec")
            .and_then(decode)
            .ok_or("Missing or invalid Exec")
            .and_then(|exec| {
                exec::parse_exec(
                    &exec,
                    &name,
                    get("Icon"),
                    source,
                    get("Path").and_then(decode).filter(|s| !s.is_empty()),
                )
            })
            .and_then(|spec| {
                if get("TryExec").is_some_and(|p| !executable_exists(p)) {
                    Err("TryExec unavailable")
                } else {
                    Ok(if needs_terminal {
                        terminal.expect("checked configured terminal").wrap(spec)
                    } else {
                        spec
                    })
                }
            })
    };
    Some(Application {
        id: id.into(),
        name,
        comment,
        generic_name,
        keywords,
        categories,
        source: source.to_path_buf(),
        icon: get("Icon")
            .and_then(decode)
            .filter(|icon| icon.len() <= 1024),
        launch,
    })
}

fn decode(value: &str) -> Option<String> {
    let mut out = String::new();
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next()? {
                's' => out.push(' '),
                '\\' => out.push('\\'),
                _ => return None,
            }
        } else if c.is_control() {
            return None;
        } else {
            out.push(c);
        }
    }
    Some(out)
}

// XDG list fields use semicolon separators, with escaped semicolons
// representing literal characters. Flatten only confirmed metadata for search;
// never feed the strings into the executable parser.
fn decode_search_list(value: &str) -> Option<String> {
    if value.len() > 2048 {
        return None;
    }
    let mut result = String::new();
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        let decoded = match c {
            ';' => ' ',
            '\\' => match chars.next()? {
                's' => ' ',
                ';' => ';',
                '\\' => '\\',
                _ => return None,
            },
            c if c.is_control() => return None,
            c => c,
        };
        result.push(decoded);
    }
    Some(result.trim().to_owned())
}
/// Whether this program name or absolute path can be run.
pub fn executable_exists(name: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let executable = |path: &Path| {
        fs::metadata(path)
            .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
    };
    if name.contains('/') {
        return Path::new(name).is_absolute() && executable(Path::new(name));
    }
    std::env::var_os("PATH").is_some_and(|paths| {
        std::env::split_paths(&paths)
            .filter(|p| p.is_absolute())
            .any(|p| executable(&p.join(name)))
    })
}
