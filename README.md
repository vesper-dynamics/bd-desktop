# bd-desktop

An independent Baby Dragon desktop shell built on bd-gui. Its first checkpoint provides a Wayland edge panel, optional wallpaper, ordinary standalone launcher and a layer-based launcher with read-only XDG discovery and fuzzy search. Applications are launched only after selecting an explicit command preview and pressing Launch.

## Try it

Keep sibling bd-gui, bd-theme and bd-search checkouts. Rust 1.100.1 on Linux.

```sh
# Synthetic, no execution; ordinary window in your existing desktop
cargo run --locked

# Inspect installed applications in an ordinary window; explicit Launch available
cargo run --locked -- --launcher

# Explicitly open a non-reserving Wayland layer panel (requires layer-shell)
cargo run --locked -- --panel
# Optional explicit requests, not default:
cargo run --locked -- --panel --reserve --background
```

Quit the shell with its own Quit shell button. No session files, login manager, wallpaper settings or existing compositor are changed or installed; the optional wallpaper is only a temporary Wayland background surface.

Catalog reads the XDG application roots and applies precedence, hidden flags and common Exec field codes from the [Desktop Entry specification](https://specifications.freedesktop.org/desktop-entry/latest-single/). The launcher uses literal argv without adding a shell. Unsupported or terminal-required entries are disabled. No localized labels, D-Bus activation, app icons, task list, status notifier or desktop service integration yet.

`./scripts/check` validates synthetic discovery, argument parsing, selection/approval, strict linting and a private headless render. No real installed application is launched by tests.

See [the boundary](docs/architecture.md) and [verification](HANDOFF.md).

## Attention preview

```sh
cargo run --locked -- --attention-preview
```

This synthetic window demonstrates a stable workspace profile, focus switching between coding and music, a compact working set, shared media control state, explicitly including another activity's context, and immersive mode that hides the edges without losing state. bd-collaboration owns the context windows and merges. bd-context checks scope and fits whole ranked groups to the working budget, preserving competing alternatives; the shell recomputes on events, focus changes and time ticks. It uses no model, private data, playback or process execution. Actual app focus events and cooperating application service adapters are future work.
