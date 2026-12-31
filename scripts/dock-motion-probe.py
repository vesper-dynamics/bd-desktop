"""Measure the dock magnification in an isolated KWin seat; no host interaction."""
import json, os, pathlib, re, socket, subprocess, time
root=pathlib.Path(os.environ["TMPROOT"])
assert root.name.startswith("bd-panel-layout-smoke.") and os.environ["BD_LAYOUT_SMOKE"]=="private"
logs=pathlib.Path(os.environ["LOGS"])
host=dict(os.environ,WAYLAND_DISPLAY="bd-host")
nested=dict(os.environ,WAYLAND_DISPLAY="bd-dragon-1")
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
wait(lambda:snapshot()["mapped_layers"] >= 2, "both Split surfaces")
state=snapshot()
query=subprocess.Popen(["busctl","--address",os.environ["DBUS_SESSION_BUS_ADDRESS"],"call","org.kde.KWin","/KWin","org.kde.KWin","queryWindowInfo"],stdout=subprocess.PIPE)
time.sleep(.3)
key("click",720,450)
info=query.communicate(timeout=3)[0].decode()
assert '"caption" s "Baby Dragon nested compositor"' in info
values={name:float(re.search(rf'"{name}" d (-?[0-9.]+)',info)[1]) for name in ("x","y","width","height")}
offset=(values["x"],values["y"]+values["height"]-state["output_height"])
def move(x,y):key("motion",x+offset[0],y+offset[1])
def click(x,y):key("click",x+offset[0],y+offset[1])
from PIL import Image
colors={"red":(255,0,0),"green":(0,128,0),"blue":(0,0,255),"yellow":(255,255,0)}
def bounds(name):
    with Image.open(logs/(name+".png")) as source:
        im=source.convert("RGB")
        # Restrict to dock only; wallpaper and pointer are irrelevant.
        by_color={}
        for color,rgb in colors.items():
            points=[(x,y) for y in range(im.height-60,im.height) for x in range(im.width) if im.getpixel((x,y))==rgb]
            assert points,(name,color)
            xs,ys=zip(*points)
            by_color[color]=(min(xs),min(ys),max(xs)+1,max(ys)+1)
        return by_color
def center(rect):return ((rect[0]+rect[2])/2,(rect[1]+rect[3])/2)
def width(rect):return rect[2]-rect[0]
move(720,450)
shot("dock-rest")
rest=bounds("dock-rest")
print("rest",rest,flush=True)
x,y=center(rest["green"])
move(x,y)
shot("dock-hover")
hover=bounds("dock-hover")
print("hover",hover,flush=True)
assert width(hover["green"]) >= width(rest["green"])+4
assert width(hover["red"]) > width(rest["red"])
assert width(hover["blue"]) > width(rest["blue"])
assert width(hover["yellow"]) == width(rest["yellow"])
for k in colors:
    assert abs(center(rest[k])[0]-center(hover[k])[0])<=1
    assert abs(center(rest[k])[1]-center(hover[k])[1])<=1
# Slide to the adjacent target and verify the ripple follows.
bx,by=center(rest["blue"])
move(bx,by)
shot("dock-slide")
slide=bounds("dock-slide")
assert width(slide["blue"]) >= width(rest["blue"])+4
assert width(slide["green"]) > width(rest["green"])
assert width(slide["yellow"]) > width(rest["yellow"])
assert width(slide["red"]) == width(rest["red"])
# Click at the original position, even when icons have grown.
click(bx,by)
wait(lambda:snapshot()["mapped_layers"]==3,"unchanged dock click target opened pin review")
assert not snapshot()["windows"]
move(720,450)
shot("dock-leave")
assert bounds("dock-leave")==rest
print("PASS real magnification ripple, stable icon centers, unchanged click and leave",flush=True)
