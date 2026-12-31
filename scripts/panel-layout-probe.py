"""Real panel editor in an isolated synthetic KWin seat; no host interaction."""
import json, os, pathlib, re, socket, subprocess, time
root=pathlib.Path(os.environ["TMPROOT"])
assert root.name.startswith("bd-panel-layout-smoke.") and os.environ["BD_LAYOUT_SMOKE"]=="private"
logs=pathlib.Path(os.environ["LOGS"])
host=dict(os.environ,WAYLAND_DISPLAY="bd-host")
nested=dict(os.environ,WAYLAND_DISPLAY="bd-dragon-1")
layout=root/"config/baby-dragon/panel.json"
def wait(test,label,timeout=6):
    until=time.monotonic()+timeout
    while time.monotonic()<until:
        try:
            result=test()
            if result:return result
        except (OSError,ValueError,KeyError):pass
        time.sleep(.1)
    raise AssertionError(label)
def credentials():
    pid=os.environ["COMPPID"]
    for child in pathlib.Path(f"/proc/{pid}/task/{pid}/children").read_text().split():
        env=dict(x.split(b"=",1) for x in pathlib.Path(f"/proc/{child}/environ").read_bytes().split(b"\0") if b"=" in x)
        if b"BD_CONTROL_SOCKET" in env and b"BD_CONTROL_TOKEN" in env:return env[b"BD_CONTROL_SOCKET"],env[b"BD_CONTROL_TOKEN"].decode()
path,token=wait(credentials,"private shell credentials")
def snapshot():
    with socket.socket(socket.AF_UNIX) as stream:
        stream.settimeout(1);stream.connect(path)
        stream.sendall(json.dumps({"version":1,"token":token,"action":{"kind":"snapshot"}}).encode()+b"\n")
        state=json.loads(stream.makefile("rb").readline())
        assert state["ok"]
        return state
def shot(name):
    time.sleep(.2)
    subprocess.run([os.environ["CAPTURE"],str(logs/(name+".png"))],env=dict(nested,BD_APPEARANCE_CAPTURE="private"),check=True,timeout=4)
def key(command,*args):
    subprocess.run([os.environ["INPUT"],command,*map(str,args)],env=host,check=True,timeout=3)
    time.sleep(.2)
def bus(*args):
    return subprocess.check_output(["busctl","--address",os.environ["DBUS_SESSION_BUS_ADDRESS"],*args],timeout=3).decode()
wait(lambda:snapshot()["mapped_panels"]==1,"panel")
state=snapshot();assert state["work_area"]["y"]==44 and state["work_height"]==state["output_height"]-44 and not layout.exists()
shot("panel-default")
# Private live window geometry via KWin's interactive query; synthetic click
# on the known nested compositor in the middle of the virtual output.
query=subprocess.Popen(["busctl","--address",os.environ["DBUS_SESSION_BUS_ADDRESS"],"call","org.kde.KWin","/KWin","org.kde.KWin","queryWindowInfo"],stdout=subprocess.PIPE)
time.sleep(.3)
key("click",720,450)
info=query.communicate(timeout=3)[0].decode()
assert '"caption" s "Baby Dragon nested compositor"' in info
values={name:float(re.search(rf'"{name}" d (-?[0-9.]+)',info)[1]) for name in ("x","y","width","height")}
assert values["width"]==state["output_width"] and 0<=values["height"]-state["output_height"]<=64
offset=(values["x"],values["y"]+values["height"]-state["output_height"])
def click(x,y):key("click",x+offset[0],y+offset[1])
# The shared Apps palette opens centred, just below a top panel.
click(39,22)
wait(lambda:snapshot()["mapped_layers"]==2,"real launcher mapped")
shot("launcher-column")
area=state["work_area"]
launcher_x=(state["output_width"]-540)//2
launcher_y=area["y"]+4
try:
    from PIL import Image
except ImportError:
    print("Optional launcher alignment pixel check skipped: Pillow unavailable")
else:
    with Image.open(logs/"launcher-column.png") as image:
        image=image.convert("RGB")
        middle=launcher_y+230
        outside=image.getpixel((launcher_x-4,middle))
        assert image.getpixel((launcher_x+4,middle))!=outside, "launcher left edge"
        assert image.getpixel((launcher_x+535,middle))!=outside, "launcher right edge"
        assert image.getpixel((launcher_x+544,middle))==outside, "launcher wider than its palette"
        print("PASS Apps palette is centred below the top panel")
assert not snapshot()["windows"],"opening launcher unexpectedly launched an app"
click(launcher_x+507,launcher_y+32)
wait(lambda:snapshot()["mapped_layers"]==1,"launcher closed")
# A secondary control toggles its own anchored menu, without a window launch.
clock_x=state["output_width"]-40
click(clock_x,22)
wait(lambda:snapshot()["mapped_layers"]==2,"calendar opened")
shot("top-calendar")
click(clock_x,22)
wait(lambda:snapshot()["mapped_layers"]==1,"calendar toggled closed")
# Settings owns all taskbar layout controls. Open the actual Settings page.
settings_app=subprocess.Popen([os.environ["SETTINGS"],"--page","taskbar"],env=nested)
try:
    win=wait(lambda:next((w for w in snapshot()["windows"] if w.get("committed_geometry")),None),"Settings mapped")
    shot("taskbar-settings")
    assert not layout.exists()
    g=win["committed_geometry"]
    def settings_click(x,y):
        click(g["x"]+x,g["y"]+y-44)
    settings_click(576,266) # Split, only to see its own page
    time.sleep(.3)
    shot("taskbar-settings-split")
    settings_click(1053,737) # Revert
    settings_click(432,266) # Dock
    settings_click(390,304) # Stop reserving the entire edge
    settings_click(433,342) # Three workspaces
    settings_click(858,551) # Pins before Apps
    settings_click(376,435) # Pinned apps
    shot("pin-page")
    assert not layout.exists(),"draft unexpectedly wrote layout"
    # First app is the alphabetically ordered Other fixture. Each pinned row
    # disappears from the available list; Pinned synthetic then occupies it.
    settings_click(1179,557)
    settings_click(1179,557)
    shot("pins-added")
    settings_click(544,551) # Move Pinned synthetic before Other fixture
    shot("pins-reordered")
    settings_click(1164,737)
    wait(lambda:layout.exists(),"explicit Settings save wrote layout")
    saved=json.loads(layout.read_text())
    print("SAVED",saved,flush=True)
    assert saved["edge"]=="bottom" and saved["presentation"]=="dock" and not saved["reserve"]
    assert saved["workspaces"]==3 and saved["applets"][0]=="pins"
    assert saved["pins"]==["org.fixture.Pinned.desktop","org.fixture.Other.desktop"],saved
    wait(lambda:snapshot()["mapped_panels"]==1 and snapshot()["panel_rects"][0]["y"]>0,"live replacement panel at bottom")
    shot("dock-saved")
    assert snapshot()["work_height"]==snapshot()["output_height"]
finally:
    settings_app.terminate()
    settings_app.wait(timeout=5)
wait(lambda:not snapshot()["windows"],"Settings closed")
shot("dock-pins")
rect=snapshot()["panel_rects"][0]
from PIL import Image, ImageChops
def changed(name,before="dock-pins"):
    """Bounds of what a click drew above the dock, whatever its exact size."""
    crop=(0,0,state["output_width"],rect["y"])
    first,second=(Image.open(logs/(n+".png")).convert("RGB").crop(crop) for n in (before,name))
    return ImageChops.difference(first,second).getbbox()
# Dock controls open above it and toggle closed from the same button.
app_x,clock_x,dock_y=rect["x"]+175,rect["x"]+rect["width"]-62,rect["y"]+rect["height"]//2
for name,x in (("bottom-launcher",app_x),("bottom-calendar",clock_x)):
    click(x,dock_y)
    wait(lambda:snapshot()["mapped_layers"]==2,name+" opened")
    shot(name)
    left,top,right,bottom=changed(name)
    print(name,(left,top,right,bottom),"dock",rect,flush=True)
    assert top>0 and rect["y"]-24<=bottom<rect["y"],name+" is not attached above the dock"
    if name=="bottom-launcher":
        assert abs(left+right-state["output_width"])<=4,"Apps palette is not centred"
    else:
        assert left<clock_x<right,"calendar is not beside its clock"
    click(x,dock_y)
    wait(lambda:snapshot()["mapped_layers"]==1,name+" toggled closed")
print("PASS dock controls open above the dock, beside their button, and toggle closed")
# An icon theme change reaches the visible pin without a shell restart.
def color_count(name,color):
    image=Image.open(logs/(name+".png")).convert("RGB").crop((rect["x"],rect["y"],rect["x"]+70,rect["y"]+rect["height"]))
    return sum(1 for pixel in image.getdata() if all(abs(p-q)<8 for p,q in zip(pixel,color)))
assert color_count("dock-pins",(255,20,20))>60
settings=root/"config/baby-dragon/settings.json"
settings.write_text(json.dumps({"icon_theme":"fixture-blue"}))
time.sleep(2)
shot("pin-icon-blue")
assert color_count("pin-icon-blue",(20,240,255))>60
print("PASS selected icon theme refreshed the actual pin")
# One click opens a pin, and an impatient double-click does not open it twice.
x,y=rect["x"]+32+offset[0],dock_y+offset[1]
for _ in range(2):
    subprocess.run([os.environ["INPUT"],"click",str(x),str(y)],env=host,check=True,timeout=3)
wait(lambda:len(snapshot()["windows"])==1,"pinned app opened directly")
time.sleep(1)
assert len(snapshot()["windows"])==1 and snapshot()["mapped_layers"]==1,"pin opened twice or asked first"
shot("pinned-app-launched")
# An app that cannot start says why instead of failing silently.
(root/"bin/other").unlink()
click(rect["x"]+100,dock_y)
wait(lambda:snapshot()["mapped_layers"]==2,"failed launch shows its reason")
shot("pinned-app-failed")
assert len(snapshot()["windows"])==1
assert json.loads(layout.read_text())==saved
print("PASS actual Settings draft edits, workspace count, pin add/reorder, explicit Save, live dock replacement and pinned launch")
