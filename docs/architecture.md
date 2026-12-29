# Desktop shell boundary

bd-gui supplies visual components and window/layer requests; bd-desktop owns the shell's presentation and explicit actions. bd-compositor owns actual output, surface ordering, input dispatch, and window management. Neither the shell's UI nor its catalog parser changes system settings.

- `catalog`: bounded read-only Desktop Entry discovery, stable IDs and literal argument plans.
- `state`: structured weighted field search over bounded Desktop Entry metadata, selected application preview, single-use explicit Launch.
- `views`: ordinary synthetic preview, installed app browser, Wayland panel and passive wallpaper. Only the host effect handler calls process spawn.
- Future independent service adapters: task/window list, notifications, system tray, power/network/audio, settings and session management; add protocols and evidence incrementally.

The first launcher reads common Desktop Entry fields. No implicit shell, file URL, network request, launch on search, session installation or root access. Layout and launch data are intentionally separate. The active shell session and compositor remain under the user's control.

## Attention contract

A stable profile is separate from activity history. Cooperating services provide scoped semantic events. A future host derives activity from actual app focus and authorizes relevant cross-activity merges; no inferred focus grants effect permissions. The preview uses synthetic events, actual ContextEngine windows/merges, and bd-context's scope and ranked compaction. Never save a compacted representation over source history. A central view and its compact peripheral counterpart share service state. Immersive mode hides periphery only.

`live_tasks` is an optional bounded foreign-toplevel reader with a cancelable private socket thread, committed snapshots and no control requests. `catalog/icons` builds a bounded local icon search path once; `catalog/terminal` wraps only configured terminal entries using literal argv. Launcher navigation changes selection but cannot execute; explicit Enter/Launch consumes its frozen preview.

`shell_control` joins stable foreign-toplevel IDs with compositor snapshots and sends explicit typed task/workspace actions once over the opt-in private channel. No token is printed or inherited by launched applications. Without the compositor-provided capability the task list stays read-only.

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
