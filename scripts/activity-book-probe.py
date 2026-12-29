"""Private activity timeline test. The app title is a deliberate non-persistence sentinel."""
import json, os, pathlib, re, socket, subprocess, time
root=pathlib.Path(os.environ["TMPROOT"])
assert root.name.startswith("bd-panel-layout-smoke.") and os.environ["BD_LAYOUT_SMOKE"]=="private"
logs=pathlib.Path(os.environ["LOGS"])
host=dict(os.environ,WAYLAND_DISPLAY="bd-host")
nested=dict(os.environ,WAYLAND_DISPLAY="bd-dragon-1")
book=root/"state/baby-dragon/activity-book/book.json"
def wait(test,label,timeout=8):
    until=time.monotonic()+timeout
    while time.monotonic()<until:
        try:
            result=test()
            if result:return result
        except (OSError,ValueError,KeyError):pass
        time.sleep(.12)
    raise AssertionError(label)
def credentials():
    pid=os.environ["COMPPID"]
    for child in pathlib.Path(f"/proc/{pid}/task/{pid}/children").read_text().split():
        env=dict(x.split(b"=",1) for x in pathlib.Path(f"/proc/{child}/environ").read_bytes().split(b"\0") if b"=" in x)
        if b"BD_CONTROL_SOCKET" in env and b"BD_CONTROL_TOKEN" in env:return env[b"BD_CONTROL_SOCKET"],env[b"BD_CONTROL_TOKEN"].decode()
path,token=wait(credentials,"private shell credentials")
def request(action):
    with socket.socket(socket.AF_UNIX) as stream:
        stream.settimeout(1);stream.connect(path)
        stream.sendall(json.dumps({"version":1,"token":token,"action":action}).encode()+b"\n")
        state=json.loads(stream.makefile("rb").readline())
        assert state["ok"];return state
def snapshot():return request({"kind":"snapshot"})
def read():return json.loads(book.read_text())
def observed(kind,app=None):
    return any(r["event"]["kind"]==kind and (app is None or r["event"].get("app")==app) for r in read()["rows"])
def shot(name):
    time.sleep(.3)
    subprocess.run([os.environ["CAPTURE"],str(logs/(name+".png"))],env=dict(nested,BD_APPEARANCE_CAPTURE="private"),check=True,timeout=5)
def click_host(x,y):
    subprocess.run([os.environ["INPUT"],"click",str(x),str(y)],env=host,check=True,timeout=3)
wait(lambda:snapshot()["mapped_panels"]==1,"live panel")
wait(lambda:observed("desktop_started"),"desktop start persisted")
time.sleep(1)
app=subprocess.Popen(["foot","--app-id=org.fixture.Editor","--title=PRIVATE SENTINEL NEVER STORE","/usr/bin/sleep","40"],env=nested,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
try:
    wait(lambda:observed("app_opened","Editor fixture"),"actual app appeared")
    request({"kind":"workspace","index":1})
    wait(lambda:observed("workspace"),"actual workspace transition")
finally:
    app.terminate();app.wait(timeout=5)
wait(lambda:observed("app_closed","Editor fixture"),"actual app disappeared")
request({"kind":"workspace","index":0})
assert "PRIVATE SENTINEL" not in book.read_text()
packet=subprocess.check_output([os.environ["DESKTOP"],"--activity-context"],env=nested,timeout=5)
assert len(packet)<16384 and b"Editor fixture" in packet and b"PRIVATE SENTINEL" not in packet and b'"boot":' not in packet
print("PASS actual app/window/workspace transitions and local bounded structured projection; no title or boot ID leaked",flush=True)
# Discover the private virtual host geometry exactly as the layout smoke does.
query=subprocess.Popen(["busctl","--address",os.environ["DBUS_SESSION_BUS_ADDRESS"],"call","org.kde.KWin","/KWin","org.kde.KWin","queryWindowInfo"],stdout=subprocess.PIPE)
time.sleep(.3);click_host(720,450)
info=query.communicate(timeout=3)[0].decode()
assert '"caption" s "Baby Dragon nested compositor"' in info
values={name:float(re.search(rf'"{name}" d (-?[0-9.]+)',info)[1]) for name in ("x","y","width","height")}
state=snapshot();offset=(values["x"],values["y"]+values["height"]-state["output_height"])
def click(x,y):click_host(x+offset[0],y+offset[1])
viewer=subprocess.Popen([os.environ["DESKTOP"],"--activity-book"],env=nested)
try:
    window=wait(lambda:next((w for w in snapshot()["windows"] if w.get("committed_geometry")),None),"actual Activity app")
    time.sleep(1)
    shot("activity-book")
    print("VIEWER",window,flush=True)
    # The UI is exercised by independent synthetic pointer input; pause and
    # clear controls are calibrated against the actual standard window geometry.
    g=window["committed_geometry"]
    def local(x,y):click(g["x"]+x,g["y"]+y)
    local(g['width']-129,21)
    shot('activity-menu')
    local(g['width']-230,64)
    wait(lambda:read()["paused"],"explicit pause")
    request({"kind":"workspace","index":1})
    time.sleep(1)
    paused=read()
    assert paused["paused"]
    request({"kind":"workspace","index":0})
    time.sleep(1)
    assert read()==paused,"paused history changed"
    local(g['width']-129,21)
    time.sleep(.2)
    local(g['width']-230,98)
    shot("clear-review")
    assert read()==paused,"clear review mutated history"
    # confirm dialog row near top of content (actual screenshot verifies).
    local(g['width']-90,162)
    wait(lambda:not read()["rows"],"explicit clear")
    shot("activity-cleared")
finally:
    viewer.terminate();viewer.wait(timeout=5)
print("PASS real Activity timeline, deliberate pause, clear review and erase",flush=True)
