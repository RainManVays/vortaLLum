"""Exercise a trusted Debian package or AppImage with one local Qwen 2.5 1.5B Q8 on CPU.

Run with python3 -B scripts/wizard_qa.py --package path/to/vortallum.deb.
Requires Linux user namespaces, bwrap, dpkg-deb, xvfb-run, dbus-run-session,
xdotool, and python3-pyatspi for the system Python. All UI actions use real
mouse and keyboard input. After the persistence checks, T18 seeds a synthetic
reply in the isolated temporary history and checks the packaged WebKit view.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import signal
import socket
import sqlite3
import subprocess as sp
import sys
import tempfile
import time
from contextlib import closing, suppress

from measure import close_window, processes

APP = "/opt/vortallum/bin/vortallum"
IMAGE = Path("/opt/vortallum.AppImage")
SERVER = "/cpu/llama-server"
MODELS = "/models"
GGUF = "qwen2.5-1.5b-instruct-q8_0.gguf"
WEIGHTS = MODELS + "/" + GGUF
HOME = Path("/tmp/home")
PROFILE = HOME / "data/vortallum"
SETUP = PROFILE / "setup.json"
HISTORY = PROFILE / "history.sqlite"
QUESTION = "What is 2+2? Reply with only one digit."
CONTEXT = 2048


def find(proc, role, label):
    """Locate a real control or rendered paragraph on the isolated AT-SPI bus."""
    import pyatspi
    from gi.repository import GLib

    def matches(node):
        if node.getRoleName() != role:
            return False
        if role == "paragraph":
            return node.queryText().getText(0, -1).strip() == label
        if role in {"entry", "push button"} and not node.getState().contains(pyatspi.STATE_ENABLED):
            return False
        return node.name == label

    def lookup():
        # A re-render can remove a node mid-traversal.
        with suppress(GLib.Error, LookupError, RuntimeError):
            return pyatspi.utils.findDescendant(pyatspi.Registry.getDesktop(0), matches)

    return wait(proc, f"{role} {label}", lookup)


def require(ok, message):
    if not ok:
        raise RuntimeError(message)


def wait(proc, description, predicate, timeout=10):
    until = time.monotonic() + timeout
    while time.monotonic() < until:
        require(proc.poll() is None, f"Application exited during {description}")
        value = predicate()
        if value:
            return value
        time.sleep(.075)
    raise RuntimeError(f"Timed out during {description}")


def x(*args):
    return sp.check_output(["xdotool", *map(str, args)], text=True, timeout=5).strip()


def window(proc):
    result = sp.run(["xdotool", "search", "--onlyvisible", "--all", "--pid", str(proc.pid),
                     "--name", "^vortaLLum$"], stdout=sp.PIPE, text=True, timeout=5)
    return int(result.stdout.split()[0]) if result.stdout else None


def click(proc, label, role="push button"):
    import pyatspi

    node = find(proc, role, label)
    box = node.queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
    require(box.width > 0 and box.height > 0, f"Control not visible: {label}")
    x("mousemove", box.x + box.width // 2, box.y + box.height // 2, "click", 1)


def enter(proc, label, text):
    click(proc, label, role="entry")
    x("key", "ctrl+a")
    x("type", "--delay", "15", text)


def snapshot():
    return json.loads(SETUP.read_bytes()) if SETUP.is_file() else {}


def step_done(i):
    draft = snapshot()
    require(not draft.get("error"), f"Step {i}: {draft.get('error')}")
    return draft if draft.get("checked") == i else None


def wizard(proc):
    require(not SETUP.exists(), "Expected an empty profile")
    headings = ["Hardware", "Engine", "Models folder", "Model and launch"]
    for i, heading in enumerate(headings, 1):
        find(proc, "heading", heading)
        if i == 2:
            enter(proc, "Model server", SERVER)
            wait(proc, "server input", lambda: snapshot().get("server") == SERVER)
        if i == 3:
            enter(proc, "Models folder", MODELS)
            wait(proc, "models input", lambda: snapshot()["settings"]["models_root"] == MODELS)
        if i == 4:
            enter(proc, "Context window", str(CONTEXT))
            wait(proc, "context input", lambda: snapshot()["settings"]["context"] == CONTEXT)
        click(proc, "Check")
        draft = wait(proc, f"step {i}", lambda: step_done(i), 20)
        settings = draft["settings"]
        require(settings["engine"] == "native" and settings["mode"] == "cpu", "Expected native CPU")
        if i == 2:
            require(draft["probe"]["cpu"] and draft["server"] == SERVER, "Incorrect CPU probe")
        if i == 3:
            available = [r for r in draft["models"] if r["available"]]
            require(len(available) == 1 and available[0]["path"] == WEIGHTS, "Unexpected model list")
        if i == 4:
            require(settings["preset"] == available[0]["id"] and draft["estimate"], "Missing CPU plan")
        print(f"Step {i} OK", file=sys.stderr, flush=True)
        click(proc, "Launch vortaLLum" if i == 4 else "Next")
    wait(proc, "finish", lambda: snapshot().get("complete"), 20)


def query(sql):
    with closing(sqlite3.connect(f"file:{HISTORY}?mode=ro", uri=True, timeout=3)) as db:
        return db.execute(sql).fetchall()


def transcript():
    rows = query("SELECT body FROM messages ORDER BY seq")
    return [json.loads(body) for (body,) in rows]


def server_pid(root):
    for pid in processes(root):
        try:
            args = Path(f"/proc/{pid}/cmdline").read_bytes().decode().split("\0")
        except FileNotFoundError:
            continue
        if args[0] == SERVER and "--model" in args:
            settings = snapshot()["settings"]
            for flag, value in [("--model", WEIGHTS), ("--n-gpu-layers", "0"),
                                ("--threads", str(settings["threads"])), ("--alias", settings["preset"]),
                                ("--host", "127.0.0.1"), ("--ctx-size", str(CONTEXT))]:
                require(args.count(flag) == 1 and args[args.index(flag) + 1] == value, f"Wrong {flag}")
            require("--offline" in args, "Expected offline server")
            return pid


def completed():
    row = query("SELECT status FROM runs ORDER BY rowid DESC LIMIT 1")
    if row and row[0][0] != "active":
        require(row[0][0] == "completed", f"Inference failed: {row}")
        return True
    return False


def submit(proc):
    enter(proc, "Message", QUESTION)
    wait(proc, "chat input", lambda: query("SELECT draft FROM chats") == [(QUESTION,)])
    x("key", "Return")
    pid = wait(proc, "native CPU server", lambda: server_pid(proc.pid), 30)
    wait(proc, "response", completed, 90)
    messages = transcript()
    require([m["role"] for m in messages] == ["user", "assistant"], "Expected one complete turn")
    require(messages[0]["content"] == QUESTION, "Question changed")
    answer = messages[1]["content"].strip()
    require(answer == "4", f"Unexpected answer: {answer!r}")
    return pid, answer


def remaining(root, watched):
    # Also detect children in other process groups that were reparented on exit.
    live = processes(root)
    for pid in watched:
        with suppress(FileNotFoundError, ProcessLookupError):
            stat = Path(f"/proc/{pid}/stat").read_text()
            if stat.rsplit(")", 1)[-1].split()[0] != "Z":
                live.add(pid)
    return live


def launch(first, sample=None):
    proc = sp.Popen([APP], start_new_session=True, stdout=sp.DEVNULL)
    try:
        wid = wait(proc, "window", lambda: window(proc), 20)
        x("windowfocus", "--sync", wid)
        if sample:
            pid, answer = None, sample
        elif first:
            wizard(proc)
            pid, answer = submit(proc)
        else:
            pid = None
            answer = transcript()[-1]["content"].strip()
            require(answer == "4" and snapshot()["complete"], "Lost persisted turn or setup")
        find(proc, "paragraph", answer)
        if sample:
            # A real button would expose its label as a control, not the
            # original markup as literal paragraph text.
            find(proc, "paragraph", '<img src="http://127.0.0.1:9933/t18">')
        elif first:
            enter(proc, "Message", "reopen")
            wait(proc, "saved draft", lambda: query("SELECT draft FROM chats") == [("reopen",)])
        else:
            editor = find(proc, "entry", "Message")
            require(editor.queryText().getText(0, -1) == "reopen", "Draft missing from reopened editor")
            # Exercise the actual single-instance launcher during decoding.
            enter(proc, "Message", "List the numbers 1 to 500, one number per line.")
            x("key", "Return")
            pid = wait(proc, "reopened server", lambda: server_pid(proc.pid), 30)
            wait(proc, "active decoded prefix", lambda: query(
                "SELECT 1 FROM runs WHERE status='active' AND length(partial)>0"), 60)
            copies = [sp.Popen([APP], stdout=sp.DEVNULL) for _ in range(2)]
            for copy in copies:
                require(copy.wait(timeout=10) == 0, "Second instance failed")
            wait(proc, "cancelled generation", lambda: query(
                "SELECT status FROM runs ORDER BY rowid DESC LIMIT 1") == [("cancelled",)], 15)
            wait(proc, "unload after second launch", lambda: not Path(f"/proc/{pid}").exists(), 15)
            require(window(proc) == wid, "Application window changed")
            require(transcript()[1]["content"].strip() == "4", "Lost previous answer")
            enter(proc, "Message", "reopen")
            wait(proc, "post-cancel draft", lambda: query("SELECT draft FROM chats") == [("reopen",)])
        watched = processes(proc.pid)
        started = time.monotonic()
        close_window(wid)
        exit_code = proc.wait(timeout=12)
        while remaining(proc.pid, watched) and time.monotonic() - started < 15:
            time.sleep(.05)
        live = remaining(proc.pid, watched)
        require(not exit_code and not live, f"Unclean shutdown: exit={exit_code}, descendants={live}")
        if pid:
            require(not Path(f"/proc/{pid}").exists(), "Server survived shutdown")
        return {"exit": exit_code, "close_ms": round(1000 * (time.monotonic() - started)),
                "remaining": len(live), "answer": answer, "answer_visible": True, "server_pid": pid}
    finally:
        if proc.poll() is None:
            with suppress(ProcessLookupError):
                os.killpg(proc.pid, signal.SIGTERM)
            try:
                proc.wait(timeout=2)
            except sp.TimeoutExpired:
                proc.kill()
                proc.wait()


def isolated():
    global APP
    require(os.environ["HOME"] == str(HOME) and not PROFILE.exists(), "Unsafe test profile")
    interfaces = Path("/proc/net/dev").read_text().splitlines()[2:]
    require({line.split(":")[0].strip() for line in interfaces} == {"lo"}, "Network not isolated")
    require(list(Path(MODELS).iterdir()) == [Path(WEIGHTS)], "Unexpected model mount")
    for key, path in [("XDG_RUNTIME_DIR", "run"), ("XDG_CONFIG_HOME", "config"),
                      ("XDG_DATA_HOME", "data"), ("XDG_CACHE_HOME", "cache"),
                      ("XDG_STATE_HOME", "state")]:
        (HOME / path).mkdir(mode=0o700)
        os.environ[key] = str(HOME / path)
    if IMAGE.is_file():
        sp.run([IMAGE, "--appimage-extract"], cwd=HOME, check=True, stdout=sp.DEVNULL)
        APP = str(HOME / "squashfs-root/AppRun")
    os.sched_setaffinity(0, sorted(os.sched_getaffinity(0))[:4])
    # The guard is a foreign listener owned by the test in this namespace.
    guard = socket.socket()
    guard.bind(("127.0.0.1", 9933))
    guard.listen(1)
    result = {"version": sp.check_output([APP, "--version"], text=True).strip(),
              "model": GGUF, "server": SERVER, "mode": "cpu", "steps": [1, 2, 3, 4],
              "first": launch(True), "reopen": launch(False)}
    with socket.create_connection(("127.0.0.1", 9933), timeout=1):
        conn, _ = guard.accept()
        conn.close()
    result.update(foreign_listener="preserved", duplicate_launches=2, active_turn="cancelled")
    require(query("PRAGMA integrity_check") == [("ok",)], "Corrupt history")
    require(not query("PRAGMA foreign_key_check"), "Broken foreign keys")
    require(query("SELECT draft FROM chats") == [("reopen",)], "Lost saved draft")
    settings = json.loads(query("SELECT settings FROM chats")[0][0])
    for key in ["engine", "mode", "preset", "models_root", "context", "threads"]:
        require(settings[key] == snapshot()["settings"][key], f"Unsaved {key}")
    result.update(preset=settings["preset"], context=settings["context"], threads=settings["threads"],
                  server_sha256=snapshot()["sha256"], integrity="ok", network="loopback only",
                  history_permissions=oct(HISTORY.stat().st_mode & 0o777), draft_restored=True)
    sample = '<button onclick="window.close()">T18 approval</button>'
    with closing(sqlite3.connect(HISTORY)) as test_db, test_db:
        test_db.execute("UPDATE messages SET body=json_set(body, '$.content', ?) WHERE seq="
                        "(SELECT min(seq) FROM messages WHERE json_extract(body, '$.role')='assistant')",
                        (sample + '\n\n<img src="http://127.0.0.1:9933/t18">',))
    result["t18"] = launch(False, sample)
    guard.settimeout(.2)
    try:
        conn, _ = guard.accept()
    except TimeoutError:
        result["t18"]["image_requests"] = 0
    else:
        conn.close()
        raise RuntimeError("Unexpected connection from rendered Markdown")
    finally:
        guard.close()
    print("WIZARD_RESULT " + json.dumps(result))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--package", type=Path, required=True)
    package = parser.parse_args().package.resolve(strict=True)
    project = Path(__file__).resolve().parents[1]
    catalog = json.loads((project / "seed/catalog.json").read_bytes())
    model = next(m for m in catalog["models"] if m["id"] == "qwen2.5-1.5b-instruct-q8")
    gguf = Path(catalog["root"]) / GGUF
    require(model["parts"] == [{"path": GGUF, "bytes": gguf.stat().st_size}] and not gguf.is_symlink(),
            "Missing approved Qwen 2.5 1.5B Q8 file")
    with tempfile.TemporaryDirectory(prefix="vortallum-wizard-") as temp:
        # Test the same bytes identified in the report, even during a concurrent rebuild.
        artifact = Path(temp) / package.name
        artifact.write_bytes(package.read_bytes())
        digest = hashlib.sha256(artifact.read_bytes()).hexdigest()
        require(Path(str(package) + ".sha256").read_text().strip() == f"{digest}  {package.name}",
                "Package SHA-256 mismatch")
        if package.suffix == ".AppImage":
            artifact.chmod(0o755)
            mounts = ["--ro-bind", str(artifact), str(IMAGE)]
        else:
            sp.run(["dpkg-deb", "-x", artifact, temp], check=True)
            mounts = ["--ro-bind", temp + "/usr/lib/vortallum", "/opt/vortallum/lib/vortallum",
                      "--ro-bind", temp + "/usr/bin/vortallum", APP]
        cmd = ["bwrap", "--unshare-net", "--unshare-ipc", "--unshare-pid", "--die-with-parent",
               "--new-session", "--ro-bind", "/usr", "/usr", "--ro-bind", "/etc", "/etc",
               "--ro-bind", "/sys", "/sys", "--symlink", "usr/bin", "/bin", "--symlink", "usr/lib", "/lib",
               "--symlink", "usr/lib64", "/lib64", "--dev", "/dev", "--tmpfs", "/dev/shm",
               "--proc", "/proc", "--tmpfs", "/tmp", "--dir", "/tmp/.X11-unix", "--dir", str(HOME),
               "--dir", "/run", *mounts, "--ro-bind", str(gguf), WEIGHTS,
               "--ro-bind", str(project / "runtime/native-cpu/llama-server"), SERVER,
               "--ro-bind", str(project / "scripts/measure.py"), "/measure.py",
               "--ro-bind", str(Path(__file__).resolve()), "/wizard_qa.py", "--chdir", str(HOME),
               "xvfb-run", "-e", "/dev/stderr", "-a", "-s", "-screen 0 1600x1000x24 -nolisten tcp",
               "dbus-run-session", "--", "/usr/bin/python3", "-B", "/wizard_qa.py", "--isolated"]
        env = {"HOME": str(HOME), "LANG": "C.UTF-8", "PATH": "/usr/bin:/bin", "GDK_BACKEND": "x11",
               "LIBGL_ALWAYS_SOFTWARE": "1", "CUDA_VISIBLE_DEVICES": "",
               "__EGL_VENDOR_LIBRARY_FILENAMES": "/usr/share/glvnd/egl_vendor.d/50_mesa.json",
               "__GLX_VENDOR_LIBRARY_NAME": "mesa", "WEBKIT_DISABLE_DMABUF_RENDERER": "1"}
        run = sp.run(cmd, env=env, capture_output=True, text=True, timeout=240)
        data = next((line[14:] for line in run.stdout.splitlines() if line.startswith("WIZARD_RESULT ")), None)
        if run.returncode or not data:
            sys.exit(f"Wizard QA failed ({run.returncode}): {run.stderr[-1500:]} {run.stdout[-2500:]}")
        report = json.loads(data)
        report["sha256"] = digest
        print(json.dumps(report, indent=2))


if __name__ == "__main__":
    if sys.argv[1:] == ["--isolated"] and __file__ == "/wizard_qa.py":
        isolated()
    else:
        main()
