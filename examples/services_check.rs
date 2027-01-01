//! Render actual service views on the private GPUI headless platform.
use bd_desktop::views::ServicePreview;
use bd_gui::ui::{App, AppContext};
use std::{cell::Cell, rc::Rc};
fn main() {
    let passed = Rc::new(Cell::new(false));
    let result = passed.clone();
    bd_gui::headless_application().run(move |cx: &mut App| {
        let opening = cx.open_window(
            bd_gui::AppWindowSpec::standard("org.babydragon.services.check")
                .unwrap()
                .options(cx, None),
            |_, cx| cx.new(ServicePreview::new),
        );
        cx.spawn(async move |cx| {
            let handle = opening.await.unwrap();
            cx.update(|app| {
                app.update_window(handle.into(), |_, w, app| {
                    w.draw(app).clear(app);
                    result.set(true);
                    w.remove_window();
                })
            })
            .unwrap();
            cx.update(|app| app.quit());
        })
        .detach();
    });
    assert!(passed.get());
    println!(
        "Calendar and status views rendered with synthetic read-only data; no host service connected."
    );
}
