//! Search and explicit launch preview. Querying, selecting or closing does not spawn a process.
use crate::{catalog::Catalog, state::Launcher};
use bd_gui::ui::{
    Context, Entity, Focusable, SharedString, UniformListScrollHandle, Window, div, prelude::*, px,
    uniform_list,
};
use bd_gui::{
    ActionAvailability, ButtonVariant, Role, TextField, action_button, banner, card, color,
    keyboard_group, presence, row,
};

/// Window or embedded launcher backed by the same pure state model.
pub struct LauncherView {
    state: Launcher,
    panel_origin: Option<bool>,
    panel: Option<bd_gui::ui::WeakEntity<super::panel::Panel>>,
    search: Entity<TextField>,
    status: String,
    scroll: UniformListScrollHandle,
    allow_launch: bool,
    single_enter: bool,
    grid_mode: bool,
    compact: bool,
    requested_height: Option<f32>,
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
            TextField::try_new("Apps", "Search name, keyword or category…", "", 1024, cx).unwrap()
        });
        let focus = search.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.observe_window_activation(window, |view, window, cx| {
            if window.is_window_active() {
                view.focus_search(window, cx);
            }
        })
        .detach();
        cx.observe(&search, |view, field, cx| {
            view.state.search(field.read(cx).text());
            view.scroll
                .scroll_to_item(0, bd_gui::ui::ScrollStrategy::Top);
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
            panel: None,
            search,
            status: String::new(),
            scroll: UniformListScrollHandle::new(),
            allow_launch,
            single_enter,
            grid_mode: false,
            compact: false,
            requested_height: None,
            icons,
            icon_theme,
        }
    }
    pub(super) fn focus_search(&self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = self.search.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
    }
    pub(super) fn with_panel_origin(mut self, bottom: bool) -> Self {
        self.panel_origin = Some(bottom);
        self
    }
    pub(super) fn with_panel(mut self, panel: bd_gui::ui::WeakEntity<super::panel::Panel>) -> Self {
        self.panel = Some(panel);
        self
    }
    pub(super) fn with_compact_palette(mut self, browse: bool) -> Self {
        self.compact = true;
        self.grid_mode = browse;
        self
    }
    pub(super) fn with_pinned(mut self, pinned: Vec<String>) -> Self {
        self.state.set_pinned(pinned);
        self
    }
    pub(super) fn new_pinned(
        app: crate::catalog::Application,
        status: String,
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
        view.status = status;
        view
    }
    fn key(
        &mut self,
        event: &bd_gui::ui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
                        .scroll_to_item(row, bd_gui::ui::ScrollStrategy::Nearest);
                }
            }
            "home" | "end" if self.search.read(cx).focus_handle(cx).is_focused(window) => {
                if let Some(row) = self.state.select_edge(keys.key == "home") {
                    self.scroll
                        .scroll_to_item(row, bd_gui::ui::ScrollStrategy::Nearest);
                }
            }
            "pageup" | "pagedown" if self.search.read(cx).focus_handle(cx).is_focused(window) => {
                if let Some(row) = self.state.navigate_page(keys.key == "pagedown", 6) {
                    self.scroll
                        .scroll_to_item(row, bd_gui::ui::ScrollStrategy::Nearest);
                }
            }
            "enter" if self.search.read(cx).focus_handle(cx).is_focused(window) => {
                let direct = self.single_enter || self.panel_origin.is_some() || self.compact;
                if !event.is_held && self.state.enter(direct) {
                    self.launch(window, cx);
                }
            }
            "escape" if !event.is_held => {
                if self.state.pending.is_some() {
                    self.state.pending = None;
                } else if self.state.category.is_some() {
                    self.state.set_category(None);
                    self.scroll
                        .scroll_to_item(0, bd_gui::ui::ScrollStrategy::Top);
                } else {
                    presence::dismiss(window, cx);
                }
            }
            _ => return,
        }
        window.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }
    fn launch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.allow_launch {
            return;
        }
        if let Some(preview) = self.state.take_launch() {
            let result = if let Some(panel) = &self.panel {
                panel
                    .update(cx, |panel, _| {
                        panel.launch_app(&preview.id, &preview.command)
                    })
                    .unwrap_or_else(|_| Err(std::io::Error::other("Desktop shell unavailable")))
            } else {
                preview.command.launch()
            };
            match result {
                Ok(()) => {
                    self.status = format!("Started {}", preview.name);
                    if self.panel_origin.is_some() || self.compact {
                        presence::dismiss(window, cx);
                        return;
                    }
                }
                Err(e) => self.status = format!("Could not launch {}: {e}", preview.name),
            }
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

/// Content-fit height for the bottom-anchored palette; a bounded viewport scrolls.
pub(super) fn compact_height(count: usize, grid: bool, pending: bool) -> f32 {
    let content = if grid {
        count.div_ceil(4).clamp(1, 4) as f32 * 96.
    } else {
        count.clamp(1, 8) as f32 * 44.
    };
    (134. + content + if pending { 110. } else { 0. }).clamp(208., 460.)
}
impl bd_gui::ui::Render for LauncherView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let host = cx.entity();
        let categories = self.state.available_categories();
        let visible_count = self.state.visible.len();
        let show_grid = self.grid_mode && (!self.compact || self.search.read(cx).text().is_empty());
        if self.compact && self.panel_origin.is_some() {
            let desired = compact_height(visible_count, show_grid, self.state.pending.is_some());
            if self.requested_height != Some(desired) {
                self.requested_height = Some(desired);
                let width = window.viewport_size().width;
                window.on_next_frame(move |window, _| {
                    window.resize(bd_gui::ui::size(width, px(desired)))
                });
            }
        }
        let content =
            keyboard_group(div())
                .id("launcher-root")
                .on_mouse_exit(super::hint::clear_on_exit)
                .on_key_down(cx.listener(Self::key))
                .size_full()
                .flex()
                .flex_col()
                .p_4()
                .gap_3()
                .when(self.panel_origin.is_none(), |d| d.bg(bd_gui::canvas_bg()))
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
                                        .font_weight(bd_gui::ui::FontWeight::SEMIBOLD)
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
                        .child(
                            row()
                                .gap_1()
                                .child(
                                    bd_gui::icon_button(
                                        "launcher-view-list",
                                        bd_gui::Icon::ViewList,
                                        "List view",
                                        !show_grid,
                                    )
                                    .on_click(cx.listener(
                                        |v, _, _, cx| {
                                            v.grid_mode = false;
                                            cx.notify();
                                        },
                                    )),
                                )
                                .child(
                                    bd_gui::icon_button(
                                        "launcher-view-grid",
                                        bd_gui::Icon::GridView,
                                        "Grid view",
                                        show_grid,
                                    )
                                    .on_click(cx.listener(
                                        |v, _, _, cx| {
                                            v.grid_mode = true;
                                            cx.notify();
                                        },
                                    )),
                                )
                                .child(
                                    bd_gui::icon_button(
                                        "close-launcher",
                                        bd_gui::Icon::Close,
                                        "Close",
                                        false,
                                    )
                                    .on_click(|_, window, cx| presence::dismiss(window, cx)),
                                ),
                        ),
                )
                .when(!self.compact, |d| d.child(self.search.clone()))
                .when(!self.compact && !categories.is_empty(), |view| {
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
                            v.scroll.scroll_to_item(0, bd_gui::ui::ScrollStrategy::Top);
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
                                v.scroll.scroll_to_item(0, bd_gui::ui::ScrollStrategy::Top);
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
                    div()
                        .flex_1()
                        .min_h(px(if self.compact { 44. } else { 80. }))
                        .child(if show_grid {
                            let mut grid = div()
                                .id("applications-grid")
                                .size_full()
                                .overflow_y_scroll()
                                .flex()
                                .flex_wrap()
                                .content_start()
                                .gap_2();
                            for (row_index, &index) in self.state.visible.iter().enumerate() {
                                let app = &self.state.catalog.applications[index];
                                let launchable = app.launch.is_ok();
                                let selected = self.state.selected == Some(row_index);
                                let tile_click = host.clone();
                                let hint = app.clone();
                                grid = grid.child(
                                    div()
                                        .id(("application-tile", index))
                                        .w(px(116.))
                                        .h(px(88.))
                                        .p_2()
                                        .rounded(bd_gui::Shape::md())
                                        .border_1()
                                        .border_color(if selected {
                                            color(Role::Accent)
                                        } else {
                                            color(Role::Border).opacity(0.0)
                                        })
                                        .when(selected, |d| d.bg(color(Role::Focus)))
                                        .when(!selected, |d| d.hover(|h| h.bg(color(Role::Hover))))
                                        .cursor_pointer()
                                        .flex()
                                        .flex_col()
                                        .items_center()
                                        .justify_center()
                                        .gap_1()
                                        .tooltip(move |_, cx| {
                                            cx.new(|_| super::hint::Hint::app(&hint)).into()
                                        })
                                        .on_click(move |_, window, cx| {
                                            tile_click.update(cx, |view, cx| {
                                                view.state.selected = Some(row_index);
                                                if launchable {
                                                    view.state.preview(index);
                                                    if view.allow_launch {
                                                        view.launch(window, cx);
                                                        return;
                                                    }
                                                }
                                                cx.notify();
                                            });
                                        })
                                        .child(
                                            div()
                                                .w(px(32.))
                                                .h(px(32.))
                                                .flex_none()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .child(
                                                    if let Some(icon) = app
                                                        .icon
                                                        .as_ref()
                                                        .and_then(|name| self.icons.get(name))
                                                    {
                                                        bd_gui::ui::img(icon.clone())
                                                            .size(px(32.))
                                                            .into_any_element()
                                                    } else {
                                                        bd_gui::icon_view(
                                                            bd_gui::Icon::Apps,
                                                            24.,
                                                            Role::Muted,
                                                        )
                                                        .into_any_element()
                                                    },
                                                ),
                                        )
                                        .child(
                                            div()
                                                .w_full()
                                                .text_center()
                                                .text_size(px(12.))
                                                .truncate()
                                                .child(SharedString::from(app.name.clone())),
                                        ),
                                );
                            }
                            grid.into_any_element()
                        } else {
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
                                            let hint = app.clone();
                                            let launchable = app.launch.is_ok();
                                            let selected = view.state.selected == Some(row_index);
                                            div()
                                    .id(("application-row", index))
                                    // UniformList lays items out as individual roots;
                                    // explicitly fill the viewport rather than measuring
                                    // each row at its own intrinsic content width.
                                    .w_full()
                                    .h(px(44.))
                                    .rounded(bd_gui::Shape::md())
                                    .border_1()
                                    .border_color(if selected {
                                        color(Role::Accent)
                                    } else {
                                        color(Role::Border).opacity(0.0)
                                    })
                                    .when(selected, |d| d.bg(color(Role::Focus)))
                                    .when(!selected, |d| d.hover(|h| h.bg(color(Role::Hover))))
                                    .px_2()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .cursor_pointer()
                                    .tooltip(move |_, cx| {
                                        cx.new(|_| super::hint::Hint::app(&hint)).into()
                                    })
                                    .on_click(move |_, window, cx| {
                                        row_click.update(cx, |view, cx| {
                                            view.state.selected = Some(row_index);
                                            if launchable {
                                                view.state.preview(index);
                                                if view.allow_launch {
                                                    view.launch(window, cx);
                                                    return;
                                                }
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
                                                    bd_gui::ui::img(icon.clone())
                                                        .size(px(24.))
                                                        .into_any_element()
                                                } else {
                                                    bd_gui::icon_view(
                                                        bd_gui::Icon::Apps,
                                                        18.,
                                                        Role::Muted,
                                                    )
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
                                                            .font_weight(bd_gui::ui::FontWeight::MEDIUM)
                                                            .child(SharedString::from(match &app
                                                                .launch
                                                            {
                                                                Ok(_) => app.name.clone(),
                                                                Err(reason) => {
                                                                    format!(
                                                                        "{} · {reason}",
                                                                        app.name
                                                                    )
                                                                }
                                                            })),
                                                    )
                                                    .when(is_pinned, |r| {
                                                        r.child(
                                                            div()
                                                                .px_1()
                                                                .rounded_full()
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
                                    .when(!view.allow_launch, |d| {
                                        d.child(action_button(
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
                                        })
                                        .collect()
                                },
                            )
                            .track_scroll(&self.scroll)
                            .size_full()
                            .into_any_element()
                        }),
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
                                        cx.listener(|view, _, window, cx| view.launch(window, cx)),
                                    )),
                            ),
                    )
                })
                .when(self.compact, |d| {
                    d.child(div().flex_none().child(self.search.clone()))
                })
                .when(!self.compact || !self.status.is_empty(), |d| {
                    d.child(div().text_size(px(12.)).child(if self.allow_launch {
                        self.status.clone()
                    } else {
                        "Synthetic demo: application execution disabled.".into()
                    }))
                });
        super::popover::present(
            content,
            self.panel_origin.map(super::popover::slide),
            false,
            window,
            cx,
        )
    }
}

#[cfg(test)]
mod compact_tests {
    use super::*;
    #[test]
    fn adaptive_palette_bounds() {
        assert!(compact_height(1, false, false) < compact_height(8, true, false));
        assert_eq!(compact_height(999, true, false), 460.);
        assert_eq!(compact_height(0, false, false), 208.);
    }
}
