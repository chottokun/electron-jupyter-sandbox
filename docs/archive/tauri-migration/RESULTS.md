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

---

# Phase 2 — ElectronApp shim, native menu/dialogs, network policy, single instance, packaging (2026-12-05)

Design: `PHASE2_DESIGN.md` (surface enumerated from `src/preload.js`, `src/main.js`,
`src/menu.js`, `packages/host-drive-extension/src/index.ts`; reviewed pre-implementation).
Commits: f25f60b (shim+menu+single-instance+navigation), this entry (packaging+docs).

## 1. window.ElectronApp IPC shim — BUILT, core path PROVEN in the real Tauri window
Surface (complete; nothing else in the repo consumes it):
`openFile`, `saveFile`, `onFileImported`, `onRequestExportData`, `completeExportFile`, `isElectron`.
Implementation: `src-tauri/src/shim.js` injected via `initialization_script`; backed by Rust
commands in `src-tauri/src/bridge.rs` (`ejs_open_file`, `ejs_save_file`,
`ejs_complete_export_file`) using the dialog plugin callback API bridged by oneshot
channels (no `blocking_*` calls anywhere — they deadlock on the GTK main thread).
Tauri 2 specifics that matter: `app.withGlobalTauri=true`, and the capability must carry
`remote.urls: ["http://127.0.0.1:*/*"]` or IPC/events are denied for the external origin.
Shim sets `isElectron:false, isTauri:true` (truthful; the only consumer, host-drive,
feature-checks the functions only). Unsubscribe returns a synchronous teardown function
wrapping the async `listen()` promise, and callbacks receive the unwrapped payload,
exactly like the Electron preload.
Security fix vs Electron: `completeExportFile` only writes to absolute paths previously
chosen in the Rust save dialog (allowlist in `BridgeState.pending_export_targets`,
single-use). Electron accepted any renderer-supplied path.

Evidence (real Tauri window under Xvfb, driven by xdotool):
- Import flow E2E: native menu Import (Ctrl+O accelerator also works) -> GTK open dialog
  -> selected /tmp/import_src.ipynb -> file copied into `<dataDir>/notebooks/` ->
  `app:file-imported` emitted -> host-drive extension (unmodified) opened it:
  server log shows `GET /api/contents/import_src.ipynb` + checkpoint POST 201.
  This proves menu, Rust dialog, copy/dedupe, event emission, shim `listen`, and the
  unmodified frontend extension together.
- Export flow PARTIAL: menu Export (Ctrl+Shift+S) opens the GTK save dialog with the
  correct title (ノートブックのエクスポート先を選択); completing the save dialog could not be
  driven in this headless Xvfb setup (dialog window sits withdrawn/behind the main
  window; X focus/raise attempts failed). The remaining links (emit
  `app:request-export-data`, host-drive `completeExportFile` invoke, allowlisted write)
  are code-reviewed but NOT independently proven in-window. The unauthorized-target
  rejection is likewise code-level only (the planned in-cell test could not be driven
  because WebView mouse input does not reach the page in this environment — see below).
- `openFile`/`saveFile` commands: compiled and dialog-backed; no in-repo caller exists,
  and they were not exercised in-window.

UI-driving caveat (environment, not app): in this Xvfb/no-window-manager setup, mouse
clicks reach native GTK menus/dialogs but not the WebView page, and root-window
screenshots can lag the live WebView. Keyboard input reaches the page only when a
notebook editor already holds focus. In-window cell-level tests therefore remain
unproven here and should be re-run on a desktop session.

## 2. Native menu / dialogs — BUILT
`src-tauri/src/menu.rs` mirrors `src/menu.js`: File (open notebooks folder, Import
Ctrl+O, Export Ctrl+Shift+S, Quit), Edit (predefined), View (reload, fullscreen
toggle), Library (reload-with-settings, 3 presets, 11 local-wheel + 6 Pyodide
checkboxes persisted to config.json with menu rebuild + reload prompt), Settings
(open folders, change data dir with restart prompt, overrides/settings openers,
disabled STRICT network item), Help (log file/folder, About). Folder opening uses
spawned `xdg-open`. Dialogs are the plugin callback API throughout.
Gaps vs Electron menu: zoom items omitted; window-bounds persistence not implemented
(recorded, not claimed).

## 3. Network blocking / policy.json — BUILT with recorded mapping decision
`src/policy.json` is `{configurable:false}` = STRICT in `src/policy.js` (network toggle
forbidden, external network always denied). Tauri mapping (decision): hard-enforce
STRICT — (a) server CSP is the strict variant (verified by curl: `connect-src self
blob: data: http://127.0.0.1:58888 ws://127.0.0.1:*`, no `*`); (b)
`WebviewWindowBuilder.on_navigation` allows only http://127.0.0.1:<bound port> and
about:blank, and `on_new_window` always Deny; (c) no network toggle in the menu
(disabled STRICT item shown). Basis: WebKitGTK has no Electron `webRequest`
equivalent; navigation control + CSP is the closest layered equivalent. Residual gap
(recorded, not claimed equivalent): subresource channels not covered by CSP and
non-navigation loads are outside `on_navigation`; proof of the navigation rule is
code-level (in-window external navigation could not be driven, see caveat above).

## 4. Single instance / shutdown — BUILT, NOT PROVEN headless
`tauri-plugin-single-instance` registered as the first plugin; its callback focuses
the existing window. In this environment a second launch coexisted for >=12 s instead
of exiting (no D-Bus session under Xvfb/SSH for the plugin to arbitrate with) — so
single-instance behavior is unverified here and must be re-checked on a desktop
session. Shutdown: the HTTP server lives on in-process threads, so process exit ends
it; after killing the app, port 58888 was confirmed closed (no orphan listener).

## 5. Packaging — BUILT (shell only)
`cargo tauri build` (@tauri-apps/cli 2 via npm, no sudo):
- deb: `target/release/bundle/deb/ejs-tauri-spike_0.1.0_amd64.deb` (5.15 MiB)
- AppImage: `target/release/bundle/appimage/ejs-tauri-spike_0.1.0_amd64.AppImage` (86.19 MiB)
Caveat: bundles contain the shell binary only. The 446 MB JupyterLite payload is NOT
bundled (binary resolves it via `EJS_JUPYTERLITE_DIR` / ancestor search), so an
installed bundle cannot find JupyterLite as-is. Production packaging must add
`jupyterlite/` as bundle resources (est. total ~460-530 MB) and adjust path
resolution to the resource dir.

## 6. Auto-update — design memo only
Use `tauri-plugin-updater` with signed artifacts (minisign keypair held outside the
repo), a static JSON manifest on the release host, and update checks gated by the
STRICT policy: with `configurable:false`, external network is denied in-app, so
updater endpoints would be unreachable by design. Options: (1) ship without
in-app update under STRICT (distribute new bundles manually) — recommended default,
consistent with the offline guarantee; (2) a CONFIGURABLE build may enable the
updater with the update host allowlisted in CSP/navigation. No code written.

## Regression
Contents API scripted regression against the Phase 2 binary (server-only mode):
18/18 PASS — PUT create/overwrite, GET text+notebook, POST newUntitled, copy_from=501,
PATCH rename, checkpoints create/list/restore/delete, DELETE, deleted=404, traversal
blocked. JupyterLab boot in the real window and federated extensions loading were
re-confirmed by server logs during the import test.

---

# Phase 3 — Production packaging: bundled JupyterLite, standalone-verified (2026-12-05)

Supersedes the Phase 2 section 5 caveat: bundles now contain the full payload
and run standalone with no env vars and no repository tree nearby.

## Build
- JupyterLite rebuilt fresh in this worktree (`npm ci`, `npm run build:ext`,
  `npm run build:jupyter`): 446 MB tree, `jupyterlite/lab/index.html` present.
- `bundle.resources` in `tauri.conf.json` maps `../../jupyterlite` to
  `jupyterlite`, so both bundles carry the payload next to the binary layout:
  `usr/lib/ejs-tauri-spike/jupyterlite` (deb and AppImage alike, 445 MB
  extracted).
- Bundles (`cargo tauri build`, @tauri-apps/cli 2 via npm):
  - deb: `ejs-tauri-spike_0.1.0_amd64.deb` — 375,050,708 bytes (357.68 MiB)
  - AppImage: `ejs-tauri-spike_0.1.0_amd64.AppImage` — 457,288,184 bytes
    (436.10 MiB)

## Resource-path resolution (`src-tauri/src/config.rs`)
Priority order in `resolve_jupyterlite_dir`:
1. `EJS_JUPYTERLITE_DIR` (unchanged, strict validation errors kept).
2. Bundled-resource candidates derived from `current_exe` (new;
   `bundled_jupyterlite_candidates` + `is_valid_jupyterlite_dir` helper
   requiring both `lab/index.html` and `jupyter-lite.json`):
   `exe_dir/jupyterlite`, `exe_dir/../lib/ejs-tauri-spike/jupyterlite`,
   `exe_dir/../share/ejs-tauri-spike/jupyterlite`,
   `exe_dir/../Resources/jupyterlite`, `exe_dir/../resources/jupyterlite`.
3. Existing ancestor search (cwd first, then exe ancestors) as fallback.
PathBuf joins only (cross-platform). The resolved dir is logged with
`eprintln!`. Dev / server-only modes keep working via (1) and (3).

## Standalone verification
Method: deb extracted with `dpkg -x` into a clean /tmp directory; binary run
from there with `EJS_JUPYTERLITE_DIR` unset and cwd outside any repo tree,
under Xvfb. Startup log: `resolved jupyterlite_dir:
<extract>/usr/lib/ejs-tauri-spike/jupyterlite` — the bundled tree, found via
candidate (2), no env var and no ancestor luck.
- (a) Server + Lab from the bundled tree: PROVEN. `/lab/index.html` 200,
  `/lab/jupyter-lite.json` 200, `/lab/favicon.ico` 200 (318,886 bytes),
  `/build/1.a8fa7b2.js` 200, `/bootstrap.js` 200; `welcome.ipynb` seeded in
  the fresh data dir.
- (b) Kernel execution: PROVEN, in the packaged window itself. Real packaged
  binary under Xvfb, driven with xdotool: opened welcome.ipynb (server log:
  GET + checkpoint POST 201), typed `print(40 + 2)` into the code cell,
  Shift+Enter, Ctrl+S. The saved welcome.ipynb on disk then contained source
  `print(40 + 2)`, execution_count 2, outputs [{stream stdout, "42\n"}].
  Cross-check via the system WebKitGTK probe against the packaged server
  (server-only mode): B1 lab boots (dock panel), B2
  `PYODIDE_OK sum=2 python=3.14.2`, verdict PASS (a pyodide-test.html test
  fixture was added to the extracted tree only, not to the bundle).
- (c) Contents API regression against the packaged server: 18/18 PASS
  (PUT create/overwrite, GET text+notebook, POST newUntitled, copy_from=501,
  PATCH rename, checkpoints create/list/restore/delete, DELETE,
  deleted=404, traversal blocked with 403, root listing contains
  welcome.ipynb).
- (d) Import: PROVEN. Ctrl+O in the packaged window opened the native GTK
  file dialog; selecting /tmp/import_src.ipynb copied it into
  `<dataDir>/notebooks/` (277 bytes) and the unmodified host-drive extension
  opened it: server log shows GET /api/contents/import_src.ipynb +
  checkpoint POST 201.
- AppImage: `--appimage-extract` confirms the same layout
  (`usr/lib/ejs-tauri-spike/jupyterlite`, 445 MB); the AppImage binary itself
  was not separately driven (deb binary was the test subject).

## Phase 3 addendum — Windows package (GitHub Actions)

- Workflow .github/workflows/tauri-windows.yml (commit 3bbf60a) builds the full chain on windows-latest: npm ci, build:ext + build:jupyter, Rust stable, Tauri NSIS bundle. Branch spike/tauri-shell pushed for CI; no PR, no merge.
- Run 47442971181: SUCCESS in 10m33s, first attempt. Artifact ejs-tauri-windows (361,827,780 bytes zip) contains ejs-tauri-spike_0.1.0_x64-setup.exe (344.98 MiB).
- Windows runtime behavior is NOT verified by CI (build only). First-launch, import, Japanese rendering, and export completion are on the manual Windows test checklist.
- Linux Phase 3 totals: deb 357.68 MiB, AppImage 436.10 MiB (JupyterLite 446 MB bundled); standalone verification all proven (see Phase 3 section).

## Phase 4 — Windows portable ZIP

- Motivation: a zip that runs without installation is easier to test than the NSIS installer.
- Layout: portable-stage/ = ejs-tauri-spike.exe + jupyterlite/ + README.txt (uploaded as artifact ejs-tauri-windows-portable). The jupyterlite tree is the one Tauri copies next to the exe in target/release (verified present on the Linux build); the workflow falls back to the repo jupyterlite build output if it is ever absent, and fails the step if lab/index.html or jupyter-lite.json is missing from the stage. config.rs bundled candidates already resolve exe_dir/jupyterlite first, so no resource-resolution change was needed.
- config.rs fix (affects every Windows run, installer included): default_data_dir() was Unix-only (XDG_DATA_HOME / HOME) and would have failed startup on Windows, where neither is normally set. Added a cfg(windows) branch: %LOCALAPPDATA%/ejs-tauri-spike/data, falling back to %USERPROFILE%/AppData/Local/ejs-tauri-spike/data, else an error naming both. Non-Windows behavior is unchanged. Implemented by Hydrogen Medium; reviewed by Neon Medium (approve; minor non-blocking notes only). cargo check passes on Linux; the Windows branch is cfg-gated, so its full type-check is the Windows CI build itself.
- Linux analog proof (same standalone method as Phase 3): staged /tmp/portable-analog/{ejs-tauri-spike, jupyterlite/} from target/release, ran from a clean cwd with env -i (fresh HOME, no EJS_* vars) under Xvfb. App log: "resolved jupyterlite_dir: /tmp/portable-analog/jupyterlite" — the exe-sibling bundled candidate hit with no env override. Full scripts/e2e_webkit.py against the running app exited 0: preloaded packages imported without piplite.install, MEMFS -> host sync, AI copy button, host-drive disk persistence all SUCCESS.
- Analog-test note: e2e_webkit.py asserts the 5-package preset (numpy/pandas/matplotlib/japanize-noto-sans-jp/openpyxl) in config.json. With a fresh data dir the served defaults are the same 3 packages as the Electron app (DEFAULT_PRELOAD_PACKAGES parity confirmed in src/config.js), so the preset config was written into the analog data dir to reproduce the Phase A conditions.
- Remaining uncertainty: Windows runtime behavior is still unverified (CI builds only). The portable exe is the same binary as the NSIS one; the data-dir fix and the exe-sibling resource layout get their first real exercise in the manual Windows test.
- CI result: run 47457059155 (push of 679fa86) SUCCESS in 8m3s. The Assemble step log confirms "resources: using target/release/jupyterlite" on Windows too, i.e. the staged tree is the actual Tauri-copied bundle, not the fallback. Artifacts: ejs-tauri-windows 361,826,514 bytes (NSIS installer, as before) and ejs-tauri-windows-portable 373,590,669 bytes. This addendum commit is intentionally left unpushed: RESULTS.md sits under the tauri-spike/** path filter, so pushing it would only re-run the same CI.

## Phase 5 — Windows fixes: console window, file logging, font auto-registration, folder-open

Design: PHASE5_DESIGN.md (Neon Medium). Implementation: Hydrogen Medium, supervisor-verified diffs.

- Fix 1 (console + logging): main.rs gains #![cfg_attr(not(debug_assertions), windows_subsystem = "windows")] at crate root. New src/log.rs: tee logger — raw message to stdout/stderr exactly as before (Linux harnesses unaffected) plus a timestamped line to <dataDir>/logs/app.log. Rotation is size-based: 5 MiB per file, 3 backups (app.log.1-.3, ~20 MiB max), in-memory byte counter, handle closed before rename (Windows-safe). All println!/eprintln! call sites in main/server/config/menu/bridge converted. cargo test: log rotation + oversized-line tests PASS. Linux evidence: portable-analog run (env -i, exe-sibling jupyterlite) created logs/app.log with timestamped [INFO] lines while stdout kept the raw EJS_SERVER_URL line; under the regression load the file accumulated 270 request lines.
- Fix 2 (font auto-registration): the japanize-noto-sans-jp wheel registers its bundled Noto Sans JP font only on import; the preload extension installed it via piplite but never imported it, so matplotlib fell back to DejaVu Sans (tofu on real Windows; manual import fixed it there). preload-extension _sandbox_auto_preload now, right after piplite.install, calls importlib.invalidate_caches() and — only when japanize-noto-sans-jp is in the installed list and matplotlib is importable — imports japanize_noto_sans_jp and sets axes.unicode_minus=False, all try/except guarded. The extension is part of the shared JupyterLite build, so this improves BOTH the Electron and Tauri shells. Linux analog proof (new scripts/check_font_auto.py, default 3-package config = the real first-run condition): a cell that plots a Japanese title WITHOUT any registration code completed in 21s end-to-end; assertions PASS — effective font.family includes Noto Sans JP, findfont resolves to the bundled NotoSansJP-Subset.otf, axes.unicode_minus is False, zero Glyph-missing warnings.
- Fix 3 (folder-open error on Windows): root cause confirmed in code — menu.rs open_with_xdg spawned xdg-open on every platform; on Windows the spawn itself fails and produced the reported error dialog. Notebooks dir existence was NOT the cause (RuntimePaths::resolve create_dir_all()s it at startup). Replaced with a pure open_command_for_os() (windows=explorer with forward-slash normalization, macos=open, linux=xdg-open), spawn-only (never waits, so explorer exit-code-1-on-success cannot surface as an error), open_directory() create_dir_all()s first, open_file() keeps the missing-file dialog. Unit tests for all three OS mappings PASS on Linux. Windows click-through remains pending the manual retest.
- Regressions: scripts/e2e_webkit.py full run SUCCESS (preload import, MEMFS->host sync, AI copy button, disk persistence); Contents API curl regression 14/14 PASS (root listing, PUT/GET, POST new, PATCH rename via {path}, checkpoints create/list/restore/delete, copy_from=501, missing=404, traversal blocked, DELETE). One script-side correction during the run: rename uses the {path} field, matching contents.rs PatchRequest.
- portable/README.txt now documents the log location and rotation.
- Environment note: the Playwright WPE MiniBrowser library set under ~/.cache/ms-playwright (symlinks into /tmp/pwlibs/root) had dangled after a reboot cleared /tmp; restored by re-downloading the dependency debs (libbacktrace0, libevent-2.1-7t64, libavif16 and its tree) into /tmp/pwlibs/root. This is test tooling only, not app code.

### Phase 5 addendum — network isolation verification (steer 2026-12-05)

Script: `tauri-spike/scripts/check_network_block.py` (Playwright WebKit,
server-only analog). Result: ALL PASS.

- CSP header measured on /lab/index.html: connect-src is limited to
  `self`, blob:, data:, the local app origin and ws://127.0.0.1:* —
  no external origin, no wildcard, no https: scheme source.
- Page-context fetch to https://example.com failed, and the browser
  console attributes the refusal to CSP verbatim: "Refused to connect to
  https://example.com/ because it does not appear in the connect-src
  directive of the Content Security Policy." A fetch to a LAN address
  with CORS fully open (so only CSP can block) was refused the same way,
  while a same-origin fetch succeeded — CSP enforcement is isolated as
  the blocking mechanism, not just header presence.
- In-kernel pyodide pyfetch to https://example.com returned no data
  within 60 s (mode: pending-no-response in this WebKit analog; it never
  produced an HTTP status). On the Windows WebView2 shell the expected
  surface is an exception; the portable README documents both outcomes
  as blocked.
- NOT provable in the analog: top-level navigation / new-window
  blocking. That lives in the Tauri shell (on_navigation allows only
  the local server origin and about:blank; on_new_window is Deny) and
  is code-reviewed only here. The portable README gained a
  "network isolation check" section so the Windows retest can confirm
  it (pyfetch exception + external links do not navigate away).

## Phase 6 — Documents default data dir, bootstrap config, portable mode, legacy migration

Design: [PHASE6_DESIGN.md](PHASE6_DESIGN.md).

1. **Design & Implementation Summary**:
   - Added `dirs = "6"` to `src-tauri/Cargo.toml`.
   - `config.rs`: Implemented 4-tier (+ legacy one-time redirect) data directory resolution priority: `EJS_DATA_DIR` (`EnvVar`) > `<config_dir>/ejs-tauri-spike/settings.json` `dataDir` (`BootstrapSettings`) > exe-adjacent `portable.marker` or `data/` directory (`Portable`) > legacy `<legacy_default>/config.json` `dataDir` one-time redirect with best-effort promotion into `settings.json` (`LegacyConfigRedirect`) > `<document_dir>/ejs-tauri-spike` with fallback chain to `~/Documents/ejs-tauri-spike` and `legacy_default_data_dir()` (`DocumentsDefault`).
   - Added `DataDirSource`, `MigrationReport`, `BootstrapSettings`, `save_bootstrap_data_dir()`, and extended `RuntimePaths` with `data_dir_source`, `migration_report`, and `startup_warnings`.
   - Updated `menu.rs` `change-data-dir` to persist via `config::save_bootstrap_data_dir()` (removing `update_config_data_dir()`), and append an `EJS_DATA_DIR` precedence note when `EJS_DATA_DIR` is set.
   - Exe-adjacent portable mode (`portable/portable.marker` shipped in portable ZIP only, anchored to `current_exe().parent()` rather than CWD for hijack-safety, strict `is_file()` / `is_dir()` checks).
   - Non-destructive one-time legacy migration (`DocumentsDefault` when target is fresh and `legacy_default` has migratable files): recursively copies `notebooks/` + `config.json` using `OpenOptions::create_new(true)` (never moves, never overwrites, skips symlinks, excludes `logs/`, non-fatal error collection).
   - `main.rs`: Logs resolved `data_dir` + `data_dir_source`, `startup_warnings`, and `MigrationReport` summary/errors immediately after `log::init(&paths.data_dir)`.
2. **Unit Tests (`cargo test`)**:
   - Result: `26 passed; 0 failed` (22 new tests in `config.rs`, 2 in `menu.rs`, 2 in `log.rs`).
   - Coverage: priority matrix (`resolve_data_dir_from_inputs`), portable detection (`detect_portable_data_dir`), bootstrap settings parsing/error handling (`parse_bootstrap_data_dir`, `read_bootstrap_data_dir`), freshness & non-destructive migration/no-overwrite/symlink-skip (`is_fresh_data_dir`, `migrate_legacy_data_dir`, `copy_file_no_overwrite`), plus existing `log.rs` and `menu.rs` tests.
3. **Linux Analog Verification**:
   - Documents default + legacy migration (fresh HOME, old location seeded with notebooks/old.ipynb, config.json, logs/app.log): log shows resolved data_dir ~/Documents/ejs-tauri-spike (source: default:documents) and migration copied=2, skipped_existing=0, errors=0; old.ipynb + config.json at the new location, welcome.ipynb seeded, old logs content NOT copied, old location left intact, logs/app.log created at the new location.
   - Bootstrap settings.json override: ~/.config/ejs-tauri-spike/settings.json with dataDir -> resolved data_dir <custom> (source: bootstrap:settings.json), data created at the custom path. EJS_DATA_DIR precedence exercised by the regression run (source: env:EJS_DATA_DIR).
   - Portable analog: exe beside portable.marker + jupyterlite/ -> resolved data_dir <exe_dir>/data (source: portable); notebooks created exe-adjacent; Documents default not used.
   - Existing regression suite against the live server (5-package preset seeded in config.json, as in earlier phases): scripts/e2e_webkit.py ALL SUCCESS (preload imports without piplite.install, MEMFS to host sync, AI copy button, host-drive disk persistence); scripts/check_font_auto.py ALL PASS; scripts/check_network_block.py ALL PASS. Driver checks total 14/14 PASS.
4. **Windows CI & Manual Retest Checklist**:
   - Workflow run ID: 47483357955 (SUCCESS, all steps green; actions/checkout@v7, actions/setup-node@v7, astral-sh/setup-uv@v7, actions/upload-artifact@v7 - check-run annotations empty and no Node.js 20 deprecation warning in the job log)
   - Artifact verification: ejs-tauri-windows-portable 373,580,418 bytes and ejs-tauri-windows 361,828,473 bytes on run 47483357955; the Assemble step log lists portable.marker (100 bytes) in the stage and its Test-Path guard passed, so the marker ships in the portable artifact.
   - Manual Windows checks:
     - [ ] Portable ZIP creates `.\data` next to `ejs-tauri-spike.exe` (`source: portable`)
     - [ ] NSIS installer uses `Documents\ejs-tauri-spike` and migrates from `%LOCALAPPDATA%\ejs-tauri-spike\data` on first run (excluding `logs/`)
     - [ ] Menu `設定 → データ保存先フォルダを変更...` persists to `%APPDATA%\ejs-tauri-spike\settings.json` and takes effect on restart
5. **Future Items (Not Implemented)**:
   - Two-variant policy concept (matching the existing `policy.json` configurable concept; **not implemented**):
     - **STRICT variant**: current behavior — no external network access allowed.
     - **CONFIGURABLE variant**: external network access allowed.
     - **CONFIGURABLE-side test viewpoints** (for future verification when/if implemented):
       - `pyfetch` to an external URL succeeds.
       - `piplite` can install an external package.

---

## Production Migration to Tauri (feat/tauri-migration, 2026-12-05)

### Summary
The Tauri 2 shell prototyped on spike/tauri-shell was promoted to the production shell on branch feat/tauri-migration (base: main at cfa458d). The Electron shell was removed. Its final state is preserved by the tag legacy/electron-v2.1.0 at cfa458d together with the full git history, so the Electron version remains recoverable.

### What changed
- Layout: src-tauri/ at the repository root. The two-stage asset build is unchanged (npm run build = build:ext + build:jupyter; no beforeBuildCommand); Tauri consumes the staged JupyterLite output. Development: npm run dev (tauri dev). Server-only mode: EJS_SERVER_ONLY=1 via cargo run.
- Identity: productName JupyterSandbox, Cargo package jupyter-sandbox, identifier io.github.chottokun.jupyter-sandbox, default data folder JupyterSandbox under Documents. The spike-era name ejs-tauri-spike is retired. A legacy compatibility chain promotes spike bootstrap settings and spike/Electron config.json dataDir redirects, and performs a one-time non-destructive copy migration (notebooks/ and config.json only, create_new, never overwrite) from spike and Electron data locations.
- Electron assets deleted: the Electron main process code, electron-builder configuration, and the Node tests for the deleted code. Kept: tests/prompt.test.js, tests/jupyterlite-integrity.test.js, tests/test_wheels.py.
- Parity completions against the Electron shell: Contents API copy_from implemented (the JupyterLab duplicate action); the server re-reads config dynamically per request (library preset switching parity).
- Beginner sample notebooks, seeded on first launch only when absent and never overwritten, embedded from src-tauri/templates/notebooks/: welcome.ipynb (Japanese production version), 01_basic_python.ipynb, 02_japanese_graph.ipynb (also demonstrates automatic Japanese font registration), 03_pandas_and_csv.ipynb, 04_file_read_write.ipynb. All samples run offline on preloaded packages only. DEFAULT_PRELOAD_PACKAGES was raised from 3 to 5 (adding pandas and numpy) so the pandas sample runs without an install step.
- JupyterLab output defaults baked into the build through overrides.json (schema-validated by jupyter lite check during the build): @jupyterlab/notebook-extension:tracker maxNumberOutputs 50 -> 20; @jupyterlab/filebrowser-extension:browser maxAutoOpenSizeMB 50 -> 20.
- CI: ci.yml restructured into security-audit, unit-and-integrity, and e2e-tauri-server jobs. tauri-windows.yml formalized (push and PR to main with path filters, plus workflow_dispatch; portable assembly extracted to scripts/package_windows_portable.ps1). release.yml build steps swapped to Tauri. release-please extra-files cover src-tauri/Cargo.toml and tauri.conf.json.
- Versions: Cargo.toml and tauri.conf.json aligned to 2.1.0 in this PR (the release-please manifest is not hand-edited). Proposal: merge with a BREAKING CHANGE footer so release-please proposes 3.0.0. The final call rests with the owner.

### Verification (Linux analog: standalone portable layout, WebKitGTK)
- cargo test: 38 passed, 0 failed. npm run test:js: 5 passed. tests/test_wheels.py: 33 passed. npm audit --audit-level=high: clean.
- Contents API regression suite: 22/22 PASS, including copy_from (same-directory -Copy naming, -Copy2 collision, missing source 404, path traversal rejected, subdirectory copy, self-recursion 400), checkpoints, rename, delete.
- WebKit E2E (tests/e2e/e2e_webkit.py): ALL SUCCESS — preload imports without piplite.install, MEMFS to host sync, AI copy button, disk persistence.
- Japanese font auto-registration (tests/e2e/check_font_auto.py): ALL PASS — Noto Sans JP selected, unicode_minus off, bundled font used, no glyph warnings.
- Network blocking (tests/e2e/check_network_block.py): ALL PASS — CSP connect-src local-only, external fetch refused, pyfetch returns no data.
- Sample notebooks: all five opened in JupyterLab and Run All — ALL PASS with the expected outputs; sample_sales.csv and sample_memo.txt synced to the host notebooks folder.

### Regression found during migration verification (fixed in 8ced153)
The Phase 5 preload-extension change that imports japanize-noto-sans-jp after piplite.install (automatic Japanese font registration) lived on the spike branch outside tauri-spike/ and was never part of main, so the first migration build silently lost it (check_font_auto failed: DejaVu fallback, glyph warnings). The block was restored byte-identically and check_font_auto passes again. The full spike-vs-main diff outside tauri-spike/ was three files; this was the only behavioral one. Lesson: cross-branch changes outside the spike directory must be diffed explicitly at migration time.

### Large-output stress test (owner-requested; not a merge blocker)
Method: Playwright WebKit against the standalone server build (WebKitGTK analog of the Linux shell). Notebooks were executed with Run All. Completion means the final marker output is present in the DOM and the execution prompts have settled. Responsiveness was probed with a JS evaluate every 5 s (8 s timeout). Windows/WebView2 may behave better; a real-machine check remains a future owner test.

| Case | Content | Budget | Result |
| --- | --- | --- | --- |
| mid_text | one cell printing 3,000 lines (about 290 KB of stream text) + marker cell | 240 s | Not finished: both cells still running at 240 s; page responsive in 48/48 probes; no crash |
| mid_figs | 10 matplotlib figures in one cell + marker cell | 240 s | Finished in about 15 s |
| mid_table | 20,000 x 6 DataFrame, full HTML display of head(1000) + marker cell | 240 s | Finished in about 15 s |
| stress_text | one cell printing 30,000 lines (about 2.9 MB of stream text) + marker cell | 600 s | Not finished: cells still running at 600 s; page responsive in 112/112 probes; no crash |

Conclusions, split into the three requested categories:
- Inherited weakness (not shell-specific): a single cell flooding stdout with thousands of stream messages stalls the execution pipeline for minutes. The cost sits in the JupyterLab frontend plus Pyodide kernel stream path (per-message append and re-render of one growing output). The Electron build used the same frontend and kernel, so the weakness is inherited, not introduced by the migration. The page does not freeze or crash — the main thread stayed responsive in every probe — but the notebook is effectively unusable until the flood drains.
- Shell difference: none observed. No crash or freeze attributable to the Tauri/WebKitGTK shell; figures and a large HTML table complete in seconds.
- Mitigated by defaults: partially. The baked-in overrides cap the number of rendered output items per cell (maxNumberOutputs 20) and oversized file auto-open (20 MB), which protect the many-outputs case; they cannot cap a single growing stream output, which is one item. Saving a notebook after execution completes persists outputs normally (verified: 10 figure outputs and execution counts written to disk), so a completed heavy notebook reopens through the capped rendering path. The effective mitigation for the flood case is a kernel-side stdout byte cap in the preload extension (truncate with a notice past roughly 512 KiB to 1 MiB per cell): Phase B, recorded below as a follow-up, not part of this PR. User guidance (enable output scrolling, clear outputs) is documented in docs/references/troubleshooting.md.

### Not yet proven
- Single-instance arbitration on a real desktop (the headless analog cannot exercise it).
- release.yml end to end: the Tauri-based release flow will first run at the next release.

### Future items (owner priority order, 2026-12-05)
1. Agent integration lane: an external agent generates a notebook (Contents API write already exists), executes it without a UI, verifies outputs and errors, and hands the user an execution-verified notebook. Missing pieces identified during the spike: a UI-independent execution API, machine-readable result return, session isolation. To be discussed on the same table as item 2.
2. Two variants (STRICT / CONFIGURABLE) with the LLM integration tiers (STRICT: ai-copy polish; LOCAL: localhost LLM; CONFIGURABLE: external API), and the repository name.
3. No-rebuild library addition (last priority: it needs user expertise and error handling is hard): wheel files placed in a designated folder under the data directory are installed automatically at kernel start through the preload piplite.install path. Pure-Python or Pyodide-compatible wheels only (wheels with C extensions cannot work); needs user-facing UI and explanation.

Other follow-ups: Phase B stdout byte cap (see the stress test above); runtime merge of a data-directory settings/overrides.json in the server; single-instance arbitration proof on a real desktop.

### Decisions left to the owner
- Merge of the migration PR.
- Version: the 3.0.0 proposal above.
- Repository name (with the two-variant discussion).
