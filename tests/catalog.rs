//! Synthetic fixture tests: no application is actually launched.
use bd_desktop::{
    catalog::{Catalog, discover, parse_entry},
    state::Launcher,
};
use std::{fs, path::Path};

fn entry(name: &str, exec: &str) -> String {
    format!("[Desktop Entry]\nType=Application\nName={name}\nExec={exec}\n")
}
#[test]
fn literal_argv_and_field_codes_are_previewed() {
    let source = Path::new("/synthetic/example.desktop");
    let app = parse_entry(
        "example.desktop",
        source,
        &entry("Example", "example \"a b; c\" %% %u %c %k"),
    )
    .unwrap();
    let command = app.launch.unwrap();
    assert_eq!(command.program, "example");
    assert_eq!(
        command.args,
        ["a b; c", "%", "Example", "/synthetic/example.desktop"]
    );
    for bad in [
        "example %bad",
        "example \"unterminated",
        "%u example",
        "./relative",
    ] {
        assert!(
            parse_entry("x.desktop", source, &entry("X", bad))
                .unwrap()
                .launch
                .is_err()
        );
    }
}
#[test]
fn hidden_and_terminal_entries_are_never_silently_launched() {
    let source = Path::new("/synthetic/example.desktop");
    assert!(parse_entry("x.desktop", source, &(entry("X", "app") + "Hidden=true\n")).is_none());
    assert!(
        parse_entry(
            "x.desktop",
            source,
            &(entry("X", "app") + "OnlyShowIn=Other;\n")
        )
        .is_none()
    );
    assert!(
        parse_entry(
            "x.desktop",
            source,
            &(entry("X", "app") + "Terminal=true\n")
        )
        .unwrap()
        .launch
        .is_err()
    );
}
#[test]
fn precedence_and_recursive_desktop_ids() {
    let temp = tempfile::tempdir().unwrap();
    let first = temp.path().join("first");
    let second = temp.path().join("second");
    fs::create_dir_all(first.join("nested")).unwrap();
    fs::create_dir_all(&second).unwrap();
    fs::write(first.join("app.desktop"), entry("Preferred", "preferred")).unwrap();
    fs::write(second.join("app.desktop"), entry("Shadowed", "shadowed")).unwrap();
    fs::write(
        first.join("hidden.desktop"),
        entry("Hidden", "never") + "Hidden=true\n",
    )
    .unwrap();
    fs::write(second.join("hidden.desktop"), entry("Wrong", "never")).unwrap();
    fs::write(first.join("nested/tool.desktop"), entry("Tool", "tool")).unwrap();
    let catalog = discover(&[first, second]);
    assert_eq!(catalog.applications.len(), 2);
    assert_eq!(catalog.applications[0].name, "Preferred");
    assert_eq!(catalog.applications[1].id, "nested-tool.desktop");
}
#[test]
fn search_selection_and_apply_are_separate() {
    let source = Path::new("/synthetic/example.desktop");
    let catalog = Catalog {
        applications: vec![
            parse_entry("a.desktop", source, &entry("Synweft", "synweft")).unwrap(),
            parse_entry("b.desktop", source, &entry("Spool", "spool")).unwrap(),
        ],
        skipped: 0,
    };
    let mut state = Launcher::new(catalog);
    assert!(state.take_launch().is_none());
    state.search("snwft");
    assert_eq!(state.visible, [0]);
    state.preview(1);
    assert!(state.take_launch().is_none());
    state.preview(0);
    state.search("spool");
    assert!(state.take_launch().is_none());
    state.preview(1);
    assert_eq!(state.take_launch().unwrap().command.program, "spool");
    assert!(state.take_launch().is_none());
    state.search("|");
    assert!(state.error.is_some() && state.visible.is_empty());
}

#[test]
fn keyboard_selection_requires_distinct_confirmation() {
    let source = Path::new("/synthetic/example.desktop");
    let catalog = Catalog {
        applications: vec![
            parse_entry("a.desktop", source, &entry("App A", "app-a")).unwrap(),
            parse_entry(
                "b.desktop",
                source,
                &(entry("Disabled", "disabled") + "Terminal=true\n"),
            )
            .unwrap(),
            parse_entry("c.desktop", source, &entry("App C", "app-c")).unwrap(),
        ],
        skipped: 0,
    };
    let mut state = Launcher::new(catalog);
    assert_eq!(state.selected, Some(0));
    assert_eq!(state.navigate(true), Some(2));
    assert!(state.take_launch().is_none());
    assert!(!state.enter(false));
    assert!(state.pending.is_some());
    assert!(state.enter(false));
    assert_eq!(state.take_launch().unwrap().command.program, "app-c");
    state.navigate(false);
    assert!(state.enter(true));
    assert_eq!(state.take_launch().unwrap().command.program, "app-a");
    state.search("no such app");
    assert!(!state.enter(true));
}

#[test]
fn configured_terminal_wraps_literal_argv() {
    use bd_desktop::catalog::{TerminalCommand, parse_entry_with_terminal};
    let terminal = TerminalCommand::new("foot".into(), vec!["-e".into()]).unwrap();
    let command = parse_entry_with_terminal(
        "fixture.desktop",
        Path::new("/synthetic/fixture.desktop"),
        &(entry("Fixture", "app \"a b; literal\"") + "Terminal=true\nPath=/synthetic\n"),
        Some(&terminal),
    )
    .unwrap()
    .launch
    .unwrap();
    assert_eq!(command.program, "foot");
    assert_eq!(command.args, ["-e", "app", "a b; literal"]);
    assert_eq!(command.cwd.as_deref(), Some("/synthetic"));
}

#[test]
fn structured_launcher_queries_rank_and_filter_desktop_metadata() {
    let source = Path::new("/synthetic/example.desktop");
    let app = |id, name, metadata: &str| {
        parse_entry(id, source, &(entry(name, "fixture") + metadata)).unwrap()
    };
    let catalog = Catalog {
        applications: vec![
            app(
                "audio-player.desktop",
                "Music Library",
                "GenericName=Audio Player\nKeywords=mp3;album;rock\\;roll;\nCategories=AudioVideo;Player;\nComment=Play your collection\n",
            ),
            app(
                "audio-editor.desktop",
                "Music Editor",
                "GenericName=Tag Editor\nKeywords=mp3;metadata;\nCategories=AudioVideo;Utility;\nComment=Repair tags\n",
            ),
            app(
                "music-library-tool.desktop",
                "Other Tool",
                "Comment=Music Library\nCategories=Utility;\n",
            ),
        ],
        skipped: 0,
    };
    assert_eq!(catalog.applications[0].keywords, "mp3 album rock;roll");
    assert_eq!(catalog.applications[0].categories, "AudioVideo Player");
    let mut launcher = Launcher::new(catalog);
    launcher.search("\"Music Library\"");
    assert_eq!(
        launcher.visible,
        [0, 2],
        "name should rank ahead of comment"
    );
    launcher.search("keyword:mp3 !category:Utility");
    assert_eq!(launcher.visible, [0]);
    launcher.search("type:\"Tag Editor\" keyword:metadata");
    assert_eq!(launcher.visible, [1]);
    launcher.search("id:audio-editor");
    assert_eq!(launcher.visible, [1]);
    launcher.preview(1);
    assert!(launcher.pending.is_some());
    launcher.search("unknown:music");
    assert!(launcher.error.is_some());
    assert!(launcher.visible.is_empty() && launcher.pending.is_none());
    assert!(launcher.take_launch().is_none());
}
