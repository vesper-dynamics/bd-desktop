//! Named desktop surfaces and explicit shell controls. No session or display settings are changed.
mod dock_motion;
pub(super) mod settings_launch;
mod split;
/// Where something hanging below the clock island starts.
pub(super) const BELOW_CLOCK: f32 = split::TOP_GAP + split::TOP_HEIGHT + 6.;
use super::{LauncherView, popover::Origin, task_menu::TaskMenuSurface};
use crate::catalog::{Application, Catalog, IconResolver, LaunchSpec, xdg_roots};
use crate::panel_layout::{
    Applet, Layout, MAX_PINS, Placement, Presentation,
    store::{Review, Store},
};
use crate::taskbar::{ClickIntent, TaskEntry, build_entries, reorder_keys};
use bd_gui::ui::{
    App, Context, MouseButton, SharedString, Window, WindowBackgroundAppearance, WindowHandle, div,
    prelude::*, px,
};
use bd_gui::{
    ActionAvailability, AppWindowSpec, ButtonVariant, DesktopRole, DesktopSurface, Edge, Role,
    action_button, color, keyboard_group, row,
};
use std::{
    rc::Rc,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum PopoverSlot {
    Launcher,
    Calendar,
    Status,
    Notifications,
    Tray,
    TaskMenu,
    Activity,
}

/// Drag payload for reordering pinned or unpinned running taskbar entries.
#[derive(Clone, Debug)]
struct TaskDrag {
    key: String,
    pinned: bool,
    label: String,
}

struct TaskDragPreview(String);
impl bd_gui::ui::Render for TaskDragPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(color(Role::Accent))
            .bg(color(Role::Panel))
            .text_color(color(Role::Body))
            .child(self.0.clone())
    }
}

pub(super) struct Panel {
    catalog: Rc<Catalog>,
    activity_book: Option<crate::activity_book::Recorder>,
    layout: Layout,
    defaults: Layout,
    layout_store: Option<Store>,
    layout_review: Review,
    panel_window: Option<WindowHandle<Panel>>,
    top_window: Option<WindowHandle<Panel>>,
    top_id: Option<bd_gui::ui::WindowId>,
    top_opening: bool,
    info_hover: bool,
    info_width: bd_gui::motion::MotionValue,
    info_bell: bd_gui::motion::MotionValue,
    media_width: bd_gui::motion::MotionValue,
    dock_motion: dock_motion::DockMotion,
    last_mini: Option<crate::services::media::Player>,
    surface_layout: (Placement, Presentation, bool, bool),
    replacing: bool,
    auto_hidden: bool,
    pointer_over_panel: bool,
    last_pointer_seen: Instant,
    running_order: Vec<String>,
    pin_theme: String,
    pin_ids: Vec<String>,
    pin_checked: Option<Instant>,
    icon_resolver: Option<IconResolver>,
    app_icons: std::collections::BTreeMap<String, Option<std::path::PathBuf>>,
    launcher: Option<WindowHandle<LauncherView>>,
    opening: bool,
    launcher_toggle_pending: bool,
    settings_launch: settings_launch::SettingsLaunch,
    tasks: Option<crate::live_tasks::LiveTasks>,
    single_enter: bool,
    control: Option<crate::shell_control::ShellControl>,
    notifications: Option<crate::notifications::Handle>,
    pub(super) notification_surfaces: super::notifications::Surfaces,
    pub(super) calendar: super::calendar::CalendarSurface,
    services: Option<crate::services::status::Handle>,
    media: Option<crate::services::media::Handle>,
    pub(super) status_surface: super::status::StatusSurface,
    tray: Option<crate::services::tray::Handle>,
    pub(super) tray_surface: super::tray::TraySurface,
    pub(super) task_menu: TaskMenuSurface,
    pub(super) activity_surface: super::media::ActivitySurface,
    pub(super) osd: super::osd::Surface,
    pub(super) overview: super::overview::Surface,
}
fn visible_workspaces(count: usize, state: &crate::shell_control::ControlSnapshot) -> Vec<usize> {
    let mut slots: Vec<_> = (0..count.clamp(1, 4)).collect();
    slots.extend(
        std::iter::once(state.workspace)
            .chain(state.windows.iter().map(|w| w.workspace))
            .filter(|i| *i < 4),
    );
    slots.sort_unstable();
    slots.dedup();
    if slots.len() == 1 {
        slots.clear();
    }
    slots
}
#[cfg(test)]
mod workspace_tests {
    use super::*;
    #[test]
    fn show_only_enabled_or_in_use_slots() {
        let mut state = crate::shell_control::ControlSnapshot::default();
        assert!(visible_workspaces(1, &state).is_empty());
        assert_eq!(visible_workspaces(3, &state), vec![0, 1, 2]);
        state.workspace = 3;
        assert_eq!(visible_workspaces(1, &state), vec![0, 3]);
    }
}
impl Panel {
    pub(super) fn menu_origin(
        &self,
        event: &bd_gui::ui::ClickEvent,
        window: &Window,
        cx: &App,
    ) -> Origin {
        self.origin_at(event.position(), window, cx)
    }

    fn origin_at(
        &self,
        position: bd_gui::ui::Point<bd_gui::ui::Pixels>,
        window: &Window,
        cx: &App,
    ) -> Origin {
        let output = self
            .control
            .as_ref()
            .map(|control| control.snapshot())
            .filter(|s| s.ok)
            .map(|s| (s.output_width, s.output_height));
        let bottom = if self.layout.presentation == Presentation::Split {
            !self.is_top(window)
        } else {
            self.layout.edge.bottom()
        };
        Origin::from_position(
            bottom,
            self.effective_reserve(),
            panel_depth(&self.layout, bottom),
            output,
            position,
            window,
            cx,
        )
    }

    /// Auto-hiding panels do not reserve edge space from maximized windows.
    fn effective_reserve(&self) -> bool {
        self.layout.reserve && !self.layout.auto_hide
    }

    /// Keep the panel revealed while any menu, launcher, or overlay is open.
    fn any_popover_open(&self) -> bool {
        self.launcher.is_some()
            || self.opening
            || self.task_menu.is_open()
            || self.calendar.is_open()
            || self.notification_surfaces.is_history_open()
            || self.status_surface.is_open()
            || self.tray_surface.is_open()
            || self.activity_surface.is_open()
            || self.overview.is_open()
    }

    /// Passive grouped hover must never cover an unrelated deliberate menu.
    pub(super) fn group_preview_allowed(&self) -> bool {
        !self.any_popover_open() || self.task_menu.preview_is_open()
    }

    /// Drop stale handles for popovers that were closed directly via Close/Escape.
    fn prune_popovers(&mut self, cx: &mut Context<Self>) {
        if let Some(handle) = self.launcher
            && handle.update(cx, |_, _, _| {}).is_err()
        {
            self.launcher = None;
        }
        self.calendar.prune(cx);
        self.task_menu.prune(cx);
    }

    /// Evaluate optional auto-hide state against pointer presence, open popovers,
    /// and compositor fullscreen state.
    fn update_auto_hide(
        &mut self,
        snapshot: Option<&crate::shell_control::ControlSnapshot>,
        cx: &mut Context<Self>,
    ) {
        self.prune_popovers(cx);
        if self.replacing {
            return;
        }
        if !self.layout.auto_hide {
            if self.auto_hidden {
                self.auto_hidden = false;
                let _ = self.apply_layout(self.layout.clone(), cx);
            }
            return;
        }
        let fullscreen = snapshot.is_some_and(|s| {
            s.ok && (s.fullscreen_active
                || s.windows.iter().any(|w| {
                    w.workspace == s.workspace
                        && !w.minimized
                        && w.placement.as_deref() == Some("fullscreen")
                }))
        });
        let pointer_here = match snapshot.filter(|s| s.ok) {
            Some(s) => s.pointer_on_panel,
            None => self.pointer_over_panel,
        };
        let popover = self.any_popover_open();
        let should_hide = if fullscreen && !popover {
            true
        } else if pointer_here || popover {
            self.last_pointer_seen = Instant::now();
            false
        } else {
            self.last_pointer_seen.elapsed() >= Duration::from_millis(450)
        };
        if should_hide != self.auto_hidden {
            self.auto_hidden = should_hide;
            let _ = self.apply_layout(self.layout.clone(), cx);
        }
    }

    /// Refresh bounded local icon paths only for pinned and currently running apps.
    fn refresh_pin_icons(&mut self) {
        let now = Instant::now();
        let changed = self.pin_ids != self.layout.pins;
        if !changed
            && self
                .pin_checked
                .is_some_and(|last| now.duration_since(last) < Duration::from_secs(1))
        {
            return;
        }
        self.pin_checked = Some(now);
        let theme = IconResolver::selected_theme();
        if theme != self.pin_theme || self.icon_resolver.is_none() {
            self.pin_theme = theme;
            self.icon_resolver = Some(IconResolver::for_theme(&self.pin_theme));
            self.app_icons.clear();
        }
        self.pin_ids = self.layout.pins.clone();
        let Some(resolver) = self.icon_resolver.as_ref() else {
            return;
        };
        let mut needed: Vec<String> = self.layout.pins.clone();
        if let Some(tasks) = &self.tasks {
            let snap = tasks.snapshot();
            for task in &snap.tasks {
                if let Some(app) = crate::taskbar::match_catalog(task, &self.catalog)
                    && !needed.contains(&app.id)
                {
                    needed.push(app.id.clone());
                }
            }
        }
        for id in needed {
            if self.app_icons.contains_key(&id) {
                continue;
            }
            let path = self
                .catalog
                .applications
                .iter()
                .find(|app| app.id == id)
                .and_then(|app| app.icon.as_deref())
                .and_then(|icon| resolver.lookup(icon));
            self.app_icons.insert(id, path);
        }
    }

    fn icon_for(&self, entry: &TaskEntry) -> Option<std::path::PathBuf> {
        entry
            .desktop_id
            .as_ref()
            .and_then(|id| self.app_icons.get(id))
            .and_then(|path| path.clone())
    }

    /// Persist a direct taskbar mutation (pin/unpin or drag-reorder) through the
    /// cooperative layout store when available.
    fn persist_layout_change(&mut self, next: Layout, cx: &mut Context<Self>) {
        if let Some(store) = &self.layout_store {
            match store.save(&self.layout_review, &next) {
                Ok(review) => self.layout_review = review,
                Err(_) => {
                    // Refresh review once if external settings touched the file.
                    let reloaded = store.load(self.defaults.clone());
                    self.layout_review = reloaded.review;
                    if let Ok(review) = store.save(&self.layout_review, &next) {
                        self.layout_review = review;
                    }
                }
            }
        }
        let _ = self.apply_layout(next, cx);
    }

    pub(super) fn toggle_pin(&mut self, desktop_id: &str, cx: &mut Context<Self>) {
        let mut next = self.layout.clone();
        if next.pins.iter().any(|id| id == desktop_id) {
            next.unpin(desktop_id);
        } else {
            next.pin(desktop_id.to_owned());
        }
        self.persist_layout_change(next, cx);
    }

    pub(super) fn nudge_task_entry(
        &mut self,
        key: &str,
        pinned: bool,
        forward: bool,
        cx: &mut Context<Self>,
    ) {
        if pinned {
            let mut next = self.layout.clone();
            next.move_pin(key, forward);
            self.persist_layout_change(next, cx);
        } else {
            self.ensure_running_order_populated();
            if let Some(index) = self.running_order.iter().position(|k| k == key) {
                let target = if forward {
                    index.checked_add(1)
                } else {
                    index.checked_sub(1)
                };
                if let Some(other) = target.filter(|&n| n < self.running_order.len()) {
                    self.running_order.swap(index, other);
                    cx.notify();
                }
            }
        }
    }

    fn handle_task_drop(
        &mut self,
        drag: &TaskDrag,
        target_key: &str,
        target_pinned: bool,
        cx: &mut Context<Self>,
    ) {
        if drag.pinned != target_pinned || drag.key == target_key {
            return;
        }
        if target_pinned {
            let mut next = self.layout.clone();
            if reorder_keys(&mut next.pins, &drag.key, target_key) {
                self.persist_layout_change(next, cx);
            }
        } else {
            self.ensure_running_order_populated();
            if reorder_keys(&mut self.running_order, &drag.key, target_key) {
                cx.notify();
            }
        }
    }

    fn ensure_running_order_populated(&mut self) {
        let entries = self.unified_entries();
        let live_unpinned: Vec<String> = entries
            .into_iter()
            .filter(|e| !e.pinned)
            .map(|e| e.key)
            .collect();
        self.running_order.retain(|k| live_unpinned.contains(k));
        for key in live_unpinned {
            if !self.running_order.contains(&key) {
                self.running_order.push(key);
            }
        }
    }

    fn unified_entries(&self) -> Vec<TaskEntry> {
        let task_snapshot = self
            .tasks
            .as_ref()
            .map(|t| t.snapshot())
            .filter(|s| s.status.is_empty())
            .unwrap_or_default();
        let control = self.control.as_ref().map(|c| c.snapshot());
        build_entries(
            &self.layout.pins,
            &self.catalog,
            &task_snapshot.tasks,
            control.as_ref(),
            &self.running_order,
        )
    }

    /// Open a pinned app. Only a failure shows the review, with its reason.
    fn launch_pinned(&mut self, id: &str, origin: Origin, cx: &mut Context<Self>) {
        self.close_other_popovers(None, cx);
        let Some(spec) = self
            .catalog
            .applications
            .iter()
            .find(|a| a.id == id)
            .and_then(|a| a.launch.as_ref().ok())
            .cloned()
        else {
            return;
        };
        if let Err(error) = self.launch_app(id, &spec) {
            self.open_app_review(id, origin, format!("Could not launch: {error}"), cx);
        }
    }

    pub(super) fn open_app_review(
        &mut self,
        id: &str,
        origin: Origin,
        status: String,
        cx: &mut Context<Self>,
    ) {
        self.close_other_popovers(Some(PopoverSlot::Launcher), cx);
        if self.opening {
            return;
        }
        let Some(app) = self
            .catalog
            .applications
            .iter()
            .find(|a| a.id == id && a.launch.is_ok())
            .cloned()
        else {
            return;
        };
        if let Some(existing) = self.launcher.take() {
            let _ = existing.update(cx, |_, w, _| w.remove_window());
        }
        let options = origin.options("org.babydragon.launcher", 540., 460.);
        self.opening = true;
        let panel = cx.entity().downgrade();
        let opening = cx.open_window(options, move |w, cx| {
            cx.new(|cx| {
                LauncherView::new_pinned(app, status, w, cx)
                    .with_panel_origin(origin.bottom)
                    .with_panel(panel)
            })
        });
        cx.spawn(async move |weak, cx| {
            let result = opening.await;
            let _ = weak.update(cx, |panel, cx| {
                panel.opening = false;
                let close = std::mem::take(&mut panel.launcher_toggle_pending);
                match result {
                    Ok(handle) if close => {
                        let _ = handle.update(cx, |_, w, _| w.remove_window());
                    }
                    Ok(handle) => panel.launcher = Some(handle),
                    Err(e) => eprintln!("Launch review unavailable: {e}"),
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn refresh_layout(&mut self, cx: &mut Context<Self>) {
        if self.replacing {
            return;
        }
        let Some(store) = self.layout_store.as_ref() else {
            return;
        };
        let loaded = store.load(self.defaults.clone());
        if loaded.review == self.layout_review {
            return;
        }
        self.layout_review = loaded.review;
        if !loaded.notice.is_empty() {
            return;
        }
        let _ = self.apply_layout(loaded.layout, cx);
    }
    fn apply_layout(&mut self, draft: Layout, cx: &mut Context<Self>) -> Result<(), String> {
        if self.replacing {
            return Ok(());
        }
        let hidden = draft.auto_hide && self.auto_hidden;
        let rounded_glass = draft.uses_rounded_glass();
        let options = panel_options(&draft, false, hidden, cx).ok_or("Invalid panel geometry")?;
        let reanchor = (draft.edge, draft.presentation, hidden, rounded_glass)
            != self.surface_layout
            || self.panel_window.is_none();
        self.layout = draft;
        if !self.layout.auto_hide {
            self.auto_hidden = false;
        }
        self.refresh_pin_icons();
        if !reanchor {
            if let Some(handle) = self.panel_window {
                let reserve = self.effective_reserve() && !hidden;
                let zone = panel_exclusive_zone(&self.layout, reserve);
                let any: bd_gui::ui::AnyWindowHandle = handle.into();
                let _ = any.update(cx, |_, w, _| w.set_exclusive_zone(px(zone)));
            }
            self.sync_top(cx);
            cx.notify();
            return Ok(());
        }
        // Keep the old layer and services alive until the replacement exists.
        // The replacement begins non-reserving, so there is no double work-area deduction.
        self.replacing = true;
        let entity = cx.entity();
        let opening = cx.open_window(options, move |_, _| entity);
        cx.spawn(async move |weak, cx| {
            let result = opening.await;
            let _ = weak.update(cx, |panel, cx| {
                panel.replacing = false;
                match result {
                    Ok(handle) => {
                        if let Some(old) = panel.panel_window.take() {
                            let any: bd_gui::ui::AnyWindowHandle = old.into();
                            let _ = any.update(cx, |_, w, _| {
                                w.set_exclusive_zone(px(0.));
                                w.remove_window();
                            });
                        }
                        let any: bd_gui::ui::AnyWindowHandle = handle.into();
                        let reserve = panel.effective_reserve() && !hidden;
                        let zone = panel_exclusive_zone(&panel.layout, reserve);
                        let _ = any.update(cx, |_, w, _| w.set_exclusive_zone(px(zone)));
                        panel.panel_window = Some(handle);
                        panel.surface_layout = (
                            panel.layout.edge,
                            panel.layout.presentation,
                            hidden,
                            panel.layout.uses_rounded_glass(),
                        );
                        panel.osd.set_edge(
                            panel.layout.presentation == Presentation::Split
                                || panel.layout.edge.bottom(),
                            cx,
                        );
                        panel.sync_top(cx);
                    }
                    Err(error) => eprintln!("Could not move saved taskbar: {error}"),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
        Ok(())
    }
    pub(super) fn close_for_tray(&mut self, cx: &mut Context<Self>) {
        self.close_other_popovers(Some(PopoverSlot::Tray), cx);
    }

    /// Close every bar popover except `keep` so popovers never stack on top of each other.
    fn close_other_popovers(&mut self, keep: Option<PopoverSlot>, cx: &mut Context<Self>) {
        if keep != Some(PopoverSlot::Launcher) {
            super::popover::dismiss(self.launcher, cx);
        }
        if keep != Some(PopoverSlot::Calendar) {
            self.calendar.close(cx);
        }
        if keep != Some(PopoverSlot::Status) {
            self.status_surface.close(cx);
            self.settings_launch.end_panel();
        }
        if keep != Some(PopoverSlot::Notifications) {
            self.notification_surfaces.close_history(cx);
        }
        if keep != Some(PopoverSlot::Tray) {
            self.tray_surface.close(cx);
        }
        if keep != Some(PopoverSlot::TaskMenu) {
            self.task_menu.close(cx);
        }
        if keep != Some(PopoverSlot::Activity) {
            self.activity_surface.close(cx);
        }
    }

    pub(super) fn open_activity(&mut self, origin: Origin, cx: &mut Context<Self>) {
        self.close_other_popovers(Some(PopoverSlot::Activity), cx);
        let media = self.media.clone();
        self.activity_surface.open(media, origin, cx);
    }

    fn open_settings(&mut self, cx: &mut Context<Self>) {
        self.open_settings_page(None, cx);
    }

    /// Grow quick settings, `size` large at `origin`, into full Settings.
    /// It stays open underneath until Settings has drawn over it.
    pub(super) fn grow_settings(
        &mut self,
        page: &'static str,
        origin: Origin,
        size: (f32, f32),
        cx: &mut Context<Self>,
    ) {
        use crate::settings_panel::{BACK, READY};
        if self.settings_launch.has_panel() {
            return;
        }
        let section = self.status_surface.section();
        let from_popover = self.status_surface.is_open();
        let mut spec = self.settings_spec(Some(page));
        spec.args
            .extend(["--panel".into(), origin.grown(size).to_arg()]);
        let tasks = self.task_snapshot();
        let mut messages = match self.settings_launch.grow(&spec, &tasks) {
            Ok(Some(messages)) => messages,
            Ok(None) => return self.open_settings_page(Some(page), cx),
            Err(error) => {
                eprintln!("Could not grow Settings: {error}");
                return self.open_settings_page(Some(page), cx);
            }
        };
        cx.spawn(async move |weak, cx| {
            let mut shown = false;
            while let Ok(message) = messages.recv().await {
                let more = weak.update(cx, |panel, cx| match message.as_str() {
                    READY => {
                        shown = true;
                        panel.status_surface.refresh(cx);
                        // Dismissed while Settings was starting: stay closed.
                        if from_popover && !panel.status_surface.is_staying(cx) {
                            panel.settings_launch.end_panel();
                        }
                        panel.status_surface.close_covered(cx);
                        cx.notify();
                        true
                    }
                    BACK => {
                        panel.status_surface.reopen(
                            section,
                            panel.services.clone(),
                            panel.notifications.clone(),
                            panel.control.clone(),
                            origin,
                            cx,
                        );
                        true
                    }
                    _ => false,
                });
                if !matches!(more, Ok(true)) {
                    break;
                }
            }
            let _ = weak.update(cx, |panel, cx| {
                // Settings that cannot show a panel still opens, as a window.
                let failed = panel.settings_launch.end_panel() && !shown;
                if failed && (panel.status_surface.is_staying(cx) || !from_popover) {
                    panel.settings_launch.forget();
                    panel.open_settings_page(Some(page), cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
    /// The gear opens Settings beneath itself, where quick settings would be.
    pub(super) fn open_settings_here(
        &mut self,
        event: &bd_gui::ui::ClickEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        // The second half of a double-click must not close it again.
        if event.click_count() > 1 || self.close_settings_panel() {
            return;
        }
        let origin = self.menu_origin(event, window, cx);
        let size = super::status::popover_size(self.notifications.is_some(), self.control.as_ref());
        self.close_other_popovers(Some(PopoverSlot::Status), cx);
        self.grow_settings("Appearance", origin, size, cx);
    }
    /// Full Settings is growing out of quick settings, or has.
    pub(super) fn settings_growing(&self) -> bool {
        self.settings_launch.has_panel()
    }
    /// Quick settings' own icons close the grown panel, like the popover.
    pub(super) fn close_settings_panel(&mut self) -> bool {
        self.settings_launch.end_panel() && !self.status_surface.is_open()
    }

    fn open_settings_page(&mut self, page: Option<&'static str>, cx: &mut Context<Self>) {
        if self.settings_launch.panel_to_window(self.control.as_ref()) {
            return;
        }
        self.close_other_popovers(None, cx);
        let spec = self.settings_spec(page);
        if let Err(error) = self.launch_settings(&spec) {
            eprintln!("Could not open Settings: {error}");
        }
    }

    fn settings_spec(&self, page: Option<&'static str>) -> LaunchSpec {
        let mut spec = self
            .catalog
            .applications
            .iter()
            .find(|app| app.id == settings_launch::DESKTOP_ID)
            .and_then(|app| app.launch.as_ref().ok())
            .cloned()
            .unwrap_or_else(|| LaunchSpec {
                program: "bd-settings".into(),
                args: Vec::new(),
                cwd: None,
            });
        if let Some(page) = page {
            if let Some(index) = spec
                .args
                .iter()
                .position(|arg| arg == "--page" || arg == "--fixture")
                && let Some(value) = spec.args.get_mut(index + 1)
            {
                *value = page.into();
            } else {
                spec.args.extend(["--page".into(), page.into()]);
            }
        }
        spec
    }

    pub(super) fn launch_app(&mut self, id: &str, spec: &LaunchSpec) -> std::io::Result<()> {
        if id == settings_launch::DESKTOP_ID {
            return self.launch_settings(spec);
        }
        let (pid, _running) = spec.launch_tracked()?;
        if let Some(control) = &self.control {
            control.focus_launch(pid);
        }
        Ok(())
    }
    pub(super) fn launch_settings(&mut self, spec: &LaunchSpec) -> std::io::Result<()> {
        let tasks = self.task_snapshot();
        self.settings_launch
            .open(spec, &tasks, self.control.as_ref())
    }
    fn task_snapshot(&self) -> crate::live_tasks::TaskSnapshot {
        self.tasks
            .as_ref()
            .map(|t| t.snapshot())
            .unwrap_or_default()
    }

    fn toggle_launcher(&mut self, origin: Origin, cx: &mut Context<Self>) {
        if self.opening {
            self.launcher_toggle_pending = !self.launcher_toggle_pending;
            return;
        }
        let origin = origin.at_center();
        self.close_other_popovers(Some(PopoverSlot::Launcher), cx);
        if super::popover::toggle(self.launcher, cx) {
            return;
        }
        let catalog = (*self.catalog).clone();
        let single_enter = self.single_enter;
        let pinned = self.layout.pins.clone();
        let split = self.layout.presentation == Presentation::Split;
        let height = if split {
            super::launcher::compact_height(catalog.applications.len(), true, false)
        } else {
            460.
        };
        let mut options = origin.options("org.babydragon.launcher", 540., height);
        // Opening the search palette is an explicit request to type now.
        // Unlike passive panels, this temporary overlay owns keyboard focus;
        // the compositor restores the previous workspace focus when it closes.
        if split && let bd_gui::ui::WindowKind::LayerShell(layer) = &mut options.kind {
            layer.keyboard_interactivity =
                bd_gui::ui::layer_shell::KeyboardInteractivity::Exclusive;
        }
        self.opening = true;
        let panel = cx.entity().downgrade();
        let opening = cx.open_window(options, move |window, cx| {
            window.set_window_title("Baby Dragon launcher");
            cx.new(|cx| {
                if split {
                    bd_gui::presence::leave_with_focus(window, cx, |_, _| true);
                }
                let view = LauncherView::new_with_mode(catalog, true, single_enter, window, cx)
                    .with_pinned(pinned)
                    .with_panel_origin(origin.bottom)
                    .with_panel(panel);
                if split {
                    view.with_compact_palette(true)
                } else {
                    view
                }
            })
        });
        cx.spawn(async move |weak, cx| {
            let result = opening.await;
            let _ = weak.update(cx, |panel: &mut Panel, cx| {
                panel.opening = false;
                let close = std::mem::take(&mut panel.launcher_toggle_pending);
                match result {
                    Ok(handle) if close => {
                        let _ = handle.update(cx, |_, w, _| w.remove_window());
                    }
                    Ok(handle) => {
                        let _ = handle.update(cx, |view, window, cx| {
                            window.activate_window();
                            view.focus_search(window, cx);
                        });
                        cx.activate(true);
                        panel.launcher = Some(handle);
                    }
                    Err(e) => eprintln!("Launcher unavailable: {e}"),
                };
                cx.notify();
            });
        })
        .detach();
    }
    fn toggle_overview(&mut self, origin: Option<Origin>, cx: &mut Context<Self>) {
        let tasks = self
            .tasks
            .as_ref()
            .map(|t| t.snapshot())
            .unwrap_or_default();
        self.overview
            .toggle(self.control.as_ref(), &tasks, origin, cx);
    }
    /// Render one unified taskbar button (pinned, running, or both) with
    /// running indicator, hover metadata tooltip, right-click context menu,
    /// and drag-to-reorder support.
    #[allow(clippy::too_many_arguments)]
    fn render_task_entry(
        &self,
        id_prefix: &'static str,
        index: usize,
        total_in_group: usize,
        entry: TaskEntry,
        control_available: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let icon = self.icon_for(&entry);
        let active = entry.is_active();
        let running = entry.is_running();
        let minimized = entry.all_minimized();
        let count = entry.windows.len();
        let rounded_glass = self.layout.uses_rounded_glass();
        let split = self.layout.presentation == Presentation::Split;
        let has_icon = icon.is_some();
        let dock_key = format!("{id_prefix}:{}", entry.key);
        let dock_image_size = self.dock_motion.size(&dock_key, 23.);
        let dock_fallback_size = self.dock_motion.size(&dock_key, 22.);
        let dock_icon_only =
            split || (self.layout.presentation.is_floating() && has_icon && entry.pinned);
        let label = entry.button_label(if entry.pinned { 14 } else { 22 });
        let intent = entry.primary_click(control_available);
        let settings = entry.desktop_id.as_deref() == Some(settings_launch::DESKTOP_ID);
        let interactive =
            !matches!(intent, ClickIntent::None) || running || entry.desktop_id.is_some();

        let hint = entry.label.clone();
        let hover_entry = entry.clone();
        let hover_icon = icon.clone();
        let menu_entry = entry.clone();
        let menu_icon = icon.clone();
        let menu_entry_click = entry.clone();
        let menu_icon_click = icon.clone();
        let drag_payload = TaskDrag {
            key: entry.key.clone(),
            pinned: entry.pinned,
            label: entry.label.clone(),
        };
        let drop_key = entry.key.clone();
        let drop_pinned = entry.pinned;
        let can_earlier = index > 0;
        let can_later = index + 1 < total_in_group;
        let can_pin = self.layout.pins.len() < MAX_PINS;
        let aria = if count == 0 {
            format!("Open {}", entry.label)
        } else if count == 1 {
            format!("{} ({})", entry.label, entry.windows[0].status_label())
        } else {
            format!("{} ({count} windows)", entry.label)
        };

        div()
            .id((id_prefix, index))
            .role(bd_gui::ui::A11yRole::Button)
            .aria_label(aria)
            .relative()
            .flex_none()
            .h(px(32.))
            .px_2()
            .when(split, |d| d.w(px(38.)).px_0().justify_center())
            .when(rounded_glass, |d| {
                d.rounded_full().when(!split, |d| d.px_3())
            })
            .when(!rounded_glass, |d| d.rounded_md())
            .border_1()
            .border_color(if active {
                color(Role::Accent)
            } else if rounded_glass {
                color(Role::Border).opacity(0.65)
            } else {
                color(Role::Border)
            })
            .when(active, |d| d.bg(color(Role::Raised)))
            .when(!active && running && !minimized, |d| {
                d.bg(color(Role::Raised).opacity(0.55))
            })
            .flex()
            .gap_1()
            .items_center()
            .when_some(icon, |d, path| {
                d.child(bd_gui::ui::img(path).size(px(if split { dock_image_size } else { 20. })))
            })
            .when(split && !has_icon, |d| {
                d.child(bd_gui::icon_view(
                    bd_gui::Icon::Apps,
                    dock_fallback_size,
                    Role::Muted,
                ))
            })
            .when(split, |d| d.child(self.dock_motion.slot(dock_key)))
            .when(!dock_icon_only, |d| {
                d.child(
                    div()
                        .text_size(px(13.))
                        .when(minimized, |t| t.text_color(color(Role::Muted)))
                        .child(SharedString::from(label)),
                )
            })
            .when(count > 1 && !split, |d| {
                d.child(
                    div()
                        .px(px(5.))
                        .h(px(16.))
                        .rounded_full()
                        .bg(color(Role::Focus))
                        .border_1()
                        .border_color(color(Role::Accent).opacity(0.6))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(10.))
                        .font_weight(bd_gui::ui::FontWeight::SEMIBOLD)
                        .text_color(color(Role::Accent))
                        .child(format!("{count}")),
                )
            })
            // Running indicator along the panel edge: single pill for one window,
            // distinct multi-window pips when grouped so stacked windows stand out.
            .when(running && count <= 1, |d| {
                d.child(
                    div()
                        .absolute()
                        .left(px(8.))
                        .right(px(8.))
                        .bottom(px(1.))
                        .h(px(2.))
                        .rounded_full()
                        .bg(if active {
                            color(Role::Accent)
                        } else if minimized {
                            color(Role::Border)
                        } else {
                            color(Role::Muted)
                        }),
                )
            })
            .when(running && count > 1, |d| {
                let dots = count.min(4);
                let dot_color = if active {
                    color(Role::Accent)
                } else if minimized {
                    color(Role::Border)
                } else {
                    color(Role::Muted)
                };
                d.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom(px(1.))
                        .flex()
                        .justify_center()
                        .gap(px(3.))
                        .children(
                            (0..dots).map(move |_| {
                                div().w(px(5.)).h(px(2.5)).rounded_full().bg(dot_color)
                            }),
                        ),
                )
            })
            .when(!control_available, |d| {
                d.tooltip(move |_, cx| cx.new(|_| super::hint::Hint::new(hint.clone())).into())
            })
            .when(control_available, |d| {
                let leave_key = hover_entry.key.clone();
                let exit_key = leave_key.clone();
                d.on_mouse_move(cx.listener(
                    move |panel, event: &bd_gui::ui::MouseMoveEvent, window, cx| {
                        // Actual motion re-arms hover even if GPUI retained the
                        // previous element hover state across layer-surface leave.
                        if event.pressed_button.is_none() {
                            let origin = panel.origin_at(event.position, window, cx);
                            let control = panel.control.clone();
                            panel.task_menu.hover_entry(
                                hover_entry.clone(),
                                hover_icon.clone(),
                                control,
                                origin,
                                cx,
                            );
                        }
                    },
                ))
                .on_hover(cx.listener(move |panel, hovered: &bool, _, cx| {
                    if !*hovered {
                        panel.task_menu.leave_hover(&leave_key, cx);
                    }
                }))
                .on_mouse_exit(cx.listener(move |panel, _, _, cx| {
                    panel.task_menu.leave_hover(&exit_key, cx);
                }))
            })
            .on_drag(drag_payload, |drag, _, _, cx| {
                let label = drag.label.clone();
                cx.new(|_| TaskDragPreview(label))
            })
            .drag_over::<TaskDrag>(move |style, drag, _, _| {
                if drag.pinned == drop_pinned {
                    style.border_color(color(Role::Accent))
                } else {
                    style
                }
            })
            .on_drop(cx.listener(move |panel, drag: &TaskDrag, _, cx| {
                panel.handle_task_drop(drag, &drop_key, drop_pinned, cx);
            }))
            .when(interactive, |d| {
                d.tab_index(0)
                    .cursor_pointer()
                    .hover(|d| d.bg(color(Role::Hover)))
                    .focus_visible(|d| d.border_color(color(Role::Accent)))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |panel, e: &bd_gui::ui::MouseDownEvent, w, cx| {
                            let origin = panel.origin_at(e.position, w, cx);
                            let control = panel.control.clone();
                            panel.close_other_popovers(Some(PopoverSlot::TaskMenu), cx);
                            panel.task_menu.open(
                                menu_entry.clone(),
                                menu_icon.clone(),
                                control,
                                origin,
                                can_earlier,
                                can_later,
                                can_pin,
                                cx,
                            );
                        }),
                    )
                    .on_click(
                        cx.listener(move |panel, e: &bd_gui::ui::ClickEvent, w, cx| {
                            use crate::shell_control::Action;
                            if settings {
                                panel.open_settings(cx);
                                return;
                            }
                            match &intent {
                                // A double-click must not open the app twice.
                                ClickIntent::Launch(_) if e.click_count() > 1 => {}
                                ClickIntent::Launch(desktop_id) => {
                                    let origin = panel.menu_origin(e, w, cx);
                                    panel.launch_pinned(desktop_id, origin, cx);
                                }
                                ClickIntent::Minimize(id) => {
                                    panel.close_other_popovers(None, cx);
                                    if let Some(control) = &panel.control
                                        && !control.send(Action::Minimize { id: id.clone() })
                                    {
                                        eprintln!("Control busy");
                                    }
                                }
                                ClickIntent::Activate(id) => {
                                    panel.close_other_popovers(None, cx);
                                    if let Some(control) = &panel.control
                                        && !control.send(Action::Activate { id: id.clone() })
                                    {
                                        eprintln!("Control busy");
                                    }
                                }
                                ClickIntent::ShowGroup => {
                                    let origin = panel.menu_origin(e, w, cx);
                                    let control = panel.control.clone();
                                    panel.close_other_popovers(Some(PopoverSlot::TaskMenu), cx);
                                    panel.task_menu.open_group(
                                        menu_entry_click.clone(),
                                        menu_icon_click.clone(),
                                        control,
                                        origin,
                                        cx,
                                    );
                                }
                                ClickIntent::None => {}
                            }
                            cx.notify();
                        }),
                    )
            })
            .when(!interactive, |d| {
                d.text_color(color(Role::Disabled))
                    .a11y_synthetic_children(|builder| builder.parent_node().set_disabled())
            })
    }

    fn task_strip(&self, cx: &mut Context<Self>) -> Option<bd_gui::ui::Div> {
        use crate::shell_control::Action;
        let control = self.control.as_ref().map(|client| client.snapshot());
        let available = control.as_ref().filter(|state| state.ok);
        let control_ready = available.is_some();
        let has_pins_applet = self.layout.applets.contains(&Applet::Pins);
        let islands = matches!(
            self.layout.presentation,
            Presentation::Islands | Presentation::Split
        );
        let mut strip = row()
            .when(!islands, |d| d.flex_1())
            .overflow_hidden()
            .gap_1()
            .items_center();

        let mut has_content = false;
        if let Some(state) = available.filter(|_| self.layout.presentation != Presentation::Split) {
            let visible = visible_workspaces(self.layout.workspaces, state);
            for index in visible {
                has_content = true;
                strip = strip.child(div().id(("workspace", index)).child(action_button(
                    "switch",
                    format!("{}", index + 1),
                    if state.workspace == index {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Secondary
                    },
                    ActionAvailability::Ready,
                    cx.listener(move |panel, _, _, cx| {
                        if let Some(control) = &panel.control
                            && !control.send(Action::Workspace { index })
                        {
                            eprintln!("Control busy");
                        }
                        cx.notify();
                    }),
                )));
            }
        }

        let entries: Vec<TaskEntry> = self
            .unified_entries()
            .into_iter()
            .filter(|entry| {
                if has_pins_applet {
                    !entry.pinned
                } else {
                    entry.is_running()
                }
            })
            .collect();
        let total = entries.len();
        let shown = total.min(8);
        for (index, entry) in entries.into_iter().take(shown).enumerate() {
            has_content = true;
            strip =
                strip.child(self.render_task_entry("task", index, total, entry, control_ready, cx));
        }
        if total > shown {
            strip = strip.child(
                div()
                    .text_size(px(11.))
                    .text_color(color(Role::Muted))
                    .child(format!("+{}", total - shown)),
            );
        }
        if self.tasks.as_ref().is_some_and(|t| t.snapshot().limited) {
            has_content = true;
            strip = strip.child("…");
        }
        if islands && !has_content {
            return None;
        }
        Some(
            div()
                .when(!islands, |d| d.flex_1())
                .overflow_hidden()
                .child(strip),
        )
    }
}
impl Panel {
    fn render_applet(
        &self,
        applet: Applet,
        cx: &mut Context<Self>,
    ) -> Option<bd_gui::ui::AnyElement> {
        use bd_gui::ui::IntoElement;
        Some(match applet {
            Applet::Applications => {
                let open = self.launcher.is_some() || self.opening;
                if self.layout.presentation == Presentation::Split {
                    return Some(
                        div()
                            .id("split-apps")
                            .role(bd_gui::ui::A11yRole::Button)
                            .aria_label("Apps")
                            .tab_index(0)
                            .cursor_pointer()
                            .w(px(34.))
                            .h(px(30.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(open, |d| d.bg(color(Role::Focus)))
                            .hover(|d| d.bg(color(Role::Hover)))
                            .focus_visible(|d| d.border_2().border_color(color(Role::Accent)))
                            .child(bd_gui::icon_view(
                                bd_gui::Icon::Apps,
                                self.dock_motion.size("apps", 19.),
                                Role::Body,
                            ))
                            .relative()
                            .child(self.dock_motion.slot("apps".into()))
                            .on_click(cx.listener(|panel, e, w, cx| {
                                let origin = panel.menu_origin(e, w, cx);
                                panel.toggle_launcher(origin, cx);
                            }))
                            .into_any_element(),
                    );
                }
                row()
                    .gap_1()
                    .items_center()
                    .child(
                        bd_gui::icon_button("launcher", bd_gui::Icon::Apps, "Apps", open).on_click(
                            cx.listener(|panel, e, w, cx| {
                                let origin = panel.menu_origin(e, w, cx);
                                panel.toggle_launcher(origin, cx)
                            }),
                        ),
                    )
                    .when(self.layout.presentation != Presentation::Split, |r| {
                        r.child(
                            bd_gui::icon_button(
                                "quick-settings-app",
                                bd_gui::Icon::Settings,
                                "Settings",
                                false,
                            )
                            .on_click(cx.listener(|panel, _, _, cx| panel.open_settings(cx))),
                        )
                    })
                    .into_any_element()
            }
            Applet::Tasks => self.task_strip(cx)?.into_any_element(),
            Applet::Pins if !self.layout.pins.is_empty() => {
                let control_ready = self.control.as_ref().is_some_and(|c| c.snapshot().ok);
                let pinned: Vec<TaskEntry> = self
                    .unified_entries()
                    .into_iter()
                    .filter(|e| e.pinned)
                    .collect();
                let total = pinned.len();
                let mut strip = row().gap_1().items_center();
                for (index, entry) in pinned.into_iter().enumerate() {
                    strip = strip.child(self.render_task_entry(
                        "pin-launch",
                        index,
                        total,
                        entry,
                        control_ready,
                        cx,
                    ));
                }
                strip.into_any_element()
            }
            Applet::Media => {
                let open = self.activity_surface.is_open();
                super::media::strip(self.media.as_ref(), &self.activity_surface.timer, open, cx)?
                    .into_any_element()
            }
            Applet::Notifications => {
                let service = self.notifications.clone()?;
                let snapshot = service.snapshot();
                let highlight = snapshot.unread > 0 || snapshot.dnd;
                row()
                    .gap_1()
                    .items_center()
                    .child(
                        bd_gui::icon_button(
                            "notifications",
                            bd_gui::Icon::Bell,
                            if snapshot.dnd {
                                "Notifications (Do Not Disturb)"
                            } else {
                                "Notifications"
                            },
                            highlight,
                        )
                        .on_click(cx.listener(move |p, e, w, cx| {
                            let origin = p.menu_origin(e, w, cx);
                            p.close_other_popovers(Some(PopoverSlot::Notifications), cx);
                            p.notification_surfaces.open_history(&service, origin, cx)
                        })),
                    )
                    .when(snapshot.unread > 0, |d| {
                        d.child(
                            div()
                                .px_1()
                                .rounded_sm()
                                .bg(color(Role::Focus))
                                .text_size(px(11.))
                                .text_color(color(Role::Accent))
                                .child(snapshot.unread.to_string()),
                        )
                    })
                    .when(snapshot.unread == 0 && snapshot.dnd, |d| {
                        d.child(
                            div()
                                .text_size(px(10.))
                                .text_color(color(Role::Muted))
                                .child("DND"),
                        )
                    })
                    .into_any_element()
            }
            Applet::Status => {
                let service = self.services.clone()?;
                let snapshot = service.snapshot();
                if self.layout.presentation != Presentation::Split
                    && snapshot.audio.is_none()
                    && snapshot.network.is_none()
                    && snapshot.battery.is_none()
                {
                    return None;
                }
                let network_problem = snapshot
                    .network
                    .is_some_and(|n| n != "Internet connected" && n != "Connected");
                let muted = snapshot.audio.is_some_and(|a| a.muted);
                let mut status = row().gap_1().items_center().child(
                    bd_gui::icon_button(
                        "system-status",
                        if muted {
                            bd_gui::Icon::SpeakerMuted
                        } else if snapshot.audio.is_some() {
                            bd_gui::Icon::Speaker
                        } else {
                            bd_gui::Icon::Network
                        },
                        "Quick settings: sound, network & power",
                        network_problem,
                    )
                    .on_click(cx.listener(move |p, e, w, cx| {
                        let origin = p.menu_origin(e, w, cx);
                        let notifications = p.notifications.clone();
                        if p.close_settings_panel() {
                            return;
                        }
                        p.close_other_popovers(Some(PopoverSlot::Status), cx);
                        p.status_surface.open(
                            &service,
                            notifications,
                            p.control.clone(),
                            origin,
                            cx,
                        )
                    })),
                );
                if network_problem && snapshot.audio.is_some() {
                    let network = snapshot.network.unwrap_or("Network unavailable");
                    let service = self.services.clone()?;
                    status = status.child(
                        bd_gui::icon_button("network-status", bd_gui::Icon::Network, network, true)
                            .on_click(cx.listener(move |p, e, w, cx| {
                                let origin = p.menu_origin(e, w, cx);
                                let notifications = p.notifications.clone();
                                if p.close_settings_panel() {
                                    return;
                                }
                                p.close_other_popovers(Some(PopoverSlot::Status), cx);
                                p.status_surface.open(
                                    &service,
                                    notifications,
                                    p.control.clone(),
                                    origin,
                                    cx,
                                )
                            })),
                    );
                }
                if let Some(battery) = snapshot.battery {
                    status = status.child(format!("{battery}%"));
                }
                status.into_any_element()
            }
            Applet::Tray => {
                let tray = self.tray.as_ref()?;
                if tray.snapshot().entries.is_empty() {
                    return None;
                }
                super::tray::strip(tray, cx).into_any_element()
            }
            Applet::Clock => action_button(
                "clock",
                crate::services::calendar::format_clock(
                    self.layout.clock_24h,
                    self.layout.clock_date,
                ),
                ButtonVariant::Ghost,
                ActionAvailability::Ready,
                cx.listener(|p, e, w, cx| {
                    let origin = p.menu_origin(e, w, cx);
                    p.close_other_popovers(Some(PopoverSlot::Calendar), cx);
                    p.calendar.open(origin, cx)
                }),
            )
            .into_any_element(),
            Applet::ShowDesktop => {
                let control = self.control.as_ref()?;
                let snap = control.snapshot();
                if !snap.ok {
                    return None;
                }
                let active = snap.show_desktop_active;
                div()
                    .id("show-desktop")
                    .role(bd_gui::ui::A11yRole::Button)
                    .aria_label(if active {
                        "Restore windows"
                    } else {
                        "Show desktop"
                    })
                    .tab_index(0)
                    .w(px(12.))
                    .h(px(28.))
                    .rounded_sm()
                    .border_l_1()
                    .border_color(if active {
                        color(Role::Accent)
                    } else {
                        color(Role::Border)
                    })
                    .when(active, |d| d.bg(color(Role::Focus)))
                    .cursor_pointer()
                    .hover(|d| d.bg(color(Role::Hover)))
                    .focus_visible(|d| d.border_color(color(Role::Accent)))
                    .tooltip(move |_, cx| {
                        let label = if active {
                            "Restore windows"
                        } else {
                            "Show desktop"
                        };
                        cx.new(|_| super::hint::Hint::new(label)).into()
                    })
                    .on_click(cx.listener(|panel, _, _, cx| {
                        panel.close_other_popovers(None, cx);
                        if let Some(control) = &panel.control
                            && !control.send(crate::shell_control::Action::ShowDesktop)
                        {
                            eprintln!("Control busy");
                        }
                        cx.notify();
                    }))
                    .into_any_element()
            }
            _ => return None,
        })
    }
}
impl bd_gui::ui::Render for Panel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.layout.presentation == Presentation::Split && self.is_top(window) {
            return self.render_split_top(window, cx).into_any_element();
        }
        if self.auto_hidden && self.layout.auto_hide {
            window.set_input_region(None);
            return div()
                .id("panel-auto-hide-sensor")
                .size_full()
                .bg(color(Role::Border).opacity(0.3))
                .on_hover(cx.listener(|panel, hovered: &bool, _, cx| {
                    panel.pointer_over_panel = *hovered;
                    if *hovered && !panel.replacing {
                        panel.last_pointer_seen = Instant::now();
                        panel.auto_hidden = false;
                        let _ = panel.apply_layout(panel.layout.clone(), cx);
                    }
                }))
                .into_any_element();
        }
        if self.layout.presentation == Presentation::Split {
            return self.render_split_dock(window, cx).into_any_element();
        }
        window.set_input_region(None);
        let rounded_glass = self.layout.uses_rounded_glass();
        if self.layout.presentation == Presentation::Islands {
            struct IslandGroup {
                id: u8,
                has_tasks: bool,
                items: Vec<(usize, Applet, bd_gui::ui::AnyElement)>,
            }
            let mut groups: Vec<IslandGroup> = Vec::new();
            for (index, applet) in self.layout.applets.iter().copied().enumerate() {
                if let Some(content) = self.render_applet(applet, cx) {
                    let group_id = island_group(applet);
                    let is_tasks = applet == Applet::Tasks;
                    if let Some(last) = groups.last_mut()
                        && last.id == group_id
                    {
                        last.has_tasks |= is_tasks;
                        last.items.push((index, applet, content));
                    } else {
                        groups.push(IslandGroup {
                            id: group_id,
                            has_tasks: is_tasks,
                            items: vec![(index, applet, content)],
                        });
                    }
                }
            }
            let mut islands = row()
                .flex_1()
                .min_w(px(0.))
                .h_full()
                .items_center()
                .justify_between()
                .gap_3();
            for (group_index, group) in groups.into_iter().enumerate() {
                let mut capsule = div()
                    .id(("panel-island", group_index))
                    .h(px(44.))
                    .px_3()
                    .rounded_full()
                    .bg(color(Role::Panel).opacity(0.84))
                    .border_1()
                    .border_color(color(Role::Border).opacity(0.75))
                    .flex()
                    .items_center()
                    .gap_2()
                    .when(group.has_tasks, |d| {
                        d.flex_initial().max_w(px(720.)).overflow_hidden()
                    })
                    .when(!group.has_tasks, |d| d.flex_none());
                for (index, applet, content) in group.items {
                    capsule = capsule.child(
                        div()
                            .id(("panel-applet", index))
                            .when(applet == Applet::Tasks, |d| {
                                d.flex_initial().overflow_hidden()
                            })
                            .when(applet != Applet::Tasks, |d| d.flex_none())
                            .child(content),
                    );
                }
                islands = islands.child(capsule);
            }
            return keyboard_group(row())
                .id("panel-root")
                .on_mouse_exit(super::hint::clear_on_exit)
                .size_full()
                .items_center()
                .text_color(color(Role::Body))
                .on_hover(cx.listener(|panel, hovered: &bool, _, _| {
                    panel.pointer_over_panel = *hovered;
                    if *hovered {
                        panel.last_pointer_seen = Instant::now();
                    }
                }))
                .child(islands)
                .into_any_element();
        }
        let mut applets = row().flex_1().min_w(px(0.)).gap_2();
        for (index, applet) in self.layout.applets.iter().copied().enumerate() {
            if let Some(content) = self.render_applet(applet, cx) {
                applets = applets.child(
                    div()
                        .id(("panel-applet", index))
                        .when(applet == Applet::Tasks, |d| {
                            d.flex_1().min_w(px(80.)).overflow_hidden()
                        })
                        .when(applet != Applet::Tasks, |d| d.flex_none())
                        .child(content),
                );
            }
        }
        let dock = self.layout.presentation == Presentation::Dock;
        keyboard_group(row())
            .id("panel-root")
            .on_mouse_exit(super::hint::clear_on_exit)
            .size_full()
            .px_3()
            .when(dock, |d| {
                d.when(rounded_glass, |d| d.rounded_full())
                    .when(!rounded_glass, |d| d.rounded(px(16.)))
                    .bg(color(Role::Panel).opacity(0.86))
                    .border_1()
                    .border_color(color(Role::Border).opacity(0.75))
            })
            .when(!dock && rounded_glass, |d| {
                d.bg(color(Role::Panel).opacity(0.88))
                    .border_t_1()
                    .border_color(color(Role::Border).opacity(0.65))
            })
            .when(!dock && !rounded_glass, |d| d.bg(color(Role::Panel)))
            .text_color(color(Role::Body))
            .on_hover(cx.listener(|panel, hovered: &bool, _, _| {
                panel.pointer_over_panel = *hovered;
                if *hovered {
                    panel.last_pointer_seen = Instant::now();
                }
            }))
            .child(
                div()
                    .id("panel-scroll")
                    .flex_1()
                    .min_w(px(0.))
                    .overflow_x_scroll()
                    .child(applets),
            )
            .into_any_element()
    }
}

fn island_group(applet: Applet) -> u8 {
    match applet {
        Applet::Applications => 0,
        Applet::Pins | Applet::Tasks | Applet::Overview => 1,
        Applet::Media => 2,
        Applet::Notifications
        | Applet::Status
        | Applet::Tray
        | Applet::Theme
        | Applet::Clock
        | Applet::ShowDesktop
        | Applet::Quit => 3,
    }
}

/// How far a visible panel reaches in from its edge, including a floating gap.
fn panel_depth(layout: &Layout, bottom: bool) -> f32 {
    if layout.presentation == Presentation::Split && !bottom {
        split::TOP_GAP + split::TOP_HEIGHT
    } else if layout.presentation.is_floating() {
        54.
    } else {
        44.
    }
}

fn panel_exclusive_zone(layout: &Layout, reserve: bool) -> f32 {
    if !reserve {
        return 0.;
    }
    panel_depth(layout, true)
}

fn panel_options(
    layout: &Layout,
    reserve: bool,
    hidden: bool,
    cx: &App,
) -> Option<bd_gui::ui::WindowOptions> {
    let floating = layout.presentation.is_floating();
    let thickness = if hidden {
        3.
    } else if floating {
        46.
    } else {
        44.
    };
    let effective_reserve = reserve && !layout.auto_hide && !hidden;
    let mut options = DesktopSurface::new(
        if layout.presentation == Presentation::Split {
            "org.babydragon.split-dock"
        } else {
            "org.babydragon.panel"
        },
        DesktopRole::Panel {
            edge: if layout.presentation == Presentation::Split || layout.edge.bottom() {
                Edge::Bottom
            } else {
                Edge::Top
            },
            thickness,
            reserve_space: effective_reserve,
        },
    )
    .ok()?
    .options(None)
    .ok()?;
    if hidden || floating || layout.uses_rounded_glass() {
        options.window_background = WindowBackgroundAppearance::Transparent;
    }
    if !hidden
        && floating
        && let bd_gui::ui::WindowKind::LayerShell(layer) = &mut options.kind
    {
        if effective_reserve {
            layer.exclusive_zone = Some(px(panel_exclusive_zone(layout, true)));
        }
        let side = if matches!(
            layout.presentation,
            Presentation::Islands | Presentation::Split
        ) {
            12.
        } else {
            0.
        };
        layer.margin = Some(
            if layout.presentation == Presentation::Split || layout.edge.bottom() {
                (px(0.), px(side), px(8.), px(side))
            } else {
                (px(8.), px(side), px(0.), px(side))
            },
        );
    }
    if layout.presentation == Presentation::Dock && !hidden {
        let width = cx
            .primary_display()
            .map(|d| f32::from(d.bounds().size.width))
            .unwrap_or(800.);
        let width = (width - 24.).clamp(300., 920.);
        options.window_bounds = Some(bd_gui::ui::WindowBounds::Windowed(bd_gui::ui::Bounds {
            origin: bd_gui::ui::point(px(0.), px(0.)),
            size: bd_gui::ui::size(px(width), px(thickness)),
        }));
        if let bd_gui::ui::WindowKind::LayerShell(layer) = &mut options.kind {
            layer.anchor = if layout.edge.bottom() {
                bd_gui::ui::layer_shell::Anchor::BOTTOM
            } else {
                bd_gui::ui::layer_shell::Anchor::TOP
            };
        }
    }
    Some(options)
}
/// Ordinary preview window over synthetic applications. It cannot launch processes.
pub fn open_preview(cx: &mut App) {
    let catalog = Catalog {
        applications: ["Synweft", "Weft", "Spool", "MP3 Diags"]
            .into_iter()
            .map(|name| Application {
                id: name.into(),
                name: name.into(),
                comment: "Synthetic preview".into(),
                generic_name: String::new(),
                keywords: String::new(),
                categories: String::new(),
                source: Default::default(),
                icon: None,
                launch: Ok(LaunchSpec {
                    program: name.to_lowercase(),
                    args: Vec::new(),
                    cwd: None,
                }),
            })
            .collect(),
        skipped: 0,
    };
    let opening = cx.open_window(
        AppWindowSpec::standard("org.babydragon.desktop.preview")
            .unwrap()
            .options(cx, None),
        move |window, cx| {
            window.set_window_title("Baby Dragon desktop preview");
            cx.new(|cx| LauncherView::new(catalog, false, window, cx))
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

/// Explicit request for an actual panel on the currently selected Wayland output.
/// Reserves space only when the caller explicitly asks.
pub fn open_panel(cx: &mut App, reserve: bool) {
    open_panel_with_tasks(cx, reserve, false);
}

/// Open the panel with an optional explicitly nested read-only window list.
pub fn open_panel_with_tasks(cx: &mut App, reserve: bool, live_tasks: bool) {
    open_panel_with_options(cx, reserve, live_tasks, false, None);
}

/// Open panel with an explicitly configured launcher confirmation mode.
pub fn open_panel_with_options(
    cx: &mut App,
    reserve: bool,
    live_tasks: bool,
    single_enter: bool,
    terminal: Option<crate::catalog::TerminalCommand>,
) {
    open_panel_with_services(
        cx,
        PanelOptions {
            reserve,
            reserve_override: Some(reserve),
            live_tasks,
            single_enter,
            terminal,
            ..Default::default()
        },
    )
}

/// Explicit desktop shell configuration. Effects stay disabled unless opted in.
#[derive(Default)]
pub struct PanelOptions {
    /// Explicit per-launch Split presentation without a saved layout write.
    pub split: bool,
    /// Reserve the edge from maximized windows.
    pub reserve: bool,
    /// Read cooperating nested window metadata.
    pub live_tasks: bool,
    /// Direct Enter instead of separate launch confirmation.
    pub single_enter: bool,
    /// Literal configured terminal wrapper.
    pub terminal: Option<crate::catalog::TerminalCommand>,
    /// Anchor the startbar at the bottom instead of the top.
    pub bottom: bool,
    /// Deliberate edge override for this session only.
    pub edge_override: Option<bool>,
    /// Deliberate reservation override for this session only.
    pub reserve_override: Option<bool>,
    /// Private-session notification daemon.
    pub notifications: bool,
    /// Read-only host audio, network and power status.
    pub system_status: bool,
    /// Allow explicit changes to the shared default audio sink.
    pub audio_controls: bool,
    /// Read and explicitly control bd-player on the isolated session bus.
    pub media_controls: bool,
    /// Private-session StatusNotifierWatcher and tray.
    pub tray: bool,
}
/// Open a cooperating panel with explicit service options.
pub fn open_panel_with_services(cx: &mut App, config: PanelOptions) {
    let PanelOptions {
        split,
        reserve,
        live_tasks,
        single_enter,
        terminal,
        bottom,
        edge_override,
        reserve_override,
        notifications,
        system_status,
        audio_controls,
        media_controls,
        tray,
    } = config;
    let catalog = Rc::new(crate::catalog::discover_with_terminal(
        &xdg_roots(),
        terminal.as_ref(),
    ));
    let defaults = Layout::defaults(bottom, reserve);
    let layout_store = crate::live_tasks::nested_display_selected()
        .then(Store::user)
        .flatten();
    let loaded = layout_store
        .as_ref()
        .map(|store| store.load(defaults.clone()));
    let (mut layout, layout_review) = loaded
        .map_or((defaults.clone(), Review::Unreadable), |loaded| {
            (loaded.layout, loaded.review)
        });
    if split {
        layout.select_presentation(Presentation::Split);
    }
    if let Some(bottom) = edge_override {
        layout.edge = if bottom {
            Placement::Bottom
        } else {
            Placement::Top
        };
    }
    if let Some(reserve) = reserve_override {
        layout.reserve = reserve;
    }
    let bottom = layout.presentation == Presentation::Split || layout.edge.bottom();
    let options = panel_options(&layout, layout.reserve, false, cx).unwrap();
    let opening = cx.open_window(options, move |window, cx| {
        let panel_window = window.window_handle().downcast::<Panel>();
        cx.new(|cx| {
            let tasks = if live_tasks {
                match crate::live_tasks::LiveTasks::connect() {
                    Ok(tasks) => Some(tasks),
                    Err(error) => {
                        eprintln!("Open apps unavailable: {error}");
                        None
                    }
                }
            } else {
                None
            };
            let notifications = if notifications {
                crate::notifications::Handle::start().ok()
            } else {
                None
            };
            let services = if system_status {
                crate::services::status::Handle::start(audio_controls)
            } else {
                None
            };
            let tray = if tray {
                crate::services::tray::Handle::start()
            } else {
                None
            };
            let media = if media_controls {
                crate::services::media::Handle::start()
            } else {
                None
            };
            let volume_osd =
                services.is_some() && crate::notifications::PrivateBus::environment().is_ok();
            let control = crate::shell_control::ShellControl::with_services(
                media.clone(),
                volume_osd,
                live_tasks,
                true,
            );
            let poll_control = control.is_some();
            let poll_services =
                notifications.is_some() || services.is_some() || tray.is_some() || media.is_some();
            cx.spawn(async move |weak, cx| {
                loop {
                    cx.background_executor()
                        .timer(if live_tasks || poll_services || poll_control {
                            Duration::from_millis(250)
                        } else {
                            Duration::from_secs(15)
                        })
                        .await;
                    if weak
                        .update(cx, |panel: &mut Panel, cx| {
                            if let Some(service) = panel.notifications.clone() {
                                panel.notification_surfaces.refresh(&service, cx);
                            }
                            panel.status_surface.refresh(cx);
                            let snapshot = panel.control.as_ref().map(|control| control.snapshot());
                            let volume_key = panel
                                .control
                                .as_ref()
                                .and_then(|control| control.take_volume_event());
                            let task_snapshot = panel
                                .tasks
                                .as_ref()
                                .map(|t| t.snapshot())
                                .unwrap_or_default();
                            if let Some(book) = &mut panel.activity_book {
                                book.observe(&task_snapshot, snapshot.as_ref(), &panel.catalog);
                            }
                            let tasks = task_snapshot;
                            panel.overview.refresh(snapshot.as_ref(), &tasks, cx);
                            if panel.control.as_ref().is_some_and(
                                crate::shell_control::ShellControl::take_overview_event,
                            ) {
                                panel.toggle_overview(None, cx);
                            }
                            if let Some(s) = panel
                                .control
                                .as_ref()
                                .filter(|control| control.take_launcher_event())
                                .map(|control| control.snapshot())
                                .filter(|s| s.ok && s.output_width > 0 && s.output_height > 0)
                            {
                                let bottom = panel.layout.presentation == Presentation::Split
                                    || panel.layout.edge.bottom();
                                let origin = Origin::centered(
                                    bottom,
                                    panel.effective_reserve(),
                                    panel_depth(&panel.layout, bottom),
                                    s.output_width,
                                    s.output_height,
                                );
                                panel.toggle_launcher(origin, cx);
                            }
                            panel.osd.refresh(
                                snapshot.as_ref(),
                                volume_key,
                                panel.services.as_ref(),
                                cx,
                            );
                            panel.tray_surface.refresh(cx);
                            panel.activity_surface.refresh(cx);
                            panel.refresh_layout(cx);
                            panel.update_auto_hide(snapshot.as_ref(), cx);
                            panel.refresh_pin_icons();
                            cx.notify();
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
            let activity_book = if tasks.is_some() && control.is_some() {
                crate::activity_book::Recorder::start(system_status)
            } else {
                None
            };
            let mut panel = Panel {
                catalog,
                activity_book,
                surface_layout: (
                    layout.edge,
                    layout.presentation,
                    false,
                    layout.uses_rounded_glass(),
                ),
                layout,
                defaults,
                layout_store,
                layout_review,
                panel_window,
                top_window: None,
                top_id: None,
                top_opening: false,
                info_hover: false,
                info_width: bd_gui::motion::MotionValue::new(148., Instant::now()),
                info_bell: bd_gui::motion::MotionValue::new(0., Instant::now()),
                media_width: bd_gui::motion::MotionValue::new(0., Instant::now()),
                dock_motion: Default::default(),
                last_mini: None,
                replacing: false,
                auto_hidden: false,
                pointer_over_panel: false,
                last_pointer_seen: Instant::now(),
                running_order: Vec::new(),
                pin_theme: String::new(),
                pin_ids: Vec::new(),
                pin_checked: None,
                icon_resolver: None,
                app_icons: Default::default(),
                launcher: None,
                opening: false,
                launcher_toggle_pending: false,
                settings_launch: Default::default(),
                tasks,
                single_enter,
                notifications,
                notification_surfaces: Default::default(),
                calendar: Default::default(),
                services,
                media,
                status_surface: Default::default(),
                tray,
                tray_surface: Default::default(),
                task_menu: Default::default(),
                activity_surface: Default::default(),
                osd: super::osd::Surface::new(bottom),
                overview: Default::default(),
                control,
            };
            panel.refresh_pin_icons();
            panel
        })
    });
    cx.spawn(async move |cx| match opening.await {
        Ok(handle) => {
            let _ = handle.update(cx, |panel, _, cx| panel.sync_top(cx));
        }
        Err(e) => {
            eprintln!("Panel unavailable: {e}");
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
}

/// Open the real installed-application launcher in an ordinary window.
pub fn open_launcher_window(cx: &mut App) {
    open_launcher_with_mode(cx, false, None);
}

/// Open the installed launcher with configured confirmation behavior.
pub fn open_launcher_with_mode(
    cx: &mut App,
    single_enter: bool,
    terminal: Option<crate::catalog::TerminalCommand>,
) {
    let catalog = crate::catalog::discover_with_terminal(&xdg_roots(), terminal.as_ref());
    let mut options = AppWindowSpec::standard("org.babydragon.launcher.window")
        .unwrap()
        .options(cx, None);
    options.window_bounds = Some(bd_gui::ui::WindowBounds::Windowed(
        bd_gui::ui::Bounds::centered(None, bd_gui::ui::size(px(540.), px(460.)), cx),
    ));
    let opening = cx.open_window(options, move |window, cx| {
        window.set_window_title("Baby Dragon applications");
        cx.new(|cx| {
            LauncherView::new_with_mode(catalog, true, single_enter, window, cx)
                .with_compact_palette(false)
        })
    });
    cx.spawn(async move |cx| match opening.await {
        Ok(_) => cx.update(|cx| cx.activate(true)),
        Err(e) => {
            eprintln!("{e}");
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
}
