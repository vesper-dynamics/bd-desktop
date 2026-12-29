# Desktop shell daily-driver roadmap

Do not alter the host Plasma session. Keep service adapters independent, explicit effects separated from read-only state, and run scripts/check after each milestone.

## Nested shell
- [x] Optional layer-shell panel, wallpaper and launcher; private headless rendering.
- [x] Explicit reviewed local wallpaper preferences, live replacement, bounded image decode and changed-file fallback.
- [x] Passive workspace and read-only routed volume OSD lifecycle, with private graphical fixture.
- [x] Read-only live task list on an explicitly selected Baby Dragon nested display; private Wayland protocol snapshot tests.
- [x] Private opted-in shell control protocol with focus/minimize/restore and workspace pills; virtual KWin real GPUI panel and window integration smoke passed.
- [ ] Manual real pointer/keyboard task button and workspace pill smoke.
- [x] Local PNG/SVG icon theme lookup (configured theme, inheritance, hicolor/pixmaps fallback).
- [x] Literal configured terminal wrapper for Terminal=true entries.
- [x] Keyboard-first launcher with Up/Down, Enter preview and approval, Escape, opt-in single Enter.
- [ ] Real keyboard, icon and app launch verification (the nested wallpaper and launcher were opened on the development workstation).

- [x] Top/bottom startbar placement and one-command private nested session launcher.

## Services
- [x] Private-session D-Bus notifications, passive layer-shell toast, explicit dismiss/actions and bounded in-memory history; virtual top/bottom smoke passed.
- [x] Local 24-hour clock and navigable calendar overlay, synthetic headless rendering.
- [x] Read-only WirePlumber status and opt-in shared default-sink volume/mute; fake backend tests reject stale writes.
- [x] Read-only NetworkManager/UPower adapters, private fake-bus tests.
- [ ] logind power/session effects only after a genuine hardware session; read-only UPower menu implemented. No host power/session effects.
- [x] Private StatusNotifierWatcher, title/icon-name tray and explicit Activate; private bus lifecycle test. Native DBusMenu, pixmap-only icons and actual app compatibility remain.

## Attention and session
- [x] Model-free synthetic attention preview built on bd-collaboration and bd-context.
- [ ] Real authorized semantic application/focus events and relevant context merges. Keep stable profile separate and no duplicate storage.
- [ ] Shared functional peripheral views for cooperating app state and immersive restoration.
- [ ] Explicit separate hardware session integration with bd-compositor, tested recovery and optional login manager entry alongside Plasma. Never install or make default automatically.

- [ ] A real authenticated login and optional encrypted keyring integration only after the [production security gates](docs/session-security.md), including isolated VM validation.
