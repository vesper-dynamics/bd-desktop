//! Explicit staged editor: changes affect the draft until Save.
use super::panel::Panel;
use crate::{
    catalog::Catalog,
    panel_layout::{Applet, Layout, MAX_PINS, Placement, Presentation},
};
use bd_gui::{
    ActionAvailability, ButtonVariant, Role, TextField, action_button, card, col, color,
    keyboard_group, row,
};
use gpui::{Context, Entity, FocusHandle, WeakEntity, Window, div, prelude::*, px};
use std::rc::Rc;
#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Applets,
    Pins,
}
pub(super) struct LayoutView {
    panel: WeakEntity<Panel>,
    bottom: bool,
    saved: Layout,
    draft: Layout,
    defaults: Layout,
    catalog: Rc<Catalog>,
    page: Page,
    search: Entity<TextField>,
    focus: FocusHandle,
    notice: String,
}
impl LayoutView {
    pub(super) fn new(
        panel: WeakEntity<Panel>,
        layout: Layout,
        defaults: Layout,
        catalog: Rc<Catalog>,
        notice: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        w.focus(&focus, cx);
        let search = cx.new(|cx| {
            TextField::new(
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
            panel,
            bottom: false,
            saved: layout.clone(),
            draft: layout,
            defaults,
            catalog,
            page: Page::Applets,
            search,
            focus,
            notice,
        }
    }
    pub(super) fn with_panel_origin(mut self, bottom: bool) -> Self {
        self.bottom = bottom;
        self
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
        match self
            .panel
            .update(cx, |panel, cx| panel.save_layout(draft.clone(), cx))
        {
            Ok(Ok(())) => {
                self.saved = draft;
                self.notice = "Layout saved. Applies to this session and future starts.".into();
            }
            Ok(Err(error)) => self.notice = format!("Not saved: {error}"),
            Err(_) => self.notice = "Panel unavailable; no layout saved.".into(),
        }
        cx.notify();
    }
    fn applets(&self, cx: &mut Context<Self>) -> gpui::Div {
        let selected = self.draft.applets.clone();
        row().items_stretch().flex_1().min_h(px(0.)).gap_3()
            .child(card().flex_1().p_2().gap_2().flex().flex_col().child("Visible applets · in order")
                .child(div().id("visible-applets").flex_1().min_h(px(0.)).overflow_y_scroll().flex().flex_col().gap_1()
                    .children(selected.iter().copied().enumerate().map(|(index,a)|{
                        row().id(("applet",index)).child(div().flex_1().child(a.label()))
                            .child(action_button("up","↑",ButtonVariant::Ghost,Self::ready(index>0),cx.listener(move |v,_,_,cx|{v.draft.move_applet(a,false);cx.notify()})).aria_label(format!("Move {} earlier",a.label())))
                            .child(action_button("down","↓",ButtonVariant::Ghost,Self::ready(index+1<selected.len()),cx.listener(move |v,_,_,cx|{v.draft.move_applet(a,true);cx.notify()})).aria_label(format!("Move {} later",a.label())))
                            .child(action_button("remove","Remove",ButtonVariant::Secondary,ActionAvailability::Ready,cx.listener(move |v,_,_,cx|{v.draft.remove(a);cx.notify()})).aria_label(format!("Remove {}",a.label())))
                    }))))
            .child(card().w(px(220.)).p_2().flex().flex_col().gap_2().child("Available applets")
                .child(div().text_size(px(12.)).text_color(color(Role::Muted)).child("Services only appear if already enabled. Layout never enables a private service."))
                .child(div().id("available-applets").flex_1().min_h(px(0.)).overflow_y_scroll().flex().flex_col().gap_1()
                    .children(Applet::ALL.into_iter().filter(|a|!selected.contains(a)).enumerate().map(|(i,a)|{
                        div().id(("available",i)).child(action_button("add",format!("+ {}",a.label()),ButtonVariant::Secondary,ActionAvailability::Ready,cx.listener(move |v,_,_,cx|{v.draft.add(a);cx.notify()})))
                    }))))
    }
    fn pins(&self, cx: &mut Context<Self>) -> gpui::Div {
        let query = self.search.read(cx).text().to_lowercase();
        let pins = &self.draft.pins;
        row()
            .items_stretch()
            .flex_1()
            .min_h(px(0.))
            .gap_3()
            .child(
                card()
                    .flex_1()
                    .p_2()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(format!("Pinned apps · {} / {}", pins.len(), MAX_PINS))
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
                card()
                    .flex_1()
                    .p_2()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child("Installed apps")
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
impl gpui::Render for LayoutView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dirty = self.saved != self.draft;
        let content = keyboard_group(col())
            .size_full()
            .p_3()
            .gap_2()
            .bg(bd_gui::canvas_bg())
            .text_color(color(Role::Body))
            .id("layout-editor")
            .role(gpui::Role::Dialog)
            .aria_label("Panel layout")
            .track_focus(&self.focus)
            .on_key_down(|e, w, cx| {
                if e.keystroke.key == "escape" && !e.is_held && !w.default_prevented() {
                    w.prevent_default();
                    cx.stop_propagation();
                    w.remove_window()
                }
            })
            .child(
                row()
                    .justify_between()
                    .child(div().text_size(px(22.)).child("Panel layout"))
                    .child(action_button(
                        "close-layout",
                        "Close · Esc",
                        ButtonVariant::Secondary,
                        ActionAvailability::Ready,
                        |_, w, _| w.remove_window(),
                    )),
            )
            .child(
                div()
                    .text_color(color(Role::Muted))
                    .text_size(px(12.))
                    .child("Edit a draft. Nothing changes until Save layout."),
            )
            .child(
                row()
                    .gap_2()
                    .child("Placement")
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
                                    ActionAvailability::Ready,
                                    cx.listener(move |v, _, _, cx| {
                                        v.draft.edge = edge;
                                        cx.notify()
                                    }),
                                ))
                            }),
                    )
                    .child("Style")
                    .children(
                        [Presentation::Panel, Presentation::Dock]
                            .into_iter()
                            .enumerate()
                            .map(|(index, style)| {
                                div().id(("style", index)).child(action_button(
                                    "choose-style",
                                    if style == Presentation::Panel {
                                        "Panel"
                                    } else {
                                        "Dock"
                                    },
                                    if self.draft.presentation == style {
                                        ButtonVariant::Primary
                                    } else {
                                        ButtonVariant::Secondary
                                    },
                                    ActionAvailability::Ready,
                                    cx.listener(move |v, _, _, cx| {
                                        v.draft.presentation = style;
                                        cx.notify()
                                    }),
                                ))
                            }),
                    )
                    .child(action_button(
                        "reserve",
                        if self.draft.reserve {
                            "Reserve edge on"
                        } else {
                            "Reserve edge off"
                        },
                        if self.draft.reserve {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Secondary
                        },
                        ActionAvailability::Ready,
                        cx.listener(|v, _, _, cx| {
                            v.draft.reserve = !v.draft.reserve;
                            cx.notify()
                        }),
                    )),
            )
            .child(
                row().children([Page::Applets, Page::Pins].into_iter().enumerate().map(
                    |(index, page)| {
                        div().id(("layout-page", index)).child(action_button(
                            "page",
                            if page == Page::Applets {
                                "Applets"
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
                        "Save layout",
                        ButtonVariant::Primary,
                        Self::ready(dirty || !self.notice.is_empty()),
                        cx.listener(|v, _, _, cx| v.save(cx)),
                    )),
            );
        super::popover::reveal(content, Some(self.bottom), false)
    }
}
