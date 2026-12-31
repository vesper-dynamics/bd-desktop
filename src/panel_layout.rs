//! Versioned panel composition, independent of GPUI and host services.
pub(crate) mod store;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Placement {
    Top,
    Bottom,
}
impl Placement {
    pub fn bottom(self) -> bool {
        self == Self::Bottom
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Presentation {
    Panel,
    Dock,
    Islands,
    Split,
}
impl Presentation {
    pub const ALL: [Self; 4] = [Self::Panel, Self::Dock, Self::Islands, Self::Split];

    pub fn label(self) -> &'static str {
        match self {
            Self::Panel => "Panel",
            Self::Dock => "Dock",
            Self::Islands => "Islands",
            Self::Split => "Split",
        }
    }

    pub fn is_floating(self) -> bool {
        matches!(self, Self::Dock | Self::Islands | Self::Split)
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum DateFormat {
    #[default]
    None,
    Short,
    Iso,
}
impl DateFormat {
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "Time only",
            Self::Short => "Short date",
            Self::Iso => "ISO date",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Applet {
    Applications,
    Overview,
    Tasks,
    Pins,
    Media,
    Notifications,
    Status,
    Tray,
    Theme,
    Clock,
    ShowDesktop,
    Quit,
}
impl Applet {
    pub const ALL: [Self; 9] = [
        Self::Applications,
        Self::Pins,
        Self::Tasks,
        Self::Media,
        Self::Notifications,
        Self::Status,
        Self::Tray,
        Self::Clock,
        Self::ShowDesktop,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Applications => "Apps",
            Self::Overview => "Workspace overview",
            Self::Tasks => "Open apps & workspaces",
            Self::Pins => "Pinned apps",
            Self::Media => "Now playing",
            Self::Notifications => "Notifications",
            Self::Status => "System status",
            Self::Tray => "System tray",
            Self::Theme => "Shared appearance",
            Self::Clock => "Clock & calendar",
            Self::ShowDesktop => "Show desktop",
            Self::Quit => "Exit preview (legacy)",
        }
    }
}
pub(crate) const MAX_PINS: usize = 8;
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Layout {
    version: u8,
    pub edge: Placement,
    pub presentation: Presentation,
    pub reserve: bool,
    pub applets: Vec<Applet>,
    /// Stable desktop-entry IDs only. No commands or paths are persisted.
    pub pins: Vec<String>,
    /// Number of explicitly enabled workspace slots.
    #[serde(default = "one_workspace")]
    pub workspaces: usize,
    /// Hide the panel automatically when inactive and reveal at the screen edge.
    #[serde(default)]
    pub auto_hide: bool,
    /// Display 24-hour time (true) or 12-hour AM/PM time (false).
    #[serde(default = "default_true")]
    pub clock_24h: bool,
    /// Optional date formatting shown alongside the clock.
    #[serde(default)]
    pub clock_date: DateFormat,
    /// Use rounded glass pills and softer corners inspired by Smooth.
    #[serde(default)]
    pub rounded: bool,
}
impl Layout {
    /// Split starts in overlay/dodge mode; explicitly saved Split choices
    /// are preserved when reopening the same presentation.
    pub fn select_presentation(&mut self, presentation: Presentation) {
        if presentation == Presentation::Split && self.presentation != Presentation::Split {
            self.reserve = false;
            self.auto_hide = false;
        }
        self.presentation = presentation;
    }
    pub fn defaults(bottom: bool, reserve: bool) -> Self {
        Self {
            version: 1,
            edge: if bottom {
                Placement::Bottom
            } else {
                Placement::Top
            },
            presentation: Presentation::Panel,
            reserve,
            applets: Applet::ALL
                .into_iter()
                .filter(|a| *a != Applet::Media)
                .collect(),
            pins: Vec::new(),
            workspaces: 1,
            auto_hide: false,
            clock_24h: true,
            clock_date: DateFormat::None,
            rounded: false,
        }
    }
    pub fn uses_rounded_glass(&self) -> bool {
        self.presentation != Presentation::Split
            && (self.rounded || self.presentation == Presentation::Islands)
    }
    pub fn validate(&self) -> bool {
        self.version == 1
            && self.applets.len() <= Applet::ALL.len() + 3
            && (1..=4).contains(&self.workspaces)
            && self.applets.iter().collect::<BTreeSet<_>>().len() == self.applets.len()
            && self.pins.len() <= MAX_PINS
            && self.pins.iter().all(|id| valid_pin(id))
            && self.pins.iter().collect::<BTreeSet<_>>().len() == self.pins.len()
    }
    pub fn add(&mut self, a: Applet) {
        if self.applets.len() < Applet::ALL.len() && !self.applets.contains(&a) {
            self.applets.push(a)
        }
    }
    pub fn remove(&mut self, a: Applet) {
        self.applets.retain(|x| *x != a)
    }
    pub fn move_applet(&mut self, a: Applet, forward: bool) {
        if let Some(index) = self.applets.iter().position(|x| *x == a) {
            reorder(&mut self.applets, index, forward)
        }
    }
    pub fn pin(&mut self, id: String) {
        if self.pins.len() < MAX_PINS && valid_pin(&id) && !self.pins.contains(&id) {
            self.pins.push(id);
            self.add(Applet::Pins)
        }
    }
    pub fn unpin(&mut self, id: &str) {
        self.pins.retain(|x| x != id)
    }
    pub fn move_pin(&mut self, id: &str, forward: bool) {
        if let Some(index) = self.pins.iter().position(|x| x == id) {
            reorder(&mut self.pins, index, forward)
        }
    }
}
fn one_workspace() -> usize {
    1
}
fn default_true() -> bool {
    true
}
fn valid_pin(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 256
        && id.ends_with(".desktop")
        && !id.contains(['/', '\\'])
        && !id.chars().any(char::is_control)
}
fn reorder<T>(items: &mut [T], index: usize, forward: bool) {
    let other = if forward {
        index.checked_add(1)
    } else {
        index.checked_sub(1)
    };
    if let Some(other) = other.filter(|n| *n < items.len()) {
        items.swap(index, other)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selecting_split_defaults_to_dodge_without_overwriting_existing_choice() {
        let mut layout = Layout::defaults(true, true);
        layout.auto_hide = true;
        layout.select_presentation(Presentation::Split);
        assert!(!layout.reserve);
        assert!(!layout.auto_hide);
        layout.reserve = true;
        layout.select_presentation(Presentation::Split);
        assert!(layout.reserve);
    }
    #[test]
    fn default_taskbar_is_quiet_and_extra_workspaces_are_explicit() {
        let mut layout = Layout::defaults(true, true);
        assert_eq!(layout.workspaces, 1);
        assert!(!layout.applets.contains(&Applet::Theme));
        assert!(!layout.applets.contains(&Applet::Overview));
        assert!(!layout.applets.contains(&Applet::Media));
        assert!(layout.applets.contains(&Applet::Clock));
        assert!(layout.applets.contains(&Applet::Notifications));
        layout.workspaces = 5;
        assert!(!layout.validate());
    }
    #[test]
    fn registry_and_order_are_bounded_unique() {
        let mut layout = Layout::defaults(true, true);
        layout.remove(Applet::Tray);
        layout.add(Applet::Tray);
        layout.add(Applet::Tray);
        assert_eq!(layout.applets.last(), Some(&Applet::Tray));
        layout.move_applet(Applet::Tray, false);
        assert_eq!(layout.applets[layout.applets.len() - 2], Applet::Tray);
        layout.pin("org.fixture.One.desktop".into());
        layout.pin("org.fixture.One.desktop".into());
        layout.pin("/tmp/evil.desktop".into());
        layout.pin("org.fixture.Two.desktop".into());
        layout.move_pin("org.fixture.Two.desktop", false);
        assert_eq!(
            layout.pins,
            ["org.fixture.Two.desktop", "org.fixture.One.desktop"]
        );
        assert!(layout.validate());
        layout.applets.push(Applet::Tray);
        assert!(!layout.validate());
    }
    #[test]
    fn islands_and_rounded_glass_serialize_and_validate() {
        let mut layout = Layout::defaults(true, true);
        assert!(!layout.uses_rounded_glass());
        layout.presentation = Presentation::Islands;
        assert!(layout.presentation.is_floating());
        assert!(layout.uses_rounded_glass());
        assert!(layout.validate());
        let json = serde_json::to_string(&layout).unwrap();
        let parsed: Layout = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, layout);
        layout.presentation = Presentation::Panel;
        layout.rounded = true;
        assert!(layout.uses_rounded_glass());
    }
}
