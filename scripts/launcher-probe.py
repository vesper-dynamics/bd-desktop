"""One real shell launcher, keyboard and dock; isolated virtual seat only."""
import json, os, pathlib, socket, subprocess, time, re
from PIL import Image, ImageChops
root = pathlib.Path(os.environ["TMPROOT"])
assert root.name.startswith("bd-daily-driver-smoke.launcher.") and os.environ["BD_DAILY_SMOKE"] == "private"
logs = pathlib.Path(os.environ["LOGS"])
nested = dict(os.environ, WAYLAND_DISPLAY="bd-dragon-1")
host = dict(os.environ, WAYLAND_DISPLAY="bd-host")
def wait(test,label,timeout=6):
    end=time.monotonic()+timeout
    while time.monotonic()<end:
        try:
            result=test()
            if result: return result
        except (OSError,ValueError,KeyError): pass
        time.sleep(.1)
    raise AssertionError(label)
def credential():
    for pid in pathlib.Path(f"/proc/{os.environ['COMPPID']}/task/{os.environ['COMPPID']}/children").read_text().split():
        env=dict(x.split(b"=",1) for x in pathlib.Path(f"/proc/{pid}/environ").read_bytes().split(b"\0") if b"=" in x)
        if b"BD_CONTROL_SOCKET" in env and b"BD_CONTROL_TOKEN" in env:
            return env[b"BD_CONTROL_SOCKET"],env[b"BD_CONTROL_TOKEN"].decode()
path,token=wait(credential,"cooperating shell credentials")
def request(action):
    with socket.socket(socket.AF_UNIX) as stream:
        stream.settimeout(1)
        stream.connect(path)
        stream.sendall(json.dumps({"version":1,"token":token,"action":action}).encode()+b"\n")
        return json.loads(stream.makefile("rb").readline())
def snapshot():
    state=request({"kind":"snapshot"})
    assert state["ok"]
    return state
def shot(name):
    subprocess.run([os.environ["CAPTURE"],str(logs/(name+".png"))],env=dict(nested,BD_APPEARANCE_CAPTURE="private"),check=True,timeout=3)
def key(command,*args):
    subprocess.run([os.environ["INPUT"],command,*map(str,args)],env=host,check=True,timeout=3)
    time.sleep(.25)

app=subprocess.Popen(["foot","-c","/dev/null","-T","Launcher focus fixture","sh","-c",f"cat > {root/'typed'}"],env=nested,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
try:
    state=wait(lambda:(s if (s:=snapshot())["mapped_layers"]==2 and len(s["windows"])==1 else None),"Split and fixture")
    ident=state["windows"][0]["id"]
    assert request({"kind":"activate","id":ident})["ok"]
    query=subprocess.Popen(["busctl","--address",os.environ["DBUS_SESSION_BUS_ADDRESS"],"call","org.kde.KWin","/KWin","org.kde.KWin","queryWindowInfo"],stdout=subprocess.PIPE)
    time.sleep(.3)
    key("click",640,400)
    info=query.communicate(timeout=3)[0].decode()
    assert '"caption" s "Baby Dragon nested compositor"' in info
    values={name:float(re.search(rf'"{name}" d (-?[0-9.]+)',info)[1]) for name in ("x","y","width","height")}
    offset=(values["x"],values["y"]+values["height"]-state["output_height"])
    def click(x,y):
        key("click",x+offset[0],y+offset[1])
    def motion(x,y):
        key("motion",x+offset[0],y+offset[1])
    def opened():
        s=snapshot()
        assert len(s["windows"])==1,"shortcut spawned another ordinary launcher window"
        assert s["work_area"]==state["work_area"],"palette reserved layout"
        return s["mapped_layers"]==3 and s["exclusive_layer_focused"]
    def closed():
        s=snapshot()
        return len(s["windows"])==1 and s["mapped_layers"]==2 and not s["exclusive_layer_focused"] and s["windows"][0]["active"]
    # Fixture home has no pins, a single tracked app and optional Show Desktop.
    # Apps is the first icon in the small centered dock.
    bottom=max(state["panel_rects"],key=lambda r:r["y"])
    dock_y=bottom["y"]+bottom["height"]/2
    dock_x=state["output_width"]/2-32
    motion(1000,400)
    time.sleep(.5)
    shot("launcher-closed")
    key("launcher")
    wait(opened,"Super+Space opened one shell layer")
    time.sleep(.5)
    shot("launcher-keyboard")
    # Resting on a shortened name shows it in full; leaving clears it.
    motion(424,500)
    time.sleep(1.2)
    shot("launcher-hint")
    motion(1000,300)
    time.sleep(.5)
    shot("launcher-hint-cleared")
    plain,hint,cleared=(Image.open(logs/(n+".png")).convert("RGB").crop((300,80,980,740)) for n in ("launcher-keyboard","launcher-hint","launcher-hint-cleared"))
    grown=ImageChops.difference(plain,hint).getbbox()
    assert grown and grown[2]-grown[0]>200,"hover did not show the full app name"
    assert not ImageChops.difference(plain,cleared).getbbox(),"app name stayed after the pointer left"
    key("files")
    time.sleep(.5)
    shot("launcher-keyboard-search")
    before=Image.open(logs/"launcher-keyboard.png").convert("RGB")
    after=Image.open(logs/"launcher-keyboard-search.png").convert("RGB")
    assert ImageChops.difference(before.crop((300,80,980,740)),after.crop((300,80,980,740))).getbbox(),"query did not alter palette"
    # Search input must not have reached the previously focused terminal.
    assert not (root/"typed").read_bytes()
    key("launcher")
    wait(closed,"same key toggle closes and restores app")
    click(dock_x,dock_y)
    wait(opened,"dock opens same shell layer")
    motion(1000,400)
    time.sleep(.5)
    shot("launcher-dock")
    # Match actual pixels in the content region, excluding time and dock.
    a=Image.open(logs/"launcher-keyboard.png").convert("RGB")
    b=Image.open(logs/"launcher-dock.png").convert("RGB")
    region=(300,80,980,740)
    diff=ImageChops.difference(a.crop(region),b.crop(region))
    assert sum(any(rgb) for rgb in diff.getdata()) < 120,"dock/shortcut palette rendering or geometry differs"
    key("launcher")
    wait(closed,"shortcut closes dock-origin palette")
    key("launcher")
    wait(opened,"shortcut reopens")
    click(dock_x,dock_y)
    wait(closed,"dock closes keyboard-origin palette")
    key("launcher")
    wait(opened,"shortcut reopened for Escape")
    key("escape")
    wait(closed,"Escape closes and returns focus")
    key("files")
    key("enter")
    wait(lambda:(root/"typed").read_bytes()==b"files\n","actual original terminal receives typing again")
    print("PASS actual Super+Space and dock toggle one identical compact palette, typing focus, cross-close, Escape, and original terminal restored")
finally:
    app.terminate()
    try: app.wait(timeout=1)
    except subprocess.TimeoutExpired: app.kill();app.wait()
