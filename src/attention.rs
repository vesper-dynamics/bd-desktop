//! Model-free attention preview over the existing collaboration and context engines.
//! The example owns synthetic service state; it does not inspect other apps.
use bd_collaboration::{Activity, AttentionFocus, ContextEngine, ContextWindow, EntityRef};
use bd_context::{
    scope::{Observation, Scope},
    working::compact_ranked,
};
use std::time::{Duration, Instant};

/// Stable identity shared by all activities, never merged into activity history.
pub const PROFILE: &str = "Local workspace · same profile";
/// Synthetic editing activity.
pub const EDITING: Activity = Activity(1);
/// Synthetic music activity.
pub const MUSIC: Activity = Activity(2);

/// Synthetic activity coordinator; the collaboration engine owns the windows.
pub struct Attention {
    engine: ContextEngine,
    started: Instant,
    /// Presentation-only immersive mode.
    pub immersive: bool,
    /// Example service state shared by center and peripheral controls.
    pub playing: bool,
}
impl Default for Attention {
    fn default() -> Self {
        let mut engine = ContextEngine::new(ContextWindow::new(EDITING, 1, "Coding", 4));
        engine
            .fork(MUSIC, 2, "Music")
            .expect("unique demo activity");
        let mut model = Self {
            engine,
            started: Instant::now(),
            immersive: false,
            playing: false,
        };
        for (key, label, weight) in [
            ("editor", "Editor · design.rs", 100),
            ("terminal", "Terminal · project shell", 95),
            ("repository", "Repository · working tree", 90),
            ("build", "Build · checks passing", 85),
            ("scratch", "Earlier scratch note", 1),
        ] {
            model.observe(EDITING, "demo-editor", key, label, weight);
        }
        model.observe(
            MUSIC,
            "demo-player",
            "library",
            "Music library · example playlist",
            100,
        );
        model.observe(MUSIC, "demo-player", "player", "Player · paused", 90);
        model.focus(EDITING);
        model
    }
}
impl Attention {
    fn now(&self) -> u64 {
        self.started.elapsed().as_millis().min(u64::MAX as u128) as u64
    }

    fn observe(&mut self, activity: Activity, source: &str, key: &str, label: &str, weight: u16) {
        let (task, allow): (&str, &[&str]) = if activity == EDITING {
            ("coding", &["demo-editor"])
        } else if activity == MUSIC {
            ("music", &["demo-player"])
        } else {
            return;
        };
        let now = Instant::now();
        let observation = Observation {
            source,
            task,
            sampled: now,
            value: &label,
        };
        let scope = Scope {
            task,
            sources: allow,
            max_age: Duration::from_secs(5),
        };
        let Ok(label) = scope.select(&observation, now) else {
            return;
        };
        let ms = self.now();
        if let Some(window) = self.engine.window_mut(activity) {
            window.include_at(
                key,
                EntityRef::External(key.into()),
                *label,
                false,
                weight,
                ms,
            );
        }
    }

    /// Focus a known activity; restore its previous window. No application starts.
    pub fn focus(&mut self, activity: Activity) {
        if self.engine.switch(activity).is_ok() {
            self.engine.set_focus(AttentionFocus {
                primary: Some(EntityRef::External(
                    if activity == EDITING {
                        "editor"
                    } else {
                        "library"
                    }
                    .into(),
                )),
                half_life_ms: 900_000,
            });
        }
    }
    /// Current activity.
    pub fn active(&self) -> Activity {
        self.engine.active_activity()
    }
    /// Current title, owned by collaboration.
    pub fn title(&self) -> &str {
        self.engine.current().title()
    }
    /// Recompute the bounded working view from original history, including all alternatives.
    pub fn context(&self) -> (Vec<Vec<String>>, usize) {
        let projected = self.engine.project_context(self.now());
        let groups: Vec<Vec<&str>> = projected
            .items
            .iter()
            .map(|p| p.versions.iter().map(|v| v.label.as_str()).collect())
            .collect();
        let Ok(compacted) = compact_ranked(&groups, projected.omitted_keys, 768) else {
            return (vec![], groups.len() + projected.omitted_keys);
        };
        (
            compacted
                .included
                .into_iter()
                .map(|i| groups[i].iter().map(|label| label.to_string()).collect())
                .collect(),
            compacted.omitted,
        )
    }
    /// Explicitly simulate a media control. Updates the same state in every representation.
    pub fn toggle_player(&mut self) {
        self.playing = !self.playing;
        let label = if self.playing {
            "Player · playing"
        } else {
            "Player · paused"
        };
        self.observe(MUSIC, "demo-player", "player", label, 90);
    }
    /// Explicitly incorporate the other permitted activity's observations into this window.
    pub fn merge_other(&mut self) -> Result<(), bd_collaboration::Error> {
        self.engine.merge_into_current(if self.active() == EDITING {
            MUSIC
        } else {
            EDITING
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn attention_moves_without_erasing_history_and_rejects_unpermitted_sources() {
        let mut view = Attention::default();
        let before = view.context();
        assert_eq!(before.1, 1);
        view.observe(
            EDITING,
            "unknown-source",
            "private",
            "must not appear",
            1000,
        );
        assert_eq!(view.context(), before);
        view.focus(MUSIC);
        view.toggle_player();
        assert!(
            view.context()
                .0
                .iter()
                .flatten()
                .any(|x| x == "Player · playing")
        );
        view.focus(EDITING);
        assert_eq!(view.context(), before);
        view.immersive = true;
        assert_eq!(view.context(), before);
        view.merge_other().unwrap();
        assert!(view.engine.current().len() > 5);
        view.focus(MUSIC);
        assert!(view.playing);
        assert_eq!(PROFILE, "Local workspace · same profile");
    }
}
