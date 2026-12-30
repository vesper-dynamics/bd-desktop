# Actual nested development captures

These are real 1280 × 800 screencopy frames of the current Baby Dragon shell
on a disposable virtual KWin display, not mockups or installed-hardware
screenshots. The private user, mount, network and PID namespaces, tmpfs,
HOME, XDG roots and D-Bus session isolate all fixtures. The wallpaper is the
approved public Vesper Dusk image.

- desktop.png: Material Dark optional floating islands with the actual Apps grid.
- desktop-light.png: the same shell and launcher in Material Light.
- desktop-closed.png: the idle islands, with only useful controls shown.
- activity.png: actual anchored focus timer.
- calendar.png: actual anchored calendar with date selection.
- notifications.png: private example notifications and history.
- panel-layout.png: current Taskbar settings with Islands selected.

Reproduce with the following commands from bd-desktop:

    ./scripts/daily-driver-smoke --gallery-dark
    ./scripts/daily-driver-smoke --gallery-light

The launcher catalog is staged with synthetic entries for real Baby Dragon
applications; no host application or real personal media is opened. Captures
use the existing guarded appearance-capture Wayland example without UI
retouching. task-menu.png and workspace-overview.png are historical evidence
from the previous panel presentation, not the current visual identity.

## Split checkpoint

`split-rest.png`, `split-apps.png`, `split-search.png`, `split-media.png`, `split-notice.png`, `split-calendar.png`, `split-history.png`, `split-settings.png` and `split-apps-light.png` are real 1280 × 800 nested frames from the Split smoke. The MPRIS fixture publishes only synthetic metadata and controls; no audio is played or user media opened. Audio status comes from a private read-only fixture; unbacked controls report unavailable.

    ./scripts/daily-driver-smoke --split
    ./scripts/daily-driver-smoke --split-light

The older named captures remain evidence of the optional single-edge Islands and Panel modes.
