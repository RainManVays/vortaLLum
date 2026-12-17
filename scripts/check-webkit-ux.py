"""Run via xvfb-run -a /usr/bin/python3 scripts/check-webkit-ux.py after npm run build."""
import json
import mimetypes
import os
from pathlib import Path
import tempfile

import gi

gi.require_version("WebKit2", "4.1")
gi.require_version("Gtk", "3.0")
from gi.repository import Gtk, WebKit2, GLib, Gio

ROOT = Path(__file__).resolve().parents[1]
DIST = (ROOT / os.environ.get("UI_DIST", "dist")).resolve()
source = (ROOT / "src/check-ui.mjs").read_text()
mock = source.split("  await page.addInitScript((events) => {")[1].split("  }, fixture)")[0]
events = [json.loads(row) for row in (ROOT / "fixtures/events.jsonl").read_text().splitlines()]
script = """
(() => {
const report = data => window.webkit.messageHandlers.ux.postMessage(JSON.stringify(data))
window.onerror = (error, path, line) => report({error, path, line})
window.onunhandledrejection = e => report({error: String(e.reason)})
const events = """ + json.dumps(events) + """
""" + mock + r"""
""" + (ROOT / 'scripts/webkit-ux.js').read_text() + """
})()
"""


def serve(request):
    path = (DIST / (request.get_path().lstrip("/") or "index.html")).resolve()
    if DIST not in path.parents or not path.is_file():
        raise ValueError(path)
    blob = path.read_bytes()
    mime = mimetypes.guess_type(str(path))[0]
    request.finish(Gio.MemoryInputStream.new_from_bytes(GLib.Bytes.new(blob)), len(blob), mime)


passed = False


def receive(manager, result):
    global passed
    msg = json.loads(result.get_js_value().to_string())
    print(msg, flush=True)
    if "resize" in msg:
        window.resize(*msg["resize"])
    if "error" in msg or msg.get("done"):
        passed = msg.get("done", False)
        Gtk.main_quit()


with tempfile.TemporaryDirectory() as tmp:
    for key in ["HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_CONFIG_HOME", "XDG_STATE_HOME"]:
        os.environ[key] = str(Path(tmp) / key)
    print("WebKitGTK", WebKit2.get_major_version(), WebKit2.get_minor_version(), WebKit2.get_micro_version())
    manager = WebKit2.UserContentManager()
    manager.register_script_message_handler("ux")
    manager.connect("script-message-received::ux", receive)
    manager.add_script(WebKit2.UserScript.new(script, WebKit2.UserContentInjectedFrames.TOP_FRAME,
                                               WebKit2.UserScriptInjectionTime.START, None, None))
    context = WebKit2.WebContext.new_ephemeral()
    context.register_uri_scheme("ux", serve)
    context.get_security_manager().register_uri_scheme_as_secure("ux")
    context.get_security_manager().register_uri_scheme_as_cors_enabled("ux")
    view = WebKit2.WebView(web_context=context, user_content_manager=manager)
    view.get_settings().set_hardware_acceleration_policy(WebKit2.HardwareAccelerationPolicy.NEVER)
    view.get_settings().set_enable_write_console_messages_to_stdout(True)
    window = Gtk.Window()
    window.set_default_size(1180, 760)
    window.add(view)
    window.show_all()
    view.load_uri("ux://testing/")
    GLib.timeout_add_seconds(60, Gtk.main_quit)
    Gtk.main()
    window.destroy()
    raise SystemExit(0 if passed else 1)
