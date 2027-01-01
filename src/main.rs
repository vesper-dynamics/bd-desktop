//! Desktop shell entry point. Ordinary read-only preview is the default.
use gpui::App;
fn main() {
    let mut command = std::env::args_os().skip(1);
    if command.next().is_some_and(|flag| flag == "--run-terminal") {
        let error = bd_desktop::default_terminal::run(command.collect());
        eprintln!("Could not open a terminal: {error}");
        std::process::exit(1);
    }
    let raw: Vec<_> = std::env::args().skip(1).collect();
    let mut args = Vec::new();
    let mut terminal_program = None;
    let mut theme = None;
    let mut panel_edge = None;
    let mut default_edge = None;
    let mut terminal_args = Vec::new();
    let mut iter = raw.into_iter();
    while let Some(flag) = iter.next() {
        match flag.as_str() {
            "--panel-edge" if panel_edge.is_none() => {
                panel_edge = match iter.next().as_deref() {
                    Some("top") => Some(false),
                    Some("bottom") => Some(true),
                    _ => {
                        eprintln!("Panel edge must be top or bottom");
                        std::process::exit(2)
                    }
                };
            }
            "--panel-default-edge" if default_edge.is_none() => {
                default_edge = match iter.next().as_deref() {
                    Some("top") => Some(false),
                    Some("bottom") => Some(true),
                    _ => {
                        eprintln!("Default edge must be top or bottom");
                        std::process::exit(2)
                    }
                };
            }
            "--theme" if theme.is_none() => {
                theme = iter
                    .next()
                    .and_then(|name| bd_gui::DesktopTheme::from_id(&name));
                if theme.is_none() {
                    eprintln!("Unknown or missing theme; use --help");
                    std::process::exit(2);
                }
            }
            "--terminal-program" if terminal_program.is_none() => {
                let Some(program) = iter.next() else {
                    eprintln!("Missing terminal program");
                    std::process::exit(2);
                };
                terminal_program = Some(program);
            }
            "--terminal-arg" if terminal_program.is_some() => {
                let Some(arg) = iter.next() else {
                    eprintln!("Missing terminal argument");
                    std::process::exit(2);
                };
                terminal_args.push(arg);
            }
            _ => args.push(flag),
        }
    }
    let terminal = terminal_program
        .map(|program| bd_desktop::catalog::TerminalCommand::new(program, terminal_args))
        .transpose()
        .unwrap_or_else(|error| {
            eprintln!("{error}");
            std::process::exit(2);
        });
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!(
            "bd-desktop [--activity-book | --activity-book-preview | --activity-context | --attention-preview | --launcher | --panel [--reserve] [--background] [--live-tasks]] [--single-enter]\nDefault: synthetic application preview with launch disabled. --attention-preview shows model-free switching, compact context and shared functional views. --launcher opens the real installed-app browser in a normal window. --panel explicitly requests a Wayland panel; --reserve explicitly reserves space, --background explicitly adds a passive wallpaper layer using the shared approved image, or the themed fallback. --single-enter opts into direct Enter launch. --run-terminal [COMMAND [ARG...]] becomes the preferred terminal of xdg-terminals.list, or Ember or Foot. --terminal-program PATH [--terminal-arg ARG] configures Terminal=true entries. --split selects the four-area Split presentation for this launch without saving it; newly selected Split uses non-reserving window dodge unless --reserve is also given. --panel-edge top|bottom overrides the saved startbar position for legacy layouts. --panel-default-edge top|bottom and --panel-default-reserve provide fallback layout defaults; saved panel.json otherwise wins. --notifications opts in to the private Baby Dragon session bus. --tray opts in to private tray. --media-controls opts in to the private-session bd-player Now Playing strip. --system-status opts in to read-only host status; --audio-controls additionally enables deliberate shared audio changes."
        );
        println!(
            "--theme NAME selects a color palette: {}",
            bd_gui::DesktopTheme::ALL.map(|theme| theme.id()).join(", ")
        );
        return;
    }
    if args == ["--activity-context"]
        && theme.is_none()
        && terminal.is_none()
        && panel_edge.is_none()
        && default_edge.is_none()
    {
        match bd_desktop::activity_context_packet() {
            Ok(packet) => println!("{}", String::from_utf8_lossy(&packet)),
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(1);
            }
        }
        return;
    }
    let activity_book = args.iter().any(|a| a == "--activity-book");
    let activity_preview = args.iter().any(|a| a == "--activity-book-preview");
    let attention = args.iter().any(|a| a == "--attention-preview");
    let panel = args.iter().any(|a| a == "--panel");
    let split = args.iter().any(|a| a == "--split");
    let launcher = args.iter().any(|a| a == "--launcher");
    let single_enter = args.iter().any(|a| a == "--single-enter");
    let live_tasks = args.iter().any(|a| a == "--live-tasks");
    let reserve = args.iter().any(|a| a == "--reserve");
    let default_reserve = args.iter().any(|a| a == "--panel-default-reserve");
    let background = args.iter().any(|a| a == "--background");
    let notifications = args.iter().any(|a| a == "--notifications");
    let system_status = args.iter().any(|a| a == "--system-status");
    let tray = args.iter().any(|a| a == "--tray");
    let media_controls = args.iter().any(|a| a == "--media-controls");
    let audio_controls = args.iter().any(|a| a == "--audio-controls");
    if args.iter().any(|a| {
        !matches!(
            a.as_str(),
            "--activity-book"
                | "--activity-book-preview"
                | "--attention-preview"
                | "--launcher"
                | "--panel"
                | "--split"
                | "--reserve"
                | "--panel-default-reserve"
                | "--background"
                | "--live-tasks"
                | "--single-enter"
                | "--notifications"
                | "--system-status"
                | "--audio-controls"
                | "--tray"
                | "--media-controls"
        )
    }) || (!panel
        && (split
            || reserve
            || background
            || live_tasks
            || notifications
            || system_status
            || audio_controls
            || tray
            || media_controls
            || panel_edge.is_some()
            || default_edge.is_some()
            || default_reserve))
        || (audio_controls && !system_status)
        || ((single_enter || terminal.is_some()) && !(panel || launcher))
        || ((activity_book || activity_preview)
            && (panel || launcher || attention || (activity_book && activity_preview)))
        || (panel && launcher)
        || (attention && (panel || launcher))
    {
        eprintln!("Invalid options; use --help");
        std::process::exit(2);
    }
    if (live_tasks || background) && !bd_desktop::live_tasks::nested_display_selected() {
        eprintln!("--live-tasks and --background require explicitly selecting a bd-dragon display");
        std::process::exit(2);
    }
    if (notifications || tray || audio_controls || media_controls)
        && let Err(error) = bd_desktop::notifications::validate_environment()
    {
        eprintln!("{error}");
        std::process::exit(2);
    }
    bd_gui::application().run(move |cx: &mut App| {
        bd_gui::start_theme_sync(cx, bd_gui::DesktopTheme::default(), theme);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit()
            }
        })
        .detach();
        if panel {
            if background {
                bd_desktop::views::open_wallpaper(cx);
            }
            bd_desktop::views::open_panel_with_services(
                cx,
                bd_desktop::views::PanelOptions {
                    split,
                    reserve: reserve || default_reserve,
                    reserve_override: reserve.then_some(true),
                    live_tasks,
                    single_enter,
                    terminal,
                    bottom: default_edge.unwrap_or(false),
                    edge_override: panel_edge,
                    notifications,
                    system_status,
                    audio_controls,
                    media_controls,
                    tray,
                },
            );
        } else if activity_book || activity_preview {
            bd_desktop::views::open_activity_book(cx, activity_preview);
        } else if attention {
            bd_desktop::views::open_attention(cx);
        } else if launcher {
            bd_desktop::views::open_launcher_with_mode(cx, single_enter, terminal);
        } else {
            bd_desktop::views::open_preview(cx);
        }
    });
}
