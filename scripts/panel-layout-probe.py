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
launcher_x=8
launcher_y=area["y"]+4
try:
    from PIL import Image
except ImportError:
    print("Optional launcher alignment pixel check skipped: Pillow unavailable")
else:
    with Image.open(logs/"launcher-column.png") as image:
        image=image.convert("RGB")
        # The launcher is attached to the Applications button at the top-left.
        assert image.getpixel((launcher_x+20,launcher_y+20)) != image.getpixel((launcher_x+20,launcher_y-1)), "launcher not adjacent to panel"
        # Its Preview buttons are inset 8px from the Close column by row padding.
        close_right=launcher_x+522
        close_y=launcher_y+32
        border=image.getpixel((close_right,close_y))
        assert border!=image.getpixel((close_right+1,close_y)), "fixture close border"
        action_right=close_right-8
        for center in (launcher_y+124,launcher_y+166):
            assert image.getpixel((action_right,center))==border, "Preview not right aligned"
            assert image.getpixel((action_right+1,center))!=border, "Preview extends beyond column"
        print("PASS differently sized launcher titles share a flush-right Preview column")
assert not snapshot()["windows"],"opening launcher unexpectedly launched an app"
click(launcher_x+494,launcher_y+31)
wait(lambda:snapshot()["mapped_layers"]==1,"launcher closed")
# A secondary control toggles its own anchored menu, without a window launch.
clock_x=state["output_width"]-122
click(clock_x,22)
wait(lambda:snapshot()["mapped_layers"]==2,"calendar opened")
shot("top-calendar")
click(clock_x,22)
wait(lambda:snapshot()["mapped_layers"]==1,"calendar toggled closed")
# The fixed Layout button sits at the trailing right edge.
click(state["output_width"]-40,22)
wait(lambda:snapshot()["mapped_layers"]==2,"real layout editor mapped")
shot("layout-editor")
# The larger layout editor is attached to the trailing panel control.
old_layout_x=area["x"]+(area["width"]-820)//2
old_layout_y=area["y"]+(area["height"]-610)//2
layout_x=state["output_width"]-820-8
layout_y=area["y"]+4
def layout_click(x,y):
    click(x-old_layout_x+layout_x,y-old_layout_y+layout_y)
# First six keyboard-focusable controls: Close, Top, Bottom, Panel, Dock, Reserve.
for _ in range(3):key("tab")
key("enter") # Bottom draft
for _ in range(2):key("tab")
key("enter") # Dock draft
key("tab");key("enter") # non-reserving draft
assert not layout.exists(),"draft unexpectedly wrote layout"
# Move pin applet ahead of task strip; remove and add back tray.
for y in (436,402,368):layout_click(649,y)
layout_click(757,572)
shot("layout-applet-reordered")
layout_click(904,392)
layout_click(371,253)
shot("pin-page")
layout_click(1005,374)
layout_click(1005,374)
shot("pins-added")
layout_click(477,368)
shot("pins-reordered")
# Save by direct deliberate click in the editor footer; screenshot is synthetic.
layout_click(990,700)
wait(lambda:layout.exists(),"explicit save wrote layout")
saved=json.loads(layout.read_text())
assert saved["edge"]=="bottom" and saved["presentation"]=="dock" and not saved["reserve"]
assert saved["applets"][0]=="pins" and saved["applets"][-1]=="tray"
assert saved["pins"]==["org.fixture.Pinned.desktop","org.fixture.Other.desktop"],saved
wait(lambda:snapshot()["mapped_panels"]==1 and snapshot()["panel_rects"][0]["y"]>0,"live replacement panel at bottom")
shot("dock-saved")
assert snapshot()["work_height"]==snapshot()["output_height"]
layout_y=4 # reservation has moved from top to bottom
click(layout_x+760,layout_y+30)
wait(lambda:snapshot()["mapped_layers"]==1,"layout editor closed")
shot("dock-pins")
rect=snapshot()["panel_rects"][0]
# Real bottom dock origin includes its centering offset. Open and close the
# Applications menu directly, then check the trailing calendar control.
app_x=rect["x"]+228
click(app_x,rect["y"]+22)
wait(lambda:snapshot()["mapped_layers"]==2,"bottom dock launcher opened")
shot("bottom-launcher")
click(app_x,rect["y"]+22)
wait(lambda:snapshot()["mapped_layers"]==1,"bottom dock launcher toggled closed")
clock_x=rect["x"]+rect["width"]-120
click(clock_x,rect["y"]+22)
wait(lambda:snapshot()["mapped_layers"]==2,"bottom dock calendar opened")
shot("bottom-calendar")
click(clock_x,rect["y"]+22)
wait(lambda:snapshot()["mapped_layers"]==1,"bottom dock calendar toggled closed")
# Earlier menu geometry and a real image prove both edge and dock offset.
try:
    from PIL import Image
except ImportError:
    pass
else:
    for name,x,y,w,h in (
        ("top-calendar",state["output_width"]-360-8,48,360,370),
        ("bottom-launcher",app_x-270,state["output_height"]-48-460,540,460),
        ("bottom-calendar",min(clock_x-180,state["output_width"]-360-8),state["output_height"]-48-370,360,370),
    ):
        image=Image.open(logs/(name+".png")).convert("RGB")
        assert image.getpixel((x+w//2,y)) != image.getpixel((x+w//2,y-1)), f"{name} top edge"
        assert image.getpixel((x+w//2,y+h-1)) != image.getpixel((x+w//2,y+h)), f"{name} bottom edge"
    print("PASS top and bottom controls open at their own edge and dock offset")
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
    pin_x=max(8,min(state["output_width"]-540-8,rect["x"]+28-270))
    pin_y=state["output_height"]-48-460
    old_pin_x=(state["output_width"]-540)//2
    old_pin_y=(state["output_height"]-460)//2
    review_region=(385-old_pin_x+pin_x,274-old_pin_y+pin_y,427-old_pin_x+pin_x,315-old_pin_y+pin_y)
    assert color_count("pin-review",panel_region,(255,20,20))>60
    assert color_count("pin-review",review_region,(255,20,20))>60
    assert color_count("pin-review-icon-blue",panel_region,(20,240,255))>60
    assert color_count("pin-review-icon-blue",review_region,(20,240,255))>60
    print("PASS selected icon theme refreshed actual pin and open launcher")
pin_x=max(8,min(state["output_width"]-540-8,rect["x"]+28-270))
pin_y=state["output_height"]-48-460
click(817-(state["output_width"]-540)//2+pin_x,555-(state["output_height"]-460)//2+pin_y)
wait(lambda:len(snapshot()["windows"])==1,"explicit Launch selected mapped synthetic pinned app")
shot("pinned-app-launched")
assert json.loads(layout.read_text())==saved
print("PASS actual draft edits, applet add/remove/reorder, pin add/reorder, explicit Save and live bottom dock replacement, pin review and distinct launch")
