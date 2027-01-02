# Development

## 0.6.0 · Unreleased

- Network, sound, battery, power and drives come from bd-system and follow changes as they happen. Missing services, refusals and unconfirmed results are said in words.
- Quick settings shows connected removable drives, with mount, eject and turn off.
- Log out is offered wherever the session can end, including nested desktops. Lock, restart and shut down stay native only.
- `file_associations` finds and sets default apps. bd-settings had this code; it moved here so that any app can use it.
- App discovery, launching and file associations build without the interface: use `default-features = false`. The `shell` feature, on by default, adds the rest.
- `notifications::validate_environment` returns a `String` error. The check of the private bus moved to bd-session.

## 0.5.1 · Unreleased

- Use bd-collaboration 0.6 and bd-context 0.7. Behavior is unchanged.

## 0.5.0

- Shared native windows, panel, wallpaper, and fuzzy launcher.
- Synthetic attention preview: stable profile, scoped context, revolving activity windows, atomic compaction and shared controls.

- Nested read-only task feed, local SVG/PNG theme icons, configured terminal entries and keyboard selection/approval.

- Optional authenticated nested task controls and workspace pills. Virtual KWin real GPUI smoke passed.

- Live reviewed wallpaper with blurred aspect-preserving fill and fallback; passive workspace and read-only hardware volume OSD.
