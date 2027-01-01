//! Render the attention preview on GPUI's private headless backend.
use bd_desktop::views::AttentionView;
use bd_gui::ui::{App, AppContext};
use std::{cell::Cell, rc::Rc};
fn main() {
    let passed = Rc::new(Cell::new(false));
    let result = passed.clone();
    bd_gui::headless_application().run(move |cx: &mut App| {
        let opening = cx.open_window(
            bd_gui::AppWindowSpec::standard("org.babydragon.attention.check")
                .unwrap()
                .options(cx, None),
            |_, cx| cx.new(|_| AttentionView::default()),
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
    println!("Attention view rendered without a display, model, or process launch.");
}
