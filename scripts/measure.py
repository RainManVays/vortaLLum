"""Measure an installed user package in a temporary offline X11 session."""
import argparse
import ctypes as C
import json
import os
from pathlib import Path
import signal
import statistics
import subprocess as sp
import sys
import time

APP = "/opt/vortallum/bin/vortallum"


def close_window(wid):
    # Request a normal GTK close without relying on a host window manager.
    x = C.CDLL("libX11.so.6")
    x.XOpenDisplay.restype = C.c_void_p
    display = C.c_void_p(x.XOpenDisplay(None))
    if not display:
        raise RuntimeError("No test display")

    class Client(C.Structure):
        _fields_ = [("type", C.c_int), ("serial", C.c_ulong), ("send", C.c_int),
                    ("display", C.c_void_p), ("window", C.c_ulong), ("message", C.c_ulong),
                    ("format", C.c_int), ("data", C.c_long * 5), ("padding", C.c_long * 16)]

    event = Client()
    event.type, event.display, event.window, event.format = 33, display, wid, 32
    event.message = x.XInternAtom(display, b"WM_PROTOCOLS", 0)
    event.data[0] = x.XInternAtom(display, b"WM_DELETE_WINDOW", 0)
    x.XSendEvent(display, wid, False, 0, C.byref(event))
    x.XSync(display, False)
    x.XCloseDisplay(display)


def processes(root):
    table = {}
    for stat in Path("/proc").glob("[0-9]*/stat"):
        try:
            state, parent, group = stat.read_text().rsplit(")", 1)[-1].split()[:3]
        except (OSError, ValueError):
            continue
        if state != "Z":
            table[int(stat.parent.name)] = (int(parent), int(group))
    tree = {pid for pid, (_, group) in table.items() if group == root or pid == root}
    while True:
        extra = {pid for pid, (parent, _) in table.items() if parent in tree} - tree
        if not extra:
            return tree
        tree.update(extra)


def memory(root):
    result = []
    for pid in sorted(processes(root)):
        proc = Path("/proc") / str(pid)
        try:
            name = (proc / "comm").read_text().strip()
            pss = next(int(l.split()[1]) for l in (proc / "smaps_rollup").read_text().splitlines()
                       if l.startswith("Pss:"))
        except FileNotFoundError:
            continue
        result.append(dict(pid=pid, name=name, pss_kib=pss))
    if not any(row["pid"] == root for row in result) or not any("WebKit" in r["name"] for r in result):
        raise RuntimeError("Incomplete process tree: " + str(result))
    return result


def launch(home, idle):
    env = dict(os.environ, HOME=str(home))
    for key, path in [("XDG_RUNTIME_DIR", "run"), ("XDG_CONFIG_HOME", "config"),
                      ("XDG_DATA_HOME", "data"), ("XDG_CACHE_HOME", "cache"),
                      ("XDG_STATE_HOME", "state")]:
        (home / path).mkdir(mode=0o700, parents=True, exist_ok=True)
        env[key] = str(home / path)
    start = time.monotonic()
    proc = sp.Popen([APP], env=env, cwd=home, stdout=sp.DEVNULL, start_new_session=True)
    try:
        while proc.poll() is None and time.monotonic() - start < 15:
            ids = sp.run(["xdotool", "search", "--onlyvisible", "--all", "--pid", str(proc.pid),
                          "--name", "^vortaLLum$"], stdout=sp.PIPE, text=True).stdout.split()
            if ids:
                break
            time.sleep(.025)
        else:
            raise RuntimeError(f"No visible app window, exit={proc.poll()}")
        visible = time.monotonic()
        time.sleep(idle)
        rows = memory(proc.pid)
        closing = time.monotonic()
        close_window(int(ids[0]))
        exit_code = proc.wait(timeout=8)
        while processes(proc.pid) and time.monotonic() - closing < 10:
            time.sleep(.05)
        if exit_code or processes(proc.pid):
            raise RuntimeError(f"Unclean shutdown: exit={exit_code}, descendants={processes(proc.pid)}")
        return {"window_ms": round((visible - start) * 1000), "idle_processes": rows,
                "pss_mib": round(sum(r["pss_kib"] for r in rows) / 1024, 2),
                "close_ms": round((time.monotonic() - closing) * 1000),
                "exit": exit_code, "remaining": 0}
    finally:
        if proc.poll() is None:
            try:
                os.killpg(proc.pid, signal.SIGTERM)
                proc.wait(timeout=2)
            except (ProcessLookupError, sp.TimeoutExpired):
                proc.kill()
                proc.wait()


def measure(idle):
    result = {"version": sp.check_output([APP, "--version"], text=True).strip(),
              "idle_seconds": idle, "window_poll_ms": 25}
    for kind, count in (("clean", 3), ("repeat", 5)):
        rows = [launch(Path("/tmp") / f"profile-{i if kind == 'clean' else 2}", idle)
                for i in range(count)]
        summary = {}
        for key in ("window_ms", "pss_mib", "close_ms"):
            values = [row[key] for row in rows]
            summary[key] = {"median": statistics.median(values), "worst": max(values)}
        result[kind] = {"summary": summary, "runs": rows}
    print("T20_RESULT " + json.dumps(result))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--prefix", type=Path, required=True)
    parser.add_argument("--package", type=Path, required=True)
    parser.add_argument("--idle", type=float, default=3)
    args = parser.parse_args()
    prefix = args.prefix.resolve()
    store = prefix / "lib/vortallum"
    root = (store / "current").resolve(strict=True)
    if root.parent != store / "releases" or not 1 <= args.idle <= 60:
        parser.error("Expected a user installation and 1–60 seconds idle")
    import hashlib
    with args.package.open("rb") as f:
        digest = hashlib.file_digest(f, "sha256").hexdigest()
    if not root.name.endswith("-" + digest[:16]):
        parser.error("Package and active release do not match")
    cmd = ["bwrap", "--unshare-net", "--unshare-pid", "--die-with-parent", "--new-session",
           "--ro-bind", "/usr", "/usr", "--ro-bind", "/etc", "/etc", "--ro-bind", "/sys", "/sys",
           "--symlink", "usr/bin", "/bin", "--symlink", "usr/lib", "/lib", "--symlink", "usr/lib64", "/lib64",
           "--dev", "/dev", "--tmpfs", "/dev/shm", "--proc", "/proc", "--tmpfs", "/tmp", "--dir", "/tmp/.X11-unix", "--dir", "/tmp/home", "--dir", "/run",
           "--ro-bind", str(root), "/opt/vortallum", "--ro-bind", str(Path(__file__).resolve()), "/measure.py",
           "--chdir", "/tmp/home", "xvfb-run", "-e", "/dev/stderr", "-a", "-s", "-screen 0 1600x1000x24 -nolisten tcp",
           "dbus-run-session", "--", "/usr/bin/python3", "-B", "/measure.py", "--isolated", str(args.idle)]
    env = {"HOME": "/tmp/home", "LANG": "C.UTF-8", "PATH": "/usr/bin:/bin", "GDK_BACKEND": "x11",
           "NO_AT_BRIDGE": "1", "LIBGL_ALWAYS_SOFTWARE": "1",
           "__EGL_VENDOR_LIBRARY_FILENAMES": "/usr/share/glvnd/egl_vendor.d/50_mesa.json",
           "__GLX_VENDOR_LIBRARY_NAME": "mesa", "WEBKIT_DISABLE_DMABUF_RENDERER": "1"}
    proc = sp.run(cmd, text=True, capture_output=True, env=env, timeout=8 * (40 + args.idle))
    if proc.returncode:
        sys.exit(f"Measurement failed ({proc.returncode}): {proc.stderr} {proc.stdout}")
    data = next((line[11:] for line in proc.stdout.splitlines() if line.startswith("T20_RESULT ")), None)
    if not data:
        sys.exit(f"Missing measurements: {proc.stdout[-500:]} {proc.stderr[-500:]}")
    report = json.loads(data)
    report.update(package_bytes=args.package.stat().st_size, sha256=digest,
                  installed_bytes=sum(p.stat().st_size for p in root.rglob("*") if p.is_file()),
                  dependencies=sp.check_output(["dpkg-deb", "-f", args.package, "Depends"], text=True).strip())
    print(json.dumps(report, indent=2, ensure_ascii=False))


if __name__ == "__main__":
    if sys.argv[1:2] == ["--isolated"] and __file__ == "/measure.py":
        measure(float(sys.argv[2]))
    else:
        main()
