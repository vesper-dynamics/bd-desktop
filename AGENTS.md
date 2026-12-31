# Working on bd-desktop

The shell: panels, dock, launcher, quick settings, notifications and wallpaper.

Follow the [shared rules](../baby-dragon/AGENTS.md). [HANDOFF.md](HANDOFF.md) says what is true now.

**Start in** [src/views/panel.rs](src/views/panel.rs); [ownership](docs/architecture.md).

**Rules here**

- Keep catalog parsing and launcher state pure. Process effects follow explicit user actions.
- Do not change system settings, autostart or login sessions.
- Animate content and geometry together; never swap a full-size control into a slot before space exists.

**Focused check** `./scripts/daily-driver-smoke --split`
