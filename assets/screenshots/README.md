# Actual nested development captures

These are real 1280 × 800 screencopy frames of `bd-compositor` and
`bd-desktop` running on a disposable virtual KWin display, not screenshots of
an installed host session and not mockups. The capture environment used a fresh
user, mount, network and PID namespace, private tmpfs `/tmp`, `HOME`, XDG, and
D-Bus (`./scripts/daily-driver-smoke`). The shell used a private copy of the
approved Vesper Dusk 16:9 wallpaper and the Baby Dragon app artwork.

- `desktop.png`: real nested desktop with Vesper Dusk wallpaper, bottom
  taskbar (Apps, unified pinned apps with icons, workspace slots, notification
  bell, formatted short date and 24-hour clock, Show Desktop strip) and the
  categorized start menu.
- `task-menu.png`: real right-click taskbar context menu over an active unified
  pinned/running application entry, showing compositor window metadata,
  focus/close, workspace move targets, new window review, unpin, and reorder.
- `calendar.png`: real calendar popover with month/year navigation, today and
  selectable date highlight, and relative date summary.
- `notifications.png`: real Notification Center with per-app notification
  grouping, group/all dismissal, unread clearing, and Do Not Disturb toggle.
- `panel-layout.png`: real Settings → Taskbar editor showing placement, style,
  reserved edge, auto-hide, 12/24-hour clock, date format, workspaces, and
  reorderable items including Show Desktop.
- `workspace-overview.png`: real Vesper Edit and Foot windows in a tiled
  workspace, actual Files and Notes windows on adjacent workspaces, with an
  empty fourth workspace selected over the wallpaper.

All app content and settings were synthetic fixtures. Images were captured
directly through the existing private `appearance-capture` Wayland example and
saved as lossless RGB PNGs with metadata removed. No cropping, redrawing, UI
retouching or scaling was performed. The native hardware path was not used.
