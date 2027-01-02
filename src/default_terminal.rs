//! The terminal a person prefers, kept as the proposed XDG standard says:
//! `xdg-terminals.list`, also read by `xdg-terminal-exec` and the apps using it.
//! <https://github.com/Vladimir-csp/xdg-terminal-exec>. An `:action` after an
//! entry is accepted, but the entry itself is started.
use crate::catalog::{self, Application};
use std::{
    collections::BTreeSet,
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

const LIST: &str = "xdg-terminals.list";
/// Ours, then the dependable one, when nothing is chosen or the choice is gone.
const FALLBACK: [&str; 2] = ["org.babydragon.ember.desktop", "foot.desktop"];
/// These cannot show a window by themselves.
const UNSUITABLE: [&str; 4] = [
    "foot-server.desktop",
    "footclient.desktop",
    "kitty-open.desktop",
    "org.kde.yakuake.desktop",
];

fn directories(variable: &str, default: &str) -> Vec<PathBuf> {
    let value = std::env::var_os(variable)
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| default.into());
    std::env::split_paths(&value)
        .filter(|p| p.is_absolute())
        .collect()
}
fn config_home() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
}
/// Every list that may exist, most important first.
fn lists() -> Vec<PathBuf> {
    let desktops = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let names: Vec<String> = desktops
        .split(':')
        .filter(|d| !d.is_empty() && !d.contains('/'))
        .map(|d| format!("{}-{LIST}", d.to_lowercase()))
        .chain([LIST.into()])
        .collect();
    let data = directories("XDG_DATA_DIRS", "/usr/local/share:/usr/share");
    config_home()
        .into_iter()
        .chain(directories("XDG_CONFIG_DIRS", "/etc/xdg"))
        .chain(data.into_iter().map(|d| d.join("xdg-terminal-exec")))
        .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
        .collect()
}
/// The entry a line names, without its mark or action.
fn entry(line: &str) -> Option<&str> {
    let id = line.trim().trim_start_matches(['+', '-']);
    let id = id.split_once(':').map_or(id, |(id, _)| id);
    (id.ends_with(".desktop") && !id.starts_with(['#', '/'])).then_some(id)
}
/// Wanted entries in order, and those never to be picked unasked.
fn preferences<'a>(texts: impl Iterator<Item = &'a str>) -> (Vec<String>, BTreeSet<String>) {
    let (mut wanted, mut excluded, mut marked) = (Vec::new(), BTreeSet::new(), BTreeSet::new());
    for line in texts.flat_map(str::lines).map(str::trim) {
        let Some(id) = entry(line) else { continue };
        if line.starts_with(['+', '-']) {
            if marked.insert(id.to_owned()) && line.starts_with('-') {
                excluded.insert(id.to_owned());
            }
        } else if !wanted.iter().any(|known| known == id) {
            wanted.push(id.to_owned());
        }
    }
    (wanted, excluded)
}

/// Installed terminals that can be started.
pub fn installed() -> Vec<Application> {
    catalog::discover(&catalog::xdg_roots())
        .applications
        .into_iter()
        .filter(|app| {
            !UNSUITABLE.contains(&app.id.as_str())
                && catalog::entry_value(&app.source, "Categories")
                    .is_some_and(|all| all.split(';').any(|c| c == "TerminalEmulator"))
                && app
                    .launch
                    .as_ref()
                    .is_ok_and(|spec| catalog::executable_exists(&spec.program))
        })
        .collect()
}
/// The one to use now.
pub fn current(installed: &[Application]) -> Option<&Application> {
    let texts: Vec<String> = lists()
        .iter()
        .filter_map(|path| fs::read_to_string(path).ok())
        .collect();
    let (wanted, excluded) = preferences(texts.iter().map(String::as_str));
    let find = |id: &str| installed.iter().find(|app| app.id == id);
    wanted
        .iter()
        .find_map(|id| find(id))
        .or_else(|| FALLBACK.iter().find_map(|id| find(id)))
        .or_else(|| installed.iter().find(|app| !excluded.contains(&app.id)))
}

/// This list with `id` first; everything else in it stays.
fn preferring(text: &str, id: &str) -> String {
    let rest = text
        .lines()
        .filter(|line| line.starts_with(['+', '-']) || entry(line) != Some(id));
    let mut out = format!("{id}\n");
    for line in rest {
        out.push_str(line);
        out.push('\n');
    }
    out
}
/// Prefer this installed terminal from now on, for every desktop that follows
/// the proposal.
pub fn choose(id: &str) -> io::Result<()> {
    let installed = installed();
    if !installed.iter().any(|app| app.id == id) {
        return Err(io::Error::other("That terminal is no longer installed"));
    }
    let path = config_home()
        .ok_or_else(|| io::Error::other("No settings folder"))?
        .join(LIST);
    save(&path, id)?;
    if current(&installed).is_some_and(|app| app.id == id) {
        Ok(())
    } else {
        Err(io::Error::other("Saved, but another list takes priority"))
    }
}
fn save(path: &Path, id: &str) -> io::Result<()> {
    // Keep a linked file linked, as people do with their settings.
    let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let old = match fs::read_to_string(&path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        old => old?,
    };
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let draft = path.with_extension(format!("list.{}", std::process::id()));
    fs::write(&draft, preferring(&old, id))?;
    fs::rename(&draft, &path).inspect_err(|_| {
        let _ = fs::remove_file(&draft);
    })
}

/// Become the preferred terminal, running `command` in it if there is one.
/// Returns only if that failed.
pub fn run(command: Vec<OsString>) -> io::Error {
    use std::os::unix::process::CommandExt;
    let installed = installed();
    let (program, mut args) = match current(&installed) {
        Some(app) => {
            let spec = app.launch.clone().expect("only startable terminals");
            (spec.program, spec.args)
        }
        // Without any desktop entry there may still be a program.
        None if catalog::executable_exists("bd-ember") => ("bd-ember".into(), Vec::new()),
        None => ("foot".into(), Vec::new()),
    };
    if !command.is_empty() {
        let flag = current(&installed)
            .and_then(|app| catalog::entry_value(&app.source, "X-TerminalArgExec"))
            .unwrap_or_else(|| "-e".into());
        args.extend((!flag.is_empty()).then_some(flag));
    }
    let mut terminal = Command::new(program);
    terminal.args(args).args(command);
    bd_session::environment::remove_secrets(&mut terminal);
    terminal.exec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_are_read_in_order_and_first_mention_wins() {
        let user = "# mine\nb.desktop:new\n-c.desktop\n/directive:x\n";
        let system = "a.desktop\nb.desktop\n+c.desktop\n-d.desktop\n";
        let (wanted, excluded) = preferences([user, system].into_iter());
        assert_eq!(wanted, ["b.desktop", "a.desktop"]);
        assert_eq!(
            excluded.into_iter().collect::<Vec<_>>(),
            ["c.desktop", "d.desktop"]
        );
    }
    #[test]
    fn choosing_moves_one_entry_and_keeps_the_rest() {
        let before = "# mine\na.desktop\nb.desktop:new\n-b.desktop\n";
        let after = "b.desktop\n# mine\na.desktop\n-b.desktop\n";
        assert_eq!(preferring(before, "b.desktop"), after);
        assert_eq!(preferring(after, "b.desktop"), after);
    }
    #[test]
    fn saving_keeps_a_linked_file_linked() {
        let home = tempfile::tempdir().unwrap();
        let (real, link) = (home.path().join("real"), home.path().join(LIST));
        fs::write(&real, "a.desktop\n").unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        save(&link, "b.desktop").unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(fs::read_to_string(&real).unwrap(), "b.desktop\na.desktop\n");
        assert_eq!(fs::read_dir(home.path()).unwrap().count(), 2);
    }
}
