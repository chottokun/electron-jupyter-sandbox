#!/usr/bin/env python3
import sys, time, json
import gi
gi.require_version('Gtk', '3.0')
gi.require_version('WebKit2', '4.1')
from gi.repository import GLib, Gtk, WebKit2
BASE = sys.argv[1].rstrip('/')
Q1 = "String(!!document.querySelector('#jp-main-dock-panel'))"
Q2 = "String(window.__b2done || 'PENDING')"
CAPTURE = '''
window.__logs = [];
(function(){
  const push = (kind, args) => { try { window.__logs.push(kind + ': ' + Array.from(args).map(a => String(a)).join(' ')); } catch(e){} };
  const oe = console.error.bind(console); console.error = function(){ push('console.error', arguments); oe.apply(null, arguments); };
  const ow = console.warn.bind(console); console.warn = function(){ push('console.warn', arguments); ow.apply(null, arguments); };
  window.addEventListener('error', e => push('window.error', [e.message, e.filename||'']));
  window.addEventListener('unhandledrejection', e => push('unhandledrejection', [(e.reason && e.reason.message) || e.reason]));
})();
'''
SETUP_JS = '''
window.__b2 = (async () => {
  try {
    const m = await import('/static/pyodide/pyodide.mjs');
    const p = await m.loadPyodide({indexURL: '/static/pyodide/'});
    const s = p.runPython('1 + 1');
    const v = p.runPython('import sys; sys.version.split()[0]');
    return 'PYODIDE_OK sum=' + s + ' python=' + v;
  } catch(e) { return 'PYODIDE_FAIL ' + ((e && e.message) || e); }
})();
'started'
'''
def pump(sec):
    end = time.time() + sec
    while time.time() < end:
        while GLib.MainContext.default().pending():
            GLib.MainContext.default().iteration(False)
        time.sleep(0.05)
def eval_js(view, script, timeout=20):
    out = {'done': False, 'value': None, 'error': None}
    def cb(obj, res, _d=None):
        try:
            v = obj.run_javascript_finish(res)
            out['value'] = v.get_js_value().to_string() if v else None
        except Exception as e:
            out['error'] = str(e)
        out['done'] = True
    view.run_javascript(script, None, cb, None)
    t0 = time.time()
    while not out['done'] and time.time() - t0 < timeout:
        pump(0.2)
    return out
Gtk.init([])
print('WebKitGTK: %d.%d.%d' % (WebKit2.get_major_version(), WebKit2.get_minor_version(), WebKit2.get_micro_version()), flush=True)
ucm = WebKit2.UserContentManager()
ucm.add_script(WebKit2.UserScript(CAPTURE, WebKit2.UserContentInjectedFrames.TOP_FRAME, WebKit2.UserScriptInjectionTime.START, None, None))
win = Gtk.Window()
view = WebKit2.WebView(user_content_manager=ucm)
win.add(view); win.set_default_size(1280, 900); win.show_all()
load_failures = []
def _lf(v, ev, uri, err):
    load_failures.append(uri + ' :: ' + (err.message if err else 'unknown'))
view.connect('load-failed', _lf)
view.load_uri(BASE + '/lab/index.html')
dock = False; waited = 0
for i in range(24):
    pump(5); waited += 5
    r = eval_js(view, Q1)
    if r['value'] == 'true':
        dock = True; break
print('DOCK_PANEL:', dock, '(after ~%ds)' % waited, flush=True)
meta = eval_js(view, 'JSON.stringify({coi: window.crossOriginIsolated, sab: typeof SharedArrayBuffer, atomics: typeof Atomics, href: location.href})')
print('PAGE_META:', meta['value'], 'ERR:', meta['error'], flush=True)
setup = eval_js(view, SETUP_JS)
print('B2_SETUP:', setup['value'], setup['error'], flush=True)
eval_js(view, "window.__b2.then(v => { window.__b2done = v; }, e => { window.__b2done = String(e); })")
res = None
for i in range(24):
    pump(5)
    r2 = eval_js(view, Q2)
    if r2['value'] and r2['value'] != 'PENDING':
        res = r2['value']; break
print('B2_RESULT:', res, flush=True)
logs = eval_js(view, 'JSON.stringify(window.__logs || [])', timeout=10)
try:
    arr = json.loads(logs['value']) if logs['value'] else []
except Exception:
    arr = ['<unparsed> ' + str(logs)]
print('CONSOLE_LOGS_COUNT:', len(arr))
for line in arr[:40]:
    print('LOG:', line[:300])
print('LOAD_FAILURES:', json.dumps(load_failures))
