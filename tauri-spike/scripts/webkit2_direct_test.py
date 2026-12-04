#!/usr/bin/env python3
"""Direct system-WebKitGTK verification (Stage B2), independent of Playwright.

Uses python3-gi with the OS WebKit2 4.1 typelib (system WebKitGTK) under a
virtual display (Xvfb). Two checks:
  B1: load the JupyterLite lab page served by the Rust spike server and wait
      for #jp-main-dock-panel; report crossOriginIsolated / SharedArrayBuffer.
  B2: load a minimal page that imports pyodide.mjs from the same server
      origin and runs loadPyodide + runPython("1 + 1").
Usage: webkit2_direct_test.py <lab_base_url> [pyodide_test_base_url]
Requires: DISPLAY set (Xvfb), WEBKIT_DISABLE_DMABUF_RENDERER=1 recommended.
"""
import sys
import time

import gi

gi.require_version("Gtk", "3.0")
gi.require_version("WebKit2", "4.1")
from gi.repository import GLib, Gtk, WebKit2  # noqa: E402

BASE = sys.argv[1].rstrip("/")
PYODIDE_BASE = sys.argv[2].rstrip("/") if len(sys.argv) > 2 else BASE


def eval_js(view, script, timeout=10):
    """Run JS synchronously-ish via async callback + main loop pumping."""
    result = {"done": False, "value": None, "error": None}

    def cb(obj, res, _user_data=None):
        try:
            val = obj.run_javascript_finish(res)
            result["value"] = val.get_js_value().to_string() if val else None
        except Exception as e:  # noqa: BLE001
            result["error"] = str(e)
        result["done"] = True

    view.run_javascript(script, None, cb, None)
    start = time.time()
    while not result["done"] and time.time() - start < timeout:
        while GLib.MainContext.default().pending():
            GLib.MainContext.default().iteration(False)
        time.sleep(0.05)
    return result


def wait_load(view, timeout=60):
    state = {"done": False}

    def on_load_changed(v, event):
        if event == WebKit2.LoadEvent.FINISHED:
            state["done"] = True

    view.connect("load-changed", on_load_changed)
    start = time.time()
    while not state["done"] and time.time() - start < timeout:
        while GLib.MainContext.default().pending():
            GLib.MainContext.default().iteration(False)
        time.sleep(0.05)
    return state["done"]


def main():
    Gtk.init([])
    print(f"WebKitGTK system version: {WebKit2.get_major_version()}.{WebKit2.get_minor_version()}.{WebKit2.get_micro_version()}")
    win = Gtk.Window()
    view = WebKit2.WebView()
    win.add(view)
    win.set_default_size(1280, 900)
    win.show_all()

    # ---- B1: JupyterLite lab boot in system WebKitGTK ----
    view.load_uri(f"{BASE}/lab/index.html")
    wait_load(view, 60)
    dock = False
    coi = sab = None
    for _ in range(24):  # up to ~120 s
        r = eval_js(view, "String(!!document.querySelector('#jp-main-dock-panel'))")
        if r["value"] == "true":
            dock = True
            break
        time.sleep(5)
    print(f"B1 dock-panel: {dock}")
    if dock:
        coi = eval_js(view, "String(window.crossOriginIsolated)")["value"]
        sab = eval_js(view, "typeof SharedArrayBuffer")["value"]
        print(f"B1 crossOriginIsolated: {coi}")
        print(f"B1 SharedArrayBuffer: {sab}")

    # ---- B2: raw Pyodide in system WebKitGTK ----
    view.load_uri(f"{PYODIDE_BASE}/pyodide-test.html")
    wait_load(view, 60)
    result = None
    for _ in range(24):  # up to ~120 s
        r = eval_js(view, "window.__result || PENDING")
        if r["value"] and r["value"] != "PENDING":
            result = r["value"]
            break
        time.sleep(5)
    print(f"B2 result: {result}")

    ok = dock and result is not None and result.startswith("PYODIDE_OK")
    print('DIRECT_WEBKIT2_VERDICT:' + ('PASS' if ok else 'FAIL'))
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
