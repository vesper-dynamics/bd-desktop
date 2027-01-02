# Desktop shell boundary

bd-gui supplies visual components and window/layer requests; bd-desktop owns the shell's presentation and explicit actions. bd-compositor owns actual output, surface ordering, input dispatch, and window management. Neither the shell's UI nor its catalog parser changes system settings.

- `catalog`: bounded read-only Desktop Entry discovery, stable IDs and literal argument plans.
- `state`: structured weighted field search over bounded Desktop Entry metadata, selected application preview, single-use explicit Launch.
- `views`: ordinary synthetic preview, installed app browser, Wayland panel and passive wallpaper. Only the host effect handler calls process spawn.
- `file_associations` and `default_terminal`: which app opens a file type, a link or a terminal command.
- `services`: the state the shell shows. `status` follows network, sound, power and drives through bd-system on one worker; `session` sends requests to the compositor and to bd-system. Neither talks to a service itself.

`catalog`, `state`, `file_associations` and `default_terminal` build without the `shell` feature, and so without a display or service library. Any app may use them that way.

The first launcher reads common Desktop Entry fields. No implicit shell, file URL, network request, launch on search, session installation or root access. Layout and launch data are intentionally separate. The active shell session and compositor remain under the user's control.

## Attention contract

A stable profile is separate from activity history. Cooperating services provide scoped semantic events. A future host derives activity from actual app focus and authorizes relevant cross-activity merges; no inferred focus grants effect permissions. The preview uses synthetic events, actual ContextEngine windows/merges, and bd-context's scope and ranked compaction. Never save a compacted representation over source history. A central view and its compact peripheral counterpart share service state. Immersive mode hides periphery only.

`live_tasks` is an optional bounded foreign-toplevel reader with a cancelable private socket thread, committed snapshots and no control requests. `catalog/icons` builds a bounded local icon search path once; `catalog/terminal` wraps only configured terminal entries using literal argv. Launcher navigation changes selection but cannot execute; explicit Enter/Launch consumes its frozen preview.

`shell_control` joins stable foreign-toplevel IDs with compositor snapshots and sends explicit typed task/workspace actions (`activate`, `minimize`, `close`, `move_window`, `set_tiling`, `workspace`, `show_desktop`) once over the opt-in private channel. No token is printed or inherited by launched applications. Without the compositor-provided capability the task list stays read-only.

## Daily-driver taskbar and shell surfaces

- `taskbar`: pure unified identity and grouping model merging `panel_layout::Layout::pins`, catalog Desktop Entry metadata, live `ext_foreign_toplevel_list_v1` handles, and compositor `ControlSnapshot` states into shared `TaskEntry` slots without side effects.
- `views/task_menu`: metadata-only hover tooltips (`TaskTooltip`) and anchored right-click context menu / grouped window picker (`TaskMenu`) routing focus, minimize, close, workspace moves, pin/unpin, and reorder actions cleanly.
- Auto-hide: optional `Layout::auto_hide` releases the 44 px exclusive zone, collapses the layer-shell panel to a 3 px screen-edge sensor when inactive or when `ControlSnapshot::fullscreen_active` is true, and reveals on compositor-reported `pointer_on_panel` edge hover or any open popover.
- Start menu (`state` + `views/launcher`): pure category classification (`Pinned`, `System`, `Development`, `Graphics`, `Media`, `Network`, `Office`, `Utilities`), field-aware `bd-search` ranking, and Home/End/PageUp/PageDown/arrow keyboard navigation without implicit execution.
- Growing Settings: `settings_panel` is the whole contract. Quick settings starts `bd-settings --panel` with its own rectangle; that process draws the growing surface, so a Settings crash cannot reach the shell. Short messages over stdin/stdout hand quick settings over and back, and closing stdin ends the panel. If the panel cannot start, Settings opens as a window.
- Notifications & quick settings: session-only unread tracking, per-app grouping, group/all dismissal, Do Not Disturb toast suppression, and cohesive quick settings exposing only actions backed by real opt-in services.

## Requests to the system

bd-system decides whether an action worked; the shell decides when to ask and how to say it. A request is first made with `Authorization::Silent`. If the service wants a password, the popover closes, so that the prompt is not covered, and the same request is made again with `Authorization::Interactive`. Restart and shut down ask for confirmation first. Nothing is retried by itself. A service that is missing, refuses, or accepts without a visible result each has its own sentence.

## Passive appearance and feedback

The wallpaper view polls only the shared reviewed preference and cheap file
identity on a background worker. Actual bounded PNG/JPEG/WebP decoding verifies
recorded dimensions and retains a sharp aspect-fit texture plus a small blurred
cover behind it. Invalid settings, revoked content or missing files remove
the image, returning to the palette fallback. The shell never persists the
preference; bd-settings owns review and Apply.

The OSD tracker reacts to a verified workspace transition, not an initial
snapshot or local button prediction. Coalesced authenticated volume events queue
a read-only audio sample request, correlated by serial with a bounded deadline.
The shared system-status worker samples actual audio status; no hardware-event
path enqueues an AudioAction. The OSD is a non-reserving overlay with no pointer
or keyboard input, a finite lifetime and no effect actions. The shell does
not operate a keyring or own credentials; see [production gates](session-security.md).

## Split presentation

The saved `split` preset owns one service-backed Panel entity and two Wayland layer surfaces: top information/Spaces/system controls, bottom app dock/independent media mini. Both retain existing service workers and the explicit layout-save contract. Actual capsule bounds define pointer input regions; optional reserved zones operate independently of the wallpaper. The top-centre information island keeps the clock and shows a bell while something is unread; the newest notification appears briefly as a card below it. Other layouts show the same card in a corner. The mini validates MPRIS owner, current track and playback before allowing transport. It never plays audio itself.

The click-launched compact palette temporarily takes the compositor's exclusive overlay keyboard focus so typing works immediately, while ordinary status and toast surfaces remain on-demand/passive. Escape or the explicit close control releases it; the compositor restores the previous workspace focus. This is a scoped exception for an explicitly invoked command surface, not a permanent keyboard grab. Search currently ranks installed applications and their metadata; new providers must be bounded and respect the existing effect contract.

`bd-gui::motion` provides a shared interruptible scalar; Split requests display frames only while morphing. `bd_gui::presence` opens and closes the temporary surfaces. On a click elsewhere the compositor takes the keyboard from them, and closes only those that have not left within half a second. No host session installation, new compositor dependency, or disposable-space isolation is implemented here.
