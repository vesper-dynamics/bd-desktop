# bd-desktop · 0.5.0-dev

First shell checkpoint: synthetic ordinary preview, real installed launcher, explicitly requested non-reserving panel, optional explicit reservation and wallpaper. Fuzzy searching and app preview do not execute; one separate Launch consumes the exact command. Unsupported launch types remain disabled.

Full check passed: four synthetic catalog/state tests, strict linting, documentation and help. Private headless launcher render included in the check. No installed app launched, no live layer-shell verification or session installation. Compositor/task list, notifications, settings adapters and physical desktop verification remain separate next stages.

Attention preview: `cargo run --locked -- --attention-preview`. Scope checks, context restore on focus switch, compaction, merge, and preservation of service state are covered by synthetic tests; private headless render is also part of the check. No live application attention feed or real media service is connected.

Daily-driver shell slice: real private Wayland test proves task snapshots are committed on Done and removed on Closed; launcher keyboard-state, terminal argv, local icon lookup and headless rendering tests pass. No actual graphical panel or host applications were opened. Restricted task/workspace control and services remain next.

Private shell client socket test passed. Real nested integration through separate virtual KWin passed with actual mapped GPUI panel, 44 px reservation, window activation/minimize/restore and workspace switching via the authenticated protocol. Physical monitor and manual input verification remain.
