"""Private test proxy: preserve actual compositor state; inject one synthetic key."""
import json, os, pathlib, secrets, socket, subprocess
root = pathlib.Path(os.environ["TMPROOT"])
assert root.as_posix().startswith("/tmp/bd-appearance-smoke.")
assert os.environ["BD_APPEARANCE_SMOKE"] == "private"
actual = os.environ["BD_CONTROL_SOCKET"]
actual_token = os.environ["BD_CONTROL_TOKEN"]
# Never print the bearer; both files/socket only exist in the private tmpfs.
credential = root / "actual-control"
credential.write_text(json.dumps([actual, actual_token]))
credential.chmod(0o600)
path = root / "run" / ("bd-control-" + secrets.token_hex(8))
token = secrets.token_hex(24)
server = socket.socket(socket.AF_UNIX)
server.bind(str(path))
path.chmod(0o600)
server.listen()
server.settimeout(.15)
app = subprocess.Popen(
    [os.environ["DESKTOP"], "--panel", "--reserve", "--background", "--live-tasks", "--system-status"] + (["--audio-controls"] if os.environ["AUDIO_MODE"] == "--audio-controls" else []),
    env=dict(os.environ, BD_CONTROL_SOCKET=str(path), BD_CONTROL_TOKEN=token))
try:
    while app.poll() is None:
        try:
            conn, _ = server.accept()
        except TimeoutError:
            continue
        with conn:
            conn.settimeout(1)
            try:
                raw = conn.makefile("rb").readline(4097)
                request = json.loads(raw)
                if request.get("token") != token or len(raw) > 4096:
                    continue
                request["token"] = actual_token
                with socket.socket(socket.AF_UNIX) as upstream:
                    upstream.settimeout(1)
                    upstream.connect(actual)
                    upstream.sendall(json.dumps(request).encode() + b"\n")
                    response = json.loads(upstream.makefile("rb").readline(65537))
                event = root / "volume-fixture"
                if request["action"]["kind"] == "poll_media" and response.get("ok") and event.exists():
                    key = event.read_text() or "volume_mute"
                    event.unlink()
                    assert key in ("volume_mute", "volume_up", "volume_down")
                    response["media_keys"] = [key]
                conn.sendall(json.dumps(response).encode() + b"\n")
            except (OSError, ValueError, KeyError):
                continue
finally:
    if app.poll() is None:
        app.terminate()
        app.wait(timeout=2)
    server.close()
