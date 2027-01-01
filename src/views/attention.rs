//! Synthetic desktop attention presentation; no effects outside this process.
use crate::attention::{Attention, EDITING, MUSIC, PROFILE};
use bd_gui::ui::{App, AppContext, Context, Window, div, prelude::*, px};
use bd_gui::{
    ActionAvailability, AppWindowSpec, ButtonVariant, Role, action_button, card, color,
    keyboard_group, row,
};

/// Compact activity views around a primary focus.
#[derive(Default)]
pub struct AttentionView {
    model: Attention,
}
impl bd_gui::ui::Render for AttentionView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (groups, omitted) = self.model.context();
        let music = self.model.active() == MUSIC;
        let immersive = self.model.immersive;
        let playing = self.model.playing;
        let toggle = |id, cx: &mut Context<Self>| {
            action_button(
                id,
                if playing {
                    "Pause (demo)"
                } else {
                    "Play (demo)"
                },
                ButtonVariant::Secondary,
                ActionAvailability::Ready,
                cx.listener(|view, _, _, cx| {
                    view.model.toggle_player();
                    cx.notify();
                }),
            )
        };
        keyboard_group(div())
            .size_full()
            .flex()
            .flex_col()
            .p_4()
            .gap_3()
            .bg(bd_gui::canvas_bg())
            .text_color(color(Role::Body))
            .child(
                row()
                    .child(div().flex_1().child(PROFILE))
                    .child(action_button(
                        "immersive",
                        if immersive { "Show edges" } else { "Immersive" },
                        ButtonVariant::Secondary,
                        ActionAvailability::Ready,
                        cx.listener(|view, _, _, cx| {
                            view.model.immersive = !view.model.immersive;
                            cx.notify();
                        }),
                    )),
            )
            .when(!immersive, |d| {
                d.child(
                    row()
                        .child(action_button(
                            "coding",
                            "Coding",
                            ButtonVariant::Secondary,
                            ActionAvailability::Ready,
                            cx.listener(|view, _, _, cx| {
                                view.model.focus(EDITING);
                                cx.notify();
                            }),
                        ))
                        .child(action_button(
                            "music",
                            "Music",
                            ButtonVariant::Secondary,
                            ActionAvailability::Ready,
                            cx.listener(|view, _, _, cx| {
                                view.model.focus(MUSIC);
                                cx.notify();
                            }),
                        )),
                )
            })
            .child(
                row()
                    .flex_1()
                    .items_start()
                    .child(
                        card()
                            .flex_1()
                            .p_4()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .text_size(px(24.))
                                    .child(self.model.title().to_owned()),
                            )
                            .child(if music {
                                "Music library · synthetic"
                            } else {
                                "Editor · design.rs"
                            })
                            .when(music, |d| d.child(toggle("center-player", cx)))
                            .child(div().text_size(px(12.)).child("Active working context"))
                            .children(groups.into_iter().map(|alternatives| {
                                div().p_2().child(format!(
                                    "{}{}",
                                    if alternatives.len() > 1 {
                                        "Alternatives: "
                                    } else {
                                        ""
                                    },
                                    alternatives.join(" / ")
                                ))
                            }))
                            .child(format!("{omitted} retained outside current view")),
                    )
                    .when(!immersive, |d| {
                        d.child(
                            card()
                                .w(px(220.))
                                .p_3()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(if music {
                                    "Coding · project available"
                                } else {
                                    "Music · example player"
                                })
                                .when(!music, |d| d.child(toggle("edge-player", cx)))
                                .child(action_button(
                                    "switch",
                                    "Switch attention",
                                    ButtonVariant::Secondary,
                                    ActionAvailability::Ready,
                                    cx.listener(move |view, _, _, cx| {
                                        view.model.focus(if music { EDITING } else { MUSIC });
                                        cx.notify();
                                    }),
                                ))
                                .child(action_button(
                                    "merge",
                                    "Include other context",
                                    ButtonVariant::Secondary,
                                    ActionAvailability::Ready,
                                    cx.listener(|view, _, _, cx| {
                                        if let Err(e) = view.model.merge_other() {
                                            eprintln!("{e:?}");
                                        }
                                        cx.notify();
                                    }),
                                )),
                        )
                    }),
            )
            .child(div().text_size(px(12.)).child(
                "Synthetic preview · no model, applications, playback or background collection",
            ))
    }
}

/// Open a normal isolated window showing the attention design.
pub fn open_attention(cx: &mut App) {
    let opening = cx.open_window(
        AppWindowSpec::standard("org.babydragon.attention")
            .unwrap()
            .options(cx, None),
        |window, cx| {
            window.set_window_title("Baby Dragon attention preview");
            cx.new(|cx| {
                cx.spawn(async move |weak, cx| {
                    loop {
                        cx.background_executor()
                            .timer(std::time::Duration::from_secs(15))
                            .await;
                        if weak.update(cx, |_, cx| cx.notify()).is_err() {
                            break;
                        }
                    }
                })
                .detach();
                AttentionView::default()
            })
        },
    );
    cx.spawn(async move |cx| match opening.await {
        Ok(_) => cx.update(|cx| cx.activate(true)),
        Err(e) => {
            eprintln!("{e}");
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
}
