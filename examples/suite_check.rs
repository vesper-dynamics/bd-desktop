//! Optional integration proof over actual staged desktop entries. It never
//! executes without the explicit isolated nested-suite smoke option.
use bd_desktop::{
    catalog::{TerminalCommand, discover_with_terminal},
    live_tasks::LiveTasks,
    state::Launcher,
};
use std::{path::PathBuf, thread, time::Duration};

const APPS: [(&str, &str); 15] = [
    ("org.babydragon.launcher.window.desktop", "bd-desktop"),
    ("org.babydragon.activity.desktop", "bd-desktop"),
    ("org.babydragon.weft.desktop", "weft"),
    ("org.babydragon.synweft.desktop", "synweft"),
    ("org.babydragon.player.desktop", "bd-player"),
    ("org.babydragon.video.desktop", "bd-video"),
    ("org.babydragon.convert.desktop", "bd-convert"),
    ("org.babydragon.mp3diags.desktop", "bd-mp3diags"),
    ("org.babydragon.files.desktop", "bd-files"),
    ("org.babydragon.ember.desktop", "bd-ember"),
    ("org.babydragon.monitor.desktop", "bd-monitor"),
    ("org.babydragon.viewer.desktop", "bd-viewer"),
    ("org.babydragon.settings.desktop", "bd-settings"),
    ("org.babydragon.notes.desktop", "bd-notes"),
    ("org.babydragon.edit.desktop", "bd-edit"),
];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let stage = match args.as_slice() {
        [path] | [path, _] => PathBuf::from(path),
        _ => return Err("usage: suite_check STAGE [--launch-files]".into()),
    };
    let launch = args.get(1).is_some_and(|arg| arg == "--launch-files");
    if args.len() == 2 && !launch {
        return Err("unknown option".into());
    }
    let terminal = TerminalCommand::new("foot".to_owned(), vec![])?;
    let catalog = discover_with_terminal(&[stage.join("share/applications")], Some(&terminal));
    assert_eq!(catalog.applications.len(), APPS.len());
    for (id, command) in APPS {
        let app = catalog
            .applications
            .iter()
            .find(|app| app.id == id)
            .unwrap();
        let spec = app.launch.as_ref().expect("built entry not launchable");
        if command == "weft" {
            assert_eq!(spec.program, "foot");
            assert_eq!(spec.args, ["weft"]);
        } else {
            assert_eq!(spec.program, command);
            if id == "org.babydragon.activity.desktop" {
                assert_eq!(spec.args, ["--activity-book"]);
            }
        }
    }
    let mut model = Launcher::new(catalog);
    model.search("Baby Dragon Files");
    let index = *model
        .visible
        .iter()
        .find(|&&index| model.catalog.applications[index].id == "org.babydragon.files.desktop")
        .expect("Files missing from actual fuzzy search");
    // A preview is not execution, and a changed search cancels it.
    model.preview(index);
    assert!(model.pending.is_some());
    model.search("Baby Dragon Files");
    assert!(model.take_launch().is_none());
    println!("PASS fourteen staged entries, exact launch destinations, search and cancellation");
    if !launch {
        return Ok(());
    }
    // The runner starts a private mount/network/PID namespace, fresh /tmp,
    // and synthetic HOME. Never connect to host Wayland or real files.
    let private_path =
        |name| std::env::var(name).is_ok_and(|path| path.starts_with("/tmp/bd-nested-suite."));
    if std::env::var("BD_SUITE_SMOKE").as_deref() != Ok("private")
        || !stage
            .to_str()
            .is_some_and(|path| path.starts_with("/tmp/bd-nested-suite."))
        || !private_path("HOME")
        || !private_path("XDG_RUNTIME_DIR")
        || std::env::var_os("DISPLAY").is_some()
        || !bd_desktop::live_tasks::nested_display_selected()
    {
        return Err("actual launch requires the isolated nested-suite-smoke runner".into());
    }
    let tasks = LiveTasks::connect()?;
    for _ in 0..100 {
        if tasks.snapshot().status.is_empty() {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    assert!(tasks.snapshot().status.is_empty());
    assert!(tasks.snapshot().tasks.is_empty());
    model.preview(index);
    model.search("Baby Dragon Files"); // Cancel.
    thread::sleep(Duration::from_millis(200));
    assert!(tasks.snapshot().tasks.is_empty());
    model.preview(index);
    assert!(model.enter(false));
    let approved = model.take_launch().expect("explicit confirmation");
    assert_eq!(approved.command.program, "bd-files");
    assert!(approved.command.args.is_empty());
    assert!(model.take_launch().is_none());
    approved.command.launch()?;
    let mut ident = None;
    for _ in 0..200 {
        let snapshot = tasks.snapshot();
        if snapshot.tasks.len() == 1 && snapshot.tasks[0].app_id == "org.babydragon.files" {
            ident = Some(snapshot.tasks[0].identifier.clone());
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    let ident = ident.ok_or("the actual Files app never appeared in the task list")?;
    println!("SUITE_MAPPED {ident}");
    // The private runner minimizes/restores this same ID and closes the one
    // synthetic child. Confirm the committed foreign-task entry disappears.
    for _ in 0..300 {
        if tasks.snapshot().tasks.is_empty() {
            println!("PASS Files disappeared from live task list after closing fixture process");
            return Ok(());
        }
        thread::sleep(Duration::from_millis(50));
    }
    Err("fixture app did not leave its task list".into())
}
