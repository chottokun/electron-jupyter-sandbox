#!/usr/bin/env python3
"""Diagnostic variant: on boot timeout, dump page/network state."""
from pathlib import Path
import sys
import threading
import time
from playwright.sync_api import sync_playwright


def guarded(fn, timeout=15):
    box = {}
    def run():
        try:
            box["v"] = fn()
        except Exception as e:
            box["e"] = repr(e)
    t = threading.Thread(target=run, daemon=True)
    t.start()
    t.join(timeout)
    if t.is_alive():
        return "EVALUATE_TIMED_OUT"
    return box.get("v", box.get("e"))


JS_STATE = """function() {
  var res = performance.getEntriesByType("resource").map(function(e) {
    return {name: e.name, dur: Math.round(e.duration), respEnd: Math.round(e.responseEnd)};
  });
  var cfg = document.getElementById("jupyter-config-data");
  var scripts = [];
  for (var i = 0; i != document.scripts.length; i++) { scripts.push(document.scripts[i].src || "INLINE"); }
  return {
    readyState: document.readyState,
    url: location.href,
    scripts: scripts,
    configTextLen: cfg ? cfg.textContent.length : -1,
    dockPanel: !!document.getElementById("jp-main-dock-panel"),
    resources: res
  };
}"""

JS_SW = """(async function() {
  if (!navigator.serviceWorker) { return "no serviceWorker API"; }
  var regs = await navigator.serviceWorker.getRegistrations();
  var out = [];
  for (var i = 0; i != regs.length; i++) {
    var r = regs[i];
    out.push({scope: r.scope, active: r.active ? r.active.state : "none", installing: !!r.installing, waiting: !!r.waiting});
  }
  return out;
})()"""


def dump_state(page, label):
    print("===== DIAG DUMP " + label + " =====", flush=True)
    print(guarded(lambda: page.evaluate(JS_STATE)), flush=True)
    print("SW:", guarded(lambda: page.evaluate(JS_SW)), flush=True)


def on_response(resp):
    if resp.status not in (200, 204, 301, 302, 304):
        print("RESP:", resp.status, resp.url, flush=True)


def main():
    if len(sys.argv) != 3:
        print("Usage: python3 e2e_webkit.py base_url data_dir")
        sys.exit(1)
    base_url = sys.argv[1].rstrip("/")
    data_dir = Path(sys.argv[2])
    print("Connecting to JupyterLite server at " + base_url + " (data_dir=" + str(data_dir) + ")...", flush=True)
    with sync_playwright() as p:
        browser = p.webkit.launch(headless=True)
        page = browser.new_page()
        page.on("console", lambda msg: print("PAGE LOG:", msg.type, msg.text, flush=True))
        page.on("pageerror", lambda err: print("PAGE ERROR:", err, flush=True))
        page.on("requestfailed", lambda req: print("REQ FAILED:", req.url, req.failure, flush=True))
        page.on("response", on_response)
        t0 = time.monotonic()
        page.goto(base_url + "/lab/index.html", wait_until="domcontentloaded")
        print("domcontentloaded at %.1fs" % (time.monotonic() - t0), flush=True)
        try:
            page.wait_for_selector("#jp-main-dock-panel", timeout=30000)
            print("dock panel visible at %.1fs" % (time.monotonic() - t0), flush=True)
            print("DIAG: boot OK", flush=True)
            browser.close()
            return
        except Exception:
            print("DOCK PANEL TIMEOUT at 30s; extended observation", flush=True)
            dump_state(page, "t=30s")
        appeared = False
        for label in ("t=60s", "t=90s", "t=120s"):
            try:
                page.wait_for_selector("#jp-main-dock-panel", timeout=30000)
                print("dock panel EVENTUALLY visible at %.1fs" % (time.monotonic() - t0), flush=True)
                appeared = True
                break
            except Exception:
                dump_state(page, label)
        if appeared:
            print("DIAG RESULT: slow boot, not a hard hang", flush=True)
        else:
            print("DIAG RESULT: dock panel never appeared in 120s", flush=True)
            print(guarded(lambda: page.content()[:3000]), flush=True)
        browser.close()
    sys.exit(1)


if __name__ == "__main__":
    main()
