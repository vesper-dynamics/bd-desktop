//! Pure projection of authenticated control state. Window titles are joined
//! by stable identifier from the separate foreign-toplevel feed; no pixels.
use crate::{
    live_tasks::TaskSnapshot,
    shell_control::{ControlSnapshot, Geometry, WindowState},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Entry {
    pub state: WindowState,
    pub title: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Workspace {
    pub index: usize,
    pub active: bool,
    pub tiling: Option<bool>,
    pub windows: Vec<Entry>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Projection {
    pub workspaces: [Workspace; 4],
    pub output: Option<(i32, i32)>,
}
impl Projection {
    pub fn new(control: &ControlSnapshot, tasks: &TaskSnapshot) -> Option<Self> {
        if !control.ok || control.workspace >= 4 {
            return None;
        }
        let workspaces = std::array::from_fn(|index| Workspace {
            index,
            active: control.workspace == index,
            tiling: control.tiling.map(|values| values[index]),
            windows: control
                .windows
                .iter()
                .filter(|w| w.workspace == index && !w.id.is_empty() && w.id.len() <= 128)
                .take(128)
                .map(|state| {
                    let title = tasks
                        .tasks
                        .iter()
                        .find(|task| task.identifier == state.id)
                        .map(|task| {
                            if task.title.is_empty() {
                                &task.app_id
                            } else {
                                &task.title
                            }
                        })
                        .filter(|label| !label.is_empty())
                        .map_or_else(
                            || "Window".to_owned(),
                            |label| label.chars().filter(|c| !c.is_control()).take(72).collect(),
                        );
                    Entry {
                        state: state.clone(),
                        title,
                    }
                })
                .collect(),
        });
        let dimensions = (control.output_width, control.output_height);
        Some(Self {
            workspaces,
            output: (dimensions.0 > 0
                && dimensions.1 > 0
                && dimensions.0 <= 32_768
                && dimensions.1 <= 32_768)
                .then_some(dimensions),
        })
    }
    pub fn entry(&self, id: &str) -> Option<&Entry> {
        let mut matches = self
            .workspaces
            .iter()
            .flat_map(|w| &w.windows)
            .filter(|w| w.state.id == id);
        let one = matches.next()?;
        matches.next().is_none().then_some(one)
    }
}
/// Clip true logical bounds to the advertised output. Negative/off-screen
/// coordinates and absurd dimensions cannot escape the schematic.
pub(super) fn clipped(geometry: Geometry, output: (i32, i32)) -> Option<[f32; 4]> {
    if geometry.width <= 0 || geometry.height <= 0 || output.0 <= 0 || output.1 <= 0 {
        return None;
    }
    let [x, y, w, h] = [geometry.x, geometry.y, geometry.width, geometry.height].map(i64::from);
    let [ow, oh] = [output.0, output.1].map(i64::from);
    let [l, t, r, b] = [
        x.clamp(0, ow),
        y.clamp(0, oh),
        (x + w).clamp(0, ow),
        (y + h).clamp(0, oh),
    ];
    (l < r && t < b).then_some([
        l as f32 / ow as f32,
        t as f32 / oh as f32,
        (r - l) as f32 / ow as f32,
        (b - t) as f32 / oh as f32,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live_tasks::LiveTask;
    #[test]
    fn respects_authoritative_state_and_optional_geometry() {
        let control: ControlSnapshot = serde_json::from_str(r#"{"ok":true,"workspace":2,"windows":[{"id":"a","workspace":1,"minimized":false,"active":false,"tiled":true,"placement":"floating","geometry":{"x":-50,"y":20,"width":200,"height":100}},{"id":"b","workspace":2,"minimized":true,"active":false}],"tiling":[false,true,false,false],"output_width":400,"output_height":200,"error":null}"#).unwrap();
        let tasks = TaskSnapshot {
            tasks: vec![LiveTask {
                identifier: "a".into(),
                title: "Editor".into(),
                app_id: "".into(),
            }],
            ..Default::default()
        };
        let view = Projection::new(&control, &tasks).unwrap();
        assert!(view.workspaces[2].active);
        assert_eq!(view.workspaces[1].tiling, Some(true));
        assert_eq!(view.entry("a").unwrap().title, "Editor");
        assert_eq!(view.entry("b").unwrap().title, "Window");
        assert!(view.entry("b").unwrap().state.geometry.is_none());
        assert_eq!(
            clipped(
                view.entry("a").unwrap().state.geometry.unwrap(),
                view.output.unwrap()
            ),
            Some([0., 0.1, 0.375, 0.5])
        );
        assert!(
            clipped(
                Geometry {
                    x: i32::MAX,
                    y: 0,
                    width: i32::MAX,
                    height: 100
                },
                (400, 200)
            )
            .is_none()
        );
    }
    #[test]
    fn rejects_failed_or_out_of_range_snapshot_and_preserves_old_server_compatibility() {
        assert!(Projection::new(&ControlSnapshot::default(), &TaskSnapshot::default()).is_none());
        let mut old = ControlSnapshot {
            ok: true,
            workspace: 1,
            ..Default::default()
        };
        let view = Projection::new(&old, &TaskSnapshot::default()).unwrap();
        assert_eq!(view.workspaces[1].tiling, None);
        assert_eq!(view.output, None);
        old.workspace = 5;
        assert!(Projection::new(&old, &TaskSnapshot::default()).is_none());
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Intent {
    Switch(usize),
    Focus { id: String, workspace: usize },
    Move { id: String, from: usize, to: usize },
    Tiling { workspace: usize, from: bool },
}
impl Intent {
    pub fn action(&self, live: &ControlSnapshot) -> Option<crate::shell_control::Action> {
        use crate::shell_control::Action;
        if !live.ok || live.workspace >= 4 {
            return None;
        }
        let window = |id: &str, workspace: usize| {
            let mut matches = live.windows.iter().filter(|w| w.id == id);
            matches.next().is_some_and(|w| w.workspace == workspace) && matches.next().is_none()
        };
        match self {
            Self::Switch(index) if *index < 4 => Some(Action::Workspace { index: *index }),
            Self::Focus { id, workspace } if *workspace < 4 && window(id, *workspace) => {
                Some(Action::Activate { id: id.clone() })
            }
            Self::Move { id, from, to }
                if live.tiling.is_some()
                    && *from < 4
                    && *to < 4
                    && from != to
                    && window(id, *from) =>
            {
                Some(Action::MoveWindow {
                    id: id.clone(),
                    workspace: *to,
                })
            }
            Self::Tiling { workspace, from }
                if *workspace < 4 && live.tiling.is_some_and(|v| v[*workspace] == *from) =>
            {
                Some(Action::SetTiling {
                    workspace: *workspace,
                    enabled: !*from,
                })
            }
            _ => None,
        }
    }
    pub fn observed(&self, state: &ControlSnapshot) -> bool {
        if !state.ok {
            return false;
        }
        match self {
            Self::Switch(index) => state.workspace == *index,
            Self::Focus { id, workspace } => {
                state.workspace == *workspace
                    && state.windows.iter().any(|w| {
                        w.id == *id && w.workspace == *workspace && w.active && !w.minimized
                    })
            }
            Self::Move { id, to, .. } => state
                .windows
                .iter()
                .any(|w| w.id == *id && w.workspace == *to),
            Self::Tiling { workspace, from } => state
                .tiling
                .is_some_and(|v| v.get(*workspace) == Some(&!*from)),
        }
    }
    pub fn closes(&self) -> bool {
        matches!(self, Self::Switch(_) | Self::Focus { .. })
    }
}

#[test]
fn reviewed_actions_reject_stale_layout_or_window_and_unsupported_tiling() {
    use crate::shell_control::Action;
    let mut live: ControlSnapshot = serde_json::from_str(r#"{"ok":true,"workspace":0,"windows":[{"id":"a","workspace":0,"minimized":false,"active":true}],"tiling":[false,false,false,false],"error":null}"#).unwrap();
    let move_window = Intent::Move {
        id: "a".into(),
        from: 0,
        to: 2,
    };
    assert!(matches!(
        move_window.action(&live),
        Some(Action::MoveWindow { workspace: 2, .. })
    ));
    live.windows[0].workspace = 2;
    assert!(move_window.action(&live).is_none());
    assert!(move_window.observed(&live));
    let tiling = Intent::Tiling {
        workspace: 0,
        from: false,
    };
    assert!(matches!(
        tiling.action(&live),
        Some(Action::SetTiling {
            workspace: 0,
            enabled: true
        })
    ));
    live.tiling = Some([true, false, false, false]);
    assert!(tiling.action(&live).is_none());
    assert!(tiling.observed(&live));
    live.tiling = None;
    assert!(tiling.action(&live).is_none());
    live.windows[0].workspace = 0;
    assert!(move_window.action(&live).is_none());
}
