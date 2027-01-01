//! Render a synthetic launcher on GPUI's private headless backend with no execution.
use bd_desktop::{
    catalog::{Catalog, parse_entry},
    views::LauncherView,
};
use bd_gui::ui::{App, AppContext};
use std::{cell::Cell, path::Path, rc::Rc};
fn main() {
    let passed = Rc::new(Cell::new(false));
    let result = passed.clone();
    bd_gui::headless_application().run(move |cx: &mut App| {
        let source = Path::new("/synthetic/demo.desktop");
        let catalog = Catalog {
            applications: vec![
                parse_entry(
                    "a.desktop",
                    source,
                    "[Desktop Entry]\nType=Application\nName=Example A\nExec=not-run",
                )
                .unwrap(),
                parse_entry(
                    "b.desktop",
                    source,
                    "[Desktop Entry]\nType=Application\nName=Example B\nExec=not-run",
                )
                .unwrap(),
            ],
            skipped: 0,
        };
        let opening = cx.open_window(
            bd_gui::AppWindowSpec::standard("org.babydragon.desktop.check")
                .unwrap()
                .options(cx, None),
            move |window, cx| cx.new(|cx| LauncherView::new(catalog, false, window, cx)),
        );
        cx.spawn(async move |cx| {
            let handle = opening.await.unwrap();
            cx.update(|app| {
                app.update_window(handle.into(), |_, window, app| {
                    window.draw(app).clear(app);
                    result.set(true);
                    window.remove_window();
                })
            })
            .unwrap();
            cx.update(|app| app.quit());
        })
        .detach();
    });
    assert!(passed.get());
    println!("Synthetic launcher rendered without a display or process launch.");
}
