# Desktop shell boundary

bd-gui supplies visual components and window/layer requests; bd-desktop owns the shell's presentation and explicit actions. bd-compositor owns actual output, surface ordering, input dispatch, and window management. Neither the shell's UI nor its catalog parser changes system settings.

- `catalog`: bounded read-only Desktop Entry discovery, stable IDs and literal argument plans.
- `state`: fuzzy search, selected application preview, single-use explicit Launch.
- `views`: ordinary synthetic preview, installed app browser, Wayland panel and passive wallpaper. Only the host effect handler calls process spawn.
- Future independent service adapters: task/window list, notifications, system tray, power/network/audio, settings and session management; add protocols and evidence incrementally.

The first launcher reads common Desktop Entry fields. No implicit shell, file URL, network request, launch on search, session installation or root access. Layout and launch data are intentionally separate. The active shell session and compositor remain under the user's control.
