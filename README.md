# bd-desktop

<img align="right" src="assets/icons/hicolor/128x128/apps/org.babydragon.launcher.window.png" width="96" height="96" alt="Baby Dragon launcher app icon">

**A native Rust desktop shell for Baby Dragon, with a keyboard-first launcher, workspace overview and configurable Wayland panel or dock.**

The shell brings together live workspace controls, pinned applications, shared appearance, a reviewed application launcher, wallpaper, and opt-in private-session notifications, tray, media and status controls.

[Baby Dragon](https://github.com/vesper-dynamics/baby-dragon) · [Try the shell](#try-it) · [Panel and dock](#configurable-panel-and-dock) · [Workspace overview](#live-workspace-overview) · [Architecture](docs/architecture.md)

**Development snapshot.** Run the cooperating shell safely inside an existing desktop; the native compositor path remains experimental. This is not a production login or authentication environment.

![Actual Baby Dragon Split desktop in Material Dark with Apps grid and Vesper Dusk wallpaper](assets/screenshots/split-apps.png)

*Actual 1280 × 800 nested Wayland capture of Split in Material Dark with staged app entries. The search input stays at the bottom. No host desktop, user files or mockup.*

![Actual Material Light Split shell and Apps grid](assets/screenshots/split-apps-light.png)

![Actual interactive media mini beside the dynamic app dock](assets/screenshots/split-media.png)

The shell shares the [Baby Dragon UX direction](https://github.com/vesper-dynamics/baby-dragon/blob/main/docs/ux-design-direction.md): familiar Material Symbols, neutral light/dark colors, calm content-first surfaces and panels anchored to the controls that opened them. Personal Vesper themes remain independent. Split, the conventional panel, dock and rounded islands are available today; true backdrop blur, live window thumbnails and per-display side placement are future work.

From sibling checkouts, launch the complete nested development session:

```sh
../baby-dragon/scripts/nested-desktop shared saved --split
```

The launcher follows shared appearance and saved panel placement, with a private Wayland window and session bus. No login-manager changes or installation. [Family project mark](assets/repo-mark.svg) · [Verification](HANDOFF.md)

## Try it

Choose **Split** in Settings → Taskbar → Style and Save to persist it, or use the temporary `--split` launch switch. Spaces are currently ordinary workspaces (hidden when there is only one). Top centre is date/calendar/notifications, top right is system controls only, and active bd-player playback opens a separate mini beside the app dock. Click Apps for the grid; type to shrink to search results above the input. Super+Space uses the same compact view via the session shortcut. Search is currently installed application metadata, not yet a universal file/command provider.

Keep sibling bd-gui, bd-theme and bd-search checkouts. Rust 1.100.1 on Linux.

```sh
# Synthetic, no execution; ordinary window in your existing desktop
cargo run --locked

# Inspect installed applications in an ordinary window; explicit Launch available
cargo run --locked -- --launcher

# Explicitly open a non-reserving Wayland layer panel (requires layer-shell)
cargo run --locked -- --panel
# Optional explicit requests, not default:
# Inside an explicitly selected Baby Dragon display:
WAYLAND_DISPLAY=bd-dragon-1 cargo run --locked -- --panel --reserve --background
```

Close the nested desktop window when finished (the experimental native session exits with Ctrl+Alt+Esc). No session files, login manager, wallpaper settings or existing compositor are changed or installed. The optional wallpaper is only a temporary Baby Dragon Wayland background surface and reads only the explicitly reviewed image selected in bd-settings.

Catalog reads the XDG application roots and applies precedence, hidden flags and common Exec field codes from the [Desktop Entry specification](https://specifications.freedesktop.org/desktop-entry/latest-single/). The launcher uses literal argv without adding a shell. Unsupported entries are disabled. Local PNG/SVG icons follow the shared appearance icon theme, with deliberate BD_ICON_THEME override and inherited theme/hicolor/pixmaps fallback. Terminal entries remain disabled unless explicitly configured. Localized labels and D-Bus application activation are not complete; the private-session StatusNotifier tray, notifications and status adapters are available only when explicitly configured.

`./scripts/check` validates synthetic discovery, argument parsing, selection/approval, strict linting and a private headless render. Private integration tests use staged applications and synthetic data, not personal files or the running desktop.

See [the boundary](docs/architecture.md) and [verification](HANDOFF.md).

## Wallpaper and on-screen feedback

The optional `--background` layer reads the shared wallpaper preference live;
it never scans for images, changes Plasma, or opens a host desktop wallpaper.
Only reviewed regular local PNG/JPEG/WebP files are loaded, checked against their
recorded identity and decoded dimensions (32 MiB encoded / 8192 pixel edge /
32 Mi pixels). Large decoded textures are downsampled; the sharp image retains
its aspect, and a dimmed blurred cover fills any margins. An unavailable, changed
or invalid file returns to the themed background. Re-select and explicitly apply
a changed image in bd-settings. The passive layer has no pointer or keyboard input.

Workspace changes reported by the authenticated private compositor control
channel display a short-lived, non-reserving passive overlay. The initial
workspace, unchanged values and failed/reconnected snapshots do not trigger it.
Hardware volume/mute events routed by the compositor's explicit media-key option,
with an explicitly enabled system-status adapter and private session bus, request a
fresh read of the current audio state. By default the overlay labels this as
read-only feedback and never writes. With the separate explicit
`--audio-controls` opt-in, a routed volume key is a deliberate action: ±5
percentage points bounded to 0–100%, or toggle mute. The worker rechecks the
default sink's numeric node ID, object serial, current volume/mute, private
bus and key deadline; ambiguous/stale identities are refused. It addresses
only the reviewed numeric node, not the moving default alias. Confirmed
feedback requires a matching post-action sample; otherwise the overlay says
"Not confirmed" and shows only an actual fresh reading (if available).
Repeated key observations may be coalesced, never replayed.

`./scripts/appearance-smoke` exercises real wallpaper and workspace layers and
synthetic routed volume feedback in a private virtual KWin/Baby Dragon session,
with a synthetic read-only audio adapter. `./scripts/appearance-smoke --audio-controls`
also exercises explicit mock mute/volume writes and refusal of an ambiguous
sink identity. No production keyring or automatic login
is configured; see [session security](docs/session-security.md).

## Attention preview

```sh
cargo run --locked -- --attention-preview
```

This synthetic window demonstrates a stable workspace profile, focus switching between coding and music, a compact working set, shared media control state, explicitly including another activity's context, and immersive mode that hides the edges without losing state. bd-collaboration owns the context windows and merges. bd-context checks scope and fits whole ranked groups to the working budget, preserving competing alternatives; the shell recomputes on events, focus changes and time ticks. It uses no model, private data, playback or process execution. Actual app focus events and cooperating application service adapters are future work.

## Nested task list and keyboard launcher

Start the nested compositor first and use the socket it prints, for example:

```sh
WAYLAND_DISPLAY=bd-dragon-1 cargo run --locked -- --panel --reserve --live-tasks
```

Live task titles are read only from that explicitly selected private nested socket, never from Plasma. Metadata updates atomically on protocol Done and disappears on Closed. The manually launched panel is read-only. When explicitly launched by bd-compositor with --shell-program, the private control capability enables task buttons and workspace pills when multiple workspaces are enabled or in use; the active window button minimizes, an inactive or minimized window button switches/restores focus.

Up/Down navigates enabled results; the compact palette launches on one deliberate Enter or click, and Escape closes it. Legacy preview retains separate review; `--single-enter` opts into direct Enter there. Holding Enter never repeatedly launches. To enable terminal entries, configure a terminal executable and any literal prefix arguments:

```sh
cargo run --locked -- --launcher --terminal-program foot
# Example for a terminal that needs an execution prefix:
cargo run --locked -- --launcher --terminal-program konsole --terminal-arg -e
```

The command preview includes the terminal, original argv and declared working directory; no shell is added. The actual desktop and terminal applications remain responsible for their own behavior. Icon lookup stays local and bounded.

For the interactive panel, build this project and run the cooperating-shell example in [bd-compositor](https://github.com/vesper-dynamics/bd-compositor#cooperating-shell-with-live-task-controls). Ordinary nested applications never inherit the shell control capability from the launcher. No control request is produced by a snapshot, search, or passive observation. The integration map's optional nested smoke test verified both a real GPUI window and mapped panel plus the compositor controls in a separate virtual KWin session.

### Configurable panel, dock, islands and Split

![Actual Settings Taskbar page, with placement, dock style, auto-hide, clock/date format, workspaces and reorderable items](assets/screenshots/panel-layout.png)

*The Settings app in a disposable nested session; changes stay in a draft until explicit Save taskbar.*

Menus open next to the control that launched them and gently slide away from
the panel; reduced motion skips the animation. The normal taskbar is quiet and
familiar: Apps, unified pinned and running apps (sharing one taskbar entry per
application, grouping multiple windows with a count badge and running
indicator), a notification bell with unread count and Do Not Disturb, compact
quick settings, active background tray apps, configurable 12/24-hour clock
with optional date, and a trailing Show Desktop edge strip. An empty tray is
hidden, and Now Playing is optional.

Hovering a grouped running entry opens a compact preview on the dock's
interior edge, showing each real window title, application icon and active
or minimized state without stealing keyboard focus. A primary click opens
the same concise window picker with keyboard focus; select a row to focus
it or its close icon to close that exact window. Confirmed closed members
disappear while other members remain selectable. Right-click instead opens
the separate context menu for minimize/restore, move to workspace 1–4,
close all, new window review, pin/unpin and reorder. The preview contains
truthful metadata, not fabricated or screen-cropped thumbnails. Drag-to-reorder
works directly on pinned entries (persisted to `panel.json`) and unpinned
running entries (preserved in-session).

The optional activity island opens its focus timer and, when an actual compatible player is available, media controls.

![Actual activity popover and focus timer](assets/screenshots/activity.png)

![Actual calendar popover with month/year navigation and selectable dates](assets/screenshots/calendar.png)

![Actual notification center with app grouping, unread clearing, and Do Not Disturb](assets/screenshots/notifications.png)

Open **Settings → Taskbar** (or `bd-settings --page taskbar`) to configure
placement, full-width taskbar, centered dock or independently grouped floating islands, reserved edge, optional
auto-hide (which releases reserved work area, collapses to a 3 px screen-edge
trigger strip when inactive or during fullscreen, and reveals on edge hover or
open popover), 12/24-hour clock, optional short/ISO date display, order of
items, and one to four workspace slots. A single workspace has no pill. The
taskbar also preserves access to an occupied or active workspace outside the
selected count; the compositor never closes or moves windows when a count
changes. The four underlying compositor slots remain available via shortcuts
and the overview. The taskbar reserves 44 logical pixels only when requested
and auto-hide is off.

The **Pinned apps** tab searches installed, launchable Desktop Entry rows.
Add up to eight distinct entries, reorder or remove them, and place the Pins
applet anywhere. A pin uses the selected icon theme if an icon is available;
a dock otherwise shows a short name. Clicking a pin opens the same exact
argv launch review as the launcher, and a separate Launch action is required.
No pin stores an executable command or automatically launches on startup.

**Save taskbar** is the explicit action that persists the draft. The running desktop observes the saved file and applies it live.
**Revert draft** discards unsaved edits, **Reset draft** stages defaults, and
closing Settings discards unapplied changes. Saving a different placement/style
replaces only the panel layer, preserving the existing shell/service state.
The persistent version-1 document is `$XDG_CONFIG_HOME/baby-dragon/panel.json`
(or `$HOME/.config/baby-dragon/panel.json`). Reads never create files; Save
uses a private regular cooperative lock, bounded validated JSON and atomic
replacement. Stale, unreadable, oversized or symlinked files are refused.
Malformed regular JSON falls back to defaults and can be replaced only by
an explicit reviewed Save. This is cooperative same-user persistence,
not an adversarial filesystem security boundary. No Plasma settings are
read or changed. No layout enables services that weren't explicitly opted in.

`--panel-default-edge top|bottom` and `--panel-default-reserve` choose startup
fallbacks; valid saved layout wins. `--panel-edge top|bottom` and `--reserve`
are explicit launch-only overrides. They do not write the file. The default
layout retains ordinary taskbar items and only service indicators with something useful to show.

The standalone local icon resolver respects a valid intentional
`BD_ICON_THEME` override, otherwise the shared appearance setting
`icon_theme`, then hicolor fallback. A changed valid selection refreshes
bounded pin, launcher and private tray icon lookup without changing the
host icon theme. Missing icons use labels/glyphs. Layouts are session-shell
preferences, separate from shared appearance bundles.

`./scripts/panel-layout-smoke` uses only disposable XDG data/settings and
a fresh virtual KWin/Baby Dragon seat. It exercises actual Settings draft editing,
workspace count and pin ordering, explicit Save, real bottom dock geometry/work-area
and exact launcher review. The optional Pillow screenshot checks inspect
synthetic icon color changes. Physical displays, multi-panel placement,
vertical edges and automatic hide are not covered.

### Live workspace overview

[Earlier workspace overview verification capture](assets/screenshots/workspace-overview.png) (previous panel presentation).

*The overview reads real compositor layout metadata. The rectangles are geometry schematics, not captured window thumbnails.*

In a cooperating Baby Dragon panel, press
**Super+Shift+W** to open/close the workspace overview. It is a non-reserving
overlay, not an application window. Escape closes it; Tab/Shift+Tab and
Enter/Space navigate and activate its accessible controls.

The four cards show compositor-reported active workspace, live window titles
and minimized/tiled/manual-placement state. The small diagrams are **window
geometry schematics, not screenshots or live thumbnails**. The active card
uses mapped buffer bounds where known; hidden cards use compositor-reported
remembered or planned positions. Missing geometry stays unknown. No window
contents are captured.

Each card's **Switch/Return** selects that workspace and closes only after
the compositor confirms the switch. **Tiling on/off** explicitly changes
only that workspace's policy; floating remains the default. Select a window's
listing, then choose **Focus** (restore/focus and switch), or **Move to 1–4**.
Move stays in the overview and refreshes its actual destination; it does
not implicitly activate the moved window. **Super+Shift+T** toggles tiling
for the current workspace. These fixed shifted shortcuts do not conflict
with the existing editable Super/Alt shortcut bindings.

All actions use stable compositor identifiers and a fresh authenticated
snapshot; busy actions are not repeated and stale/missing window or
workspace state is refused. Old cooperating compositors without additive
layout data still show the basic switch/focus cards, but do not expose
unsupported tiling or move actions.

`./scripts/overview-smoke` tests the actual overlay with three disposable
Wayland app windows and real input on a separate virtual KWin seat, using
fresh mount/network/PID namespaces, no host display or input. It verifies
geometry, non-reserving keyboard scope, real global shortcuts, Escape,
Tab/Enter, and actual UI-driven tiling, window moves, focus and switching.
The synthetic captures under the test's target directory are not user data.

Use `--theme ocean` (or any name listed by `--help`) to select the shared palette for the panel, launcher or preview without changing the host desktop.

## Daily-driver nested session

From the integration checkout, run:

```sh
../baby-dragon/scripts/nested-desktop shared saved
```

This builds and opens the nested compositor with its own D-Bus session,
wallpaper, taskbar, launcher, local 24-hour clock/calendar, notifications and
private status notifier tray. The panel can be anchored top or bottom.
The wrapper does not log out, install a session, or change Plasma.

The private bus is a separate daemon in a mode-0700 runtime subdirectory with
no automatic service activation. Nested applications inherit that bus, not the
host user bus. `--notifications` and `--tray` reject ordinary host sessions.
Test notifications with `notify-send "Baby Dragon" "Hello"` in a terminal
opened **inside the nested desktop**. The latest active toast does not reserve
work space or steal keyboard focus. The panel's Notifications button opens
session-only bounded history and action buttons. Notification actions emit
standard D-Bus signals; they never execute payload text. The tray supports
bounded authenticated same-owner SNI registration, icon-name lookup, explicit
Activate and disconnected-item removal; DBusMenu and pixmap-only icons remain
future work.

The default launcher enables read-only system status (WirePlumber default sink,
NetworkManager connectivity and UPower battery/power where available).
No status sample changes a setting. Explicitly passing the third argument
`--audio-controls` enables the nested panel's volume/mute controls; these affect
the **shared host default audio sink**, so the default is read-only. Stale
audio actions are rejected when observed state or sink identity differs.
The external `wpctl` inspection and numeric-ID write are not a transactional
PipeWire compare-and-swap; concurrent graph/ID changes in the final
check-to-write gap cannot be ruled out. An atomic native adapter is future work.
Network and power remain read-only; no sleep,
reboot, logout or lock operation is implemented here.

`../baby-dragon/scripts/notification-smoke [top|bottom]` exercises private
virtual KWin, a real D-Bus notification, actual mapped toast, replacement and
close, unchanged work area and tray host; it cannot connect to the live Plasma
display. Unit tests use a disposable bus and fake network/power/audio data.

### Shared appearance

The theme button in the startbar opens a swatch chooser. Explicitly selecting
a palette atomically saves the shared settings and updates watching GUI apps
(bd-player, bd-mp3diags, Synweft and other updated bd-desktop instances).
`nested-desktop shared bottom` follows the saved palette on startup.
An explicit palette argument or `--theme` is an initial local preview, which
does not rewrite the shared selection; future shared changes are still followed.

### Launcher search

In the managed Baby Dragon shell, the dock Apps button and Super+Space
toggle the same panel-owned palette. Split mode uses the compact,
bottom-centered presentation with immediate search focus; closing by
either entry point, Escape or outside dismissal restores the previous
application focus. The standalone launcher is still available outside
the shell, but is never started by the managed shortcut.


The launcher ranks structured Desktop Entry metadata through bd-search.
Ordinary fuzzy queries search all fields, with display names ranked above
generic type, keywords, categories, comments and desktop IDs. Quoted phrases
match contiguous text; fields can be scoped by name:

- `mp3 player` searches across metadata fields.
- `keyword:mp3 !category:Utility` keeps MP3-related apps out of Utility.
- `type:"Tag Editor"` searches the generic application type.
- `name:"Music Library"`, `comment:audio`, and `id:org.example` narrow the scope.

Unknown field names or malformed expressions produce an error and no results.
Changing a query clears any pending launch preview. No process is spawned by
search, highlighting, or navigating a result; the existing explicit launch
confirmation remains in control.

## Desktop entry and packaging

The standalone launcher has an XDG application entry. Its desktop ID matches
its existing ordinary-window application ID (`org.babydragon.launcher.window`).
It does **not** start a panel, compositor, or login session.

Build the executable, then explicitly choose a staging prefix:

```sh
cargo build --release --locked
./scripts/install-desktop /tmp/bd-desktop-package release
# Optional per-user installation when desired:
# ./scripts/install-desktop "$HOME/.local" release
```

The prefix contains `bin/bd-desktop` and
`share/applications/org.babydragon.launcher.window.desktop`. The installed
binary must be on PATH and the prefix's share directory in the desktop's XDG
data roots. No files are installed by building or running the check script.

Until the original matching Baby Dragon flame artwork is available here, the
entry uses the theme's standard `system-search` icon, not a new mascot. To
wire the approved artwork, place its PNG sizes under
`assets/icons/hicolor/<size>/apps/org.babydragon.launcher.window.png` and
set the entry's Icon to `org.babydragon.launcher.window`. The packaging helper
then stages those files with the entry.

### Now Playing

`--panel --media-controls` explicitly enables the private-session bd-player
MPRIS projection and transport strip. The integration launchers pass this
option along with compositor `--media-keys on`. The shell queries only the
existing `org.mpris.MediaPlayer2.bd_player` on its private bus, never starts
a player or bridges the host user bus. It displays actual playback title and
status and enables previous/play/pause/next only as reported by the player.
Every button or delivered compositor media key is attempted once after
checking the unique owner, playback status and track identity. A changed
track, replaced player, unavailable command or busy queue cannot replay a
stale effect. Metadata titles are display-only, not parsed as file or shell
commands. The test uses a disposable private bus and synthetic metadata.

The repository mark is a scalable interim launcher icon; staged installations retain approved raster icons at their supplied sizes when available. It is not the missing Concept B artwork. Nothing is installed into the host automatically.

### Activity
Open **Activity** from Apps, or run `bd-desktop --activity-book`. The
cooperating Baby Dragon desktop records normal local activity automatically:
first observation after system startup, desktop start, known installed
apps appearing/disappearing or receiving focus, and workspace switches.
With the existing system-status service enabled, read-only systemd queries
observe failures and recoveries of NetworkManager, Bluetooth and CUPS.
No raw journal, window title, browser URL, document contents, keystrokes,
clipboard or command line is captured. Unknown app IDs are omitted; a
window disappearing does not establish why it closed.

![Actual synthetic Activity timeline](assets/screenshots/activity-book.png)

The book groups repeated events, keeps 30 days / up to 2048 compact rows,
and identifies omitted activity. Pause recording or explicitly Clear history
from the hamburger menu. It uses `$XDG_STATE_HOME/baby-dragon/activity-book`
(default `~/.local/state/baby-dragon/activity-book`). The explicit
`bd-desktop --activity-context` command emits a bounded structured local
projection, with no raw boot ID or automatic external transfer. No model
or embedding service is required. `--activity-book-preview` opens synthetic
read-only content; ordinary launcher/preview never records activity.
The private `./scripts/activity-book-smoke` proves actual nested transitions,
a model-neutral packet and the deliberate pause/clear UI. Package-update
events, richer semantic sources, and per-activity focus restoration are
future integrations; no physical session or real systemd host bus was used in tests.
