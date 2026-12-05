[English](security-network-policy.en.md) | [日本語](security-network-policy.md)

---
type: Architecture Specification
title: Security & Network Policy Specification
description: External network control, defense-in-depth (CSP + WebView navigation guards), residual gaps, and future dual-variant plan in Tauri 2.
tags:
  - security
  - network
  - policy
  - tauri
  - rust
  - pyodide
status: stable
generated:
  by: agent:antigravity
  at: '2026-12-05T07:00:00Z'
---

# Security & Network Policy Specification

Specification for external network control, defense-in-depth architecture, residual gaps, and future extensibility in `JupyterSandbox` (Tauri 2 production edition).

---

## 🛡️ Core Policy & Current Behavior (STRICT Fixed)

This application provides a secure Jupyter execution environment designed for complete air-gapped isolation on local machines.
As of the Tauri 2 production migration, the application operates exclusively in **Fully Isolated (`STRICT`) mode**, blocking outbound network access.

```mermaid
graph TD
    A[Request / Navigation from Pyodide or WebView] --> B{Local Server / Internal URI Check<br/>127.0.0.1:&lt;port&gt;, about:blank, blob:, data:}
    B -- Yes (Internal) --> C[Allow (Pass)]
    B -- No (External Origin) --> D{Defense-in-Depth Checks}
    D -- fetch / XHR / WS --> E[Blocked by Strict Server CSP connect-src]
    D -- Top-level Navigation --> F[Rejected by Tauri on_navigation]
    D -- New Window / Popup --> G[Denied by Tauri on_new_window]
```

* The application menu item is fixed (disabled) as `External Network: Fully Isolated (Locked)`.
* The legacy Electron `CONFIGURABLE` mode (`src/policy.json`, `package:win:configurable`) was removed during the Tauri 2 migration. Future re-introduction is planned via compile-time Cargo features.

---

## ⚙️ Architectural Layer Details

### 1. Tauri WebView Guard Layer (`src-tauri/src/main.rs`)
* **`on_navigation`**: Hooks top-level navigations and rejects (`false`) any URL other than `http://127.0.0.1:<bound_port>` and `about:blank`.
* **`on_new_window`**: Unconditionally denies (`NewWindowResponse::Deny`) all new window / popup requests (`window.open()`, `target="_blank"`, etc.).

### 2. Embedded Rust HTTP Server & Browser Layer (`src-tauri/src/server.rs`)
* **Strict `Content-Security-Policy` (CSP)**:
  All HTTP responses carry a strict CSP restricting `connect-src` to the local server origin (`http://127.0.0.1:<port>`, `ws://127.0.0.1:*`) and `'self' blob: data:` (no `*` or external domains). Outbound `fetch`, `XHR`, WebSocket, and Pyodide `pyfetch` calls are blocked at the browser engine layer.
* **Cross-Origin Isolation (`COOP` / `COEP` / `CORP`)**:
  Sets `Cross-Origin-Opener-Policy: same-origin`, `Cross-Origin-Embedder-Policy: credentialless`, and `Cross-Origin-Resource-Policy: same-origin` to support Pyodide execution while maintaining origin isolation.

### 3. Filesystem Boundary (`src-tauri/src/config.rs`, `contents.rs`)
* **Data Directory Boundary**: Python code runs inside WebAssembly (Pyodide), and the host only exposes `/api/contents` via `contents.rs`. Every path resolution normalizes paths and enforces prefix checks to block traversal outside `<data_dir>/notebooks/`.

---

## ⚠️ Known Residual Gaps (Verification Record)

Because WebKitGTK and WebView2 do not expose a universal subresource hook equivalent to Electron's `session.webRequest.onBeforeRequest`, Tauri 2 relies on layered defense via strict CSP + WebView navigation guards (see `docs/archive/tauri-migration/RESULTS.md`, Phase 2 §3).

1. **Subresource Channels Outside CSP / Non-Navigation Loads**: `on_navigation` applies only to top-level navigations; any specialized subresource channel not covered by CSP directives falls outside `on_navigation`.
2. **Verification Scope**: External `fetch` and in-kernel `pyfetch` blocking via `connect-src` are proven by Playwright WebKit E2E (`tests/e2e/check_network_block.py`). Top-level external navigation blocking (`on_navigation`) is verified at the code level.

---

## 💻 Allowed Internal URIs

Only the following URIs required by JupyterLite are permitted:

* `http://127.0.0.1:<port>` / `ws://127.0.0.1:*` : Embedded Rust HTTP server
* `about:blank` : Initial WebView navigation
* `blob:`, `data:` : Internal data URIs for charts, images, and Web Workers

---

## 🔮 Future Dual-Variant Plan

If a configurable mode (`CONFIGURABLE`) for personal development or external API access is reintroduced in the future, it will be implemented as a **compile-time Cargo feature** (e.g., `configurable-network`) rather than a mutable JSON policy file, ensuring that `STRICT` binaries never include code paths capable of enabling outbound network access.
