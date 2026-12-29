"""Private actual shell and synthetic app windows; no host input or titles."""
import json, os, pathlib, socket, subprocess, time
root = pathlib.Path(os.environ["TMPROOT"])
assert root.name.startswith("bd-overview-smoke.") and os.environ["BD_OVERVIEW_SMOKE"] == "private"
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
def key(command):
    subprocess.run([os.environ["INPUT"],command],env=host,check=True,timeout=3)
    time.sleep(.25)
def app(title,color):
    return subprocess.Popen(["foot","-c","/dev/null","-T",title,"-o",f"colors-dark.background={color}","/usr/bin/sleep","50"],env=nested,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
def windows_in(n):
    return [w for w in snapshot()["windows"] if w["workspace"]==n]
def layers(n):
    return snapshot()["mapped_layers"]==n
apps=[]
try:
    wait(lambda:layers(1),"panel mapped")
    work_height=snapshot()["work_height"]
    assert snapshot()["tiling"] == [False]*4, "floating default"
    apps.append(app("Overview synthetic A","782844"))
    a=wait(lambda:windows_in(0),"fixture A window")[0]["id"]
    apps.append(app("Overview synthetic B","285a78"))
    wait(lambda:len(windows_in(0))==2,"fixture B window")
    b=next(w["id"] for w in windows_in(0) if w["id"]!=a)
    assert request({"kind":"workspace","index":1})["ok"]
    apps.append(app("Overview synthetic C","1c684c"))
    c=wait(lambda:windows_in(1),"fixture C window")[0]["id"]
    assert request({"kind":"workspace","index":0})["ok"]
    assert all(w["geometry"] for w in snapshot()["windows"])
    key("overview")
    wait(lambda:layers(2),"global keyboard shortcut mapped overview")
    assert snapshot()["work_height"]==work_height
    assert snapshot()["exclusive_layer_focused"]
    shot("overview-floating")
    key("escape")
    wait(lambda:layers(1),"Escape closed keyboard-focused overview")
    assert not snapshot()["exclusive_layer_focused"]
    key("tiling")
    wait(lambda:snapshot()["tiling"][0],"global tiling key")
    wait(lambda:all(w["tiled"] for w in windows_in(0)),"actual window layout")
    key("overview")
    wait(lambda:layers(2),"overview reopened")
    shot("overview-tiled")
    # Actual shell receives keyboard Tab and Enter. The first Close control
    # is tabbable from the root; verify independent of pointer injection.
    key("tab")
    shot("overview-keyboard-focus")
    key("enter")
    wait(lambda:layers(1),"keyboard activation of close")
    # Deliberate UI layout toggle using ordinary keyboard traversal.
    key("overview")
    wait(lambda:layers(2),"overview for UI tiling")
    for _ in range(3):key("tab")
    key("enter")
    wait(lambda:not snapshot()["tiling"][0],"overview tiling button disabled current policy")
    key("escape")
    wait(lambda:layers(1),"overview closed")
    key("tiling")
    wait(lambda:snapshot()["tiling"][0],"global tiling restored")
    # Select the first actual window by Tab+Enter, then navigate to explicit
    # Move to 3. No synthetic JSON action is injected for this operation.
    key("overview")
    wait(lambda:layers(2),"overview for UI move")
    for _ in range(4):key("tab")
    key("enter")
    shot("overview-selected")
    for _ in range(11):key("tab")
    key("enter")
    wait(lambda:any(w["id"]==a for w in windows_in(2)),"overview moved selected window to workspace 3")
    key("escape")
    wait(lambda:layers(1),"overview closed after UI move")
    # Select actual window C in workspace 2 and activate its Focus button.
    # This is a real shell operation, not direct authenticated test mutation.
    key("overview")
    wait(lambda:layers(2),"overview for UI focus")
    for _ in range(7):key("tab")
    key("enter")
    for _ in range(6):key("tab")
    key("enter")
    wait(lambda:snapshot()["workspace"]==1 and any(w["id"]==c and w["active"] for w in windows_in(1)),"actual UI focused window")
    wait(lambda:layers(1),"focus confirmation closed overview")
    key("overview")
    wait(lambda:layers(2),"updated actual workspace overview")
    shot("overview-moved")
    key("overview")
    wait(lambda:layers(1),"global shortcut closed overview")
    # Choose the first card's deliberate switch action from keyboard.
    key("overview")
    wait(lambda:layers(2),"overview for UI workspace switch")
    for _ in range(2):key("tab")
    key("enter")
    wait(lambda:snapshot()["workspace"]==0 and layers(1),"UI switched workspace and closed")
    assert snapshot()["tiling"]==[True,False,False,False]
    print("PASS real overview global toggle/Escape/Tab+Enter, actual UI tiling/move/focus/switch, window geometry and non-reserving layer")
finally:
    for child in apps:
        child.terminate()
        try: child.wait(timeout=1)
        except subprocess.TimeoutExpired: child.kill();child.wait()
