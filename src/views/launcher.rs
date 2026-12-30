//! Search and explicit launch preview. Querying, selecting or closing does not spawn a process.
use crate::{catalog::Catalog, state::Launcher};
use bd_gui::{
    ActionAvailability, ButtonVariant, Role, TextField, action_button, banner, card, color,
    keyboard_group, row,
};
use gpui::{
    Context, Entity, Focusable, SharedString, UniformListScrollHandle, Window, div, prelude::*, px,
    uniform_list,
};

/// Window or embedded launcher backed by the same pure state model.
pub struct LauncherView {
    state: Launcher,
    panel_origin: Option<bool>,
    search: Entity<TextField>,
    status: String,
    scroll: UniformListScrollHandle,
    allow_launch: bool,
    single_enter: bool,
    icons: std::collections::BTreeMap<String, std::path::PathBuf>,
    icon_theme: String,
}

impl LauncherView {
    /// Build a launcher over a previously read catalog; demo mode cannot spawn.
    pub fn new(
        catalog: Catalog,
        allow_launch: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new_with_mode(catalog, allow_launch, false, window, cx)
    }
    /// Configure optional single-Enter launch; synthetic views remain non-executing.
    pub fn new_with_mode(
        catalog: Catalog,
        allow_launch: bool,
        single_enter: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| {
            TextField::new("Apps", "Search name, keyword or category…", "", 1024, cx).unwrap()
        });
        let focus = search.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.observe(&search, |view, field, cx| {
            view.state.search(field.read(cx).text());
            view.scroll.scroll_to_item(0, gpui::ScrollStrategy::Top);
            cx.notify();
        })
        .detach();
        let icon_theme = crate::catalog::IconResolver::selected_theme();
        let icons = resolve_icons(&catalog, &icon_theme);
        cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(1))
                    .await;
                if weak
                    .update(cx, |view: &mut Self, cx| {
                        let theme = crate::catalog::IconResolver::selected_theme();
                        if theme != view.icon_theme {
                            view.icons = resolve_icons(&view.state.catalog, &theme);
                            view.icon_theme = theme;
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        Self {
            state: Launcher::new(catalog),
            panel_origin: None,
            search,
            status: String::new(),
            scroll: UniformListScrollHandle::new(),
            allow_launch,
            single_enter,
            icons,
            icon_theme,
        }
    }
    pub(super) fn with_panel_origin(mut self, bottom: bool) -> Self {
        self.panel_origin = Some(bottom);
        self
    }
    pub(super) fn with_pinned(mut self, pinned: Vec<String>) -> Self {
        self.state.set_pinned(pinned);
        self
    }
    pub(super) fn new_pinned(
        app: crate::catalog::Application,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self::new_with_mode(
            Catalog {
                applications: vec![app],
                skipped: 0,
            },
            true,
            false,
            window,
            cx,
        );
        view.state.preview(0);
        view
    }
    fn key(&mut self, event: &gpui::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if window.default_prevented() || self.search.read(cx).is_composing() {
            return;
        }
        let keys = &event.keystroke;
        let modifiers = &keys.modifiers;
        if modifiers.control
            || modifiers.alt
            || modifiers.shift
            || modifiers.platform
            || modifiers.function
        {
            return;
        }
        match keys.key.as_str() {
            "up" | "down" if self.search.read(cx).focus_handle(cx).is_focused(window) => {
                if let Some(row) = self.state.navigate(keys.key == "down") {
                    self.scroll
                        .scroll_to_item(row, gpui::ScrollStrategy::Nearest);
                }
            }
            "home" | "end" if self.search.read(cx).focus_handle(cx).is_focused(window) => {
                if let Some(row) = self.state.select_edge(keys.key == "home") {
                    self.scroll
                        .scroll_to_item(row, gpui::ScrollStrategy::Nearest);
                }
            }
            "pageup" | "pagedown" if self.search.read(cx).focus_handle(cx).is_focused(window) => {
                if let Some(row) = self.state.navigate_page(keys.key == "pagedown", 6) {
                    self.scroll
                        .scroll_to_item(row, gpui::ScrollStrategy::Nearest);
                }
            }
            "enter" if self.search.read(cx).focus_handle(cx).is_focused(window) => {
                if !event.is_held && self.state.enter(self.single_enter) {
                    self.launch(cx);
                }
            }
            "escape" if !event.is_held => {
                if self.state.pending.is_some() {
                    self.state.pending = None;
                } else if self.state.category.is_some() {
                    self.state.set_category(None);
                    self.scroll.scroll_to_item(0, gpui::ScrollStrategy::Top);
                } else {
                    window.remove_window();
                }
            }
            _ => return,
        }
        window.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }
    fn launch(&mut self, cx: &mut Context<Self>) {
        if !self.allow_launch {
            return;
        }
        if let Some(preview) = self.state.take_launch() {
            self.status = match preview.command.launch() {
                Ok(()) => format!("Started {}", preview.name),
                Err(e) => format!("Could not launch {}: {e}", preview.name),
            };
            cx.notify();
        }
    }
}

fn resolve_icons(
    catalog: &Catalog,
    theme: &str,
) -> std::collections::BTreeMap<String, std::path::PathBuf> {
    let resolver = crate::catalog::IconResolver::for_theme(theme);
    catalog
        .applications
        .iter()
        .filter_map(|a| a.icon.as_ref())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .take(512)
        .filter_map(|name| resolver.lookup(name).map(|path| (name.clone(), path)))
        .collect()
}

impl gpui::Render for LauncherView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let host = cx.entity();
        let categories = self.state.available_categories();
        let visible_count = self.state.visible.len();
        let content = keyboard_group(div())
            .on_key_down(cx.listener(Self::key))
            .size_full()
            .flex()
            .flex_col()
            .p_4()
            .gap_3()
            .bg(bd_gui::canvas_bg())
            .text_color(color(Role::Body))
            .child(
                row()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .items_baseline()
                            .gap_2()
                            .child(
                                div()
                                    .text_size(px(18.))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child("Apps"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(color(Role::Muted))
                                    .child(format!(
                                        "{visible_count} {}",
                                        if visible_count == 1 { "app" } else { "apps" }
                                    )),
                            ),
                    )
                    .child(action_button(
                        "close-launcher",
                        "Close",
                        ButtonVariant::Secondary,
                        ActionAvailability::Ready,
                        |_, window, _| window.remove_window(),
                    )),
            )
            .child(self.search.clone())
            .when(!categories.is_empty(), |view| {
                let mut tabs = row().gap_1().flex_wrap().child(action_button(
                    "cat-all",
                    "All",
                    if self.state.category.is_none() {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Ghost
                    },
                    ActionAvailability::Ready,
                    cx.listener(|v, _, _, cx| {
                        v.state.set_category(None);
                        v.scroll.scroll_to_item(0, gpui::ScrollStrategy::Top);
                        cx.notify();
                    }),
                ));
                for (i, cat) in categories.iter().copied().enumerate() {
                    tabs = tabs.child(div().id(("cat-tab", i)).child(action_button(
                        "cat",
                        cat.label(),
                        if self.state.category == Some(cat) {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Ghost
                        },
                        ActionAvailability::Ready,
                        cx.listener(move |v, _, _, cx| {
                            v.state.set_category(Some(cat));
                            v.scroll.scroll_to_item(0, gpui::ScrollStrategy::Top);
                            cx.notify();
                        }),
                    )));
                }
                view.child(tabs)
            })
            .when_some(self.state.error.as_ref(), |view, error| {
                view.child(banner(error.clone(), Role::Error))
            })
            .child(
                div().flex_1().min_h(px(80.)).child(
                    uniform_list(
                        "applications",
                        self.state.visible.len(),
                        move |range, _, cx| {
                            let view = host.read(cx);
                            range
                                .map(|row_index| {
                                    let index = view.state.visible[row_index];
                                    let app = &view.state.catalog.applications[index];
                                    let is_pinned = view.state.pinned.contains(&app.id);
                                    let clicked = host.clone();
                                    let row_click = host.clone();
                                    let launchable = app.launch.is_ok();
                                    div()
                                        .id(("application-row", index))
                                        // UniformList lays items out as individual roots;
                                        // explicitly fill the viewport rather than measuring
                                        // each row at its own intrinsic content width.
                                        .w_full()
                                        .h(px(42.))
                                        .rounded_md()
                                        .when(view.state.selected == Some(row_index), |d| {
                                            d.bg(color(Role::Raised))
                                        })
                                        .hover(|d| d.bg(color(Role::Hover)))
                                        .px_2()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .on_click(move |event, _, cx| {
                                            row_click.update(cx, |view, cx| {
                                                view.state.selected = Some(row_index);
                                                if event.click_count() >= 2 && launchable {
                                                    view.state.preview(index);
                                                }
                                                cx.notify();
                                            });
                                        })
                                        .child(
                                            div()
                                                .w(px(24.))
                                                .h(px(24.))
                                                .flex_none()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .child(
                                                    if let Some(icon) = app
                                                        .icon
                                                        .as_ref()
                                                        .and_then(|name| view.icons.get(name))
                                                    {
                                                        gpui::img(icon.clone())
                                                            .size(px(24.))
                                                            .into_any_element()
                                                    } else {
                                                        div()
                                                            .text_color(color(Role::Muted))
                                                            .child("◇")
                                                            .into_any_element()
                                                    },
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w(px(0.))
                                                .overflow_hidden()
                                                .flex()
                                                .flex_col()
                                                .child(
                                                    row()
                                                        .gap_1()
                                                        .items_center()
                                                        .child(
                                                            div()
                                                                .truncate()
                                                                .font_weight(
                                                                    gpui::FontWeight::MEDIUM,
                                                                )
                                                                .child(SharedString::from(
                                                                    match &app.launch {
                                                                        Ok(_) => app.name.clone(),
                                                                        Err(reason) => {
                                                                            format!(
                                                                                "{} · {reason}",
                                                                                app.name
                                                                            )
                                                                        }
                                                                    },
                                                                )),
                                                        )
                                                        .when(is_pinned, |r| {
                                                            r.child(
                                                                div()
                                                                    .px_1()
                                                                    .rounded_sm()
                                                                    .bg(color(Role::Focus))
                                                                    .text_size(px(10.))
                                                                    .text_color(color(Role::Accent))
                                                                    .child("Pinned"),
                                                            )
                                                        }),
                                                )
                                                .when(
                                                    !app.generic_name.is_empty()
                                                        || !app.comment.is_empty(),
                                                    |name| {
                                                        name.child(
                                                            div()
                                                                .text_size(px(11.))
                                                                .text_color(color(Role::Muted))
                                                                .truncate()
                                                                .child(SharedString::from(
                                                                    if app.generic_name.is_empty() {
                                                                        app.comment.clone()
                                                                    } else {
                                                                        app.generic_name.clone()
                                                                    },
                                                                )),
                                                        )
                                                    },
                                                ),
                                        )
                                        .child(action_button(
                                            "preview",
                                            "Preview",
                                            ButtonVariant::Secondary,
                                            if launchable {
                                                ActionAvailability::Ready
                                            } else {
                                                ActionAvailability::Disabled
                                            },
                                            move |_, _, cx| {
                                                clicked.update(cx, |view, cx| {
                                                    view.state.preview(index);
                                                    cx.notify();
                                                });
                                            },
                                        ))
                                })
                                .collect()
                        },
                    )
                    .track_scroll(&self.scroll)
                    .size_full(),
                ),
            )
            .when_some(self.state.pending.as_ref(), |view, pending| {
                view.child(
                    card()
                        .p_3()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(format!("Launch {}", pending.name))
                        .child(div().text_size(px(11.)).child(pending.command.preview()))
                        .child(
                            row()
                                .justify_end()
                                .child(action_button(
                                    "cancel-preview",
                                    "Cancel",
                                    ButtonVariant::Secondary,
                                    ActionAvailability::Ready,
                                    cx.listener(|view, _, _, cx| {
                                        view.state.pending = None;
                                        cx.notify();
                                    }),
                                ))
                                .child(action_button(
                                    "apply-launch",
                                    "Launch selected",
                                    ButtonVariant::Primary,
                                    if self.allow_launch {
                                        ActionAvailability::Ready
                                    } else {
                                        ActionAvailability::Disabled
                                    },
                                    cx.listener(|view, _, _, cx| view.launch(cx)),
                                )),
                        ),
                )
            })
            .child(div().text_size(px(12.)).child(if self.allow_launch {
                self.status.clone()
            } else {
                "Synthetic demo: application execution disabled.".into()
            }));
        super::popover::reveal(content, self.panel_origin, false)
    }
}
