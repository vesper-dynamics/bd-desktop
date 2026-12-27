# Desktop shell daily-driver roadmap

Do not alter the host Plasma session. Keep service adapters independent, explicit effects separated from read-only state, and run scripts/check after each milestone.

## Nested shell
- [x] Optional layer-shell panel, wallpaper and launcher; private headless rendering.
- [x] Read-only live task list on an explicitly selected Baby Dragon nested display; private Wayland protocol snapshot tests.
- [ ] Authorized task/window and workspace control protocol with focus, minimize and workspace pills; real nested graphical tests.
- [x] Local PNG/SVG icon theme lookup (configured theme, inheritance, hicolor/pixmaps fallback).
- [x] Literal configured terminal wrapper for Terminal=true entries.
- [x] Keyboard-first launcher with Up/Down, Enter preview and approval, Escape, opt-in single Enter.
- [ ] Real graphical keyboard, icon, layer-shell and app launch verification.

## Services
- [ ] D-Bus notifications daemon scoped to Baby Dragon session, layer-shell toasts with dismiss/actions and history.
- [ ] Clock with date/calendar popover.
- [ ] Audio volume and mute via PipeWire/WirePlumber.
- [ ] NetworkManager status adapter.
- [ ] logind/UPower power/session menu, with explicit user actions and no automatic lock, sleep, reboot, shutdown, or logout.
- [ ] StatusNotifierWatcher and tray for background apps.

## Attention and session
- [x] Model-free synthetic attention preview built on bd-collaboration and bd-context.
- [ ] Real authorized semantic application/focus events and relevant context merges. Keep stable profile separate and no duplicate storage.
- [ ] Shared functional peripheral views for cooperating app state and immersive restoration.
- [ ] Explicit separate hardware session integration with bd-compositor, tested recovery and optional login manager entry alongside Plasma. Never install or make default automatically.
