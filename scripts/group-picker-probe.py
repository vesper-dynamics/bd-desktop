"""One real grouped-window picker and dock; isolated virtual seat only."""
import json, os, pathlib, socket, subprocess, time, re

root = pathlib.Path(os.environ["TMPROOT"])
assert root.name.startswith("bd-daily-driver-smoke.group-picker.") and os.environ["BD_DAILY_SMOKE"] == "private"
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


apps=[]
ids={}
def launch(name,title,maximized=False):
    app=subprocess.Popen(["foot","-c","/dev/null","-a","org.babydragon.fixture.group","-T",title,
                          *(["--maximized"] if maximized else []),"sh","-c",f"cat > {root/name}"],env=nested,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
    apps.append(app)
    ident=wait(lambda:next((w["id"] for w in snapshot()["windows"] if w["id"] not in ids),None),"actual "+title)
    ids[ident]=(app,name)
    return ident
try:
    state=wait(lambda:(s if (s:=snapshot())["mapped_layers"]==2 else None),"actual Split shell")
    a=launch("alpha","Project files")
    b=launch("beta","System build logs",True)
    assert request({"kind":"activate","id":b})["ok"]
    wait(lambda:next(w for w in snapshot()["windows"] if w["id"]==b)["active"],"second app active")
    wait(lambda:next(w for w in snapshot()["windows"] if w["id"]==b)["placement"]=="maximized","real ordinary max covers dock")
    assert state["work_area"]=={"x":0,"y":0,"width":state["output_width"],"height":state["output_height"]},state
    query=subprocess.Popen(["busctl","--address",os.environ["DBUS_SESSION_BUS_ADDRESS"],"call","org.kde.KWin","/KWin","org.kde.KWin","queryWindowInfo"],stdout=subprocess.PIPE)
    time.sleep(.3)
    key("click",640,400)
    info=query.communicate(timeout=3)[0].decode()
    assert '"caption" s "Baby Dragon nested compositor"' in info
    values={name:float(re.search(rf'"{name}" d (-?[0-9.]+)',info)[1]) for name in ("x","y","width","height")}
    offset=values["x"],values["y"]+values["height"]-state["output_height"]
    def click(x,y): key("click",x+offset[0],y+offset[1])
    def right(x,y): key("right_click",x+offset[0],y+offset[1])
    def motion(x,y): key("motion",x+offset[0],y+offset[1])
    bottom=max(state["panel_rects"],key=lambda r:r["y"])
    dock_x=state["output_width"]/2+10
    dock_y=bottom["y"]+bottom["height"]/2
    baseline=state["mapped_layers"]
    def mapped(count=1): return snapshot()["mapped_layers"]==baseline+count
    def compact():
        # Popover uses the actual dock trigger and bottom work area margin.
        return state["output_height"]-48
    def reveal_dock():
        motion(dock_x,state["output_height"]-1)
        motion(dock_x,dock_y)
    def open_group():
        reveal_dock()
        click(dock_x,dock_y)
        wait(lambda:mapped() and snapshot()["exclusive_layer_focused"],"actual grouped picker opens")
        motion(1000,400)
        time.sleep(.4)
    def active():
        return next((w["id"] for w in snapshot()["windows"] if w["active"]),None)
    row0=compact()-162+48+26
    row1=row0+57
    motion(1000,400)
    shot("group-dodged")
    reveal_dock()
    wait(lambda:mapped(),"dwell opens anchored grouped hover")
    assert not snapshot()["exclusive_layer_focused"] and active()==b, "passive hover stole keyboard"
    shot("group-hover")
    motion(dock_x-60,row0)
    time.sleep(.7)
    assert mapped() and active()==b,"preview did not retain transit into card"
    motion(1000,400)
    wait(lambda:mapped(0),"leaving both closes passive preview")
    shot("group-dodged-after-hover")
    reveal_dock()
    wait(lambda:mapped(),"reveal and hover reopened")
    right(dock_x,dock_y)
    wait(lambda:mapped(),"right click context opens")
    motion(1000,400)
    time.sleep(.5)
    shot("group-context")
    # Group primary click switches context to the compact picker.
    reveal_dock()
    click(dock_x,dock_y)
    wait(lambda:mapped() and snapshot()["exclusive_layer_focused"],"grouped picker replaces context")
    motion(1000,400)
    time.sleep(.5)
    shot("group-picker")
    key("escape")
    wait(lambda:mapped(0) and not snapshot()["exclusive_layer_focused"],"Escape closes picker and returns focus")
    reveal_dock()
    wait(lambda:mapped(),"passive hover on covered dock")
    click(dock_x,dock_y)
    wait(lambda:mapped() and snapshot()["exclusive_layer_focused"],"click promotes hover to one picker")
    motion(1000,400)
    print("PASS anchored group hover above dodged dock, no keyboard steal, retention into panel, leave and click promotion")
    click(dock_x-60,row0)
    wait(lambda:mapped(0),"click first member closes picker")
    first=wait(active,"selected first window active")
    key("files")
    key("enter")
    wait(lambda:(root/ids[first][1]).read_bytes()==b"files\n","first selected window received actual typing")
    open_group()
    click(dock_x-60,row1)
    wait(lambda:mapped(0),"click second member closes picker")
    second=wait(lambda:(current if (current:=active())!=first else None),"distinct second window active")
    key("files")
    key("enter")
    wait(lambda:(root/ids[second][1]).read_bytes()==b"files\n","second selected window received actual typing")
    assert first!=second
    print("PASS actual grouped dock opens compact picker, both separate titles can receive focus and keyboard input")
    open_group()
    click(dock_x+152,row0)
    wait(lambda:len(snapshot()["windows"])==1 and mapped(),"close one member while picker remains")
    time.sleep(.5)
    shot("group-one-after-close")
    survivor=snapshot()["windows"][0]["id"]
    gone=next(i for i in ids if i!=survivor)
    wait(lambda:ids[gone][0].poll() is not None,"chosen fixture process closed")
    assert ids[survivor][0].poll() is None
    row=compact()-105+48+26
    click(dock_x+152,row)
    wait(lambda:not snapshot()["windows"] and mapped(0),"last member closes picker")
    wait(lambda:ids[survivor][0].poll() is not None,"second selected fixture process closed")
    print("PASS actual per-window close, confirmed removal, remaining live member, final dismissal; no context action mixed into primary picker")
finally:
    for app in apps:
        if app.poll() is None:
            app.terminate()
            try: app.wait(timeout=1)
            except subprocess.TimeoutExpired: app.kill();app.wait()
