"""Assert actual private panel/workspace layers and read-only key OSD."""
import json, os, pathlib, socket, subprocess, time
root = pathlib.Path(os.environ["TMPROOT"])
assert root.as_posix().startswith("/tmp/bd-appearance-smoke.")
assert os.environ["BD_APPEARANCE_SMOKE"] == "private"
logs = pathlib.Path(os.environ["LOGS"])
capture_env = dict(os.environ, WAYLAND_DISPLAY="bd-dragon-1", BD_APPEARANCE_CAPTURE="private")
def wait(test, name, timeout=8):
    deadline = time.monotonic()+timeout
    while time.monotonic()<deadline:
        try:
            value=test()
            if value:
                return value
        except (OSError, ValueError):
            pass
        time.sleep(.10)
    raise AssertionError(name)

def request(action):
    path, token = json.loads((root/"actual-control").read_text())
    with socket.socket(socket.AF_UNIX) as stream:
        stream.settimeout(.8)
        stream.connect(path)
        stream.sendall(json.dumps({"version":1,"token":token,"action":action}).encode()+b"\n")
        return json.loads(stream.makefile("rb").readline())

def layers(n):
    state=request({"kind":"snapshot"})
    return state["ok"] and state["mapped_layers"] == n

def shot(name):
    path=logs/(name+".png")
    subprocess.run([os.environ["CAPTURE"],str(path)],env=capture_env,check=True,timeout=3)
    return path

def pixels(choice, path):
    return subprocess.run([os.environ["FIXTURE"],"check",choice,str(path)],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL).returncode==0

wait(lambda:layers(2),"panel and wallpaper layers")
assert request({"kind":"snapshot"})["work_height"] < request({"kind":"snapshot"})["output_height"]
wait(lambda:pixels("first",shot("wallpaper-first")),"first wallpaper")
assert request({"kind":"workspace","index":1})["workspace"]==1
wait(lambda:layers(3),"workspace OSD")
assert pixels("osd",shot("workspace-osd")), "workspace OSD placement"
wait(lambda:layers(2),"workspace OSD expired")
# The proxy injects exactly one authorized synthetic compositor volume event;
# the real desktop path requests wpctl read-only and renders the fresh result.
(root/"volume-fixture").touch()
wait(lambda:layers(3),"volume OSD")
assert pixels("osd",shot("volume-osd")), "volume OSD placement"
wait(lambda:layers(2),"volume OSD expired")
assert (root/"audio-reads").exists()
assert not (root/"unexpected-audio-write").exists()
if os.environ["AUDIO_MODE"] == "--audio-controls":
    assert (root/"audio-state").read_text() == "73 0"
    (root/"volume-fixture").write_text("volume_up")
    wait(lambda:layers(3),"volume up OSD")
    assert pixels("osd",shot("volume-up-osd"))
    wait(lambda:layers(2),"volume up expired")
    assert (root/"audio-state").read_text() == "78 0"
    (root/"ambiguous-sink").touch()
    (root/"volume-fixture").write_text("volume_down")
    wait(lambda:layers(3),"ambiguous sink OSD")
    assert pixels("osd",shot("ambiguous-audio-osd"))
    wait(lambda:layers(2),"ambiguous sink expired")
    assert (root/"audio-writes").read_text() == "mute 42 0\nvolume 42 78\n"
    assert not (root/"unexpected-audio-write").exists()
else:
    assert not (root/"audio-writes").exists()
subprocess.run([os.environ["FIXTURE"],"set","second"],check=True)
wait(lambda:pixels("second",shot("wallpaper-second")),"live replacement")
(root/"second.png").write_bytes(b"invalidated fixture")
wait(lambda:pixels("fallback",shot("wallpaper-fallback")),"revoked image fallback")
print("PASS actual private wallpaper replacement/revocation, workspace OSD/expiry, routed synthetic audio fixture mode " + os.environ["AUDIO_MODE"])
