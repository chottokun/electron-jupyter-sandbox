[English](security-network-policy.en.md) | [日本語](security-network-policy.md)

---
type: Architecture Specification
title: セキュリティ＆ネットワークポリシー設計書
description: Tauri 2 本番版における外部通信制御、多層防御（CSP + WebView ナビゲーション制御）、残余ギャップ、および将来の 2 バリアント化計画。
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

# セキュリティ＆ネットワークポリシー設計書

`JupyterSandbox`（Tauri 2 本番版）における外部通信制御、多層防御アーキテクチャ、残余ギャップ、および今後の拡張計画の仕様解説です。

---

## 🛡️ 基本方針と現行動作（STRICT 固定）

本アプリケーションは、ローカル環境での完全隔離実行を前提とした安全な Jupyter 実行基盤を提供します。
Tauri 2 本番移行時点では **完全隔離 (`STRICT`) 専用** として動作し、外部ネットワーク通信を遮断しています。

```mermaid
graph TD
    A[Pyodide / WebView からの通信・遷移要求] --> B{ローカルサーバー / 内部URI判定<br/>127.0.0.1:&lt;port&gt;, about:blank, blob:, data:}
    B -- Yes (内部通信/遷移) --> C[許可 (Pass)]
    B -- No (外部オリジン) --> D{多層防御チェック}
    D -- fetch / XHR / WS --> E[サーバー厳格 CSP connect-src により遮断]
    D -- トップレベル遷移 --> F[Tauri on_navigation で拒否]
    D -- 新規ウィンドウ / ポップアップ --> G[Tauri on_new_window で全面 Deny]
```

* アプリケーションメニューの項目は `外部ネットワーク接続: 完全隔離 (変更不可)` として固定（グレーアウト）表示されます。
* 旧 Electron 版に存在した設定可能モード（`CONFIGURABLE` / `src/policy.json` / `package:win:configurable`）は Tauri 2 本番移行に伴い廃止され、当面は STRICT 専用として提供します（将来の再導入計画は後述）。

---

## ⚙️ レイヤー別の技術仕様

### 1. Tauri WebView 制御層 (`src-tauri/src/main.rs`)
* **`on_navigation`**: トップレベルの画面遷移をフックし、`http://127.0.0.1:<bound_port>` および `about:blank` 以外の URL への遷移をすべて拒否（`false` を返却）します。
* **`on_new_window`**: `window.open()` や `target="_blank"` 等による新規ウィンドウ生成要求を全面的に `NewWindowResponse::Deny` で拒否します。

### 2. ローカル HTTP サーバー & ブラウザ層 (`src-tauri/src/server.rs`)
* **厳格 CSP (`Content-Security-Policy`)**:
  すべての応答に厳格な CSP を付与し、`connect-src` をローカルアプリオリジン（`http://127.0.0.1:<port>`, `ws://127.0.0.1:*`）および `'self' blob: data:` に限定します（`*` や外部ドメインは一切許可しません）。これにより、`fetch` / `XMLHttpRequest` / WebSocket / Pyodide の `pyfetch` による外部通信がブラウザエンジン層で遮断されます。
* **Cross-Origin Isolation (`COOP` / `COEP` / `CORP`)**:
  `Cross-Origin-Opener-Policy: same-origin`、`Cross-Origin-Embedder-Policy: credentialless`、`Cross-Origin-Resource-Policy: same-origin` を付与し、Pyodide の高速実行要件とオリジン隔離を両立しています。

### 3. 設定永続化 & ファイルシステム境界 (`src-tauri/src/config.rs`, `contents.rs`)
* **データディレクトリ境界**: Python コードは WebAssembly (Pyodide) 内で実行され、ホスト側へは `contents.rs` が提供する `/api/contents` のみを開放します。全パス解決は正規化と接頭辞検証により `<data_dir>/notebooks/` 外へのパストラバーサルを拒否します。

---

## ⚠️ 既知の残余ギャップ（検証記録）

WebKitGTK / WebView2 には Electron の `session.webRequest.onBeforeRequest` に相当する全サブリソース横断フックが存在しないため、Tauri 2 では「厳格 CSP ＋ WebView ナビゲーション制御」の多層防御を採用しています（詳細は `docs/archive/tauri-migration/RESULTS.md` Phase 2 §3 を参照）。

1. **CSP 対象外のサブリソース通信・非ナビゲーション読み込み**: `on_navigation` はトップレベル遷移のみを対象とし、CSP のディレクティブでカバーされない特殊なサブリソースチャネルは `on_navigation` の対象外となります。
2. **検証スコープ**: `connect-src` による外部 `fetch` / `pyfetch` 遮断は Playwright WebKit E2E（`tests/e2e/check_network_block.py`）で実機実証済みです。一方、WebView 内のトップレベル外部遷移拒否（`on_navigation`）の挙動はコードレベルの検証に基づきます。

---

## 💻 内部通信として許可される URI

JupyterLite 本体の動作に必要な以下の URI のみ許可されます：

* `http://127.0.0.1:<port>` / `ws://127.0.0.1:*` : 組み込み Rust HTTP サーバー
* `about:blank` : WebView 初期遷移
* `blob:`, `data:` : グラフ描画・画像生成・Worker ロード用の内部データ URI

---

## 🔮 将来の 2 バリアント化計画

将来的に個人開発・外部 API 連携向けの「設定可能モード（`CONFIGURABLE`）」を再導入する場合は、旧 `src/policy.json` による書き換えではなく、**Rust の Cargo feature（例: `configurable-network`）によるビルド時バリアント分離**として実装する予定です。これにより、STRICT 版バイナリには外部通信を許可するコードパス自体を含めない構造的保証を維持できます。
