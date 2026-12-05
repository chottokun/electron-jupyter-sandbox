[English](contents-api-and-host-drive.en.md) | [日本語](contents-api-and-host-drive.md)

---
type: Component Specification
title: Contents API & Host Drive Integration Specification
description: Technical specification for Rust (tiny_http) Contents API (src-tauri/src/contents.rs), Tauri bridge (shim.js + bridge.rs), and Contents.IDrive extension for direct host OS directory binding and security validation.
tags:
  - contents-api
  - host-drive
  - tauri
  - jupyterlab
  - security
status: stable
generated:
  by: agent:antigravity
  at: '2026-09-10T00:00:00Z'
---

# Contents API & Host Drive Integration Specification (`src-tauri/src/contents.rs` & `packages/host-drive-extension`)

This component provides the core architecture to bridge **"secure code execution inside WebAssembly (Pyodide) browser sandbox"** with **"direct file system operations on the host OS (`notebooks/`)"**.

It consists of a Rust REST API delivery layer conforming to the official Jupyter Server `FileContentsManager` specification (`src-tauri/src/contents.rs` & `src-tauri/src/server.rs`), a Tauri native dialog bridge (`src-tauri/src/shim.js` + `src-tauri/src/bridge.rs`), and a TypeScript frontend JupyterLab extension that substitutes the primary default contents drive.

```mermaid
sequenceDiagram
    autonumber
    participant UI as JupyterLab UI
    participant HD as HostDrive (Contents.IDrive)
    participant Server as Rust HTTP Server (server.rs /api/contents)
    participant FCM as Contents Handler (src-tauri/src/contents.rs)
    participant FS as Host File System (notebooks/)

    UI->>HD: Notebook Save / File Operation Request
    HD->>Server: HTTP PUT / PATCH / DELETE / GET (/api/contents/path)
    Server->>FCM: resolve_safe_path(root, raw_rel) Path Traversal Validation
    alt Path Outside Boundary (.. or absolute path)
        FCM-->>Server: HTTP 403 Forbidden ("Access Denied")
        Server-->>UI: Display Error Dialog
    else Path Inside Boundary (Allowed)
        FCM->>FS: Safe File I/O (JSON / UTF-8 / Base64)
        FS-->>FCM: Result / Metadata
        FCM-->>Server: Jupyter Contents Model Response
        Server-->>HD: 200 OK (JSON)
        HD-->>UI: Emit File Changed Signal (fileChanged)
    end
```

---

## 1. Rust Contents API (`src-tauri/src/contents.rs`)

A Rust implementation of the official Jupyter Server `FileContentsManager` specification (BSD-3-Clause).

### Security & Path Traversal Prevention
For every file operation request, `resolve_safe_path` evaluates and verifies path boundaries against the host root directory (`notebooks_dir`).

```rust
pub fn resolve_safe_path(root: &Path, raw_rel: &str) -> Result<PathBuf, u16> {
    let decoded = percent_decode_str(raw_rel)
        .decode_utf8()
        .map_err(|_| 403u16)?;

    if decoded.contains('\0') {
        return Err(403);
    }

    let canonical_root = fs::canonicalize(root).map_err(|_| 500u16)?;
    let mut candidate = canonical_root.clone();

    for seg in decoded.split(['/', '\\']) {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return Err(403);
        }
        candidate.push(seg);
    }
    // Canonicalizes existing target (or nearest existing ancestor for new paths)
    // and enforces starts_with(&canonical_root), returning 403 Forbidden otherwise.
    ...
}
```

* **Null Byte & `..` Rejection**: Any request containing null bytes or `..` path segments after URL decoding is immediately rejected with `403 Forbidden`.
* **Canonicalization & Symlink Boundary Check**: Existing targets (or the nearest existing ancestor for new files) are resolved via `fs::canonicalize` and verified with `starts_with(&canonical_root)`, eliminating directory traversal and symlink escape vectors.

### Supported Endpoints Specification
The internal Rust HTTP server (`src-tauri/src/server.rs`) routes `/api/contents/*` to `contents::handle_request`:

| HTTP Method | API Endpoint Path | Functionality | Handler Function |
| :--- | :--- | :--- | :--- |
| `GET` | `/api/contents/:path*` | Fetch file or directory content model | `dispatch` (`build_model`) |
| `PUT` | `/api/contents/:path*` | Save/update file, notebook, or directory | `handle_put` |
| `POST` | `/api/contents/:path*` | Create new untitled item or copy file (`copy_from`) | `handle_post` (`perform_copy_from`) |
| `PATCH` | `/api/contents/:path*` | Rename or move file/directory | `handle_patch` |
| `DELETE` | `/api/contents/:path*` | Delete file/directory | `handle_delete` |
| `GET/POST/DELETE` | `/api/contents/:path*/checkpoints` | List, create, restore, or delete checkpoints (`.ipynb_checkpoints`) | `handle_checkpoints_root` / `handle_checkpoint_item` |

### Internal HTTP Server (`src-tauri/src/server.rs`) Modular Architecture
`src-tauri/src/server.rs` separates concerns into dedicated functions:

* **`handle_static`**: Static asset delivery (HTML, JS, CSS, Wasm, Wheels). Encapsulates `resolve_safe_path` traversal validation, existence check, MIME resolution (`mime_for_path`), and security headers.
* **`add_static_headers`**: Attaches `Cross-Origin-Opener-Policy`, `Cross-Origin-Embedder-Policy`, `Cross-Origin-Resource-Policy`, and strict Content Security Policy (`CSP`) headers.
* **`handle_jupyter_lite_json` / `build_jupyter_lite_json_body`**: Injects user overrides and preloaded package configurations (`loadPyodideOptions.packages` / `piplitePreloadPackages`) into `jupyter-lite.json`.
* **`contents::handle_request`**: Dispatches `/api/contents/...` and `/checkpoints` REST operations, including safe request body parsing (`read_body_bytes`).

### Tauri Native Bridge (`src-tauri/src/shim.js` + `src-tauri/src/bridge.rs`)
Communication between the WebView2 frontend and OS native file dialogs (import/export) is mediated by the Tauri initialization shim (`shim.js`) and Rust commands (`bridge.rs`):

* **Compatibility Shim (`shim.js`)**: Exposes `window.ElectronApp` (`isTauri: true`) on WebView initialization, bridging `window.__TAURI__.core.invoke` and event subscriptions (`app:file-imported` / `app:request-export-data`).
* **Export Allowlist (`pending_export_targets` in `bridge.rs`)**: When exporting, only the absolute path explicitly chosen by the user in the native Save dialog is registered in `BridgeState.pending_export_targets` (`Mutex<HashSet<PathBuf>>`). `ejs_complete_export_file` verifies and consumes this allowlist entry before writing, preventing arbitrary file writes from frontend scripts.

### Automated Verification
Unit tests in `src-tauri/src/contents.rs` (`npm run test:rust`) and `tests/jupyterlite-integrity.test.js` verify boundary protection and API conformance:
1. **Path Traversal Defense**: Guards against URL encoding, Windows backslashes (`\`), and non-existent parent paths.
2. **Recursive Copy (`copy_from`)**: Verifies root/subdir/cross-directory copying and rejection of self-into-self traversal.
3. **Idempotent Checkpoint Deletion**: Adheres to REST DELETE idempotency by responding with HTTP 204 when deleting non-existent checkpoints.

---

## 2. Frontend Host Drive Extension (`packages/host-drive-extension`)

Replaces JupyterLab's default in-memory virtual drive (`JupyterLite Drive`) with `HostDrive`, connected directly to the host OS file system via REST endpoints.

### Primary Default Drive Replacement Logic (`src/index.ts`)
```typescript
const hostDrivePlugin: JupyterFrontEndPlugin<void> = {
  id: 'electron-jupyter-sandbox:host-drive-extension',
  autoStart: true,
  requires: [IDocumentManager, IFileBrowserFactory],
  activate: (app: JupyterFrontEnd, docManager: IDocumentManager, factory: IFileBrowserFactory) => {
    const drive = new HostDrive('');
    docManager.services.contents.addDrive(drive);
    (docManager.services.contents as any)._defaultDrive = drive;
    console.log('[HostDrive] Host Contents Drive successfully registered as primary default drive.');
  }
};
```

* **`Contents.IDrive` Implementation**: Implements the standard JupyterLab interface to deliver identical user experience as native JupyterLab Desktop.
* **Real-time Signal Emission**: Emits Lumino signals (`this._fileChanged.emit(...)`) right after save, delete, rename, or create actions, triggering immediate UI file tree updates.

---

## 3. Transparent Synchronization to Pyodide MEMFS

When reading/writing local files within the Python Wasm runtime (Pyodide), `@electron-jupyter-sandbox/preload-extension` coordinates initialization during kernel startup:

1. **Top-Level `await` Preloading**:
   When launching a notebook session, the directory structure of the notebook is automatically mirrored into Pyodide's virtual in-memory file system (MEMFS).
2. **20MB Upper Limit Guard**:
   To prevent Wasm heap memory exhaustion (`OOM / RuntimeError: memory access out of bounds`), files exceeding 20MB are guarded with warning logs directing users to stream or chunk large datasets.

---

## 4. Build and Reflection Steps

Steps to rebuild and apply changes in `packages/host-drive-extension`:

```bash
# 1. Compile JupyterLab extension
npm run build:ext

# 2. Rebuild JupyterLite assets
npm run build:jupyter

# 3. Launch application for testing
npm run dev
```
