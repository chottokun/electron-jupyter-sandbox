[English](system-overview.en.md) | [日本語](system-overview.md)

---
type: Architecture Overview
title: Fully Isolated Desktop Jupyter Environment Architecture Overview
description: Overall system architecture for a fully isolated, fully offline Python execution environment using WebAssembly (Pyodide)-based JupyterLite wrapped in Tauri 2 (Rust).
tags:
  - architecture
  - tauri
  - rust
  - jupyterlite
  - pyodide
  - security
status: stable
generated:
  by: agent:antigravity
  at: '2026-12-05T07:00:00Z'
---

# Overall System Architecture & Design Principles

This system (**JupyterSandbox**) is a desktop application that wraps **WebAssembly (Pyodide)**-based **JupyterLite** inside **Tauri 2 (Rust + OS WebView)**, providing a completely isolated and fully offline Python execution environment that leaves zero footprint on the host OS.

```text
┌─────────────────────────────────────────────────────────────┐
│                   Tauri 2 App (JupyterSandbox)              │
│ ┌─────────────────────────────────────────────────────────┐ │
│ │ Rust Core (src-tauri/)                                  │ │
│ │  - Internal HTTP Server (tiny_http, 127.0.0.1:<random>) │ │
│ │    - Strict CSP / COOP / COEP / CORP header injection   │ │
│ │    - Accurate MIME-Type serving (.wasm, .whl, .mjs etc) │ │
│ │    - Dynamic jupyter-lite.json injection (preloads)     │ │
│ │    - Contents REST API + checkpoints (contents.rs)      │ │
│ │  - WebView Navigation Guards (on_navigation/on_new_win) │ │
│ │  - Native Menu & IPC Commands (menu.rs, bridge.rs)      │ │
│ │  - Integrated File Logger (log.rs: 5 MiB × 3 rotations) │ │
│ └─────────────────────────┬───────────────────────────────┘ │
│                           │ Tauri IPC / initialization_script
│                           │ (shim.js: window.ElectronApp compat)
│ ┌─────────────────────────▼───────────────────────────────┐ │
│ │ OS WebView (Windows: WebView2 / Linux: WebKitGTK)       │ │
│ │  ┌────────────────────────────────────────────────────┐ │ │
│ │  │ JupyterLite (JupyterLab 4.6.4 UI)                  │ │ │
│ │  │  ┌──────────────────────────────────────────────┐  │ │ │
│ │  │  │ JupyterLab Extensions (packages/)            │  │ │ │
│ │  │  │  - ai-copy-extension (AI prompt generation)  │  │ │ │
│ │  │  │  - preload-extension (auto-preload & fonts)  │  │ │ │
│ │  │  │  - host-drive-extension (MEMFS <-> Host sync)│  │ │ │
│ │  │  └──────────────────────────────────────────────┘  │ │ │
│ │  │  ┌──────────────────────────────────────────────┐  │ │ │
│ │  │  │ Pyodide / WebAssembly Worker (314.0.5)       │  │ │ │
│ │  │  │  - Fully isolated Python environment         │  │ │ │
│ │  │  │  - Bundled offline Wheels (wheels/)          │  │ │ │
│ │  │  └──────────────────────────────────────────────┘  │ │ │
│ │  └────────────────────────────────────────────────────┘ │ │
│ └─────────────────────────────────────────────────────────┘ │
└─────────────────────────────────────────────────────────────┘
```

## Security Design Principles

1. **Guaranteed Fully Offline / Network Isolation (STRICT Fixed)**
   - The embedded Rust HTTP server (`src-tauri/src/server.rs`) attaches a strict `Content-Security-Policy` (`connect-src 'self' blob: data: http://127.0.0.1:<port> ws://127.0.0.1:*`) to all responses, blocking outbound requests from the browser engine layer.
   - Tauri WebView's `on_navigation` (allows only the local server origin and `about:blank`) and `on_new_window` (denies all new windows) block top-level external navigation and popup creation.
   - Zero risk of accidental external data leakage even when handling confidential notebooks or running untrusted code.

2. **OS Protection & Sandboxing**
   - Python code executes strictly within WebAssembly (Pyodide) inside the WebView sandbox, eliminating direct host OS filesystem destruction or unauthorized system modification.

3. **Internal HTTP Server Delivery (`tiny_http`)**
   - A lightweight multi-threaded Rust HTTP server listens on a random free port on `127.0.0.1`, serving static `jupyterlite/` assets and the `/api/contents` REST API.
   - Setting `EJS_SERVER_ONLY=1` (`npm run dev:server`) starts the HTTP server without a GUI, serving as the execution target for Playwright WebKit E2E tests in Linux CI.

## Architecture Comparison with JupyterLab Desktop (Official)

The architectural philosophy and operational differences between the official **JupyterLab Desktop (`jupyterlab-desktop`)** and this project (**JupyterSandbox**) are as follows:

```text
[JupyterLab Desktop (Official)]
  [ JupyterLab UI ]
         ↓ (HTTP/WS)
  [ Native Python Process (jupyter-server) ]
         ↓ (Executed directly with host OS privileges)
  [ Host OS (Unrestricted access to files, network, and shell commands) ]
  * No sandboxing (Regular Python execution with full host OS manipulation)

[This Project (JupyterSandbox / Tauri 2)]
  [ JupyterLab UI ]
         ↓ (WASM / Web Worker)
  [ Pyodide Python Runtime (Secure WebView Sandbox) ]
         ↓ (Isolation & Filtered API)
  [ Internal Rust HTTP Server (Contents API) ] ➔ [ Restricted to <data_dir>/notebooks/ only ]
  * Fully Isolated (Host OS destruction and unauthorized external egress blocked via defense-in-depth)
```

### Detailed Feature & Architecture Comparison Table

| Comparison Item | JupyterLab Desktop (Official) | This Project (JupyterSandbox) |
| :--- | :--- | :--- |
| **Shell / WebView** | Electron (Bundled Chromium) | **Tauri 2 (Rust + OS Native WebView)** |
| **Python Execution Base** | **Native Python on Host OS** (Conda/CPython) | **WebAssembly (Pyodide)** (In-WebView sandbox) |
| **Security / Isolation** | **No Isolation**<br>(Full OS command execution, network egress, full filesystem access) | **Fully Isolated (Sandboxed)**<br>(No OS command execution, network blocked, restricted directory boundary) |
| **Filesystem Integration** | Python process directly calls native OS system calls | Rust **Contents API** (`contents.rs`) safely mediates with path traversal defense |
| **External Network Control** | Uncontrolled (same as regular PC environment) | **STRICT network isolation** (CSP + `on_navigation` / `on_new_window`) |
| **Package Management** | Downloaded from external internet via `pip` / `conda` | **Safely preloaded from bundled offline Wheels** (`wheels/`) |
| **Target Use Cases** | Standard development & data science (trusted code only) | **Education, safe AI-generated code execution, secure enterprise, air-gap** |

### Design Rationale: Contents API Direct Binding

To achieve **"the seamless local file operations of JupyterLab Desktop (direct mapping to host OS `<data_dir>/notebooks/`)"** while simultaneously preserving **"the robust WebAssembly sandbox isolation and offline security"**, this project implements a safe subset of the official Jupyter Server **`FileContentsManager` (Contents REST API)** (read/write, directory operations, `copy_from`, and checkpoints) in the internal Rust server (`src-tauri/src/contents.rs`) with strict path traversal protection.
