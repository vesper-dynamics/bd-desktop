# Actual nested development captures

These are real 1280 × 800 screencopy frames of bd-compositor
(`99c0364`) and bd-desktop (`dd8b24b`) running on a disposable virtual KWin
display, not screenshots of an installed host session and not mockups.
The capture environment used a fresh user, mount, network and PID namespace,
private tmpfs /tmp, HOME, XDG, and D-Bus. The shell used a private copy of the
approved Vesper Dusk 16:9 wallpaper and the actual Baby Dragon app artwork.

- `desktop.png`: real nested desktop with a configured centered dock
  and launcher listing seven staged Desktop Entry files; no app content opened.
  Refreshed from the launcher implementation in this revision after making
  each virtual list row fill the viewport. All seven Preview button borders
  were verified at the same right-edge pixel coordinate.
- `workspace-overview.png`: real Vesper Edit and Foot windows in a tiled
  workspace, actual Files and Notes windows on adjacent workspaces, with an
  empty fourth workspace selected over the wallpaper. The overview uses real
  compositor layout metadata, not window-image thumbnails.
- `panel-layout.png`: real configuration editor in the same session.

All app content and settings were synthetic fixtures. Images were captured
directly through the existing private `appearance-capture` Wayland example,
then converted losslessly to RGB PNG with metadata removed. Every delivered
pixel was verified against the captured RGB value; no cropping, redrawing,
UI retouching or scaling was performed. The native hardware path was not used.
