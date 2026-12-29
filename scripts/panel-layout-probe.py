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
# The two differently sized fixture titles must share one trailing action
# column when actually rendered by the nested launcher.
click(60,22)
wait(lambda:snapshot()["mapped_layers"]==2,"real launcher mapped")
shot("launcher-column")
area=state["work_area"]
launcher_x=area["x"]+(area["width"]-540)//2
launcher_y=area["y"]+(area["height"]-460)//2
try:
    from PIL import Image
except ImportError:
    print("Optional launcher alignment pixel check skipped: Pillow unavailable")
else:
    with Image.open(logs/"launcher-column.png") as image:
        image=image.convert("RGB")
        # The 540x460 launcher is centered in the logical work area.
        # Its Preview buttons are inset 8px from the Close column by row padding.
        close_right=launcher_x+523
        close_y=launcher_y+31
        border=image.getpixel((close_right,close_y))
        assert border!=image.getpixel((close_right+1,close_y)), "fixture close border"
        action_right=close_right-8
        for center in (launcher_y+123,launcher_y+165):
            assert image.getpixel((action_right,center))==border, "Preview not right aligned"
            assert image.getpixel((action_right+1,center))!=border, "Preview extends beyond column"
        print("PASS differently sized launcher titles share a flush-right Preview column")
assert not snapshot()["windows"],"opening launcher unexpectedly launched an app"
click(launcher_x+494,launcher_y+31)
wait(lambda:snapshot()["mapped_layers"]==1,"launcher closed")
# The fixed Layout button sits at the trailing right edge.
click(state["output_width"]-40,22)
wait(lambda:snapshot()["mapped_layers"]==2,"real layout editor mapped")
shot("layout-editor")
# First six keyboard-focusable controls: Close, Top, Bottom, Panel, Dock, Reserve.
for _ in range(3):key("tab")
key("enter") # Bottom draft
for _ in range(2):key("tab")
key("enter") # Dock draft
key("tab");key("enter") # non-reserving draft
assert not layout.exists(),"draft unexpectedly wrote layout"
# Move pin applet ahead of task strip; remove and add back tray.
for y in (436,402,368):click(649,y)
click(757,572)
shot("layout-applet-reordered")
click(904,392)
click(371,253)
shot("pin-page")
click(1005,374)
click(1005,374)
shot("pins-added")
click(477,368)
shot("pins-reordered")
# Save by direct deliberate click in the editor footer; screenshot is synthetic.
click(990,700)
wait(lambda:layout.exists(),"explicit save wrote layout")
saved=json.loads(layout.read_text())
assert saved["edge"]=="bottom" and saved["presentation"]=="dock" and not saved["reserve"]
assert saved["applets"][0]=="pins" and saved["applets"][-1]=="tray"
assert saved["pins"]==["org.fixture.Pinned.desktop","org.fixture.Other.desktop"],saved
wait(lambda:snapshot()["mapped_panels"]==1 and snapshot()["panel_rects"][0]["y"]>0,"live replacement panel at bottom")
shot("dock-saved")
assert snapshot()["work_height"]==snapshot()["output_height"]
click(990,125)
wait(lambda:snapshot()["mapped_layers"]==1,"layout editor closed")
shot("dock-pins")
rect=snapshot()["panel_rects"][0]
click(rect["x"]+28,rect["y"]+22)
wait(lambda:snapshot()["mapped_layers"]==2,"pinned app review opened")
assert not snapshot()["windows"],"pin opened without explicit launch"
shot("pin-review")
# Change only the approved synthetic XDG icon theme in the disposable settings
# directory while both the panel and preview remain visible.
settings=root/"config/baby-dragon/settings.json"
settings.write_text(json.dumps({"icon_theme":"fixture-blue"}))
time.sleep(2)
shot("pin-review-icon-blue")
try:
    from PIL import Image
except ImportError:
    print("Optional screenshot pixel checks skipped: Pillow unavailable")
else:
    def color_count(name,region,color):
        image=Image.open(logs/(name+".png")).convert("RGB").crop(region)
        return sum(1 for pixel in image.getdata() if all(abs(p-q)<8 for p,q in zip(pixel,color)))
    panel_region=(rect["x"],rect["y"],rect["x"]+70,rect["y"]+44)
    review_region=(385,274,427,315)
    assert color_count("pin-review",panel_region,(255,20,20))>60
    assert color_count("pin-review",review_region,(255,20,20))>60
    assert color_count("pin-review-icon-blue",panel_region,(20,240,255))>60
    assert color_count("pin-review-icon-blue",review_region,(20,240,255))>60
    print("PASS selected icon theme refreshed actual pin and open launcher")
click(817,555)
wait(lambda:len(snapshot()["windows"])==1,"explicit Launch selected mapped synthetic pinned app")
shot("pinned-app-launched")
assert json.loads(layout.read_text())==saved
print("PASS actual draft edits, applet add/remove/reorder, pin add/reorder, explicit Save and live bottom dock replacement, pin review and distinct launch")
