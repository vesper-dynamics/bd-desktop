# bd-desktop · handoff

Updated 2027-01-02.

## True now

- Network, sound, battery, power and drives come from bd-system, by watching. An
  action asks silently first; if a password is needed, quick settings closes and
  the system's own prompt follows. A refusal stays visible as a sentence.
- App discovery, launching and file associations build without the interface
  (`--no-default-features`), and `scripts/check` proves it.
- Log out works in nested desktops and ends only those. Lock, restart and shut
  down appear in native sessions only.
- All graphical tests run in bd-testkit with stand-in services. `desktop-smoke`
  covers a whole session: start, launch, typing, switching, services, a replaced
  shell and log out.
- One panel process owns the shell. Split is the main layout: workspaces left,
  clock and notices centre, status right, dock below. Panel, dock and islands remain.
- Super+Space and the dock open the same app search. Pinned apps open with one click.
- Dock icons group windows, with hover previews and a picker showing titles, not pictures.
- Wi-Fi, sound and session icons open one quick settings popover. Sound acts at
  once; restart and shut down ask first.
- A new notification shows as a card below the clock, with sender, time and buttons.
  The bell stays while something is unread and opens history. See `scripts/notification-smoke`.
- Quick settings, calendar, notifications and app search leave the way they came,
  through `bd_gui::presence`. They hold the keyboard only until they start to leave.
- Hovering the dock shows a card above it for every app; see `scripts/dock-preview-smoke`.
- `bd-desktop --run-terminal [COMMAND]` opens the preferred terminal
  (`src/default_terminal.rs`). Ctrl+Alt+T and apps needing a terminal use it.
- The gear opens Settings beneath itself. The network row, sound arrow and "All
  settings" grow quick settings into Settings. Back or Escape shrinks it; the
  detach button or a header drag makes it a window. See "Growing Settings" in
  [architecture](docs/architecture.md).
- Focused tests are in `scripts/*-smoke`; `daily-driver-smoke --split` covers the most.

## Broken or untested

- The tray, media, task menu and workspace overview popovers still vanish at once.
- Notifications from services outside the session's own bus do not arrive. Browser
  notifications are untested; Firefox would not start in the test session.
- "New window…" in a dock menu still asks for confirmation.
- With no status services running, the gear opens Settings as an ordinary window.
- Growing and detaching with file pickers or password prompts has no graphical test.
- Lock, restart, shut down and every action on real services are tested with fakes only.
- One monitor only. No window thumbnails, brightness or Bluetooth controls.
- Search finds apps only: no files, sums or commands.

## Next

- With the user present, try each control on a real computer.
- Bluetooth in quick settings, once Settings can pair.
