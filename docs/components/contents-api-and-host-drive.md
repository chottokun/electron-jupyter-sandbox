[English](contents-api-and-host-drive.en.md) | [日本語](contents-api-and-host-drive.md)

---
type: Component Specification
title: Contents API と Host Drive 連携仕様
description: Rust版 (tiny_http) Contents API (src-tauri/src/contents.rs)、Tauri ブリッジ (shim.js + bridge.rs) および Contents.IDrive 拡張機能によるホストディレクトリ直接結合とセキュリティ検証の仕様。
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

# Contents API と Host Drive 連携仕様 (`src-tauri/src/contents.rs` & `packages/host-drive-extension`)

本コンポーネントは、**「WebAssembly (Pyodide) のブラウザサンドボックスによる安全なコード実行環境」** と **「ローカルPC（ホストOS）のファイルシステム（ノートブック保存先 `notebooks/`）の直接操作」** をシームレスかつセキュアに両立させるためのコアアーキテクチャです。

Jupyter Server 公式の `FileContentsManager` 仕様に準拠した REST API 配信層（Rust / `src-tauri/src/contents.rs`・`src-tauri/src/server.rs`）、ネイティブファイルダイアログ連携を担う Tauri ブリッジ（`src-tauri/src/shim.js` + `src-tauri/src/bridge.rs`）、および JupyterLab のプライマリドライブを差し替えるフロントエンド拡張機能（TypeScript）で構成されています。

```mermaid
sequenceDiagram
    autonumber
    participant UI as JupyterLab UI
    participant HD as HostDrive (Contents.IDrive)
    participant Server as Rust HTTP Server (server.rs /api/contents)
    participant FCM as Contents Handler (src-tauri/src/contents.rs)
    participant FS as Host File System (notebooks/)

    UI->>HD: ノートブック保存 / ファイル操作リクエスト
    HD->>Server: HTTP PUT / PATCH / DELETE / GET (/api/contents/path)
    Server->>FCM: resolve_safe_path(root, raw_rel) パストラバーサル境界検証
    alt 境界外（.. や絶対パス指定）
        FCM-->>Server: HTTP 403 Forbidden ("Access Denied")
        Server-->>UI: エラーダイアログ表示
    else 境界内（許可パス）
        FCM->>FS: 安全なファイル I/O（JSON / UTF-8 / Base64）
        FS-->>FCM: 実行結果 / メタデータ
        FCM-->>Server: Jupyter Contents Model レスポンス
        Server-->>HD: 200 OK (JSON)
        HD-->>UI: ファイル変更シグナル (fileChanged) 発行
    end
```

---

## 1. Rust 版 Contents API (`src-tauri/src/contents.rs`)

Jupyter Server 公式の `FileContentsManager` 仕様（BSD-3-Clause）に準拠して Rust で実装したリクエストハンドラ群です。

### セキュリティ・パストラバーサル防御ロジック
すべてのファイル操作リクエストにおいて、`resolve_safe_path` 関数を介してホストルートディレクトリ（`notebooks_dir`）に対する境界チェックを実行します。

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
    // 既存パスおよび未作成パス（最近接祖先ディレクトリ）を canonicalize し、
    // starts_with(&canonical_root) で境界脱出を拒否（403 Forbidden）
    ...
}
```

* **NULLバイト・`..` セグメント拒否**: URL デコード後に NULL バイトや `..` セグメントが含まれる場合、即座に `403 Forbidden` を返却します。
* **正規化とシンボリックリンク境界検証**: 既存対象は `fs::canonicalize`、未作成対象は最も近い既存祖先ディレクトリを `fs::canonicalize` し、`starts_with(&canonical_root)` でルート外への脱出を無効化します。

### サポートするエンドポイント仕様
内部 HTTP サーバー (`src-tauri/src/server.rs`) は `/api/contents/*` を `contents::handle_request` にルーティングし、以下の REST API を処理します：

| HTTP メソッド | API パス | 処理内容 | ハンドラ関数 |
| :--- | :--- | :--- | :--- |
| `GET` | `/api/contents/:path*` | ファイル/ディレクトリのコンテンツモデル取得 | `dispatch` (`build_model`) |
| `PUT` | `/api/contents/:path*` | ファイル・ノートブック・フォルダの保存/更新 | `handle_put` |
| `POST` | `/api/contents/:path*` | 新規無題作成 (Untitled) または ファイル複製 (`copy_from`) | `handle_post` (`perform_copy_from`) |
| `PATCH` | `/api/contents/:path*` | ファイル/フォルダのリネーム・移動 | `handle_patch` |
| `DELETE` | `/api/contents/:path*` | ファイル/フォルダの削除 | `handle_delete` |
| `GET/POST/DELETE` | `/api/contents/:path*/checkpoints` | チェックポイント (`.ipynb_checkpoints`) の一覧・作成・復元・削除 | `handle_checkpoints_root` / `handle_checkpoint_item` |

### 内部 HTTP サーバー (`src-tauri/src/server.rs`) の責務分離アーキテクチャ
`src-tauri/src/server.rs` は責務ごとに以下の関数群へ分離されています：

* **`handle_static`**: 静的アセット（HTML, JS, CSS, Wasm, ホイール等）の配信。`resolve_safe_path` による境界検証、存在チェック、MIME判定（`mime_for_path`）、セキュリティヘッダー付与を一手に担います。
* **`add_static_headers`**: `Cross-Origin-Opener-Policy` / `Cross-Origin-Embedder-Policy` / `Cross-Origin-Resource-Policy` および厳格な Content Security Policy (`CSP`) ヘッダーの付与。
* **`handle_jupyter_lite_json` / `build_jupyter_lite_json_body`**: `jupyter-lite.json` に対するユーザー設定オーバーライドおよびプリロードパッケージ設定（`loadPyodideOptions.packages` / `piplitePreloadPackages`）の動的注入。
* **`contents::handle_request`**: `/api/contents/...` および `/checkpoints` に対する REST 操作・ボディ読み取り（`read_body_bytes`）のルーティング処理。

### Tauri ネイティブブリッジ (`src-tauri/src/shim.js` + `src-tauri/src/bridge.rs`)
WebView2 内のフロントエンドと OS ネイティブダイアログ（インポート・エクスポート）は、Tauri の初期化スクリプト（`shim.js`）と Rust コマンド（`bridge.rs`）を介して連携します：

* **`shim.js` による互換シム**: WebView 初期化時に `window.ElectronApp`（`isTauri: true`）を提供し、`window.__TAURI__.core.invoke` およびイベント購読（`app:file-imported` / `app:request-export-data`）を仲介します。
* **`bridge.rs` の許可リスト制御 (`pending_export_targets`)**: エクスポート時はネイティブ保存ダイアログでユーザーが選択した絶対パスのみを `BridgeState.pending_export_targets`（`Mutex<HashSet<PathBuf>>`）に一時登録します。`ejs_complete_export_file` コマンドはこの許可リストに含まれるパスのみ書き込みを許可し（検証時に消費）、フロントエンドからの任意パスへのファイル書き込みを防止します。

### テストによる堅牢性検証
`src-tauri/src/contents.rs` のユニットテスト（`npm run test:rust`）および `tests/jupyterlite-integrity.test.js` 等により境界防御と仕様整合性を検証しています：
1. **パストラバーサル防御**: URL エンコードやWindowsスタイル区切り（`\`）、存在しない親パス指定時にも境界脱出が不可能であることを検証。
2. **ファイル・ディレクトリ複製 (`copy_from`)**: ルート／同一サブディレクトリ／別ディレクトリへの再帰コピーと自己循環コピー拒否を検証。
3. **チェックポイント REST 冪等性**: 存在しないチェックポイントの削除要求に対し、HTTP 204 を返却。

---

## 2. フロントエンド Host Drive 拡張機能 (`packages/host-drive-extension`)

JupyterLab のフロントエンドに標準登録されているメモリ内仮想ドライブ（`JupyterLite Drive`）を、ホストOS直結の `HostDrive` クラスで置換します。

### ドライブラジカル置換ロジック (`src/index.ts`)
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

* **`Contents.IDrive` の実装**: JupyterLab の標準インターフェースを完備し、UI 側からはネイティブの JupyterLab Desktop と同じ使用感を実現します。
* **リアルタイムシグナル発火**: 保存・削除・リネーム・新規作成操作の直後に Lumino シグナル (`this._fileChanged.emit(...)`) を発行し、ファイルツリー UI が即座に自動更新されます。

---

## 3. Pyodide 仮想ファイルシステム (MEMFS) への透過同期

Python Wasm ランタイム (Pyodide) 内からローカルファイルを読み書きする際、`@electron-jupyter-sandbox/preload-extension` がカーネル初期化時に連携します。

1. **Top-Level `await` による初期ロード**:
   Python カーネル起動時、アクティブなノートブックと同じディレクトリ構造が Wasm 上の MEMFS（仮想メモリファイルシステム）へ自動ロードされます。
2. **20MB 上限ガード機能**:
   極端に大きなバイナリファイルやデータセットのロード時に Wasm ヒープ領域（通常 2GB 上限）が枯渇してクラッシュ（`OOM / RuntimeError: memory access out of bounds`）するのを防ぐため、20MB を超えるファイルは警告ログを発行してストリーミングまたは分割処理を誘導します。

---

## 4. ビルドと拡張機能の反映手順

`packages/host-drive-extension` の変更をアプリに反映する手順：

```bash
# 1. ラボ拡張機能のコンパイル
npm run build:ext

# 2. JupyterLite アセットの再生成
npm run build:jupyter

# 3. アプリの起動・検証
npm run dev
```
