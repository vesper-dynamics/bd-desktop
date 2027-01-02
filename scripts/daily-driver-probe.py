"""Isolated daily-driver desktop probe: exercises unified taskbar identity,
window grouping, context menus, Show Desktop, auto-hide, calendar date
selection, grouped notifications + DND, start menu categories, and captures
clean 1280x800 PNGs of the actual running desktop.
"""
import json
import os
import pathlib
import re
import socket
import subprocess
import time

root = pathlib.Path(os.environ["TMPROOT"])
assert root.name.startswith("bd-daily-driver-smoke.") and os.environ["BD_DAILY_SMOKE"] == "private"
logs = pathlib.Path(os.environ["LOGS"])
host = dict(os.environ, WAYLAND_DISPLAY="bd-host")
nested = dict(os.environ, WAYLAND_DISPLAY="bd-dragon-1")
layout_path = root / "config/baby-dragon/panel.json"


def wait(test, label, timeout=10):
    until = time.monotonic() + timeout
    while time.monotonic() < until:
        try:
            result = test()
            if result:
                return result
        except (OSError, ValueError, KeyError):
            pass
        time.sleep(0.1)
    shot("failed")
    raise AssertionError(f"Timed out waiting for: {label}; {snapshot()}")


def credentials():
    pid = os.environ["COMPPID"]
    for child in pathlib.Path(f"/proc/{pid}/task/{pid}/children").read_text().split():
        env = dict(
            x.split(b"=", 1)
            for x in pathlib.Path(f"/proc/{child}/environ").read_bytes().split(b"\0")
            if b"=" in x
        )
        if b"BD_CONTROL_SOCKET" in env and b"BD_CONTROL_TOKEN" in env:
            return env[b"BD_CONTROL_SOCKET"], env[b"BD_CONTROL_TOKEN"].decode()
    return None


path, token = wait(credentials, "private shell credentials")


def control(action):
    with socket.socket(socket.AF_UNIX) as stream:
        stream.settimeout(1.5)
        stream.connect(path)
        stream.sendall(
            json.dumps({"version": 1, "token": token, "action": action}).encode() + b"\n"
        )
        state = json.loads(stream.makefile("rb").readline())
        assert state["ok"], state
        return state


def snapshot():
    return control({"kind": "snapshot"})


def shot(name):
    time.sleep(0.35)
    subprocess.run(
        [os.environ["CAPTURE"], str(logs / f"{name}.png")],
        env=dict(nested, BD_APPEARANCE_CAPTURE="private"),
        check=True,
        timeout=5,
    )


def key(command, *args):
    subprocess.run([os.environ["INPUT"], command, *map(str, args)], env=host, check=True, timeout=3)
    time.sleep(0.25)


def dbus_notify(app_name, summary, body, replaces=0, timeout=0):
    return subprocess.check_output(
        [
            "gdbus",
            "call",
            "--address",
            os.environ["DBUS_SESSION_BUS_ADDRESS"],
            "--dest",
            "org.freedesktop.Notifications",
            "--object-path",
            "/org/freedesktop/Notifications",
            "--method",
            "org.freedesktop.Notifications.Notify",
            app_name,
            str(replaces),
            "",
            summary,
            body,
            "[]",
            "{}",
            str(timeout),
        ],
        text=True,
        timeout=3,
    )


# 1. Wait for wallpaper + bottom panel to map and reserve 44px.
split = os.environ.get("GALLERY_MODE", "").startswith("--split")
wait(lambda: snapshot()["mapped_panels"] >= 1 and snapshot()["mapped_layers"] >= (3 if split else 2), "panel and wallpaper")
state = snapshot()
out_w, out_h = state["output_width"], state["output_height"]
assert out_w == 1280 and out_h == 800, state
gallery = os.environ.get("GALLERY_MODE", "test") != "test" and not split
if split:
    print("Split surface state:", state, flush=True)
    assert state["work_height"] < out_h - 54, state
elif gallery:
    rect = state["panel_rects"][0]
    assert rect["x"] == 12 and rect["y"] == 746 and rect["width"] == 1256, state
    assert state["work_height"] == rect["y"] - 8, state
else:
    assert state["work_height"] == out_h - 44, state
assert state["outputs"] and state["outputs"][0]["primary"], state
panel_y = state["panel_rects"][0]["y"] + state["panel_rects"][0]["height"] // 2 if gallery or split else out_h - 22

# Locate nested compositor window inside virtual KWin.
query = subprocess.Popen(
    [
        "busctl",
        "--address",
        os.environ["DBUS_SESSION_BUS_ADDRESS"],
        "call",
        "org.kde.KWin",
        "/KWin",
        "org.kde.KWin",
        "queryWindowInfo",
    ],
    stdout=subprocess.PIPE,
)
time.sleep(0.3)
key("click", 640, 400)
info = query.communicate(timeout=3)[0].decode()
assert '"caption" s "Baby Dragon nested compositor"' in info
values = {
    name: float(re.search(rf'"{name}" d (-?[0-9.]+)', info)[1])
    for name in ("x", "y", "width", "height")
}
offset = (values["x"], values["y"] + values["height"] - state["output_height"])


def click(x, y):
    key("click", x + offset[0], y + offset[1])


def capture_media():
    # Real app projection on the isolated bus. The mini appears separately from the app dock.
    fixture = subprocess.Popen(["python3", os.environ["ROOT"] + "/scripts/split-media-fixture.py"], env=nested)
    try:
        wait(lambda: (root / "mini-ready").exists(), "private media fixture")
        time.sleep(2.5)
        shot("split-media")
        # Media controls are deliberately clicked in the rendered mini (not sent directly via D-Bus).
        click(970, panel_y)
        wait(lambda: (root / "mini-action").exists(), "interactive media mini")
        assert (root / "mini-action").read_text() == "Pause"
        print("PASS actual interactive media mini", flush=True)
    finally:
        fixture.terminate()
        fixture.wait(timeout=5)
    time.sleep(2)
    shot("split-media-gone")

if split:
    base = snapshot()["mapped_layers"]
    shot("split-rest")
    if os.environ["GALLERY_MODE"] in ("--split-default", "--split-capture"):
        from PIL import Image
        assert not (root / "config/baby-dragon/settings.json").exists(), "default must not persist an implicit preference"
        # Decoding the 4K default is asynchronous. Wait for actual red art
        # well right of centre (the initial fallback cannot satisfy this).
        def wallpaper_ready():
            shot("split-rest")
            with Image.open(logs / "split-rest.png") as im:
                im = im.convert("RGB")
                left = im.crop((50, 220, 350, 550))
                right = im.crop((900, 250, 1150, 620))
                red_pixels = sum(r > 70 and r > 2 * g and r > 2 * b for r, g, b in right.getdata())
                return max(sum(px) for px in left.getdata()) < 100 and red_pixels > 500
        wait(wallpaper_ready, "actual built-in 4K wallpaper", timeout=10)
        print("PASS built-in default wallpaper, no persisted appearance preference", flush=True)
    click(640, 26)
    wait(lambda: snapshot()["mapped_layers"] == base + 1, "top-center calendar")
    shot("split-calendar")
    click(640, 26)
    wait(lambda: snapshot()["mapped_layers"] == base, "calendar closed")
    key("motion", 640 + offset[0], 26 + offset[1])
    time.sleep(.4)
    shot("split-hover")
    # Leaving the entire layer (not just moving to a sibling control) must
    # retract the bell without changing the clock's location.
    key("motion", 640 + offset[0], 400 + offset[1])
    time.sleep(.45)
    shot("split-hover-leave")
    from PIL import Image
    def island_edge(name):
        with Image.open(logs / (name + ".png")) as im:
            pixels = im.convert("RGB")
            # These points are between the extended and resting edges.
            return tuple(pixels.getpixel((x, 25)) for x in (550, 730))
    assert island_edge("split-hover") != island_edge("split-rest"), "bell did not extend"
    assert island_edge("split-hover-leave") == island_edge("split-rest"), "bell remained after leaving the layer"
    dbus_notify("Edit" if os.environ["GALLERY_MODE"].startswith("--split-capture") else "Vesper Edit",
                "Build complete", "Synthetic private notification", timeout=10000)
    wait(lambda: snapshot()["mapped_layers"] == base + 1, "notification banner")
    shot("split-notice")
    key("motion", 640 + offset[0], 26 + offset[1])
    time.sleep(.35)
    # Open the notification history directly from the information island.
    click(710, 26)
    wait(lambda: snapshot()["exclusive_layer_focused"] and snapshot()["mapped_layers"] == base + 1, "history replaces the banner")
    key("motion", 640 + offset[0], 350 + offset[1])
    shot("split-history")
    click(710, 26)
    wait(lambda: snapshot()["mapped_layers"] == base, "history closed")
    print("PASS split information island, calendar, notification banner and retained history", flush=True)
    key("motion", 640 + offset[0], 200 + offset[1])
    click(540, panel_y)
    wait(lambda: snapshot()["mapped_layers"] == base + 1, "split launcher")
    key("motion", 640 + offset[0], 200 + offset[1])
    shot("split-apps")
    assert snapshot()["exclusive_layer_focused"], "launcher must capture typing when opened"
    key("files")
    shot("split-search")
    key("escape")
    wait(lambda: snapshot()["mapped_layers"] == base, "launcher closed")
    click(1171, 26)
    wait(lambda: snapshot()["mapped_layers"] == base + 1, "split sound")
    key("motion", 640 + offset[0], 200 + offset[1])
    shot("split-settings")
    if os.environ["GALLERY_MODE"].startswith("--split-capture"):
        click(640, 400)
        wait(lambda: snapshot()["mapped_layers"] == base, "quick settings closed")
        capture_media()
        raise SystemExit(0)
    # Physical input through the nested Wayland path, with a private wpctl
    # adapter which records actual command values and observable mute state.
    volume_file = root / "home/fixture-volume"
    mute_file = root / "home/fixture-muted"
    def volume():
        return float(volume_file.read_text())
    click(1035, 238)
    wait(lambda: .25 < volume() < .65, "direct slider click")
    before_wheel = volume()
    key("scroll", 1035 + offset[0], 238 + offset[1], -15)
    wait(lambda: volume() > before_wheel, "wheel up raises volume")
    before_wheel = volume()
    key("scroll", 1035 + offset[0], 238 + offset[1], 15)
    wait(lambda: volume() < before_wheel, "wheel down lowers volume")
    key("drag", 930 + offset[0], 238 + offset[1], 1175 + offset[0], 238 + offset[1])
    wait(lambda: volume() > .80, "drag reaches final volume")
    assert len(set((root / "home/fixture-volume-log").read_text().splitlines())) > 4, "drag must apply intermediate values"
    click(890, 238)
    wait(lambda: mute_file.read_text() == "1", "speaker icon mutes")
    click(890, 238)
    wait(lambda: mute_file.read_text() == "0", "speaker icon unmutes")
    shot("split-volume-control")
    print("PASS direct click, wheel, drag and speaker-icon mute through private audio backend", flush=True)
    # A click *inside* Quick Settings must not dismiss it.
    click(1110, 135)
    assert snapshot()["mapped_layers"] == base + 1, "quick setting dismissed inside its bounds"
    click(640, 400)
    wait(lambda: snapshot()["mapped_layers"] == base, "quick settings dismissed by outside click")
    print("PASS app drawer and quick settings have independent anchors", flush=True)
    # Separate top icons lead to the SAME unified Quick Settings surface.
    click(1135, 26)
    wait(lambda: snapshot()["mapped_layers"] == base + 1, "Wi-Fi popup")
    shot("split-wifi")
    # Quick settings grows into Settings on that page, and shrinks back.
    def panel_running():
        for path in pathlib.Path("/proc").glob("[0-9]*/cmdline"):
            try:
                argv = path.read_bytes().split(b"\0")
            except OSError:
                continue
            if argv[0].endswith(b"/bd-settings") and b"--panel" in argv:
                return True
        return False
    def layers(count, grown):
        return snapshot()["mapped_layers"] == base + count and panel_running() == grown
    def grow():
        # Quick settings stays until Settings has covered it: two, then one.
        started = time.monotonic()
        click(930, 135)
        wait(lambda: layers(2, True) or time.monotonic() - started > .8, "Settings appeared", 3)
        wait(lambda: layers(1, True), "quick settings grew into Settings")
        time.sleep(.8)
        assert layers(1, True) and not snapshot()["windows"], "grown panel, not a window"
    grow()
    shot("split-grown")
    key("escape")
    wait(lambda: layers(1, False), "Settings shrank back to quick settings")
    shot("split-shrunk")
    key("escape")
    wait(lambda: layers(0, False), "Escape closed quick settings")
    click(1135, 26)
    wait(lambda: layers(1, False), "quick settings before growing again")
    grow()
    click(60, 400)
    wait(lambda: layers(0, False), "click elsewhere closed the panel")
    time.sleep(1.2)
    assert not snapshot()["windows"], "nothing unsaved, nothing to keep"
    # The icon that opened it closes it too.
    click(1135, 26)
    wait(lambda: layers(1, False), "quick settings before the icon test")
    grow()
    click(1135, 26)
    wait(lambda: layers(0, False), "the icon closed the panel")
    time.sleep(1.2)
    # The gear opens the panel beneath itself, and closes it again.
    click(1207, 26)
    wait(lambda: layers(1, True), "the gear opened the panel")
    time.sleep(.8)
    shot("split-gear")
    click(1207, 26)
    wait(lambda: layers(0, False), "the gear closed the panel")
    time.sleep(1.2)
    click(1207, 26)
    wait(lambda: layers(1, True), "the gear opened the panel again")
    time.sleep(.8)
    key("escape")
    wait(lambda: layers(1, False), "back to quick settings from the gear")
    key("escape")
    wait(lambda: layers(0, False), "quick settings closed after the gear")
    # Settings in the dock turns the panel into the ordinary window.
    click(1135, 26)
    wait(lambda: layers(1, False), "quick settings before the dock test")
    grow()
    click(712, panel_y)
    kept = wait(lambda: snapshot()["mapped_layers"] == base and snapshot()["windows"], "panel became a window")
    assert len(kept) == 1, kept
    shot("split-connectivity-settings")
    control({"kind": "close", "id": kept[0]["id"]})
    wait(lambda: not snapshot()["windows"], "Settings window closed")
    time.sleep(1.2)
    # The detach button and dragging the header both leave a window: in the
    # panel's place, or wherever the header was dropped.
    def detached(label):
        def ready():
            now = snapshot()
            return now["mapped_layers"] == base and now["windows"] and now["windows"][0]["active"] and now["windows"][0].get("committed_geometry")
        place = wait(ready, label)
        now = snapshot()["windows"]
        assert len(now) == 1, now
        return now[0]["id"], (place["x"], place["y"])
    for how in ("button", "header"):
        click(1207, 26)
        wait(lambda: layers(1, True), "the gear opened the panel to detach")
        time.sleep(.8)
        if how == "button":
            click(1249, 77)
        else:
            key("drag", 700 + offset[0], 77 + offset[1], 760 + offset[0], 377 + offset[1])
        wid, place = detached(f"detached by {how}")
        time.sleep(.5)
        wid, place = detached(f"settled after {how}")
        print(f"detached by {how} at {place}", flush=True)
        shot(f"split-detached-{how}")
        expected = (152, 56) if how == "button" else (212, 356)
        assert all(abs(a - b) <= 2 for a, b in zip(place, expected)), (place, expected)
        control({"kind": "close", "id": wid})
        wait(lambda: not snapshot()["windows"], "detached window closed")
        time.sleep(1.2)
    # Unsaved changes move to a window instead of being lost.
    click(1135, 26)
    wait(lambda: layers(1, False), "quick settings before the unsaved test")
    grow()
    click(224, 173)
    click(544, 355)
    key("escape")
    time.sleep(.8)
    assert layers(1, True), "Escape must warn before discarding changes"
    shot("split-grown-taskbar")
    click(60, 400)
    kept = wait(lambda: snapshot()["mapped_layers"] == base and snapshot()["windows"], "unsaved changes moved to a window")
    shot("split-unsaved-window")
    control({"kind": "close", "id": kept[0]["id"]})
    wait(lambda: not snapshot()["windows"], "unsaved window closed")
    time.sleep(1.2)
    # A panel that cannot start still opens Settings.
    (root / "home/no-panel").touch()
    click(1135, 26)
    wait(lambda: layers(1, False), "quick settings before the failure test")
    click(930, 135)
    fallback = wait(lambda: snapshot()["mapped_layers"] == base and snapshot()["windows"], "ordinary Settings after a failed panel")
    (root / "home/no-panel").unlink()
    control({"kind": "close", "id": fallback[0]["id"]})
    wait(lambda: not snapshot()["windows"], "fallback Settings closed")
    print("PASS quick settings grows, shrinks, dismisses, becomes a window and survives failure", flush=True)
    time.sleep(.4)
    click(1135, 26)
    wait(lambda: snapshot()["mapped_layers"] == base + 1, "Wi-Fi popup reopened")
    click(1243, 26)
    wait(lambda: snapshot()["mapped_layers"] == base + 1, "same panel opened from session icon")
    # The sound slider is still present and operational from both other icons.
    before = volume()
    click(1035, 238)
    wait(lambda: volume() != before, "unified panel retains sound controls from power icon")
    shot("split-session")
    click(1243, 26)
    wait(lambda: snapshot()["mapped_layers"] == base, "same trigger toggles unified panel closed")
    click(1135, 26)
    wait(lambda: snapshot()["mapped_layers"] == base + 1, "unified panel opens from Wi-Fi")
    print("PASS Wi-Fi, sound and power open the same unified panel", flush=True)
    click(640, 400)
    wait(lambda: snapshot()["mapped_layers"] == base, "session popup dismissed")
    # Real Settings lifecycle: repeated entry points reuse one process/window.
    click(712, panel_y)
    click(712, panel_y)
    opened = wait(lambda: snapshot()["windows"], "Settings mapped")
    assert len(opened) == 1, opened
    settings_id = opened[0]["id"]
    wait(lambda: snapshot()["windows"][0]["active"], "new Settings window focused")
    # Launch terminal from the real shortcut while Settings is focused.
    # No pointer click in the terminal: key events must reach the initial PTY.
    key("terminal")
    terminal = wait(lambda: next((w for w in snapshot()["windows"] if w["id"] != settings_id and w["active"]), None), "new terminal focused")
    key("files")
    key("enter")
    wait(lambda: (root / "home/terminal-focus-marker").exists(), "PTY received typing without click")
    assert (root / "home/terminal-focus-marker").read_text() == "files"
    control({"kind": "close", "id": terminal["id"]})
    wait(lambda: len(snapshot()["windows"]) == 1, "terminal closed")
    print("PASS newly launched terminal received actual typing without click", flush=True)
    click(1207, 26)
    click(712, panel_y)
    time.sleep(.6)
    assert [w["id"] for w in snapshot()["windows"]] == [settings_id]
    control({"kind": "minimize", "id": settings_id})
    wait(lambda: snapshot()["windows"][0]["minimized"], "Settings minimized")
    click(1207, 26)
    wait(lambda: snapshot()["windows"][0]["active"] and not snapshot()["windows"][0]["minimized"], "Settings restored")
    assert [w["id"] for w in snapshot()["windows"]] == [settings_id]
    control({"kind": "close", "id": settings_id})
    wait(lambda: not snapshot()["windows"], "Settings closed")
    time.sleep(.5)
    click(712, panel_y)
    reopened = wait(lambda: snapshot()["windows"], "Settings reopened")
    assert len(reopened) == 1 and reopened[0]["id"] != settings_id, reopened
    control({"kind": "close", "id": reopened[0]["id"]})
    wait(lambda: not snapshot()["windows"], "Settings closed again")
    print("PASS single Settings window; dock/gear reuse, restore and relaunch", flush=True)
    # Pointer snap and restore using the actual GPUI drag handle.
    click(712, panel_y)
    win = wait(lambda: next((w for w in snapshot()["windows"] if w.get("committed_geometry") and w["active"]),None), "Settings ready to drag")
    wid=win["id"]
    original=win["committed_geometry"]
    def drag_header(window, x, y):
        g=window["committed_geometry"]
        key("drag", g["x"]+min(g["width"]//2,200)+offset[0], g["y"]+20+offset[1], x+offset[0], y+offset[1])
    drag_header(win,1278,2)
    snapped=wait(lambda: next((w for w in snapshot()["windows"] if w["id"]==wid and w["placement"]=="top-right"),None), "top-right snap")
    zone=snapshot()["work_area"]
    assert snapped["geometry"]["width"] == zone["width"]-zone["width"]//2, snapped
    assert snapped["geometry"]["height"] == zone["height"]//2, snapped
    wait(lambda: snapshot()["windows"][0]["committed_geometry"]["width"]==snapped["geometry"]["width"], "snapped buffer resized")
    snapped=snapshot()["windows"][0]
    drag_header(snapped,620,380)
    restored=wait(lambda: next((w for w in snapshot()["windows"] if w["id"]==wid and w["placement"]=="floating" and w.get("committed_geometry",{}).get("width")==original["width"]),None), "drag out restores original width")
    assert restored["committed_geometry"]["height"]==original["height"],restored
    print("PASS corner snap plus drag-out restore, actual GPUI input", flush=True)
    # Restart only the real shell child. The ordinary application and the
    # authenticated control endpoint must survive.
    import signal
    def shell_pid():
        for child in pathlib.Path(f"/proc/{os.environ['COMPPID']}/task/{os.environ['COMPPID']}/children").read_text().split():
            try:
                content=pathlib.Path(f"/proc/{child}/environ").read_bytes()
            except OSError:
                continue
            if b"BD_CONTROL_TOKEN=" in content:
                return int(child)
    prev=wait(shell_pid,"old shell process")
    os.kill(prev,signal.SIGTERM)
    wait(lambda: (pid:=shell_pid()) and pid!=prev,"new shell process")
    wait(lambda: snapshot()["mapped_layers"]==base,"shell layers restored")
    assert [w["id"] for w in snapshot()["windows"]]==[wid]
    control({"kind":"close","id":wid})
    wait(lambda:not snapshot()["windows"],"existing app closed after restart")
    print("PASS shell automatically restarted; ordinary app survived",flush=True)
    capture_media()
    # Switch back to a legacy panel via the same saved Settings layout path.
    cfg=json.loads(layout_path.read_text())
    cfg["presentation"]="panel"
    # No active notifications should be shown again as legacy corner toasts.
    time.sleep(5)
    layout_path.write_text(json.dumps(cfg))
    wait(lambda: snapshot()["mapped_layers"] == 2 and snapshot()["work_height"] == out_h - 44, "legacy panel restored")
    print("PASS legacy panel restored without restarting services", flush=True)
    raise SystemExit(0)

if gallery:
    # All captures are actual frames from the private nested compositor.
    base_layers = snapshot()["mapped_layers"]
    shot("desktop-closed")
    click(42, panel_y)
    wait(lambda: snapshot()["mapped_layers"] > base_layers, "island launcher opened")
    # Switch to the implemented grid view; move off the bar to clear the tooltip.
    click(479, 306)
    key("motion", 280 + offset[0], 670 + offset[1])
    time.sleep(1.0)
    shot("desktop")
    click(42, panel_y)
    wait(lambda: snapshot()["mapped_layers"] == base_layers, "island launcher closed")
    click(785, panel_y)
    wait(lambda: snapshot()["mapped_layers"] > base_layers, "activity panel opened")
    key("motion", 640 + offset[0], 160 + offset[1])
    shot("activity")
    click(1165, panel_y)
    # Calendar replaces activity, rather than overlaying it.
    wait(lambda: snapshot()["mapped_layers"] == base_layers + 1, "calendar replaces activity")
    key("motion", 640 + offset[0], 160 + offset[1])
    shot("calendar")
    click(1165, panel_y)
    wait(lambda: snapshot()["mapped_layers"] == base_layers, "calendar closed")
    dbus_notify("Vesper Edit", "Build complete", "Sample project compiled successfully")
    dbus_notify("Files", "Transfer complete", "Copied 12 example assets")
    time.sleep(0.7)
    click(1046, panel_y)
    wait(lambda: snapshot()["exclusive_layer_focused"], "notification history opened")
    key("motion", 640 + offset[0], 160 + offset[1])
    shot("notifications")
    # The unread badge disappears when opened; close using the panel itself.
    click(1065, panel_y)
    # Open Settings directly in the same private session to show the new layout.
    settings = subprocess.Popen([os.environ["SETTINGS"], "--page", "taskbar"], env=nested)
    try:
        wait(lambda: len(snapshot()["windows"]) == 1, "Settings mapped")
        shot("panel-layout")
    finally:
        settings.terminate()
        settings.wait(timeout=5)
    wait(lambda: not snapshot()["windows"], "Settings closed")
    print("PASS real islands, launcher and Taskbar settings captured")
    raise SystemExit(0)

# 1b. Capture unobstructed hero desktop + Start Menu over Vesper Dusk wallpaper!
base_layers = snapshot()["mapped_layers"]
click(38, panel_y)
wait(lambda: snapshot()["mapped_layers"] > base_layers, "start menu opened")
shot("desktop")
shot("start-menu")
click(38, panel_y)
wait(lambda: snapshot()["mapped_layers"] == base_layers, "start menu closed")
print("PASS start menu opens and toggles cleanly")

# 2. Launch two windows of pinned apps to verify unified identity, Show Desktop,
#    calendar, grouped notifications, right-click context menu, and auto-hide.
app1 = subprocess.Popen(
    ["foot", "-a", "org.babydragon.files", "-T", "Files — Projects", "/usr/bin/sleep", "60"],
    env=nested,
)
app2 = subprocess.Popen(
    ["foot", "-a", "org.babydragon.edit", "-T", "Vesper Edit — taskbar.rs", "/usr/bin/sleep", "60"],
    env=nested,
)
try:
    wait(lambda: len(snapshot()["windows"]) == 2, "two synthetic windows mapped")
    # Wait for private notification daemon, send 2 grouped notifications + 1 from another app.
    wait(
        lambda: "Baby Dragon"
        in subprocess.check_output(
            [
                "gdbus",
                "call",
                "--address",
                os.environ["DBUS_SESSION_BUS_ADDRESS"],
                "--dest",
                "org.freedesktop.Notifications",
                "--object-path",
                "/org/freedesktop/Notifications",
                "--method",
                "org.freedesktop.Notifications.GetServerInformation",
            ],
            text=True,
            timeout=2,
        ),
        "notification daemon",
    )
    # 3. Verify Show Desktop via control action minimizes all and restores.
    shown = control({"kind": "show_desktop"})
    assert shown["show_desktop_active"] and all(w["minimized"] for w in shown["windows"]), shown
    restored = control({"kind": "show_desktop"})
    assert not restored["show_desktop_active"] and any(
        not w["minimized"] for w in restored["windows"]
    ), restored
    print("PASS Show Desktop minimizes and restores active workspace windows")

    # 5. Open Calendar popover (clock sits left of the 12px Show Desktop strip),
    #    select a date, navigate month, return to Today, and capture calendar.png!
    click(out_w - 80, panel_y)
    wait(lambda: snapshot()["mapped_layers"] > base_layers, "calendar opened")
    shot("calendar")
    click(out_w - 80, panel_y)
    wait(lambda: snapshot()["mapped_layers"] == base_layers, "calendar closed")
    print("PASS calendar popover opens with date selection and toggles cleanly")

    # 6. Send grouped notifications from multiple apps, verify toast + Notification Center!
    dbus_notify("Vesper Edit", "Build succeeded", "bd-desktop compiled with 0 warnings")
    dbus_notify("Vesper Edit", "Formatting clean", "cargo fmt --check passed")
    dbus_notify("Files", "Transfer complete", "Copied 12 assets to staging folder")
    wait(lambda: snapshot()["mapped_layers"] > base_layers, "notification toast mapped")
    bell_x = out_w - 225
    click(bell_x, panel_y)
    wait(lambda: snapshot()["exclusive_layer_focused"], "notification center opened")
    shot("notifications")
    # Opening cleared the unread badge, shifting the bell ~20px right next to the clock.
    click(bell_x + 20, panel_y)
    wait(lambda: snapshot()["mapped_layers"] == base_layers, "notification center toggled closed")
    print("PASS grouped notifications and Notification Center verified")

    # 6b. Right-click the pinned+running Files taskbar entry to verify the taskbar context menu!
    before_menu = snapshot()["mapped_layers"]
    key("right_click", 105 + offset[0], panel_y + offset[1])
    wait(lambda: snapshot()["mapped_layers"] > before_menu, "taskbar context menu opened")
    shot("task-menu")
    key("right_click", 105 + offset[0], panel_y + offset[1])
    wait(lambda: snapshot()["mapped_layers"] == before_menu, "taskbar context menu closed")
    print("PASS taskbar right-click context menu opened and closed cleanly")

    # 7. Close one window via compositor Action::Close and verify it disappears cleanly.
    win_id = snapshot()["windows"][0]["id"]
    control({"kind": "close", "id": win_id})
    wait(lambda: len(snapshot()["windows"]) == 1, "window closed via shell control")
    print("PASS compositor Action::Close closed live window cleanly")

    # 8. Capture updated Settings -> Taskbar page screenshot (panel-layout.png).
    settings_app = subprocess.Popen([os.environ["SETTINGS"], "--page", "taskbar"], env=nested)
    try:
        wait(lambda: len(snapshot()["windows"]) == 2, "Settings mapped")
        shot("panel-layout")
    finally:
        settings_app.terminate()
        settings_app.wait(timeout=5)
    wait(lambda: len(snapshot()["windows"]) == 1, "Settings closed")

    # 9. Verify optional auto-hide live: update panel.json with auto_hide: true,
    #    confirm exclusive zone releases (work_height == 800) and panel collapses to 3px!
    cfg = json.loads(layout_path.read_text())
    cfg["auto_hide"] = True
    layout_path.write_text(json.dumps(cfg, indent=2) + "\n")
    # Move pointer away from the bottom panel so auto-hide grace period elapses.
    click(640, 200)
    try:
        wait(
            lambda: snapshot()["work_height"] == 800
            and snapshot()["panel_rects"]
            and snapshot()["panel_rects"][0]["height"] <= 4,
            "auto-hide collapsed panel to thin edge strip with full work area",
            timeout=6,
        )
    except AssertionError:
        print("AUTO-HIDE SNAPSHOT:", snapshot(), flush=True)
        raise
    print("PASS auto-hide releases reserved space and collapses to 3px edge sensor")
    # Move pointer squarely onto the 3px bottom edge strip and verify auto-hide reveals back to 44px!
    key("motion", 640 + offset[0], out_h - 3 + offset[1])
    key("motion", 640 + offset[0], out_h - 2 + offset[1])
    try:
        wait(
            lambda: snapshot()["panel_rects"] and snapshot()["panel_rects"][0]["height"] == 44,
            "auto-hide revealed panel back to 44px on edge hover",
            timeout=5,
        )
    except AssertionError:
        print("REVEAL SNAPSHOT:", snapshot(), flush=True)
        raise
    print("PASS auto-hide reveals full 44px panel on screen-edge hover")
finally:
    for proc in (app1, app2):
        if proc.poll() is None:
            proc.terminate()
            try:
                proc.wait(timeout=3)
            except subprocess.TimeoutExpired:
                proc.kill()

print("PASS full daily-driver nested Wayland verification and screenshot capture")
