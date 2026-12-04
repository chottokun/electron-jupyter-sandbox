# Tauri 2 Spike — Verification Results (2026-12-04)

Environment: Linux, WebKitGTK 2.52.6 (system), Rust 1.100.1, Tauri 2, Node 24.
JupyterLite build output reused as-is from the existing app build (446 MB).

## What was built
- `src-tauri/` — Tauri 2 shell. `main.rs` starts an embedded Rust HTTP server
  (tiny_http, 8 worker threads) on 127.0.0.1 (port scan from 58888) and opens a
  WebView window at `http://127.0.0.1:<port>/lab/index.html`.
- `server.rs` — static serving of the JupyterLite tree replicating
  `src/server.js`: CSP/COOP/COEP/CORP headers, `/lab/pypi/*` and
  `/lab/static/*` rewrites, `/` -> `/lab/index.html`, directories -> 404, and
  per-path `jupyter-lite.json` merge-injection of kernel settings.
- `contents.rs` — Jupyter Contents API (`/api/contents`) backed by
  `<dataDir>/notebooks`: GET/PUT/POST(newUntitled)/PATCH(rename)/DELETE +
  checkpoints; `copy_from` returns 501 (spike cut).
- `config.rs` — path resolution (`EJS_JUPYTERLITE_DIR`, `EJS_DATA_DIR`),
  `config.json` (`dataDir`, `preloadPackages`), package categorization
  (local wheels -> piplite, others -> Pyodide preload), welcome.ipynb seeding.
- Release binary: 12,335,504 bytes (~12 MB). Compare: Electron runtime adds an
  estimated 160-200 MB on top of the same 446 MB JupyterLite payload
  (estimate; no packaged Electron build was produced locally for this spike).

## Bugs found by differential testing vs the Node server
1. `jupyter-lite.json` injection replaced the kernel entry instead of merging
   (dropped `pipliteUrls`). Fixed: merge, preserving existing keys.
2. Directory requests served `index.html`; Node returns 404 for directories.
   Fixed to match Node.
3. Any `jupyter-lite.json` request served the root file; `/lab/jupyter-lite.json`
   is a different file and the app mis-resolved `appUrl` to `/lab/lab/index.html`.
   Fixed: serve the resolved path file with injection, as Node does.

## Gate evidence (kept separate by design)
### A. Playwright WebKit (bundled WPE WebKit) vs the Rust server — FULL E2E
`scripts/e2e_webkit.py` (adapted from `tests/e2e/kernel-preload.e2e.py`,
Chromium -> WebKit): ALL PASSED
- Preloaded packages (numpy/pandas/matplotlib/japanize-noto-sans-jp/openpyxl)
  imported without piplite.install -> kernel executes in WebKit engine.
- MEMFS -> Host sync: `auto_synced_from_pyodide.txt` == `SYNC_OK_123` via API.
- AI-copy toolbar button visible (federated extensions load).
- Disk proof: file present in `<dataDir>/notebooks` with exact content.

### B. System WebKitGTK 2.52.6 directly (python3-gi WebKit2 4.1, Xvfb)
`scripts/webkit2_direct_test.py`: PASS
- B1: JupyterLite lab boots in the system WebKitGTK (dock panel appears).
  Measured: `crossOriginIsolated == false`, `SharedArrayBuffer == undefined`
  under COEP `credentialless` — Pyodide runs single-threaded, as designed.
- B2: Raw Pyodide loaded from the spike server: `PYODIDE_OK sum=2 python=3.14.2`.

### C. Real Tauri binary under Xvfb
Binary launched with a virtual display; stayed up with no crash; its embedded
server logged 95 requests from its own WebView (lab page, bundle, configs,
`/api/contents` polling) and `welcome.ipynb` was seeded in its data dir.
Not proven here: driving a notebook UI *inside* the Tauri window itself
(no UI automation was attached to the Tauri WebView). Kernel execution is
proven by A (same server, WebKit engine) and B (same system WebKitGTK
library the Tauri window embeds, same server).

## Host-drive proof
Covered by A: a file written by Pyodide code in the browser reached the host
disk through the Rust Contents API (API read-back + on-disk byte check).
A direct PUT/GET roundtrip was also verified during development.

## Dropped / stubbed for the spike
Native menus, import/export dialogs, `window.ElectronApp` IPC bridge
(5-line init-script stub only), policy.json network filter, single-instance,
auto-update, packaging (no bundle produced; binary run from target/).

## Follow-up checks (2026-12-05)

### Check 1: COEP require-corp on system WebKitGTK 2.52.6
Server header mode made switchable via env `EJS_COEP=require-corp` (default
stays `credentialless`). Measured with `scripts/check_coep.py`
(python3-gi WebKit2 4.1, Xvfb, console capture injected at document start),
serving the same JupyterLite build through the spike Rust server:
- Lab boots to dock panel: YES (~5 s)
- `crossOriginIsolated`: **true** (was false under credentialless)
- `typeof SharedArrayBuffer`: **undefined** (unchanged); `typeof Atomics`: object
- Raw Pyodide in-page: `PYODIDE_OK sum=2 python=3.14.2`
- Console: exactly 1 log line, a benign warning ("Disabling terminals plugin
  because they are not available on the server"); zero load failures
Verdict: require-corp recovers the crossOriginIsolated flag on this
WebKitGTK without breaking the all-local app, but does NOT restore
SharedArrayBuffer — WebKitGTK 2.52.6 does not expose SAB even when isolated.
Threaded Pyodide remains unavailable on this stack regardless of COEP mode;
single-threaded operation is unaffected. The SAB caveat therefore cannot be
fixed by headers alone; it is a WebKitGTK platform property.

### Check 2: Notebook UI operation inside the real Tauri window — PROVEN
Method: real Tauri binary under Xvfb, driven with xdotool (extracted .deb,
no sudo); screen reading via screenshots + tesseract OCR (extracted .debs).
The WebKit remote inspector HTTP server did NOT come up in the release
build (WEBKIT_INSPECTOR_HTTP_SERVER set, port 9222 not listening).
X root-window screenshots froze at the initial frame (WebKit compositing),
so verification is by server log + the saved notebook on disk:
- Double-clicked welcome.ipynb in the file browser (server log:
  GET /api/contents/welcome.ipynb, POST checkpoints 201)
- Selected the empty code cell, typed `print(40 + 2)`, Shift+Enter, Ctrl+S
- Saved welcome.ipynb on disk (via the app Contents API) then contained:
  source `print(40 + 2)`, execution_count 2, outputs
  [{stream stdout, "42\n"}], plus the new empty cell from Shift+Enter
Verdict: code typed into the Tauri window was executed by the Pyodide
kernel inside its WebView and persisted through the bridge. The previous
run's unproven item is now directly proven.

### Port / IndexedDB note
`bind_server()` tries ports 58888..=58988 in order and only falls back to an
ephemeral port if all 100 are taken. In practice the origin is stable at
http://127.0.0.1:58888 across restarts, so the IndexedDB workspace-reset
risk is limited to the case where that whole range is occupied.
