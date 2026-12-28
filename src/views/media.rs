//! Compact Now Playing strip. Only a deliberate button press may send a
//! standard MPRIS transport method to the player currently projected.
use crate::services::media::{Handle, Playback, Transport};
use bd_gui::{ActionAvailability, ButtonVariant, Role, action_button, color, row};
use gpui::{div, prelude::*, px};

pub(super) fn strip(service: &Handle) -> impl IntoElement {
    let snapshot = service.snapshot();
    let Some(player) = snapshot.player else {
        return row().when(!snapshot.notice.is_empty(), |strip| {
            strip.child(
                div()
                    .text_size(px(11.))
                    .text_color(color(Role::Muted))
                    .child(snapshot.notice),
            )
        });
    };
    let title: String = if player.title.is_empty() {
        "Baby Dragon Player".into()
    } else {
        player.title.chars().take(30).collect()
    };
    let state = match player.playback {
        Playback::Playing => "Playing",
        Playback::Paused => "Paused",
        Playback::Stopped => "Stopped",
    };
    let middle = if player.playback == Playback::Playing {
        ("Pause", Transport::Pause)
    } else {
        ("Play", Transport::Play)
    };
    let mut view = row().gap_1().child(
        div()
            .max_w(px(180.))
            .overflow_hidden()
            .text_size(px(11.))
            .child(if snapshot.notice.is_empty() {
                format!("{state}: {title}")
            } else {
                snapshot.notice
            }),
    );
    for (label, action) in [
        ("Prev", Transport::Previous),
        middle,
        ("Next", Transport::Next),
    ] {
        let expected = player.clone();
        let available = action.allowed(&player);
        let service = service.clone();
        view = view.child(action_button(
            label,
            label,
            ButtonVariant::Ghost,
            if available {
                ActionAvailability::Ready
            } else {
                ActionAvailability::Disabled
            },
            move |_, _, _| {
                let _ = service.send(expected.clone(), action);
            },
        ));
    }
    view
}
