//! One Settings window per cooperating shell, including clicks during startup.
use crate::{
    catalog::LaunchSpec,
    live_tasks::TaskSnapshot,
    settings_panel,
    shell_control::{Action, ShellControl},
};
use futures_channel::mpsc::UnboundedReceiver;
use std::{
    process::ChildStdin,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub(crate) const DESKTOP_ID: &str = "org.babydragon.settings.desktop";
const APP_ID: &str = "org.babydragon.settings";

#[derive(Default)]
pub(super) struct SettingsLaunch {
    running: Option<(u32, Arc<AtomicBool>)>,
    /// Holding this keeps the grown panel open; dropping it ends the panel.
    panel: Option<ChildStdin>,
}

#[derive(Debug, PartialEq, Eq)]
enum Intent<'a> {
    Activate(&'a str),
    Starting,
    Launch,
}

impl SettingsLaunch {
    fn intent<'a>(&self, tasks: &'a TaskSnapshot) -> Intent<'a> {
        if let Some(task) = tasks
            .tasks
            .iter()
            .find(|t| t.app_id == APP_ID && !t.identifier.is_empty())
        {
            Intent::Activate(&task.identifier)
        } else if self
            .running
            .as_ref()
            .is_some_and(|(_, r)| r.load(Ordering::Acquire))
        {
            Intent::Starting
        } else {
            Intent::Launch
        }
    }

    /// Start Settings as a panel growing out of quick settings. `None` when
    /// it is already running, where the ordinary path focuses its window.
    pub(super) fn grow(
        &mut self,
        spec: &LaunchSpec,
        tasks: &TaskSnapshot,
    ) -> std::io::Result<Option<UnboundedReceiver<String>>> {
        if self.intent(tasks) != Intent::Launch {
            return Ok(None);
        }
        let (running, input, output) = spec.launch_connected()?;
        self.running = Some(running);
        self.panel = Some(input);
        Ok(Some(settings_panel::receive(output)))
    }
    /// A panel that never appeared is ending; let a window start in its place.
    pub(super) fn forget(&mut self) {
        self.running = None;
    }
    pub(super) fn has_panel(&self) -> bool {
        self.panel.is_some()
    }
    /// End the grown panel. Settings keeps unsaved work in a window instead.
    pub(super) fn end_panel(&mut self) -> bool {
        self.panel.take().is_some()
    }
    /// Turn the grown panel into an ordinary focused window.
    pub(super) fn panel_to_window(&mut self, control: Option<&ShellControl>) -> bool {
        let Some(input) = self.panel.take() else {
            return false;
        };
        settings_panel::send(input, settings_panel::WINDOW);
        if let (Some((pid, _)), Some(control)) = (&self.running, control) {
            control.focus_launch(*pid);
        }
        true
    }

    pub(super) fn open(
        &mut self,
        spec: &LaunchSpec,
        tasks: &TaskSnapshot,
        control: Option<&ShellControl>,
    ) -> std::io::Result<()> {
        match self.intent(tasks) {
            Intent::Activate(id) => {
                if !control.is_some_and(|c| c.send(Action::Activate { id: id.into() })) {
                    return Err(std::io::Error::other("Window control unavailable"));
                }
            }
            Intent::Starting => {
                if let Some((pid, _)) = &self.running
                    && let Some(control) = control
                {
                    control.focus_launch(*pid);
                }
            }
            Intent::Launch => {
                let (pid, running) = spec.launch_tracked()?;
                self.running = Some((pid, running));
                if let Some(control) = control {
                    control.focus_launch(pid);
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live_tasks::LiveTask;

    #[test]
    fn single_settings_lifetime_and_existing_window() {
        let mut state = SettingsLaunch::default();
        let mut tasks = TaskSnapshot::default();
        assert_eq!(state.intent(&tasks), Intent::Launch);
        let running = Arc::new(AtomicBool::new(true));
        state.running = Some((42, running.clone()));
        assert_eq!(state.intent(&tasks), Intent::Starting);
        tasks.tasks.push(LiveTask {
            identifier: "settings-1".into(),
            app_id: APP_ID.into(),
            ..Default::default()
        });
        assert_eq!(state.intent(&tasks), Intent::Activate("settings-1"));
        tasks.tasks.clear();
        assert_eq!(state.intent(&tasks), Intent::Starting);
        running.store(false, Ordering::Release);
        assert_eq!(state.intent(&tasks), Intent::Launch);
        tasks.tasks.push(LiveTask {
            identifier: "unrelated".into(),
            app_id: "org.example.settings".into(),
            ..Default::default()
        });
        assert_eq!(state.intent(&tasks), Intent::Launch);
    }
}
