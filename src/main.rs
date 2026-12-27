//! Desktop shell entry point. Ordinary read-only preview is the default.
use gpui::App;
fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!(
            "bd-desktop [--attention-preview | --launcher | --panel [--reserve] [--background]]\nDefault: synthetic application preview with launch disabled. --attention-preview shows model-free switching, compact context and shared functional views. --launcher opens the real installed-app browser in a normal window. --panel explicitly requests a Wayland panel; --reserve explicitly reserves space, --background explicitly adds a wallpaper layer."
        );
        return;
    }
    let attention = args.iter().any(|a| a == "--attention-preview");
    let panel = args.iter().any(|a| a == "--panel");
    let launcher = args.iter().any(|a| a == "--launcher");
    let reserve = args.iter().any(|a| a == "--reserve");
    let background = args.iter().any(|a| a == "--background");
    if args.iter().any(|a| {
        !matches!(
            a.as_str(),
            "--attention-preview" | "--launcher" | "--panel" | "--reserve" | "--background"
        )
    }) || (!panel && (reserve || background))
        || (panel && launcher)
        || (attention && (panel || launcher))
    {
        eprintln!("Invalid options; use --help");
        std::process::exit(2);
    }
    bd_gui::application().run(move |cx: &mut App| {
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
            bd_desktop::views::open_panel(cx, reserve);
        } else if attention {
            bd_desktop::views::open_attention(cx);
        } else if launcher {
            bd_desktop::views::open_launcher_window(cx);
        } else {
            bd_desktop::views::open_preview(cx);
        }
    });
}
