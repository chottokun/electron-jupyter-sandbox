# Tauri 2 Replacement Shell — Spike Design Document

## 1. Spike File Layout & Runtime Path Resolution

### 1.1 Repository Layout

Create a self-contained `tauri-spike/` directory at the repository root. Reuse the existing `jupyterlite/` static build without rebuilding it.

```text
<repo-root>/
├── jupyterlite/                        # Existing 446MB static build (reused as-is)
├── tauri-spike/
│   ├── scripts/
│   │   ├── e2e_webkit.py               # Playwright WebKit E2E gate against Rust server
│   │   └── smoke_tauri.sh              # Headless/Xvfb smoke test for Tauri binary
│   └── src-tauri/
│       ├── Cargo.toml
│       ├── build.rs                    # Standard `tauri_build::build()`
│       ├── tauri.conf.json
│       ├── capabilities/
│       │   └── default.json
│       ├── icons/
│       │   └── icon.png                # Minimal 32x32 PNG (required by tauri-build)
│       └── src/
│           ├── main.rs                 # Entrypoint, EJS_SERVER_ONLY mode, Tauri window boot
│           ├── config.rs               # Path resolution, config.json, package categorization
│           ├── server.rs               # Local HTTP server, static routing, headers, JSON injection
│           └── contents.rs             # Jupyter Contents API + checkpoints + traversal guard
```

### 1.2 `tauri-spike/src-tauri/Cargo.toml`

```toml
[package]
name = "ejs-tauri-spike"
version = "0.1.0"
edition = "2021"

[build-dependencies]
tauri-build = { version = "2", features = [] }

[dependencies]
tauri = { version = "2", features = [] }
tiny_http = "0.12"
serde = { version = "1", features = ["derive"] }
serde_json = "1"
percent-encoding = "2"
base64 = "0.22"
chrono = { version = "0.4", default-features = false, features = ["clock", "std"] }
```

> **Note:** No `tokio`, `axum`, `tower`, or Tauri plugins are required for the spike. `chrono` is only used for ISO-8601 UTC timestamps (`DateTime::<Utc>::from(system_time).to_rfc3339()`). Static MIME types are mapped by a small ~20-line match table in `server.rs` (avoiding `mime_guess` misclassifying `.mjs` or `.wasm`).

### 1.3 Runtime Path Resolution (`src/config.rs`)

Implement `RuntimePaths::resolve() -> Result<RuntimePaths, String>`:

```rust
pub struct RuntimePaths {
    pub jupyterlite_dir: PathBuf,
    pub data_dir: PathBuf,
    pub notebooks_dir: PathBuf,
}
```

Resolution order:

1. **`jupyterlite_dir`**:
   - Env var `EJS_JUPYTERLITE_DIR` (if set and non-empty).
   - Walk up from `std::env::current_dir()` and `std::env::current_exe()` checking `<dir>/jupyterlite/lab/index.html` (handles running from repo root, `tauri-spike/`, or `tauri-spike/src-tauri/target/debug/`).
   - Fail fast at startup if `<jupyterlite_dir>/lab/index.html` or `<jupyterlite_dir>/jupyter-lite.json` does not exist.
2. **`data_dir`**:
   - Env var `EJS_DATA_DIR` (if set and non-empty).
   - Default base dir: `$XDG_DATA_HOME/ejs-tauri-spike/data` (fallback `$HOME/.local/share/ejs-tauri-spike/data`).
   - If `<default_data_dir>/config.json` exists and sets `"dataDir"`, override `data_dir` with that value (unless `EJS_DATA_DIR` was explicitly set).
3. **`notebooks_dir`**:
   - Always `<data_dir>/notebooks`.
   - Call `fs::create_dir_all(&notebooks_dir)` on startup.
   - If `notebooks_dir` is empty and a seed `welcome.ipynb` exists (optional env `EJS_WELCOME_IPYNB` or repo fallback), copy it to `<notebooks_dir>/welcome.ipynb`.

---

## 2. Serving Decision: Local Rust HTTP Server vs Tauri Custom Protocol

### 2.1 Decision: Local HTTP Server on `127.0.0.1`

Use an embedded local HTTP server bound to `127.0.0.1` (scanning ports `58888..=58988`, falling back to `127.0.0.1:0`) and point the Tauri WebView directly at `http://127.0.0.1:<port>/lab/index.html`.

#### Why NOT Tauri Custom Protocol (`tauri://` / `asset://`)

| Concern | Custom Protocol (`tauri://`, `asset://`) | Local HTTP (`http://127.0.0.1:<port>`) |
| --- | --- | --- |
| **Service Worker scope** | WebKitGTK restricts Service Workers to `https://` and `http://localhost` / `http://127.0.0.1`. Custom schemes fail registration or break scope. | `127.0.0.1` is a W3C potentially trustworthy origin; SW registration works identically to Electron. |
| **COOP / COEP headers** | `webkit_uri_scheme_request_finish_with_response` has inconsistent COOP/COEP header enforcement across WebKitGTK builds. | Parsed through standard HTTP response pipeline. |
| **`/api/contents` REST** | Non-GET methods (`PUT`/`PATCH`/`DELETE`/`OPTIONS`) and request bodies have known edge cases in custom URI scheme handlers. | Full HTTP/1.1 method, status code, query string, and body support. |
| **Pyodide Web Worker** | Module workers (`new Worker(..., {type:'module'})`) + `WebAssembly.instantiateStreaming` rely on standard HTTP origin & `application/wasm` MIME semantics. | Works out of the box with exact `Content-Type` control. |
| **Standalone E2E testing** | Cannot be tested with Playwright without launching the full Tauri binary. | Trivially testable with `EJS_SERVER_ONLY=1` + Playwright WebKit. |

### 2.2 HTTP Crate Selection

| Option | Verdict | Rationale |
| --- | --- | --- |
| **`tiny_http = "0.12"`** | **Selected** | ~6 tiny transitive deps, <2s compile, negligible binary size (~150KB), built-in `Response::from_file` for zero-copy streaming of 446MB Pyodide assets (`.wasm`/`.data`/`.whl`), exact arbitrary header control, no async runtime required for `EJS_SERVER_ONLY=1`. Spawn a fixed pool of 8 worker threads calling `Arc<tiny_http::Server>::recv()` to handle concurrent JupyterLite/Pyodide requests cleanly. |
| `axum` + `tokio` + `tower-http` | Rejected for spike | Adds ~40+ crates and compile latency; async throughput is unnecessary for a single-user localhost server. Easy to swap later if streaming/SSE is ever needed. |
| `std::net::TcpListener` only | Rejected | Hand-rolling HTTP/1.1 keep-alive, chunked encoding, and header parsing introduces subtle bugs with WebKitGTK and Playwright. |

### 2.3 Routes & Response Headers (`src/server.rs`)

#### Route Dispatch Order

1. `path == "/api/contents"` or `path.starts_with("/api/contents/")` -> `contents::handle_request(...)`
2. `path == "/jupyter-lite.json"` or `path == "/lab/jupyter-lite.json"` -> `handle_jupyter_lite_json(...)` (dynamic injection)
3. Rewrite prefixes before static lookup:
   - `/lab/pypi/*` -> `/pypi/*`
   - `/lab/static/*` -> `/static/*`
4. Static file resolution under `jupyterlite_dir` (with traversal check; trailing `/` maps to `index.html`).

#### Static Response Headers (Matching `src/server.js`)

Apply to all static responses and `/jupyter-lite.json`:

```text
Content-Security-Policy: default-src 'self' 'unsafe-inline' 'unsafe-eval' 'wasm-unsafe-eval' blob: data: http://127.0.0.1:<port>; worker-src 'self' blob:; connect-src 'self' blob: data: http://127.0.0.1:<port>;
Cross-Origin-Opener-Policy: same-origin
Cross-Origin-Embedder-Policy: credentialless
Cross-Origin-Resource-Policy: cross-origin
Cache-Control: no-cache
```

> **WebKitGTK 2.52.6 & COEP note:** `COEP: credentialless` matches `src/server.js`. WebKit has historically required `COEP: require-corp` to flip `window.crossOriginIsolated` to `true`. Because every static asset and API response is served from `127.0.0.1` with `CORP: cross-origin`, changing `credentialless` to `require-corp` is a safe 1-line fallback if `SharedArrayBuffer` is ever needed. Pyodide in JupyterLite runs single-threaded inside its Web Worker and does **not** require `SharedArrayBuffer` for standard execution or MEMFS sync.

#### Explicit MIME Map (`mime_for_path`)

- `.html` -> `text/html; charset=utf-8`
- `.js`, `.mjs` -> `application/javascript; charset=utf-8`
- `.css` -> `text/css; charset=utf-8`
- `.json`, `.map` -> `application/json; charset=utf-8`
- `.wasm` -> `application/wasm`
- `.svg` -> `image/svg+xml`
- `.png` -> `image/png`
- `.ico` -> `image/x-icon`
- `.woff2` -> `font/woff2`
- `.whl`, `.zip`, `.data` -> `application/octet-stream`
- Default -> `application/octet-stream`

---

## 3. Minimal Contents API in Rust (`src/contents.rs`)

### 3.1 Endpoint Table

All `/api/contents*` responses include CORS headers:
- `Access-Control-Allow-Origin: *`
- `Access-Control-Allow-Methods: GET, POST, PUT, PATCH, DELETE, OPTIONS`
- `Access-Control-Allow-Headers: Content-Type, Authorization, X-XSRFToken`
- `Cache-Control: no-cache`

| Method | Route | Behavior | Status Codes |
| --- | --- | --- | --- |
| `OPTIONS` | `/api/contents*` | CORS preflight | `204` |
| `GET` | `/api/contents` or `/api/contents/<path>` | Directory listing (`content != 0` includes child models, skipping dotfiles), file (text or base64 via NUL-byte sniffing), or `.ipynb` (parsed JSON, `format: "json"`). | `200`, `403`, `404` |
| `PUT` | `/api/contents/<path>` | Create/overwrite directory, notebook (serialize JSON), or file (`text` UTF-8 or `base64` decode). Creates parent dirs as needed. | `200` (updated), `201` (created), `400`, `403` |
| `POST` | `/api/contents` or `/api/contents/<dir>` | `newUntitled`: creates `Untitled.ipynb`, `untitled.txt`, or `Untitled Folder` with counter suffix (`Untitled1.ipynb`, etc.) based on body `{type, ext}`. | `201`, `400`, `403`, `404`, `501` (if `copy_from`) |
| `PATCH` | `/api/contents/<path>` | If `body.path` present: rename/move (`409` if target exists). Else return current model. | `200`, `403`, `404`, `409` |
| `DELETE` | `/api/contents/<path>` | Recursive delete (`remove_dir_all` / `remove_file`). | `204`, `403`, `404` |
| `GET` | `/api/contents/<path>/checkpoints` | Return `Vec<CheckpointModel>` (0 or 1 item for `checkpoint-1`). | `200`, `403`, `404` |
| `POST` | `/api/contents/<path>/checkpoints` | Copy file to `<parent>/.ipynb_checkpoints/<stem>-checkpoint-1<ext>`, return `CheckpointModel`. | `201`, `403`, `404` |
| `POST` | `/api/contents/<path>/checkpoints/<id>` | Restore checkpoint file over `<path>`. | `204`, `403`, `404` |
| `DELETE` | `/api/contents/<path>/checkpoints/<id>` | Delete checkpoint file if present. | `204`, `403`, `404` |

### 3.2 Data Structures

```rust
#[derive(Serialize)]
pub struct ContentsModel {
    pub name: String,
    pub path: String,
    #[serde(rename = "type")]
    pub kind: String,                 // "directory" | "file" | "notebook"
    pub writable: bool,               // always true
    pub created: String,              // ISO-8601 UTC
    pub last_modified: String,        // ISO-8601 UTC
    pub mimetype: Option<String>,     // Some("application/x-ipynb+json") for notebook, else None
    pub content: Option<serde_json::Value>,
    pub format: Option<String>,       // Some("json" | "text" | "base64") or None
    pub size: Option<u64>,
}

#[derive(Serialize)]
pub struct CheckpointModel {
    pub id: String,                   // "checkpoint-1"
    pub last_modified: String,        // ISO-8601 UTC
}

#[derive(Deserialize)]
pub struct PutRequest {
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub format: Option<String>,
    pub content: Option<serde_json::Value>,
}

#[derive(Deserialize, Default)]
pub struct PostRequest {
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub ext: Option<String>,
    pub copy_from: Option<String>,
}

#[derive(Deserialize, Default)]
pub struct PatchRequest {
    pub path: Option<String>,
}
```

### 3.3 Implementation Details

- **NUL-byte sniffing (`GET` file):** Read file bytes. If `bytes.contains(&0)` or `std::str::from_utf8(&bytes).is_err()`, return `format = Some("base64")` and `content = Some(Value::String(STANDARD.encode(&bytes)))`; otherwise return `format = Some("text")` and `content = Some(Value::String(text))`.
- **Empty notebook template (`POST` `newUntitled` with `type == "notebook"`):**
  ```json
  {"cells":[],"metadata":{},"nbformat":4,"nbformat_minor":5}
  ```
- **Checkpoints:** Given safe target file `<dir>/<stem><ext>`, checkpoint path is `<dir>/.ipynb_checkpoints/<stem>-checkpoint-1<ext>`. Create `.ipynb_checkpoints` on `POST /checkpoints`. Directory listings in `GET` skip all entries whose filename starts with `.`.
- **Path traversal guard (`resolve_safe_path(root: &Path, raw_rel: &str) -> Result<PathBuf, u16>`):**
  1. Percent-decode `raw_rel`. Reject if it contains `\0`.
  2. Split on `/` and `\`, reject any segment equal to `..`.
  3. Join clean segments onto `canonical_root` (`fs::canonicalize(root)`).
  4. If the target exists, `fs::canonicalize(&candidate)` and assert `.starts_with(&canonical_root)` (blocks symlink escapes). If it does not yet exist, canonicalize its nearest existing ancestor and assert `.starts_with(&canonical_root)`.
  5. Any violation returns HTTP `403`.

### 3.4 Scope Cut for Spike

- **Must implement:** `GET` (dir/file/notebook), `PUT` (save), `POST` (`newUntitled`), `PATCH` (rename), `DELETE`, `GET/POST` checkpoints — JupyterLab calls these during launcher notebook creation, cell save, and `preload-extension` MEMFS-to-host sync.
- **Cut for spike:** `POST` with `copy_from` (return `501 Not Implemented`). Checkpoint restore/delete are trivial (~15 LOC) and worth keeping so JupyterLab never hits 404/405.

---

## 4. `jupyter-lite.json` Injection in Rust (`src/config.rs` & `src/server.rs`)

### 4.1 Config Reading (`src/config.rs`)

```rust
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfig {
    pub data_dir: Option<String>,
    pub preload_packages: Option<Vec<String>>,
}
```

Read `<data_dir>/config.json` (fallback: `<jupyterlite_dir>/../config.json`). If absent or `preload_packages` is `None`, use the default list:

```rust
pub const DEFAULT_PRELOAD_PACKAGES: &[&str] = &[
    "japanize-noto-sans-jp",
    "matplotlib",
    "openpyxl",
];
```

### 4.2 Package Categorization

Build the local-wheel set once at startup by combining:
1. A static known set matching `src/server.js`: `["japanize-noto-sans-jp", "openpyxl", "seaborn", "python-docx"]`.
2. Dynamic discovery: scan `<jupyterlite_dir>/pypi/*.whl`, extract the distribution name prefix before the first `-`, lowercase, and replace `_` with `-`.

For each package `pkg` in `preload_packages`:
- Normalize `norm = pkg.to_lowercase().replace('_', "-")`.
- If `local_wheels.contains(&norm)` -> push `pkg` to `piplite_pkgs`.
- Else -> push `pkg` to `pyodide_pkgs`.

With the E2E config `preloadPackages = ["japanize-noto-sans-jp", "matplotlib", "pandas", "numpy", "openpyxl"]`:
- `pyodide_pkgs` = `["matplotlib", "pandas", "numpy"]`
- `piplite_pkgs` = `["japanize-noto-sans-jp", "openpyxl"]`

### 4.3 JSON Injection (`inject_jupyter_lite_json`)

On `GET /jupyter-lite.json`:
1. Read `<jupyterlite_dir>/jupyter-lite.json` and parse into `serde_json::Value`.
2. Build plugin config object:
   ```rust
   let kernel_cfg = serde_json::json!({
       "pyodideUrl": "./static/pyodide/pyodide.mjs",
       "loadPyodideOptions": {
           "packages": pyodide_pkgs,
       },
       "piplitePreloadPackages": piplite_pkgs,
   });
   ```
3. Ensure `root["jupyter-config-data"]` is an object, and insert `kernel_cfg` under `"@jupyterlite/pyodide-kernel-extension:kernel"` in **both**:
   - `root["jupyter-config-data"]["settingsOverrides"]`
   - `root["jupyter-config-data"]["litePluginSettings"]`
4. Serialize and return with `200 OK`, `Content-Type: application/json; charset=utf-8`, and the standard static headers (`Cache-Control: no-cache`, COOP/COEP/CORP, CSP).

---

## 5. Tauri Shell Specifics

### 5.1 `tauri-spike/src-tauri/tauri.conf.json`

```json
{
  "$schema": "https://schema.tauri.app/config/2",
  "productName": "ejs-tauri-spike",
  "version": "0.1.0",
  "identifier": "com.ejs.tauri-spike",
  "build": {
    "frontendDist": "../dist"
  },
  "app": {
    "windows": [],
    "security": {
      "csp": null
    }
  },
  "bundle": {
    "active": false,
    "icon": ["icons/icon.png"]
  }
}
```

- **Why `windows: []`:** The local HTTP server binds its port in `main.rs` before the WebView opens. Creating the window in Tauri's `.setup(|app| ...)` hook with `WebviewWindowBuilder::new(app, "main", WebviewUrl::External(url.parse()?))` ensures the dynamic port is known before navigation.
- **Why `csp: null`:** Tauri's `security.csp` injects CSP onto custom-protocol/bundled assets. Because the WebView loads `http://127.0.0.1:<port>/lab/index.html`, the local Rust server sends the authoritative `Content-Security-Policy` header (including the exact bound port and `'wasm-unsafe-eval'`). Disabling Tauri's CSP prevents conflicting/duplicate policies.
- **Note on `frontendDist`:** Create an empty `tauri-spike/dist/index.html` placeholder so `tauri-build` succeeds; it is never loaded because `WebviewUrl::External` is used.

### 5.2 Capabilities & Permissions (`capabilities/default.json`)

```json
{
  "$schema": "../gen/schemas/desktop-schema.json",
  "identifier": "default",
  "description": "Minimal capability for Tauri spike",
  "windows": ["main"],
  "permissions": ["core:default"]
}
```

- **No `@tauri-apps/api` usage is needed for the spike.** All browser-to-host communication (`host-drive-extension`, `preload-extension`) uses `fetch()` against `http://127.0.0.1:<port>/api/contents/...`, and `ai-copy-extension` uses standard browser Clipboard APIs.

### 5.3 `src/main.rs` Boot Sequence

```rust
fn main() {
    let paths = config::RuntimePaths::resolve().expect("failed to resolve paths");
    let app_cfg = config::load_config(&paths);
    let (port, handle) = server::start(paths, app_cfg).expect("failed to start HTTP server");
    let url = format!("http://127.0.0.1:{port}/lab/index.html");
    println!("EJS_SERVER_URL=http://127.0.0.1:{port}");

    if std::env::var("EJS_SERVER_ONLY").as_deref() == Ok("1") {
        handle.join().expect("server thread panicked");
        return;
    }

    tauri::Builder::default()
        .setup(move |app| {
            let parsed = tauri::Url::parse(&url)?;
            tauri::WebviewWindowBuilder::new(app, "main", tauri::WebviewUrl::External(parsed))
                .title("JupyterLite (Tauri Spike)")
                .inner_size(1280.0, 800.0)
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
```

### 5.4 Dropped Features for Spike & `window.ElectronApp` Impact

- **Dropped for spike:** Single-instance lock (`tauri-plugin-single-instance`), native application menus, open/save/export file dialogs, `policy.json` enforcement, Electron `webRequest` external network blocker, and the `window.ElectronApp` preload IPC bridge.
- **`window.ElectronApp` consequence:** The 3 federated extensions (`host-drive`, `preload`, `ai-copy`) run purely browser-side and do not require `window.ElectronApp` for notebook execution, MEMFS sync, or clipboard copy. Any UI code guarded by `if (window.ElectronApp)` will silently no-op. Verify during the smoke test that no unguarded `window.ElectronApp.<method>` calls throw at startup; if any do, inject a 5-line stub via `WebviewWindowBuilder::initialization_script("window.ElectronApp = window.ElectronApp || {};")`.

---

## 6. WebKitGTK 2.52.6 + Pyodide Risk Register

| Risk Area | Likelihood | Impact | Analysis & Mitigation / Fallback |
| --- | --- | --- | --- |
| **Service Worker on `http://127.0.0.1`** | Low | Low | `127.0.0.1` is a secure context in WebKitGTK 2.52.6. If SW registration ever fails (e.g., ephemeral session), JupyterLite still boots and `host-drive` works because all API calls hit the local HTTP server directly. |
| **WASM + `'wasm-unsafe-eval'` CSP** | Low | High | WebKitGTK 2.52.6 supports `'wasm-unsafe-eval'`, and our CSP also keeps `'unsafe-eval'` (matching `server.js`). Ensure `.wasm` is served with exact `Content-Type: application/wasm` so `WebAssembly.instantiateStreaming` succeeds. |
| **ES Module Web Workers (Pyodide)** | Low | High | Supported in WebKitGTK 2.52.6. CSP must explicitly include `worker-src 'self' blob:` (not just `default-src`). Verify `.mjs` is served as `application/javascript`. |
| **`SharedArrayBuffer` / `crossOriginIsolated`** | Medium | Low | WebKitGTK may ignore `COEP: credentialless` and leave `window.crossOriginIsolated === false`. **Pyodide still runs single-threaded** inside its Web Worker and passes the E2E gate without `SharedArrayBuffer`. If `crossOriginIsolated` is later required, switch header to `COEP: require-corp` (safe since all resources are local with `CORP: cross-origin`). |
| **IndexedDB (JupyterLite settings/state)** | Low | Medium | Supported on `http://127.0.0.1`, but origin includes the port. If the port changes between runs, JupyterLab workspace state resets. **Mitigation:** Always try port `58888` first. Host notebooks are stored on disk via `/api/contents`, unaffected by IndexedDB. |
| **`localStorage` persistence partition vs Electron `persist:`** | Medium | Low | Electron scopes storage to `<userData>` via `persist:` partition; WebKitGTK defaults to `$XDG_DATA_HOME/<identifier>/` keyed by origin. **Mitigation:** Acceptable for spike; for full migration, configure a custom `WebKitNetworkSession` data directory under `<dataDir>/webview-data`. |
| **Headless / software rendering crashes in WebKitGTK** | High (under Xvfb) | Medium | WebKitGTK 2.52 uses DMA-BUF/EGL by default and can render a blank screen or crash under `Xvfb`. **Mitigation:** Set `WEBKIT_DISABLE_DMABUF_RENDERER=1` (and `WEBKIT_DISABLE_COMPOSITING_MODE=1` if needed) in smoke tests. |

---

## 7. Verification Plan

### 7.1 Stage A — Playwright WebKit E2E Against Standalone Rust Server

Run the compiled Rust binary in server-only mode and execute `tauri-spike/scripts/e2e_webkit.py` (adapted from `tests/e2e/kernel-preload.e2e.py` using `p.webkit.launch()`):

1. Create a temp data dir with `config.json`:
   ```json
   { "preloadPackages": ["japanize-noto-sans-jp", "matplotlib", "pandas", "numpy", "openpyxl"] }
   ```
2. Launch `EJS_SERVER_ONLY=1 EJS_JUPYTERLITE_DIR=<repo>/jupyterlite EJS_DATA_DIR=<tmp> ./target/release/ejs-tauri-spike`, parse `EJS_SERVER_URL=http://127.0.0.1:<port>` from stdout.
3. Run Playwright WebKit (`p.webkit.launch(headless=True)`):
   - `page.goto(f"{base_url}/lab/index.html")`, wait for `#jp-main-dock-panel`.
   - Fetch `/jupyter-lite.json`, assert `matplotlib` + `pandas` in `loadPyodideOptions.packages` and `japanize-noto-sans-jp` + `openpyxl` in `piplitePreloadPackages`.
   - Open a Python notebook from Launcher, enter code importing `numpy`, `pandas`, `matplotlib`, `japanize_noto_sans_jp`, `openpyxl`, writing `SYNC_OK_123` to `auto_synced_from_pyodide.txt` in MEMFS, and printing `E2E_PRELOAD_SUCCESS`; press `Shift+Enter`.
   - Assert cell output contains `E2E_PRELOAD_SUCCESS`.
   - Poll `GET /api/contents/auto_synced_from_pyodide.txt` until `content == "SYNC_OK_123"`.
   - Assert AI-copy toolbar button is visible.

- **What Stage A proves:** Rust HTTP server routing/headers, `jupyter-lite.json` injection, package categorization, full Contents API lifecycle, Pyodide + packages + MEMFS sync under the WebKit engine, and federated extensions.
- **What Stage A does NOT prove:** Tauri binary GTK/WebKitGTK window boot and system WebKitGTK 2.52.6 runtime compatibility (Playwright uses its own bundled WebKit).

### 7.2 Stage B — Real Tauri Binary Smoke Test (`tauri-spike/scripts/smoke_tauri.sh`)

```bash
WEBKIT_DISABLE_DMABUF_RENDERER=1 \
WEBKIT_INSPECTOR_HTTP_SERVER=127.0.0.1:9222 \
EJS_JUPYTERLITE_DIR="$(pwd)/jupyterlite" \
EJS_DATA_DIR="$TMP_DATA" \
xvfb-run -a ./tauri-spike/src-tauri/target/release/ejs-tauri-spike
```

Checks during a 15–30s run:
- Stdout prints `EJS_SERVER_URL=http://127.0.0.1:<port>`.
- Server request logs show `200` for `/lab/index.html`, `/jupyter-lite.json`, `/static/pyodide/pyodide.mjs`, and `/api/contents` (no `404`/`500` on core assets).
- No fatal GTK/WebKitGTK segfaults or abort signals.
- Optional: connect to `http://127.0.0.1:9222` (WebKitGTK remote inspector) to verify zero uncaught JS console errors and inspect `window.crossOriginIsolated`.

> **Honest limitation over SSH without a display server:** If neither `DISPLAY`/`WAYLAND_DISPLAY` nor `xvfb-run` is available, GTK/WebKitGTK cannot initialize a `GdkDisplay` and will exit immediately (`cannot open display`). In that environment, Stage A is the automated gate, and Stage B must be run on a workstation or CI runner with `xvfb-run`.

### 7.3 Stage C — Host-Drive Persistence Proof

Verified at the end of Stage A (before cleaning up `<tmp>`):
1. **API proof:** `GET /api/contents/auto_synced_from_pyodide.txt` returns `200` with `json["content"] == "SYNC_OK_123"`.
2. **Disk proof:** Assert `(Path(tmp_data) / "notebooks" / "auto_synced_from_pyodide.txt").read_text(encoding="utf-8") == "SYNC_OK_123"`.

---

## 8. Migration Cost Estimate Beyond the Spike

| Workstream | Est. Effort | Implementation Path & Notes |
| --- | --- | --- |
| **Native menus & dialogs** | 1–2 days | Use Tauri 2 `tauri::menu::MenuBuilder` + `tauri-plugin-dialog` for Import Notebook, Export Notebook, and Change Data Directory. |
| **Import/Export IPC bridge** | 1 day | Expose `#[tauri::command]` handlers (`open_file`, `save_file`, `export_file`) and inject a thin `window.ElectronApp` compatibility shim via `WebviewWindowBuilder::initialization_script` so browser code needs minimal/zero changes. |
| **Network filter (`webRequest` replacement)** | 1–2 days | WebKitGTK lacks Electron's general `webRequest` subresource interceptor. Equivalent in Tauri 2: (1) `WebviewWindowBuilder::on_navigation` to block all non-`127.0.0.1` top-level navigations; (2) strict CSP (`default-src`/`connect-src`/`img-src`/`script-src` restricted to `'self' http://127.0.0.1:<port> blob: data:`) when external network is disabled; (3) read `policy.json` (`{configurable: false}`) to lock config UI and CSP mode. |
| **Single-instance & lifecycle** | 0.5 day | Add `tauri-plugin-single-instance`, graceful server shutdown on `RunEvent::Exit`, and `config.json` write/reload on data-dir change. |
| **Auto-update** | 1–2 days | Integrate `tauri-plugin-updater` with signed release manifests and update endpoint (only if external network is permitted by `policy.json`). |
| **Packaging & bundle size** | 1–2 days | Bundle `jupyterlite/` via `tauri.conf.json` `bundle.resources`. **Size comparison:** Electron runtime (~160–200MB) + `jupyterlite/` (446MB) ≈ **610–650MB** vs Tauri binary (~10–15MB) + `jupyterlite/` (446MB) ≈ **456–461MB** (~150–190MB smaller installer, significantly lower idle RAM). |
| **Windows / macOS QA & WebView parity** | 2–3 days | **Windows (WebView2 / Chromium):** Full `COEP: credentialless`, Service Workers, and `SharedArrayBuffer` parity with Electron. **macOS (WKWebView):** Same WebKit family as WebKitGTK; Service Workers work on `127.0.0.1`, prefer `COEP: require-corp` if `SharedArrayBuffer` is needed, ensure `Info.plist` allows localhost networking (`NSAllowsLocalNetworking`) if ATS blocks loopback on older macOS. |

**Total estimated effort beyond spike:** ~8–12 engineering days for a full cross-platform production replacement.
