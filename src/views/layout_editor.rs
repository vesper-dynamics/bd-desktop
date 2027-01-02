//! Explicit staged editor: changes affect the draft until Save.
use crate::{
    catalog::Catalog,
    panel_layout::{
        Applet, DateFormat, Layout, MAX_PINS, Placement, Presentation,
        store::{Review, Store},
    },
};
use bd_gui::ui::{Context, Entity, Window, div, prelude::*, px};
use bd_gui::{
    ActionAvailability, ButtonVariant, Icon, Role, TextField, action_button, col, color,
    keyboard_group, note, row, tile, tile_title, toggle_row,
};
use std::rc::Rc;
#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Applets,
    Pins,
}
/// Taskbar Settings page backed by the shell-owned layout contract.
pub struct LayoutView {
    store: Option<Store>,
    review: Review,
    fixture: bool,
    saved: Layout,
    draft: Layout,
    defaults: Layout,
    catalog: Rc<Catalog>,
    page: Page,
    search: Entity<TextField>,
    notice: String,
}
impl LayoutView {
    /// Whether the draft differs from the saved layout.
    pub fn unsaved(&self) -> bool {
        self.saved != self.draft
    }
    /// Read the saved taskbar layout, or construct a read-only synthetic page.
    pub fn new(fixture: bool, cx: &mut Context<Self>) -> Self {
        let defaults = Layout::defaults(true, true);
        let store = if fixture { None } else { Store::user() };
        let loaded = store.as_ref().map(|s| s.load(defaults.clone()));
        let (layout, review, notice) = loaded
            .map_or((defaults.clone(), Review::Unreadable, String::new()), |l| {
                (l.layout, l.review, l.notice)
            });
        let catalog = Rc::new(if fixture {
            Catalog {
                applications: vec![],
                skipped: 0,
            }
        } else {
            crate::catalog::discover_with_terminal(&crate::catalog::xdg_roots(), None)
        });
        let search = cx.new(|cx| {
            TextField::try_new(
                "Find installed apps",
                "Name or desktop entry ID…",
                "",
                128,
                cx,
            )
            .unwrap()
        });
        cx.observe(&search, |_, _, cx| cx.notify()).detach();
        Self {
            store,
            review,
            fixture,
            saved: layout.clone(),
            draft: layout,
            defaults,
            catalog,
            page: Page::Applets,
            search,
            notice,
        }
    }
    /// Re-read saved settings without overwriting an unsaved draft.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.draft != self.saved {
            self.notice = "Revert or save your draft before refreshing.".into();
        } else if let Some(store) = &self.store {
            let loaded = store.load(self.defaults.clone());
            self.saved = loaded.layout.clone();
            self.draft = loaded.layout;
            self.review = loaded.review;
            self.notice = loaded.notice;
        }
        cx.notify();
    }
    fn ready(condition: bool) -> ActionAvailability {
        if condition {
            ActionAvailability::Ready
        } else {
            ActionAvailability::Disabled
        }
    }
    fn save(&mut self, cx: &mut Context<Self>) {
        let draft = self.draft.clone();
        if self.fixture {
            return;
        }
        match self
            .store
            .as_ref()
            .ok_or_else(|| "Settings unavailable".to_owned())
            .and_then(|s| s.save(&self.review, &draft).map_err(|e| e.to_string()))
        {
            Ok(review) => {
                self.review = review;
                self.saved = draft;
                self.notice = "Taskbar saved.".into();
            }
            Err(error) => self.notice = format!("Not saved: {error}"),
        }
        cx.notify();
    }
    fn applets(&self, cx: &mut Context<Self>) -> bd_gui::ui::Div {
        if self.draft.presentation == Presentation::Split {
            return div().flex_1().min_h(px(0.)).child(
                tile()
                    .id("split-dock")
                    .max_h_full()
                    .overflow_y_scroll()
                    .p_3()
                    .gap_2()
                    .child(tile_title(Icon::PanelBottom, "Show in the bottom dock"))
                    .child(note(
                        "The top always has spaces, date and system controls. Media appears while playing.",
                    ))
                    .child(
                        col().gap_0().children(
                            [
                                Applet::Pins,
                                Applet::Tasks,
                                Applet::Tray,
                                Applet::ShowDesktop,
                            ]
                            .into_iter()
                            .enumerate()
                            .map(|(i, a)| {
                                let enabled = self.draft.applets.contains(&a);
                                div().id(("split-visible", i)).child(
                                    toggle_row("toggle", a.label(), enabled).on_click(cx.listener(
                                        move |v, _, _, cx| {
                                            if enabled {
                                                v.draft.remove(a);
                                            } else {
                                                v.draft.add(a);
                                            }
                                            cx.notify();
                                        },
                                    )),
                                )
                            }),
                        ),
                    ),
            );
        }
        let selected = self.draft.applets.clone();
        row()
            .items_stretch()
            .flex_1()
            .min_h(px(0.))
            .gap_3()
            .child(
                tile()
                    .flex_1()
                    .p_3()
                    .gap_2()
                    .child(tile_title(Icon::ViewList, "Visible items · in order"))
                    .child(
                        div()
                            .id("visible-applets")
                            .flex_1()
                            .min_h(px(0.))
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .children(selected.iter().copied().enumerate().map(|(index, a)| {
                                row()
                                    .id(("applet", index))
                                    .child(div().flex_1().child(a.label()))
                                    .child(
                                        action_button(
                                            "up",
                                            "↑",
                                            ButtonVariant::Ghost,
                                            Self::ready(index > 0),
                                            cx.listener(move |v, _, _, cx| {
                                                v.draft.move_applet(a, false);
                                                cx.notify()
                                            }),
                                        )
                                        .aria_label(format!("Move {} earlier", a.label())),
                                    )
                                    .child(
                                        action_button(
                                            "down",
                                            "↓",
                                            ButtonVariant::Ghost,
                                            Self::ready(index + 1 < selected.len()),
                                            cx.listener(move |v, _, _, cx| {
                                                v.draft.move_applet(a, true);
                                                cx.notify()
                                            }),
                                        )
                                        .aria_label(format!("Move {} later", a.label())),
                                    )
                                    .child(
                                        action_button(
                                            "remove",
                                            "Remove",
                                            ButtonVariant::Secondary,
                                            ActionAvailability::Ready,
                                            cx.listener(move |v, _, _, cx| {
                                                v.draft.remove(a);
                                                cx.notify()
                                            }),
                                        )
                                        .aria_label(format!("Remove {}", a.label())),
                                    )
                            })),
                    ),
            )
            .child(
                tile()
                    .w(px(185.))
                    .p_3()
                    .gap_2()
                    .child(tile_title(Icon::Plus, "Available items"))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(color(Role::Muted))
                            .child("Items show only when they have something useful to display."),
                    )
                    .child(
                        div()
                            .id("available-applets")
                            .flex_1()
                            .min_h(px(0.))
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .children(
                                Applet::ALL
                                    .into_iter()
                                    .filter(|a| !selected.contains(a))
                                    .enumerate()
                                    .map(|(i, a)| {
                                        div().id(("available", i)).child(action_button(
                                            "add",
                                            format!("+ {}", a.label()),
                                            ButtonVariant::Secondary,
                                            ActionAvailability::Ready,
                                            cx.listener(move |v, _, _, cx| {
                                                v.draft.add(a);
                                                cx.notify()
                                            }),
                                        ))
                                    }),
                            ),
                    ),
            )
    }
    fn pins(&self, cx: &mut Context<Self>) -> bd_gui::ui::Div {
        let query = self.search.read(cx).text().to_lowercase();
        let pins = &self.draft.pins;
        row()
            .items_stretch()
            .flex_1()
            .min_h(px(0.))
            .gap_3()
            .child(
                tile()
                    .flex_1()
                    .p_3()
                    .gap_2()
                    .child(tile_title(
                        Icon::Bookmark,
                        format!("Pinned apps · {} / {}", pins.len(), MAX_PINS),
                    ))
                    .child(
                        div()
                            .id("current-pins")
                            .flex_1()
                            .min_h(px(0.))
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .children(pins.iter().enumerate().map(|(index, id)| {
                                let title = self
                                    .catalog
                                    .applications
                                    .iter()
                                    .find(|a| a.id == *id)
                                    .map(|a| a.name.clone())
                                    .unwrap_or_else(|| format!("{id} (unavailable)"));
                                let (up, down, remove) = (id.clone(), id.clone(), id.clone());
                                row()
                                    .id(("pin", index))
                                    .child(div().flex_1().overflow_hidden().child(title))
                                    .child(action_button(
                                        "pin-up",
                                        "↑",
                                        ButtonVariant::Ghost,
                                        Self::ready(index > 0),
                                        cx.listener(move |v, _, _, cx| {
                                            v.draft.move_pin(&up, false);
                                            cx.notify()
                                        }),
                                    ))
                                    .child(action_button(
                                        "pin-down",
                                        "↓",
                                        ButtonVariant::Ghost,
                                        Self::ready(index + 1 < pins.len()),
                                        cx.listener(move |v, _, _, cx| {
                                            v.draft.move_pin(&down, true);
                                            cx.notify()
                                        }),
                                    ))
                                    .child(action_button(
                                        "unpin",
                                        "Remove",
                                        ButtonVariant::Secondary,
                                        ActionAvailability::Ready,
                                        cx.listener(move |v, _, _, cx| {
                                            v.draft.unpin(&remove);
                                            cx.notify()
                                        }),
                                    ))
                            })),
                    ),
            )
            .child(
                tile()
                    .flex_1()
                    .p_3()
                    .gap_2()
                    .child(tile_title(Icon::Apps, "Installed apps"))
                    .child(self.search.clone())
                    .child(
                        div()
                            .id("available-pins")
                            .flex_1()
                            .min_h(px(0.))
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .children(
                                self.catalog
                                    .applications
                                    .iter()
                                    .filter(|a| {
                                        a.launch.is_ok()
                                            && !pins.contains(&a.id)
                                            && (a.name.to_lowercase().contains(&query)
                                                || a.id.to_lowercase().contains(&query))
                                    })
                                    .take(40)
                                    .enumerate()
                                    .map(|(index, a)| {
                                        let id = a.id.clone();
                                        row()
                                            .id(("pin-choice", index))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .overflow_hidden()
                                                    .child(a.name.clone()),
                                            )
                                            .child(action_button(
                                                "pin-app",
                                                "Pin",
                                                ButtonVariant::Secondary,
                                                Self::ready(pins.len() < MAX_PINS),
                                                cx.listener(move |v, _, _, cx| {
                                                    v.draft.pin(id.clone());
                                                    cx.notify()
                                                }),
                                            ))
                                    }),
                            ),
                    ),
            )
    }
}
impl bd_gui::ui::Render for LayoutView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dirty = self.unsaved();
        keyboard_group(col())
            .size_full()
            .gap_3()
            .bg(bd_gui::canvas_bg())
            .text_color(color(Role::Body))
            .id("layout-editor")
            .child(
                tile()
                    .p_3()
                    .gap_2()
                    .child(tile_title(Icon::PanelBottom, "Layout"))
                    .child(
                        row()
                            .gap_2()
                            .items_center()
                            .child(
                                div()
                                    .w(px(108.))
                                    .text_color(color(Role::Muted))
                                    .child("Placement"),
                            )
                            .children(
                                [Placement::Top, Placement::Bottom]
                                    .into_iter()
                                    .enumerate()
                                    .map(|(index, edge)| {
                                        div().id(("edge", index)).child(action_button(
                                            "choose-edge",
                                            if edge.bottom() { "Bottom" } else { "Top" },
                                            if self.draft.edge == edge {
                                                ButtonVariant::Primary
                                            } else {
                                                ButtonVariant::Secondary
                                            },
                                            Self::ready(
                                                self.draft.presentation != Presentation::Split,
                                            ),
                                            cx.listener(move |v, _, _, cx| {
                                                v.draft.edge = edge;
                                                cx.notify()
                                            }),
                                        ))
                                    }),
                            ),
                    )
                    .child(
                        row()
                            .gap_2()
                            .items_center()
                            .child(
                                div()
                                    .w(px(108.))
                                    .text_color(color(Role::Muted))
                                    .child("Style"),
                            )
                            .children(Presentation::ALL.into_iter().enumerate().map(
                                |(index, style)| {
                                    div().id(("style", index)).child(action_button(
                                        "choose-style",
                                        style.label(),
                                        if self.draft.presentation == style {
                                            ButtonVariant::Primary
                                        } else {
                                            ButtonVariant::Secondary
                                        },
                                        ActionAvailability::Ready,
                                        cx.listener(move |v, _, _, cx| {
                                            v.draft.select_presentation(style);
                                            cx.notify()
                                        }),
                                    ))
                                },
                            )),
                    )
                    .child(
                        row()
                            .gap_2()
                            .items_center()
                            .child(
                                div()
                                    .w(px(108.))
                                    .text_color(color(Role::Muted))
                                    .child("Behavior"),
                            )
                            .child(action_button(
                                "reserve",
                                if self.draft.presentation == Presentation::Split {
                                    "Dodge windows"
                                } else {
                                    "Reserve edge"
                                },
                                if (self.draft.presentation == Presentation::Split
                                    && !self.draft.reserve)
                                    || (self.draft.presentation != Presentation::Split
                                        && self.draft.reserve
                                        && !self.draft.auto_hide)
                                {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Secondary
                                },
                                Self::ready(
                                    self.draft.presentation == Presentation::Split
                                        || !self.draft.auto_hide,
                                ),
                                cx.listener(|v, _, _, cx| {
                                    v.draft.reserve = !v.draft.reserve;
                                    if v.draft.presentation == Presentation::Split {
                                        v.draft.auto_hide = false;
                                    }
                                    cx.notify()
                                }),
                            ))
                            .when(self.draft.presentation != Presentation::Split, |r| {
                                r.child(action_button(
                                    "auto-hide",
                                    "Auto-hide",
                                    if self.draft.auto_hide {
                                        ButtonVariant::Primary
                                    } else {
                                        ButtonVariant::Secondary
                                    },
                                    ActionAvailability::Ready,
                                    cx.listener(|v, _, _, cx| {
                                        v.draft.auto_hide = !v.draft.auto_hide;
                                        cx.notify()
                                    }),
                                ))
                            })
                            .when(
                                !matches!(
                                    self.draft.presentation,
                                    Presentation::Islands | Presentation::Split
                                ),
                                |r| {
                                    r.child(action_button(
                                        "rounded-glass",
                                        "Rounded glass",
                                        if self.draft.rounded {
                                            ButtonVariant::Primary
                                        } else {
                                            ButtonVariant::Secondary
                                        },
                                        ActionAvailability::Ready,
                                        cx.listener(|v, _, _, cx| {
                                            v.draft.rounded = !v.draft.rounded;
                                            cx.notify()
                                        }),
                                    ))
                                },
                            )
                            .when(self.draft.presentation == Presentation::Split, |r| {
                                r.child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(color(Role::Muted))
                                        .child(if self.draft.reserve {
                                            "Reserved edges"
                                        } else {
                                            "Reveals at screen edge"
                                        }),
                                )
                            })
                            .when(self.draft.presentation == Presentation::Islands, |r| {
                                r.child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(color(Role::Muted))
                                        .child("Rounded glass always active for Islands"),
                                )
                            }),
                    )
                    .child(
                        row()
                            .gap_2()
                            .items_center()
                            .child(
                                div()
                                    .w(px(108.))
                                    .text_color(color(Role::Muted))
                                    .child("Workspaces"),
                            )
                            .children((1..=4).map(|count| {
                                div().id(("workspace-count", count)).child(action_button(
                                    "count",
                                    count.to_string(),
                                    if self.draft.workspaces == count {
                                        ButtonVariant::Primary
                                    } else {
                                        ButtonVariant::Secondary
                                    },
                                    ActionAvailability::Ready,
                                    cx.listener(move |v, _, _, cx| {
                                        v.draft.workspaces = count;
                                        cx.notify();
                                    }),
                                ))
                            })),
                    )
                    .child(
                        row()
                            .gap_2()
                            .items_center()
                            .child(
                                div()
                                    .w(px(108.))
                                    .text_color(color(Role::Muted))
                                    .child("Clock"),
                            )
                            .child(action_button(
                                "clock-24h",
                                if self.draft.clock_24h {
                                    "24-hour"
                                } else {
                                    "12-hour"
                                },
                                ButtonVariant::Secondary,
                                ActionAvailability::Ready,
                                cx.listener(|v, _, _, cx| {
                                    v.draft.clock_24h = !v.draft.clock_24h;
                                    cx.notify();
                                }),
                            ))
                            .children(
                                [DateFormat::None, DateFormat::Short, DateFormat::Iso]
                                    .into_iter()
                                    .enumerate()
                                    .map(|(index, fmt)| {
                                        div().id(("date-fmt", index)).child(action_button(
                                            "date",
                                            fmt.label(),
                                            if self.draft.clock_date == fmt {
                                                ButtonVariant::Primary
                                            } else {
                                                ButtonVariant::Secondary
                                            },
                                            ActionAvailability::Ready,
                                            cx.listener(move |v, _, _, cx| {
                                                v.draft.clock_date = fmt;
                                                cx.notify();
                                            }),
                                        ))
                                    }),
                            ),
                    ),
            )
            .child(
                row().children([Page::Applets, Page::Pins].into_iter().enumerate().map(
                    |(index, page)| {
                        div().id(("layout-page", index)).child(action_button(
                            "page",
                            if page == Page::Applets {
                                "Taskbar items"
                            } else {
                                "Pinned apps"
                            },
                            if page == self.page {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Secondary
                            },
                            ActionAvailability::Ready,
                            cx.listener(move |v, _, _, cx| {
                                v.page = page;
                                cx.notify()
                            }),
                        ))
                    },
                )),
            )
            .child(match self.page {
                Page::Applets => self.applets(cx),
                Page::Pins => self.pins(cx),
            })
            .child(
                row()
                    .justify_between()
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(12.))
                            .text_color(color(Role::Muted))
                            .child(if self.notice.is_empty() {
                                if dirty {
                                    "Unsaved changes".into()
                                } else {
                                    "No unsaved changes".into()
                                }
                            } else {
                                self.notice.clone()
                            }),
                    )
                    .child(action_button(
                        "reset",
                        "Reset draft",
                        ButtonVariant::Secondary,
                        ActionAvailability::Ready,
                        cx.listener(|v, _, _, cx| {
                            v.draft = v.defaults.clone();
                            v.notice = "Default layout staged; Save to apply.".into();
                            cx.notify()
                        }),
                    ))
                    .child(action_button(
                        "revert",
                        "Revert draft",
                        ButtonVariant::Secondary,
                        Self::ready(dirty),
                        cx.listener(|v, _, _, cx| {
                            v.draft = v.saved.clone();
                            v.notice = "Draft reverted.".into();
                            cx.notify()
                        }),
                    ))
                    .child(action_button(
                        "save",
                        "Save taskbar",
                        ButtonVariant::Primary,
                        Self::ready(!self.fixture && dirty),
                        cx.listener(|v, _, _, cx| v.save(cx)),
                    )),
            )
    }
}
