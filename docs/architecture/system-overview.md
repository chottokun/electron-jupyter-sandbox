[English](system-overview.en.md) | [日本語](system-overview.md)

---
type: Architecture Overview
title: 完全隔離型デスクトップJupyter環境 アーキテクチャ概要
description: Tauri 2 (Rust) と WebAssembly (Pyodide) ベースの JupyterLite による完全隔離・完全オフライン実行環境のシステム全体設計。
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

# システム全体設計とアーキテクチャ方針

本システムは、**WebAssembly (Pyodide)** ベースの **JupyterLite** を **Tauri 2 (Rust + OS WebView)** でラップし、ローカル PC の環境を一切汚さない「完全隔離型・完全オフライン」の Python 実行環境を提供するデスクトップアプリケーション（**JupyterSandbox**）です。

```text
┌─────────────────────────────────────────────────────────────┐
│                   Tauri 2 App (JupyterSandbox)              │
│ ┌─────────────────────────────────────────────────────────┐ │
│ │ Rust Core (src-tauri/)                                  │ │
│ │  - 内部 HTTP サーバー (tiny_http, 127.0.0.1:<random>)   │ │
│ │    ・厳格 CSP / COOP / COEP / CORP ヘッダー付与          │ │
│ │    ・正確な MIME-Type 配信 (.wasm, .whl, .mjs 等)        │ │
│ │    ・動的 jupyter-lite.json 注入 (プリロード設定)        │ │
│ │    ・Contents REST API + チェックポイント (contents.rs)  │ │
│ │  - WebView ナビゲーション制御 (on_navigation/on_new_win) │ │
│ │  - ネイティブメニュー & IPC コマンド (menu.rs, bridge.rs) │ │
│ │  - 統合ファイルロガー (log.rs: app.log 5 MiB × 3 世代)   │ │
│ └─────────────────────────┬───────────────────────────────┘ │
│                           │ Tauri IPC / initialization_script
│                           │ (shim.js: window.ElectronApp 互換)
│ ┌─────────────────────────▼───────────────────────────────┐ │
│ │ OS WebView (Windows: WebView2 / Linux: WebKitGTK)       │ │
│ │  ┌────────────────────────────────────────────────────┐ │ │
│ │  │ JupyterLite (JupyterLab 4.6.4 UI)                  │ │ │
│ │  │  ┌──────────────────────────────────────────────┐  │ │ │
│ │  │  │ JupyterLab 拡張機能 (packages/)               │  │ │ │
│ │  │  │  - ai-copy-extension (AIプロンプト生成)       │  │ │ │
│ │  │  │  - preload-extension (自動プリロード/フォント) │  │ │ │
│ │  │  │  - host-drive-extension (MEMFS ↔ Host 同期)   │  │ │ │
│ │  │  └──────────────────────────────────────────────┘  │ │ │
│ │  │  ┌──────────────────────────────────────────────┐  │ │ │
│ │  │  │ Pyodide / WebAssembly Worker (314.0.5)       │  │ │ │
│ │  │  │  - 完全隔離された Python 実行環境             │  │ │ │
│ │  │  │  - 同梱オフライン Wheel (wheels/)             │  │ │ │
│ │  │  └──────────────────────────────────────────────┘  │ │ │
│ │  └────────────────────────────────────────────────────┘ │ │
│ └─────────────────────────────────────────────────────────┘ │
└─────────────────────────────────────────────────────────────┘
```

## セキュリティ設計方針

1. **完全オフライン・ネットワーク遮断（STRICT 固定）**
   - 組み込み Rust HTTP サーバー（`src-tauri/src/server.rs`）が全レスポンスに厳格な `Content-Security-Policy`（`connect-src 'self' blob: data: http://127.0.0.1:<port> ws://127.0.0.1:*`）を付与し、外部オリジンへの通信をブラウザエンジン層で遮断します。
   - Tauri WebView の `on_navigation`（ローカルサーバーオリジンと `about:blank` のみ許可）および `on_new_window`（全面 `Deny`）により、外部 URL への画面遷移・新規ウィンドウ生成を遮断します。
   - 機密データを含むノートブックや誤ったスクリプト実行時にも外部漏洩リスクを抑止します。

2. **OS 保護とサンドボックス**
   - Python コードは WebView 内の WebAssembly (Pyodide) 上で実行されるため、OS のシステムコール直接呼び出しやシステム改ざんのリスクはありません。

3. **内部 HTTP サーバー配信 (`tiny_http`)**
   - Rust 実装のマルチスレッド軽量 HTTP サーバーを `127.0.0.1` の空きポートで起動し、`jupyterlite/` 静的資産と `/api/contents` REST API を提供します。
   - `EJS_SERVER_ONLY=1` 環境変数で GUI を伴わないサーバー単体起動（`npm run dev:server`）にも対応しており、Linux CI 上での Playwright WebKit E2E テスト基盤としても機能します。

## JupyterLab Desktop (公式) とのアーキテクチャ比較

公式の **JupyterLab Desktop (`jupyterlab-desktop`)** と本プロジェクト（**JupyterSandbox**）の設計思想・動作原理の違いは以下の通りです。

```text
【JupyterLab Desktop (公式)】
  [ JupyterLab UI ]
         ↓ (HTTP/WS)
  [ ネイティブ Python プロセス (jupyter-server) ]
         ↓ (OS権限で直接実行)
  [ ホストOS (ファイル・ネットワーク・コマンド実行が無制限) ]
  ※ サンドボックスなし（通常のPythonと同じでホストOSをそのまま操作可能）

【当プロジェクト (JupyterSandbox / Tauri 2)】
  [ JupyterLab UI ]
         ↓ (WASM / Web Worker)
  [ Pyodide Python ランタイム (安全な WebView サンドボックス) ]
         ↓ (隔離・フィルター)
  [ 内部 Rust HTTP サーバー (Contents API) ] ➔ [ 制限された <data_dir>/notebooks/ のみ ]
  ※ 完全隔離（ホストOSの破壊や意図しない外部通信を多層防御で遮断）
```

### 詳細な差異の比較表

| 比較項目 | JupyterLab Desktop (公式) | 当プロジェクト (JupyterSandbox) |
| :--- | :--- | :--- |
| **シェル / WebView** | Electron (Chromium 同梱) | **Tauri 2 (Rust + OS 標準 WebView)** |
| **Python の実行基盤** | **ホスト OS 上のネイティブ Python** (Conda/CPython) | **WebAssembly (Pyodide)** (WebView 内サンドボックス) |
| **セキュリティ / 隔離性** | **隔離なし**<br>（Python から OS コマンド実行、外部通信、ファイル全アクセスが可能） | **完全隔離（サンドボックス）**<br>（OS コマンド実行不可、外部通信遮断、指定フォルダ外アクセス不可） |
| **ファイルシステム連携** | Python プロセスが OS のシステムコールで直接アクセス | Rust 製 **Contents API** (`contents.rs`) がパストラバーサル防御付きで安全に仲介 |
| **外部通信制御** | 制御なし（通常の PC 環境と同じ） | **STRICT ネットワーク完全遮断**（CSP + `on_navigation` / `on_new_window`） |
| **パッケージ管理** | 外部インターネットから `pip` / `conda` で取得 | **同梱されたオフライン Wheel** (`wheels/`) から安全にプリロード |
| **用途・ターゲット** | 通常の開発・データ分析（信頼できるコードのみ） | **教育・AI 生成コードの安全な実行・社内セキュア環境・完全オフライン利用** |

### Contents API 直接結合の設計思想

本プロジェクトでは、**「JupyterLab Desktop（公式）と同等の快適なローカルファイル直接操作（ホスト OS の `<data_dir>/notebooks/` 直結）」** を実現しつつ、**「WebAssembly による強力なサンドボックス隔離とオフライン安全性」** を両立させるため、Jupyter Server 公式の **`FileContentsManager`（Contents REST API）** のサブセット（読み書き・ディレクトリ操作・`copy_from`・チェックポイント）を Rust サーバー (`src-tauri/src/contents.rs`) に実装し、パストラバーサル防御付きでマッピングしています。
