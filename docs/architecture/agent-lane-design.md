---
type: Architecture Design
title: エージェント連携レーン設計書
description: JupyterSandbox（Tauri 2 + Pyodide JupyterLite）に対し、外部エージェントがノートブックをヘッドレス実行・検証し、実行確認済みノートブックを利用者へ引き渡すための設計書。
tags:
  - architecture
  - agent
  - headless
  - pyodide
  - security
  - strict-policy
  - mcp
status: draft
generated:
  by: agent:design-neon
  at: '2026-12-05T12:10:00Z'
---

# エージェント連携レーン設計書

本書は、`JupyterSandbox`（リポジトリ: `jupyter-sandbox`、Tauri 2 本番版）に対して、外部エージェント（Hermes Agent 系等）がノートブックを生成・ヘッドレス実行・検証し、「実行確認済み」のノートブックを利用者へ安全に引き渡すための **エージェント連携レーン** のアーキテクチャ設計を定義する。

> [!IMPORTANT]
> 本書では **コード・実測に基づく事実**（根拠となるファイル／モジュール名を付記）と、**設計提案・推測・要確認事項** を明示的に区別して記述する。

---

## 0. 背景・現状の事実整理と不足部品

コードベースおよび検証記録から確認できる現行システムの事実は以下の通りである。

| 項目 | 確認された事実 | 根拠（ファイル / モジュール） |
|---|---|---|
| **サーバ単体起動** | `EJS_SERVER_ONLY=1` で Tauri GUI を起動せず組み込み Rust HTTP サーバ（`tiny_http`, 8 スレッド）のみ起動し、標準出力に `EJS_SERVER_URL=http://127.0.0.1:<port>` を出力する。ポートは `58888..=58988` を順次探索し、全占有時は `:0` にフォールバックする。 | `src-tauri/src/main.rs` (`main`), `src-tauri/src/server.rs` (`bind_server`, `start`) |
| **ルーティングとカーネル不在** | Rust サーバが処理するのは `/api/contents/*` と `jupyterlite/` 静的配信（および `jupyter-lite.json` への設定動的注入）のみ。サーバ側に `/api/kernels` や WebSocket カーネルエンドポイントは存在しない。Python はブラウザ／WebView 内の Pyodide (`314.0.5`) WASM Worker でのみ実行される。 | `src-tauri/src/server.rs` (`handle_connection`, `handle_static`, `build_jupyter_lite_json_body`), `docs/architecture/version-matrix.md` |
| **Contents API** | `GET / PUT / POST(newUntitled, copy_from) / PATCH / DELETE` および `checkpoints` が実装済み（移行後回帰 22/22 PASS）。`resolve_safe_path` により NULL バイト・`..`・シンボリックリンク経由の `<notebooks_dir>` 外脱出を `403` で拒否する。一方で認証トークン検証はなく、`Access-Control-Allow-Origin: *` を返す。 | `src-tauri/src/contents.rs` (`resolve_safe_path`, `add_cors_headers`, `dispatch`), `docs/archive/tauri-migration/RESULTS.md` |
| **データ保存先解決** | 優先順位は `EJS_DATA_DIR` > bootstrap `settings.json` > ポータブル（`exe_dir/portable.marker` または `exe_dir/data`）> レガシーリダイレクト > Documents 配下の `JupyterSandbox`。起動時に `seed_initial_notebooks` が 5 つのサンプル `.ipynb` を未存在時のみ作成する。 | `src-tauri/src/config.rs` (`RuntimePaths::resolve`, `resolve_data_dir_from_inputs`, `seed_initial_notebooks`) |
| **STRICT 隔離** | Rust サーバは全静的応答に厳格 CSP（`connect-src 'self' blob: data: http://127.0.0.1:{port} ws://127.0.0.1:*`）および COOP/COEP/CORP を付与する。Tauri シェルは `on_navigation`（ローカルオリジンと `about:blank` のみ許可）と `on_new_window`（全面 `Deny`）を強制する。Playwright WebKit で外部 `fetch`・LAN `fetch`・カーネル内 `pyfetch` の遮断が実証済み。 | `src-tauri/src/server.rs` (`add_static_headers`), `src-tauri/src/main.rs`, `tests/e2e/check_network_block.py`, `docs/architecture/security-network-policy.md` |
| **自前拡張の挙動** | `preload-extension` は `INotebookTracker` に依存し、`NotebookPanel` のカーネル起動時に `pyodide.loadPackage` / `piplite.install` / `japanize_noto_sans_jp` 自動登録 / MEMFS↔Host 双方向同期（カレントディレクトリ直下のみ、20 MB 上限、`.ipynb` 除外）を実行する。`host-drive-extension` はデフォルトドライブを `/api/contents` に置換し、`shim.js` + `bridge.rs` の許可リスト（`pending_export_targets`）経由でダイアログ I/O を行う。`ai-copy-extension` は UI ボタン経由の人間向けプロンプトコピーを担う。 | `packages/preload-extension/src/index.ts`, `packages/host-drive-extension/src/index.ts`, `packages/ai-copy-extension/src/index.ts`, `src-tauri/src/bridge.rs`, `src-tauri/src/shim.js` |
| **ヘッドレス実証と制約** | Gate A（`tests/e2e/e2e_webkit.py`）で Playwright WebKit + Rust サーバによるプリロード実行・MEMFS→Host 同期が実証済み。Gate B / Check 1 で WebKitGTK 2.52.6 上は `COEP: require-corp` でも `SharedArrayBuffer` が `undefined`（シングルスレッド動作）と確認済み。 | `tests/e2e/e2e_webkit.py`, `docs/archive/tauri-migration/RESULTS.md` (Gate A, Gate B, Check 1) |
| **stdout 洪水知見** | 単一セルで 3,000 行（~290 KB）または 30,000 行（~2.9 MB）を `print` すると 240 s / 600 s 経っても完了しない（クラッシュやページフリーズはしないが実行パイプラインが停滞）。原因は JupyterLab フロントエンド＋Pyodide ストリーム経路。`overrides.json` の `maxNumberOutputs: 20` 等は複数出力アイテム数のみ抑え、単一ストリーム肥大化は防げない。本命対策の「カーネル側 stdout 上限」は未実施（フォロー項目 Phase B）。 | `overrides.json`, `docs/archive/tauri-migration/RESULTS.md` (Large-output stress test) |

### 埋めるべき 3 つの不足部品

1. **UI 非依存の実行 API**: DOM クリックやキーボード操作に頼らず、ノートブックの投入・全セル実行・終了検知を行う契約。
2. **機械可読な結果返却**: `stdout`/`stderr`、リッチ出力（画像・HTML・表）、構造化エラー（トレースバック）、生成ファイル差分、および切り詰め・セキュリティ監査情報を一貫した JSON で返す仕組み。
3. **セッション分離**: 同時実行・利用者データ・ホスト OS から隔離され、かつ STRICT ポリシーを損なわない実行単位。

---

## 1. 実行 API の形

### 1.1 設計上の分離: 「外部 API の契約」と「内部の実行駆動」

候補を比較するにあたり、**外部エージェントに公開する API 契約**と、**内部で Pyodide を動かす実装配置**を分けて評価する必要がある。なぜなら Pyodide がブラウザ／WebView 内でしか動かない以上、どの API 形態を選んでも内部の実行実体はブラウザ文脈に置かれるためである。

### 1.2 候補比較

| 候補 | 概要 | 実装コスト | 分離の強さ | 既存資産の再利用 | STRICT ポリシーとの整合 | 判定 |
|---|---|---|---|---|---|---|
| **(a-1) Rust サーバ統合型実行 API** | `src-tauri/src/server.rs` に `/api/contents` と並べて実行エンドポイント（例: `POST /api/agent/runs`）を追加し、Rust サーバ自身がヘッドレスブラウザを管理・駆動する。 | **高**（`tiny_http` 同期 8 スレッド構造の上で非同期ジョブ管理・ブラウザプロセス監視・マルチ `data_dir` 対応を実装する必要あり） | **中**（単一サーバ内の複数 `notebooks_dir` 分離を自前実装する必要があり、デスクトップ版とコードベースが密結合） | **中**（Rust サーバを直接使うが、Tauri 配布バイナリにエージェント管理責務が混入する） | **中〜高**（サーバ CSP はそのまま効くが、デスクトップ版バイナリに余計な実行制御パスが増える） | 不採用（将来オプション） |
| **(a-2) ジョブ型実行 API + 外部ランナー分離型（推奨）** | Contents API (`/api/contents`) はファイル I/O 専用として無改造に保ち、上位の **Agent Runner（CLI / 薄い MCP / 必要時 HTTP）** が高水準の実行契約（Run 単位の入出力）を提供。内部で **1 Run = 1 隔離 `EJS_SERVER_ONLY=1` サーバ + 1 ヘッドレスブラウザ（UI 非依存ブリッジ駆動）** を束ねる。 | **低〜中**（既存 `EJS_SERVER_ONLY=1` と `EJS_DATA_DIR` をそのまま活かし、オーケストレータを独立実装できる） | **最高**（Run ごとに OS プロセス・ポート・一時 `data_dir`・ブラウザコンテキストを完全分離） | **最高**（`server.rs`, `contents.rs`, `config.rs`, `jupyterlite/`, `preload-extension` をほぼ無改造で再利用） | **最高**（STRICT 版デスクトップバイナリを一切汚さず、サーバ CSP＋ブラウザ側許可リスト遮断の二層防御を実現） | **推奨** |
| **(b) Jupyter カーネルプロトコル（WebSocket）直接接続** | 標準 Jupyter Server の `/api/sessions` + `/api/kernels/<id>/channels` (WebSocket) を実装し、エージェントが Jupyter プロトコルで直接セルを実行する。 | **極めて高**（現行 `server.rs` に WS/カーネル層は皆無。`tiny_http` 置換または別 WS サーバ構築＋ブラウザ内 Pyodide との中継プロトコル実装が必要） | **中**（ステートフルな長時間セッション管理・クリーンアップ漏れリスク増） | **低**（既存 HTTP 構造・E2E 資産との親和性が低い） | **中**（`ws://127.0.0.1:*` 上で任意実行チャネルが開くため、認証・Origin 検証を厳格に新設する必要あり） | 不採用 |
| **(c) Gate A ハーネス転用（UI DOM 駆動）** | `tests/e2e/e2e_webkit.py` をそのまま拡張し、エージェント側が Playwright で JupyterLab UI のクリック・キーボード入力・DOM テキスト取得を行う。 | **最小**（既存スクリプトの流用のみ） | **低〜中**（隔離・後始末の責務が呼び出し側へ漏れやすい） | **高**（Gate A そのまま） | **高**（同一サーバ CSP を利用） | 不採用（PoC 試作未満） |

### 1.3 推奨案: ジョブ指向「Run API」と既存 Contents API の役割分担

推奨は **(a-2) ジョブ指向の実行 API（CLI / MCP / 必要時ローカル HTTP で共通スキーマ）** である。

1. **Contents API に実行責務を混ぜない**: `src-tauri/src/contents.rs` は Jupyter `FileContentsManager` 互換（CRUD・`copy_from`・`checkpoints`）に専念させ、回帰 22/22 PASS の安定性を維持する。
2. **「1 ノートブック実行 = 1 Run」の宣言的契約**:
   - エージェントが欲しいのは「カーネルへ低水準メッセージを送ること」ではなく、**「入力 `.ipynb`（＋任意のデータファイル）を渡し、全セルを実行し、構造化結果 JSON・実行済み `.ipynb`・生成ファイルを受け取ること」** である。
   - したがって API の中心リソースは **Run（実行ジョブ）** とする。

```mermaid
flowchart LR
    Agent["外部エージェント (Hermes / CLI / MCP)"] -->|"RunRequest (入力ipynb, 添付ファイル, 上限設定)"| Runner["Agent Runner オーケストレータ"]
    Runner -->|"EJS_SERVER_ONLY=1 + EJS_DATA_DIR=隔離Dir"| RustSrv["既存 Rust サーバ (server.rs / contents.rs)"]
    Runner -->|"Headless + URL許可リスト遮断"| Browser["ヘッドレスブラウザ (WebKit / Chromium)"]
    Browser <-->|"127.0.0.1 動的ポート (厳格CSP + Contents API)"| RustSrv
    Browser -->|"UI非依存実行結果 + 監査ログ"| Runner
    RustSrv -->|"実行済み .ipynb + 同期済み生成ファイル"| Runner
    Runner -->|"RunResult JSON + artifacts"| Agent
```

#### 論理 API 契約（CLI / MCP / HTTP で同一スキーマを共有）

将来ローカル HTTP 表面を追加する場合の参考エンドポイントと、CLI/MCP での対応操作は以下の通りである。

| 操作 | 論理エンドポイント（HTTP 採用時） | CLI 相当 | MCP ツール相当 | 役割 |
|---|---|---|---|---|
| ノートブック実行 | `POST /api/v1/runs` | `jbox-agent run <nb.ipynb>` | `sandbox_run_notebook` | 隔離環境を作成し、ノートブックを全セル（または指定セル範囲）実行して `RunResult` を返す |
| パッケージ一覧確認 | `GET /api/v1/capabilities` | `jbox-agent capabilities` | `sandbox_list_capabilities` | 同梱 Pyodide/wheel パッケージ一覧、既定プリロード、上限値（タイムアウト・stdout 上限）を返す |
| 成果物取得 | `GET /api/v1/runs/{id}/artifacts/{path}` | 出力ディレクトリ参照 | `sandbox_read_artifact` | 生成された画像・CSV・ログ・実行済み `.ipynb` を取得する |

> [!NOTE]
> `POST /api/v1/runs` の入力には、既存 Contents API で書かれたファイルパス指定だけでなく、**入力ファイル群（`.ipynb` + データファイル）を隔離作業領域へ明示コピーするステージング手順**を標準とする（第 4 章参照）。

---

## 2. 実行の実体

### 2.1 前提制約: ブラウザ／WebView 文脈でしか動かさない理由

Pyodide (`314.0.5`) はブラウザ／WebView の WASM 環境に依存する。ホスト OS のネイティブ Python（CPython）で代替実行してはならない理由は以下の 2 点である。

1. **隔離の崩壊**: ホスト Python で LLM 生成コードを実行すると、OS コマンド実行・ファイルシステムアクセス・外部通信が可能になり、JupyterSandbox の存在意義であるサンドボックス保証が失われる。
2. **実行互換性の乖離**: Pyodide では C 拡張を伴う未移植パッケージが使えず、`piplite`・同梱 wheel・`japanize-noto-sans-jp` 自動登録・MEMFS 20 MB 制約といった固有条件がある。Pyodide 上で実行して初めて「利用者の JupyterSandbox でそのまま動く」証明になる。

### 2.2 ヘッドレス実行の 2 方式と段階的採用

ヘッドレスブラウザ内で Pyodide を UI 非依存に駆動する方法には、以下の 2 方式がある。

#### 方式 2-B（Phase 1 推奨）: JupyterLab サービス API 直接駆動（非 UI 実行ブリッジ）

JupyterLab ページ（`/lab/index.html`）をヘッドレスブラウザで開くが、Gate A (`tests/e2e/e2e_webkit.py`) のような DOM クリック・キーボード入力（`.jp-LauncherCard`, `.cm-content`, `Shift+Enter`）は**一切使わない**。代わりに、専用の軽量 JupyterLab 拡張（または初期化フック）が JupyterLab の内部サービス（`IDocumentManager`, `INotebookTracker`, `NotebookPanel.sessionContext`, `kernel.requestExecute`）を直接操作する関数をページ内へ公開し、Playwright の `page.evaluate()` から呼び出す。

* **動作シーケンス**:
  1. `docManager.open(notebookPath)` で隔離 `notebooks/` 内の対象 `.ipynb` を開く。
  2. `preload-extension` のプリロード完了（現在の DOM トースト `#sandbox-status-toast` 監視ではなく、明確な JS Promise／イベント完了フラグで待機）を確認する。
  3. セルを先頭から 1 セルずつ `kernel.requestExecute`（またはモデル連携付き実行）で実行し、`iopub` メッセージから `stream` / `display_data` / `execute_result` / `error` を直接収集しつつ、セルモデルの `outputs` と `execution_count` を更新する。
  4. 最終セル完了後、明示的に `await builtins._sandbox_push_memfs_files()` を完了待ち（現行 `preload-extension/src/index.ts` L280-288 の `post_run_cell` は `loop.create_task` の非同期起動であり完了保証がないため、明示 `await` でレースを防ぐ）。
  5. `context.save()` で実行済み `.ipynb` を HostDrive (`/api/contents`) 経由でホストディスクへ永続化する。
* **長所**:
  * `jupyterlite-pyodide-kernel 0.8.5`・IPython マジック・トップレベル `await`・`preload-extension`・`host-drive-extension` が**デスクトップ版と 100% 同一**に動作する。
  * DOM セレクタ破損・フォーカス欠落（`RESULTS.md` Phase 2 で報告された Xvfb 下のフォーカス問題等）から完全に解放される。
* **短所**:
  * JupyterLab 4 のフロントエンド資産ロード時間（数秒）とメモリオーバーヘッドがかかる。
  * セル出力を JupyterLab のモデルへ反映するため、Phase 0 の「カーネル側 stdout 上限」がないと大量 `print` 時の再描画停滞（`RESULTS.md`）の影響を受け得る。

#### 方式 2-A（Phase 3 本命候補）: 専用 UI レス・ランナー HTML（Raw Pyodide + IPython）

JupyterLab UI を一切ロードせず、同じ Rust サーバから配信される極小ページ（例: `/agent-runner/index.html`）で Web Worker 上の `./static/pyodide/pyodide.mjs` を直接ロードする（`RESULTS.md` Gate B の `pyodide-test.html` で raw Pyodide 起動自体は実証済み）。`/jupyter-lite.json` からプリロード設定を読み、`preload-extension` と共通化した初期化 Python を流したうえで、Worker 内で IPython `InteractiveShell` を駆動し、`nbformat v4.5` の JSON を直接生成して `/api/contents` へ PUT する。

* **長所**:
  * JupyterLab UI 資産と DOM 出力レンダラーを完全にバイパスするため、起動が高速・省メモリであり、JupyterLab ストリーム描画停滞の影響を構造的に受けない。
* **短所**:
  * `jupyterlite-pyodide-kernel` が行う IPython 初期化・`piplite` URL 解決・`matplotlib-inline`（SVG 出力含む）・トップレベル `await` の挙動を自前で等価再現し、デスクトップ版とのパリティを維持し続ける保守コストが発生する。

> [!TIP]
> **推奨移行戦略**: まず **Phase 1 で方式 2-B（JupyterLab サービス API 直接駆動）＋ Phase 0 のカーネル側 stdout 上限** を実装し、「デスクトップ版との 100% パリティ」と「UI DOM 非依存」を最小コストで確立する。起動レイテンシや並列密度が実運用のボトルネックになった段階で、外部 API 契約を一切変えずに内部を **方式 2-A** へ置換（またはモード追加）する。

### 2.3 ヘッドレスブラウザエンジンと強制停止の設計

* **エンジン選定**:
  * **Playwright WebKit**: 既存 CI (`tests/e2e/e2e_webkit.py`, `check_font_auto.py`, `check_network_block.py`) と同一で、Linux Tauri の WebKitGTK に近い挙動を検証できる。
  * **Playwright Chromium**: Windows Tauri の WebView2 (Chromium) と同系エンジンであり、プロセス安定性・メモリ制御に優れる。
  * ランナー実装上は Playwright の抽象層を使い、設定で `webkit` / `chromium` を切替可能にするのが合理的である。
* **無限ループ／ハング時の強制停止（重要なプラットフォーム制約）**:
  * **事実**: `RESULTS.md` Check 1 により、WebKitGTK 2.52.6 では `COEP: require-corp` 下でも `SharedArrayBuffer` が `undefined` であり、Pyodide はシングルスレッドで動作する。このため `SharedArrayBuffer` 前提の `pyodide.setInterruptBuffer()` による協調的割り込みは WebKit 系では期待できない。
  * **設計**: セル／ジョブタイムアウト到達時の確実な回収手段として、ランナーは**ブラウザコンテキスト／ブラウザプロセスの強制終了（`browser.close()` → タイムアウト後 `SIGKILL`）**および**紐づく `EJS_SERVER_ONLY=1` プロセスの終了**を行う。これにより、無限ループする非信頼コードでも確実にリソースを回収できる。

### 2.4 窓あり（Tauri アプリ内）と窓なし（ヘッドレス）の位置づけ

| 形態 | 主な利用者 | 役割・位置づけ | 制約・原則 |
|---|---|---|---|
| **窓なし（ヘッドレス）** | 外部エージェント（Hermes 等）、CI | **エージェント連携レーンの主実行形態**。ディスプレイ・Xvfb 不要。1 Run ごとに隔離環境を起動・検証・破棄する。 | 人間のデスクトップアプリ状態に一切干渉しない。 |
| **窓あり（Tauri アプリ）** | 人間の利用者 | **最終成果物の閲覧・対話編集・再実行の表面**。エージェントが検証済みの `.ipynb` を開いて確認・発展させる。 | エージェントが起動中アプリの WebView を乗っ取って実行することは**行わない**（`tauri-plugin-single-instance` の競合、人間の編集中ノートブックとの衝突、カーネル状態汚染を防ぐため）。 |

---

## 3. 結果返却と巨大出力制御

### 3.1 機械可読な返却スキーマ（`RunResult`）

エージェントが次の判断（合格報告／自己修正ループ／利用者への要約）を確定的に行えるよう、1 Run の結果を以下の構造化 JSON として返す。

```json
{
  "schema_version": "1.0",
  "run_id": "run_20261205_095900_a1b2c3",
  "status": "succeeded | cell_error | timeout | crash | infra_error",
  "timing": {
    "started_at": "2026-12-05T09:59:00.123Z",
    "finished_at": "2026-12-05T09:59:18.456Z",
    "preload_ms": 12400,
    "execution_ms": 5200,
    "sync_ms": 420,
    "total_ms": 18333
  },
  "environment": {
    "browser_engine": "webkit",
    "pyodide_version": "314.0.5",
    "preloaded_pyodide_packages": ["matplotlib", "pandas", "numpy"],
    "preloaded_piplite_packages": ["japanize-noto-sans-jp", "openpyxl"]
  },
  "notebook": {
    "input_path": "analysis.ipynb",
    "executed_path": "artifacts/executed/analysis.ipynb",
    "executed_sha256": "...",
    "nbformat": 4,
    "nbformat_minor": 5
  },
  "summary": {
    "total_cells": 6,
    "code_cells": 4,
    "executed_cells": 4,
    "failed_cells": 0,
    "generated_files_count": 2,
    "any_output_truncated": false
  },
  "cells": [
    {
      "index": 1,
      "cell_id": "cell-001",
      "cell_type": "code",
      "execution_count": 1,
      "status": "ok",
      "duration_ms": 840,
      "stdout": {
        "text": "rows=120\n",
        "bytes_total": 9,
        "bytes_returned": 9,
        "truncated": false,
        "truncation_layer": null,
        "full_artifact_ref": null
      },
      "stderr": {
        "text": "",
        "bytes_total": 0,
        "bytes_returned": 0,
        "truncated": false,
        "truncation_layer": null,
        "full_artifact_ref": null
      },
      "rich_outputs": [
        {
          "output_type": "display_data",
          "mime_types": ["image/png", "text/plain"],
          "text_plain": "<Figure size 800x400 with 1 Axes>",
          "artifact_refs": {
            "image/png": "artifacts/outputs/cell_01_out_00.png"
          },
          "size_bytes": 48210,
          "truncated": false
        }
      ],
      "error": null
    }
  ],
  "artifacts": [
    {
      "kind": "generated_file",
      "relative_path": "sales_summary.xlsx",
      "artifact_path": "artifacts/files/sales_summary.xlsx",
      "size_bytes": 14320,
      "sha256": "...",
      "mime_type": "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
      "change_type": "created"
    }
  ],
  "policy_audit": {
    "strict_enforced": true,
    "blocked_requests_count": 0,
    "blocked_requests": []
  }
}
```

#### 各出力種別の扱い

1. **`stdout` / `stderr`**: セル単位に分離して返却し、元の総バイト数・返却バイト数・切り詰め発生レイヤー（`kernel` / `notebook` / `api`）を明示する。
2. **リッチ出力（画像・HTML・表）**:
   * **実行済み `.ipynb` 本体**: 標準の `nbformat v4.5` の `outputs` として埋め込む（デスクトップ版でそのまま開いてグラフや DataFrame 表が見えるようにする）。
   * **JSON レスポンス側**: 画像（`image/png`, `image/svg+xml`）や巨大 `text/html` の生 Base64／生 HTML を JSON に直接インライン展開すると LLM コンテキストを即座に圧迫するため、**`artifacts/outputs/` 配下へファイル書き出ししてパス参照 (`artifact_refs`) と `text/plain` 抜粋のみを返す**。必要に応じてエージェントが画像ファイルを直接参照・Discord 添付できる。
3. **エラー（トレースバック）**:
   * `error` オブジェクトに `ename`（例外型）、`evalue`（メッセージ）、`traceback_raw`（元の行配列）、および `traceback_clean`（`packages/ai-copy-extension/src/prompt.ts` の `formatTraceback` と同様に ANSI エスケープシーケンス `\u001b\[[0-9;]*[a-zA-Z]` を除去した整形文字列）を格納する。
   * セルエラー発生時の挙動はリクエストオプション `stop_on_error`（既定 `true`）で制御し、未実行の後続セルは `status: "skipped"` として明示する。
4. **生成ファイル（MEMFS → Host 同期）**:
   * 実行前に隔離 `notebooks/` 内の全ファイルのパス・サイズ・SHA-256 のスナップショットを取り、実行完了および明示的な MEMFS→Host 同期後に再スキャンして `created` / `modified` ファイルを抽出する。
   * **既存制約への配慮（事実）**: 現行 `packages/preload-extension/src/index.ts` L233-270 の `_push_memfs_files` はカレントディレクトリ直下（`os.listdir(".")`）のみ対象かつ `MAX_SYNC_FILE_SIZE = 20 * 1024 * 1024`（20 MB 上限）であり、サブディレクトリ内の生成ファイルや 20 MB 超ファイルは同期されない。エージェントレーンでは同期対象外のファイル（20 MB 超過やサブディレクトリ）を検出した場合、無言で落とさず警告・同期方針（サブディレクトリ再帰同期の拡張は Phase 1/2 で対応）をレポートへ記録する。

### 3.2 巨大出力への多層キャップと「カーネル側 stdout 上限」との関係

`docs/archive/tauri-migration/RESULTS.md`（Large-output stress test）の実測により、以下の事実が判明している。

* `mid_text`（3,000 行 / ~290 KB）は 240 s で未完了、`stress_text`（30,000 行 / ~2.9 MB）は 600 s で未完了。
* 一方、`mid_figs`（matplotlib 図 10 枚）と `mid_table`（20,000×6 DataFrame の `head(1000)` HTML 表示）は ~15 s で完了。
* 同梱済み `overrides.json` の `maxNumberOutputs: 20` と `maxAutoOpenSizeMB: 20` は、複数出力アイテム数や巨大ファイル自動オープンは抑えるが、単一ストリーム出力の肥大化による停滞は防げない。

これに対し、**3 層の多層上限**を設計に織り込む。

| レイヤー | 役割 | 具体的な上限（既定案・設定可） | 超過時の挙動 |
|---|---|---|---|
| **第 1 層: カーネル側 stdout/stderr 上限（本命・フォロー項目 Phase B）** | Pyodide/IPython がフロントエンドへ大量のストリームメッセージを送出する**前**に遮断し、パイプライン停滞そのものを根絶する。 | 1 セルあたり `stdout` **512 KiB**、`stderr` **256 KiB**（`RESULTS.md` の提案レンジ 512 KiB〜1 MiB に準拠）。加えて高頻度 `write()` のバッファリング（例: 50 ms または 8 KiB ごとにフラッシュ）でメッセージ数を削減。 | 超過分を破棄し、末尾に 1 回だけ切り詰め通知（例: `\n... [truncated: per-cell stdout limit 512 KiB exceeded; N bytes dropped]\n`）を出力。`pre_run_cell` フックでセルごとにカウンタをリセット。 |
| **第 2 層: 実行済み `.ipynb` 永続化上限** | 巨大な画像・HTML を抱えた `.ipynb` が生成され、人間がデスクトップ版で開けなくなる事故を防ぐ。 | 単一リッチ出力 **5 MiB**、`.ipynb` 全体 **20 MiB**（`overrides.json` の `maxAutoOpenSizeMB: 20` と整合）。 | 超過した出力は `.ipynb` 内ではテキストプレースホルダへ置換し、生データは `artifacts/outputs/` 側へ逃がす（`truncated: true`, `truncation_layer: "notebook"`）。 |
| **第 3 層: エージェント向け JSON 応答上限** | LLM のコンテキスト長爆発を防ぐ。 | 1 セルあたりインライン `stdout`/`stderr` **16 KiB**（先頭 8 KiB + 末尾 8 KiB）、Run 全体インラインテキスト **64 KiB**。画像・巨大 HTML は原則インライン展開せず参照パスのみ。 | JSON 側には抜粋と `truncated: true`, `truncation_layer: "api"` を返し、第 1 層までの全文を `artifacts/logs/cell_XX_stdout.txt` に保存して `full_artifact_ref` で示す。 |

#### フォロー項目「カーネル側 stdout 上限（Phase B）」との関係

第 1 層のカーネル側上限は **エージェントレーン専用の独自実装にせず、デスクトップアプリ本体のフォロー項目 Phase B そのものとして `packages/preload-extension`（および将来の軽量ランナー共通初期化コード）に実装する**。理由は 3 つある。

1. 人間が使うデスクトップ版でも、`print()` 洪水によるノートブック停滞が同時に解消される。
2. エージェントレーンで「正常に完了した」ノートブックを人間がデスクトップ版で再実行したときの挙動が完全に一致する。
3. 第 2 層・第 3 層だけでは「実行完了までそもそも辿り着けない」問題（`RESULTS.md` の 290 KB 停滞）を防げないため、**Phase B はエージェントレーンの先行前提（Phase 0）** として位置づけるのが技術的に妥当である。

---

## 4. セッション分離と安全

### 4.1 同時実行の分離単位

エージェントレーンでは **「1 Run = 1 完全隔離サンドボックス」** を分離の最小単位とする。

```text
<agent_runs_root>/
  └── <run_id>/
        ├── data/                     <-- EJS_DATA_DIR に指定
        │     ├── config.json         <-- プリロード設定（明示指定または既定）
        │     ├── logs/app.log        <-- この Run 専用の Rust サーバログ
        │     └── notebooks/          <-- この Run 専用の隔離ワークスペース
        │           ├── <input.ipynb>
        │           └── <staged input files...>
        └── artifacts/                <-- ランナーが収集する出力・実行済み ipynb・JSON レポート
              ├── run_result.json
              ├── executed/<input.ipynb>
              ├── outputs/cell_01_out_00.png
              └── files/<generated files...>
```

1. **OS プロセス・ポート・ファイルシステム分離**:
   * Run ごとに一時ディレクトリ `<agent_runs_root>/<run_id>/data` を作成し、`EJS_DATA_DIR` に指定して `EJS_SERVER_ONLY=1` の Rust サーバを起動する。
   * **根拠**: `src-tauri/src/config.rs` L525-531 より、`EJS_DATA_DIR` は bootstrap `settings.json`・ポータブル・Documents のすべてに最優先する。ポートも `server.rs` L15-31 の空きポート自動探索で衝突しない。
   * **既存実装上の注意点（事実）**: `config.rs` L202 の `seed_initial_notebooks` は起動時に `welcome.ipynb` 他 5 ファイルを自動シードする。隔離 Run の `notebooks/` にサンプルが混ざらないよう、Phase 0/1 でシード抑止の環境変数（例: `EJS_NO_SEED=1`）を追加するか、スナップショット比較時に既知シード名を除外する設計とする（前者の `EJS_NO_SEED=1` を推奨）。
2. **ブラウザ・WASM・ストレージ分離**:
   * Run ごとに独立したヘッドレスブラウザインスタンス（または独立 `BrowserContext`）を起動し、終了時に破棄する。Pyodide の Python メモリ、MEMFS、IndexedDB、ServiceWorker 状態は Run 間で一切共有されない。
3. **同時実行数制御とリソース保護**:
   * Pyodide + ブラウザ 1 インスタンスあたり数百 MB 級のメモリを消費するため、ランナー側で同時実行上限（既定 `max_concurrency = 2`、設定可能）と一時ディレクトリの TTL 自動清掃（例: 完了後 N 時間、または上限容量超過時に古い Run から削除）を設ける。

### 4.2 作業ディレクトリと利用者データの分離

エージェントの作業領域と、人間の本番データディレクトリ（インストーラ版の `Documents/JupyterSandbox/notebooks/` やポータブル版の `exe横/data/notebooks/`）は **完全に分離** する。

* **Staging（隔離投入）**: 入力 `.ipynb` と必要データファイルのみを一時 `data/notebooks/` にコピーして実行する。
* **Verify（検証）**: 全セル正常完了・エラーなし・`policy_audit.blocked_requests_count == 0` 等を検証する。
* **Publish（明示的受け渡し）**: 検証合格した成果物のみを、呼び出し元が明示した受け渡し先（例: Discord 添付用の artifact パス、あるいは利用者が明示指定した `<data_dir>/notebooks/agent-inbox/<YYYYMMDD>_<run_id>/`）へ **非破壊（既存ファイルを上書きしない）** で配置する。
* これにより、エージェントが試行錯誤で生成した中間ノートブックやエラー残骸で利用者の作業フォルダを汚すことがない。

### 4.3 信頼境界（エージェントがローカル側にいる前提）

本設計では、**「エージェント本体（オーケストレータ）」と「エージェントが生成・実行する Python コード／外部入力データ」を明確に別の信頼レベルとして扱う**。

```mermaid
flowchart TB
    subgraph Host["ローカルホスト（信頼領域: ユーザー権限）"]
        User["利用者 (Discord / デスクトップアプリ)"]
        Agent["エージェント (Hermes / BlackClaw)"]
        Runner["Agent Runner (オーケストレータ)"]
        UserData["利用者本番 notebooks/"]
    end

    subgraph Sandbox["隔離実行レーン（非信頼コード実行領域: STRICT）"]
        RustSrv["一時 Rust サーバ (127.0.0.1 動的ポート)"]
        Browser["ヘッドレスブラウザ (外部通信全遮断)"]
        Pyodide["Pyodide WASM (LLM生成コード + 入力データ)"]
    end

    User <--> Agent
    Agent -->|"CLI / MCP (stdio)"| Runner
    Runner -->|"隔離コピー (EJS_DATA_DIR)"| RustSrv
    RustSrv <-->|"厳格CSP + Contents API (境界検証)"| Browser
    Browser <--> Pyodide
    Runner -.->|"検証合格時のみ明示的・非破壊配置"| UserData
```

* **なぜローカルエージェントから隔離する必要があるのか**:
  * LLM が生成した Python コードには、ハルシネーションによる破壊的コードや、入力データ（外部から受け取った CSV / Excel / PDF 等）に仕込まれた **間接プロンプトインジェクション** により「ホスト上の機密ファイルを読んで外部へ送信するコード」が混入するリスクがある。
  * したがって、エージェント本体がホスト側で動いていても、**コード実行そのものは必ず非信頼サンドボックス内に閉じ込める**必要がある。
* **ローカルループバック面（`127.0.0.1`）の防御**:
  * **現行コードの事実**: `src-tauri/src/contents.rs` L61 は `Access-Control-Allow-Origin: *` を返しており、認証トークンを持たない。
  * **エージェントレーンでの強化方針**:
    1. 外部エージェントとの通信表面には **CLI / MCP (stdio)** を基本採用し、そもそもローカル HTTP ポートを外部エージェント向けに開けない（第 5 章参照）。
    2. 将来ローカル HTTP API を提供する場合は、`127.0.0.1` 限定バインド（または Unix Domain Socket パーミッション `0600`）、起動ごとのランダム Bearer トークン、CORS 非許可（`Access-Control-Allow-Origin` を返さない）、`Host` ヘッダ検証を必須とする。
    3. 一時起動する Rust サーバ (`EJS_SERVER_ONLY=1`) は Run 終了と同時に即座に終了し、生存期間を最小化する。さらに将来的な硬化として、一時サーバの `/api/contents` にワンタイムトークン（`EJS_API_TOKEN`）を任意付与できる拡張余地を残す。

### 4.4 STRICT 隔離を破らない根拠

エージェント連携レーンが `docs/architecture/security-network-policy.md` の STRICT ポリシーを破らない根拠は以下の 4 層で担保される。

| 防御層 | デスクトップ版 (Tauri 2) | エージェントレーン（ヘッドレス） | STRICT 保証の根拠 |
|---|---|---|---|
| **1. HTTP サーバ CSP** | `server.rs` `add_static_headers` の厳格 CSP | **同一バイナリ (`EJS_SERVER_ONLY=1`) を無改造利用** | `connect-src` がローカルオリジン＋`blob:`/`data:` に厳密固定。外部 `fetch`/`pyfetch` 遮断は `tests/e2e/check_network_block.py` で実証済み。 |
| **2. ナビゲーション・サブリソース遮断** | Tauri `on_navigation` / `on_new_window`（※CSP 対象外サブリソースに残余ギャップあり） | Playwright `context.route("**/*", ...)` で許可リスト（`http://127.0.0.1:<port>/*`, `blob:*`, `data:*`, `about:blank`）以外の**全リクエストを強制 `abort()`** ＋ `popup` イベント即閉じ | Tauri 層の遮断と同等以上に、全サブリソース・ナビゲーションをブラウザ外縁で遮断。さらに遮断発生を `policy_audit.blocked_requests` として記録・監査できる。 |
| **3. ホスト FS 隔離** | Pyodide WASM + `contents.rs` `resolve_safe_path` | **同一機構** ＋ Run ごとの一時 `EJS_DATA_DIR` | Python から OS システムコール不可。ファイル I/O は隔離ディレクトリ内のみに物理限定。 |
| **4. 配布バイナリ非汚染** | STRICT 版に外部通信許可コードを含めない | オーケストレータは外部ツールとして分離 | デスクトップアプリ本体（Windows/Linux 配布物）のセキュリティ境界・バイナリ構造を一切変更しない。 |

> [!CAUTION]
> **STRICT 原則の境界線**: エージェントが Web 検索や Discord 通信・LLM API 呼び出しを行う場合、それらは必ず**サンドボックス外のエージェント層**で完結させ、取得済みの静的データのみをステージングファイルとしてサンドボックスへ渡すこと。サンドボックス内の Python に外部ネットワーク権限を与える抜け道は設けない。

---

## 5. Hermes 連携の表面

### 5.1 連携インターフェースの候補比較

| 候補 | 概要 | 長所 | 短所 | 適性 |
|---|---|---|---|---|
| **CLI（JSON stdout）** | `jbox-agent run <nb.ipynb> --json` 等のワンショットコマンド。 | ・ポート・認証・常駐デーモン不要<br>・プロセス終了＝完全クリーンアップ<br>・Hermes のコマンド実行ツール・CI・手動デバッグすべてから即利用可能 | ・毎回ブラウザ＋Pyodide のコールドスタートが発生（10〜20 秒級） | **中核基盤として最適** |
| **MCP サーバ（stdio）** | Model Context Protocol で `sandbox_run_notebook` 等の構造化ツールを提供。内部は CLI／共通コアを呼ぶ。 | ・Hermes 等の MCP 対応エージェントが引数スキーマ・エラー構造をネイティブ認識<br>・`stdio` ならポート開放・CSRF リスクがゼロ<br>・ツール単位の承認・監査がしやすい | ・MCP クライアント前提（素のシェルや CI からは呼びにくい） | **Hermes 向け一次表面として最適** |
| **ローカル HTTP API** | 常駐サーバが `POST /api/v1/runs` 等を提供。 | ・ウォームプール（事前起動済み隔離ブラウザ）で低レイテンシ化が可能<br>・非同期ポーリング／キャンセルが容易 | ・デーモン死活管理、Bearer 認証、CORS/CSRF 防御など運用・セキュリティ複雑度が増す | **将来の高速化フェーズ向け** |

#### 推奨: 「コア CLI + 薄い MCP (stdio) ラッパー」の二段構え

1. **コア表面 = CLI（確定的な JSON 入出力契約）**: すべてのロジック（隔離ディレクトリ作成、Rust サーバ起動、Playwright 実行、結果集計、クリーンアップ）を CLI コマンドに集約する。
2. **Hermes 向け表面 = MCP (stdio) サーバ**: コアを呼び出す薄いラッパーとして実装する。公開ツールは最小限（`sandbox_run_notebook`, `sandbox_list_capabilities`, `sandbox_read_artifact`）に絞る。
3. **HTTP API の留保**: 1 回の検証に 15〜25 秒かかるコールドスタートが実運用で明確なボトルネックになるまでは常駐 HTTP サーバを建てない。必要になった時点で同一の `RunRequest` / `RunResult` スキーマで拡張する。

### 5.2 利用者の既存資産（BlackClaw / HermesBot、Discord 指示系統、i-cag）との接続点と整理

> [!NOTE]
> **事実と推測の境界明示**: 本リポジトリ（`jupyter-sandbox`）内に `BlackClaw`、`HermesBot`、`i-cag` のソースコードや仕様書は存在しない（リポジトリ全体検索で確認済み）。以下の整理は、設計ブリーフで示された事実（「Hermes Agent 相当が利用者の環境で BlackClaw / HermesBot として Discord 経由の指示系統で動いている」「既存資産として i-cag がある」）を前提とした**アーキテクチャ上の接続設計と責務切り分けの提案**であり、既存資産側の正確な内部仕様・プロトコルは実装着手前に利用者側で確認する必要がある。

#### 1. BlackClaw / HermesBot ＋ Discord 指示系統との接続フロー

```mermaid
sequenceDiagram
    autonumber
    participant User as 利用者 (Discord)
    participant Bot as BlackClaw / HermesBot
    participant MCP as JupyterSandbox Agent Lane (MCP/CLI)
    participant Box as 隔離 Pyodide 実行環境

    User->>Bot: 依頼（例: データ分析ノートブック作成＋添付CSV）
    Bot->>Bot: ノートブック草案 (.ipynb) を生成
    loop 検証・自己修正（最大 N 回）
        Bot->>MCP: sandbox_run_notebook(ipynb, input_files)
        MCP->>Box: 隔離起動・全セル実行・STRICT 監視
        Box-->>MCP: 実行済み .ipynb + 出力 + artifacts + policy_audit
        MCP-->>Bot: RunResult JSON
        alt cell_error または期待出力不一致
            Bot->>Bot: traceback_clean / stdout を読みコードを修正
        end
    end
    Bot-->>User: 実行確認済み .ipynb + グラフプレビュー画像 + 要約報告
    Note over Bot,User: オプションでローカル受け渡しフォルダへ非破壊配置
```

* **接続点**:
  * **入力**: Discord から受け取った指示と添付データ（CSV / Excel 等）を、HermesBot が草案 `.ipynb` とともに `sandbox_run_notebook` へ渡す。
  * **自己修正ループ**: エラー時に `RunResult.cells[].error.traceback_clean` と `stdout`（および同梱パッケージ一覧 `sandbox_list_capabilities`）を参照して、Pyodide 固有の制約（未同梱ライブラリ、メモリ上限等）も含めて自律修正する。
  * **出力**: 検証合格した `artifacts/executed/<name>.ipynb`（グラフ・表の出力が埋め込み済み）と、Discord 上で即座に視認できるプレビュー画像（`artifacts/outputs/*.png`）を利用者へ返す。利用者は受け取った `.ipynb` を手元の `JupyterSandbox`（Windows / Linux）でそのまま開いて再現・追加編集できる。

#### 2. `i-cag` 等との重なり・違いの整理（推測を含む確認枠組み）

`i-cag` の具体仕様はリポジトリ外にあるため、重なり得る領域と `JupyterSandbox` エージェントレーン固有の責務の違いを以下の観点で切り分ける。

| 観点 | 汎用エージェント基盤側（BlackClaw / HermesBot / i-cag 想定） | JupyterSandbox エージェントレーン（本設計） | 責務分離の原則 |
|---|---|---|---|
| **得意領域・責務** | 会話管理、Discord I/O、タスク分解、LLM 呼び出し、一般的なコード実行・ツール連携（*推測を含む*） | **JupyterSandbox（Pyodide WASM・完全オフライン・同梱 wheel 構成）との 100% 互換実行と `.ipynb` 成果物検証** | 汎用実行器で代替せず、「JupyterSandbox 実機互換の検証器」として特化する。 |
| **セキュリティ保証** | ホスト／外部 API 連携を含むエージェント権限で動作 | **STRICT 完全オフライン隔離**（外部通信 0、ホスト FS 非到達） | 非信頼 Python コード実行の最終防波堤を担う。 |
| **成果物の単位** | チャット応答、スクリプト、汎用ファイル | **実行確認済み `.ipynb`（出力埋め込み済み）＋ 同期生成ファイル ＋ 構造化検証レポート** | 利用者がデスクトップ版 JupyterSandbox で開いてそのまま動くことを品質基準とする。 |
| **接続の疎結合度** | MCP クライアント／CLI 呼び出し元 | 独立した CLI / MCP (stdio) ツール | 既存資産側のコードへ JupyterSandbox 内部知識を持ち込まず、標準的なツール境界で接続する。 |

---

## 6. 段階計画

最小の実証（PoC）から実用化・最適化までを 4 段階に分けて進める。各段階は前段階の合格条件を満たしてから次に進む。

### Phase 0: 共通前提の整備（フォロー項目 Phase B ＋ シード制御）

* **目的**: ヘッドレス実行でもデスクトップ版でも停滞の原因となる `stdout` 洪水を根絶し、隔離起動時のノイズを除く。
* **主な作業**:
  1. `packages/preload-extension/src/index.ts` にカーネル側 `stdout`/`stderr` バイト上限（既定 512 KiB / 256 KiB per cell）＋フラッシュ間引き＋切り詰め通知＋`pre_run_cell` リセットを実装。
  2. `src-tauri/src/config.rs` にシード抑止オプション（例: `EJS_NO_SEED=1`）を追加。
* **検証方法**:
  * `RESULTS.md` の `mid_text`（3,000 行）と `stress_text`（30,000 行 / ~2.9 MB）を再現実行。
  * 既存テスト全実行（`cargo test`, `npm run test:js`, `tests/test_wheels.py`, `tests/e2e/e2e_webkit.py`, `check_font_auto.py`, `check_network_block.py`）。
* **合格条件**:
  * `stress_text` + 後続マーカーセルが **30 秒以内** に完走し、切り詰め通知が出力され、マーカーセルの出力が確認できること。
  * 既存回帰テストが **100% PASS** すること。

### Phase 1: 最小実証 PoC（単発ヘッドレス実行 CLI）

* **目的**: UI DOM 操作なしで「入力 `.ipynb` → 隔離 Pyodide 実行 → 構造化 JSON + 実行済み `.ipynb` + 生成ファイル」の一気通貫を実証する。
* **主な作業**:
  1. JupyterLab 内に最小の非 UI 実行ブリッジ（方式 2-B: `docManager` / `sessionContext` / `kernel.requestExecute` + 明示的 `_sandbox_push_memfs_files()` 完了待ち + `context.save()`）を追加。
  2. 独立したランナー CLI（Python + Playwright 推奨）を実装: 一時 `EJS_DATA_DIR` 作成 → `EJS_SERVER_ONLY=1` 起動 → Playwright 起動（`context.route` 許可リスト遮断＋`popup` 拒否）→ ブリッジ経由実行 → `RunResult` JSON と `artifacts/` 生成 → プロセス強制終了・後始末。
* **検証方法**:
  1. 同梱サンプル 5 本（`welcome.ipynb`, `01`〜`04`）を CLI で一括実行。
  2. 意図的エラーノートブック（`ZeroDivisionError`, `ImportError`）の実行。
  3. 外部通信試行ノートブック（`pyfetch("https://example.com")`）の実行。
  4. 無限ループノートブック（`while True: pass`）のタイムアウト回収テスト。
  5. `stress_text` ノートブックの実行。
  6. 日本語グラフ生成ノートブック（`02_japanese_graph.ipynb` 相当）の PNG/SVG artifact 抽出確認。
* **合格条件**:
  * サンプル 5 本すべて `status == "succeeded"`、実行済み `.ipynb` に出力が保存され、`sample_sales.csv` / `sample_memo.txt` が `artifacts[]` に検出されること。
  * エラーノートブックで `status == "cell_error"` と構造化 `ename` / `evalue` / `traceback_clean` が返ること。
  * 外部通信試行が成立 0 件で遮断され、`policy_audit.blocked_requests_count >= 1` として記録されること。
  * 無限ループがタイムアウト＋5 秒以内に回収され、残存ブラウザ／Rust サーバプロセスが 0 であること。
  * 利用者の既存データディレクトリが 1 バイトも変更されないこと。

### Phase 2: 実用化（MCP 接続・並列分離・受け渡し整備）

* **目的**: Hermes（BlackClaw / HermesBot）から実運用ツールとして安全・安定に呼び出せる状態にする。
* **主な作業**:
  1. Phase 1 CLI を包む **MCP サーバ（stdio）**（`sandbox_run_notebook`, `sandbox_list_capabilities`, `sandbox_read_artifact`）を実装。
  2. 同時実行セマフォ（既定 `max_concurrency = 2`）、一時ディレクトリ TTL 自動清掃、第 2 層（`.ipynb` 20 MiB 上限）・第 3 層（JSON トークン節約切り詰め）を完成。
  3. `preload-extension` の MEMFS 同期におけるサブディレクトリ対応または明示的警告の整備。
  4. 検証済み成果物の安全な受け渡しオプション（`--publish-to` 非破壊配置）を追加。
* **検証方法**:
  * MCP クライアント（または Hermes テスト接続）から「草案生成 → 意図的エラー → 自己修正 → 再実行合格 → 実行済み `.ipynb` とグラフ画像取得」の E2E ループを実行。
  * 3 本の異なるノートブック（同名ファイル生成を含む）を並列実行し、相互非干渉を確認。
  * 生成された実行済み `.ipynb` をデスクトップ版 `JupyterSandbox` で開き、表示・再実行を確認。
* **合格条件**:
  * 並列実行でファイル・変数・出力の混線が 0 件であること。
  * 自己修正ループが人手介入なしで完走し、生成された `.ipynb` がデスクトップ版でエラーなく閲覧・再実行できること。
  * MCP ツール呼び出しで外部ポートが一切開放されないこと。

### Phase 3: 最適化（任意・実測で必要と判断した場合のみ）

* **目的**: コールドスタート時間や同時実行密度を改善する。
* **主な作業**:
  1. 実行エンジンを方式 2-A（JupyterLab UI 抜きの専用ランナー HTML + raw Pyodide/IPython）へ置換または切替対応。
  2. 必要に応じてウォームブラウザコンテキストプール（事前ロード済み・未実行の待機コンテキスト、1 Run 使用後は必ず破棄）を導入。
* **検証方法**:
  * Phase 1・Phase 2 の全検証スイートを無変更で再実行（契約・挙動パリティ検証）。
  * 起動〜初回セル完了までのレイテンシ計測。
* **合格条件**:
  * Phase 1・Phase 2 の全合格条件とデスクトップ版パリティ（日本語フォント自動登録・`piplite`・トップレベル `await`・MEMFS 同期）を維持したまま、コールドスタート時間を大幅に短縮できること。

---

## 7. 判断分岐（利用者の意思決定が必要な事項）

実装に着手する前、または Phase 移行時に利用者の判断を求める分岐を以下にまとめる。

| # | 判断分岐 | 選択肢 | 推奨 | 推奨理由 |
|---|---|---|---|---|
| **1** | **Phase 1 の実行エンジン方式** | **A**: 方式 2-B（JupyterLab サービス API 直接駆動）で開始し、必要時に方式 2-A（軽量 UI レス HTML）へ移行<br>**B**: 最初から方式 2-A を新規構築 | **A** | `jupyterlite-pyodide-kernel 0.8.5`・IPython・`piplite`・`preload-extension` の挙動をデスクトップ版と 100% 一致させたまま最小工数で PoC に到達できる。API 契約を分離しておけば後から 2-A へ差し替え可能。 |
| **2** | **ランナーの実装言語・配置** | **A**: リポジトリ内の独立ツール（Python + Playwright、`uv` 管理）<br>**B**: Node.js (TypeScript) + Playwright<br>**C**: `src-tauri/` Rust バイナリへサブコマンド統合 | **A** | 既存の `tests/e2e/*.py`・`pyproject.toml`/`uv`・MCP Python SDK と資産が統一され、デスクトップ配布バイナリ (`src-tauri/`) を肥大化させない。 |
| **3** | **既定のヘッドレスブラウザ** | **A**: Playwright WebKit 固定<br>**B**: Playwright Chromium 固定<br>**C**: 設定切替可能（CI・基本検証は WebKit、Windows WebView2 互換確認で Chromium 併用） | **C** | 既存 E2E (`tests/e2e/`) と CI 資産を活かしつつ、Windows 利用者向けの WebView2 (Chromium) 系挙動差異も検証できる。 |
| **4** | **連携表面の優先順位** | **A**: コア CLI 先行 → 薄い MCP (stdio) 追加（HTTP は保留）<br>**B**: 最初から常駐 HTTP API を構築<br>**C**: MCP のみ実装 | **A** | CLI があれば CI・単体テスト・シェル系エージェントから即座に検証でき、その上に MCP (stdio) を被せるだけで Hermes 連携とセキュリティ（ポート非開放）を両立できる。 |
| **5** | **検証済みノートブックの受け渡し方法** | **A**: 指定出力先（artifacts）への返却のみを既定とし、JupyterSandbox の `notebooks/` への書き込みは明示オプション（`--publish-to`）限定<br>**B**: 実行成功したら自動的に利用者の `notebooks/` へ保存する | **A** | 暗黙のファイル書き込みによる利用者フォルダ汚染を防ぎつつ、Discord 添付型とローカル直接引き渡し型の両方に対応できる。 |
| **6** | **将来の 2 バリアント化（STRICT / CONFIGURABLE）との関係** | **A**: エージェントレーンは常に STRICT 固定（外部データ取得はエージェント側で実施し、静的ファイルとして渡す）<br>**B**: CONFIGURABLE バリアントで外部通信ありのノートブック自動実行も許可する | **A** | LLM 生成コードの自動実行は人間実行以上にプロンプトインジェクションによる情報漏洩リスクが高いため、サンドボックス内部の通信遮断は常に維持すべきである。 |
| **7** | **既存資産（BlackClaw / HermesBot / i-cag）との具体的な接続仕様** | **A**: MCP (stdio) ツールとして登録<br>**B**: CLI スキルとして登録<br>**C**: 既存資産側の独自プロトコルに合わせてアダプタを別途書く | **A（次点 B）** | 既存資産側の MCP 対応状況に依存するため、実環境の確認結果に応じて A または B を選択する（コア CLI 設計にしておけばどちらにも即対応可能）。 |
| **8** | **MCP ツール粒度（バッチ Run 型 vs セル粒度セッション型）** | **A**: Phase 1/2 はバッチ型（`sandbox_run_notebook`）に集中し、セル粒度ツール（`cell_id` 指定 CRUD＋単体実行、第 9 章参照）は Phase 2 後半〜Phase 3 の任意拡張とする<br>**B**: 最初から隔離セッション常駐＋セル粒度ツール群を主軸にする | **A** | バッチ型は「1 Run = 1 完全隔離・終了時即破棄」と整合し実装・障害回復が単純。セル粒度の段階編集は長いノートブックでの反復コストを下げる価値があるが、セッション寿命管理とクライアント対応（静的 vs 動的登録）の複雑さが増すため段階導入が妥当。 |

---

## 8. 棄てた候補と理由

設計検討の結果、以下は採用しない（棄却する）方針とした。

1. **ホスト OS のネイティブ Python（`nbconvert --execute` / `papermill`）による実行**
   * **棄却理由**: 最大の価値である WASM サンドボックス隔離を根底から破るため。また、C 拡張依存やオンラインパッケージに依存するコードが通ってしまい、利用者のオフライン `JupyterSandbox`（Pyodide `314.0.5`）で動く保証にならない。
2. **Jupyter カーネルプロトコル（WebSocket `/api/kernels/<id>/channels`）の実装・直接接続**
   * **棄却理由**: 現行 `src-tauri/src/server.rs`（`tiny_http`）にカーネル層・WebSocket 層が存在せず、ブラウザ内 Pyodide への WS ブリッジ実装コストが過大。エージェントのバッチ検証用途に対してもステートフルかつ低水準すぎ、出力上限制御やセッション後始末の複雑さだけが増す。
3. **Gate A ハーネス（`tests/e2e/e2e_webkit.py` の DOM クリック・キーボード操作）のそのままの本番流用**
   * **棄却理由**: UI 構造やフォーカスに依存して壊れやすく、「UI 非依存の実行 API」を満たさない。また JupyterLab の出力レンダリング経路を通るため `stdout` 洪水停滞を踏み、リッチ出力やトレースバックの機械可読抽出にも適さない。
4. **起動中の Tauri デスクトップアプリ（窓あり WebView）への相乗り実行**
   * **棄却理由**: 利用者の作業中ノートブックやカーネル状態と競合し、`tauri-plugin-single-instance`・GUI セッション有無に引きずられる。セッション分離と再現性を維持できない。
5. **利用者の本番 `notebooks/` ディレクトリ上での直接実行（隔離なし）**
   * **棄却理由**: `packages/preload-extension/src/index.ts` が親ディレクトリ配下の非 `.ipynb` ファイルを一括 pull/push する仕様上、同時実行時のファイル混線・利用者データの上書き・失敗時の残骸残留を避けられない。
6. **Rust サーバ (`src-tauri/`) 本体へのヘッドレスブラウザ管理・ジョブキューの直接組み込み**
   * **棄却理由**: デスクトップ配布バイナリ（Windows / Linux）に Playwright やブラウザライフサイクル管理の責務が混入し、攻撃面積・依存関係・保守コストが不要に膨らむ。既存の `EJS_SERVER_ONLY=1` を疎結合な部品として外から束ねる方が、配布物の軽量さと STRICT 保証を両立できる。

---

## 9. 参考事例: Google Colab MCP Server との比較と取り込み方針

外部先行事例として、Google 公式のオープンソース MCP サーバである **Colab MCP Server** の設計を分析し、本製品（`JupyterSandbox`）の前提との差異を明確にした上で「借りる価値のある部分」と「借りられない部分」を整理する。

### 9.1 事例概要（公開情報に基づく事実）

出典: Google Developers Blog の発表記事、公式リポジトリ `github.com/googlecolab/colab-mcp`（Apache-2.0）、および複数の二次情報源によるツール仕様・運用分析。

* **起動・通信形態**: ローカル環境で `uvx git+https://github.com/googlecolab/colab-mcp` により **stdio トランスポートの MCP サーバ**（設定名 `colab-proxy-mcp`）を起動する。
* **アーキテクチャ（Session Proxy 方式）**: ローカルの MCP サーバが、利用者のブラウザで開かれている Google Colab セッションへ WebSocket プロキシ経由で橋渡しする。ノートブック操作ツールの実体は Colab フロントエンド側が提供する。
* **動的ツール登録**: ノートブック操作ツールはブラウザ接続確立後に MCP の `notifications/tools/list_changed` で動的に解放される。そのため MCP クライアント側に `list_changed` 対応とローカル実行が前提となる（対応例: Gemini CLI、Claude Code、Windsurf）。
* **ツール設計（セル粒度・`cellId` 指定）**:
  * `open_colab_browser_connection`: ブラウザセッションへ接続し操作ツールを解放
  * `add_code_cell` / `add_text_cell`: コード／マークダウンセルの追加
  * `get_cells`: セル一覧（内容・出力を含む）の読み取り
  * `run_code_cell`: `cellId` 指定での単一セル実行（旧名 `execute_cell`）
  * `update_cell` / `delete_cell` / `move_cell`: セルの編集・削除・移動
  * （※二次情報源によれば、GPU 割り当てを行う `change_runtime` は上流で後に削除された）
* **成果物と協調モデル**: ブラウザ上のライブノートブックをエージェントが直接操作するため、利用者は作業を目視でき、いつでも手動で引き継げる。「クラウド上に残る再現可能なノートブックそのものが成果物」という位置づけである。
* **二次情報源で指摘されている弱点**:
  * ツールの出力スキーマが十分に文書化されておらず、結果形式が機械処理しにくい。
  * ブラウザ未接続時などのエラー回復ガイダンスが弱い。

### 9.2 本製品（JupyterSandbox）との前提差異

両者は「MCP 経由でエージェントがノートブックを操作・実行し、再現可能なノートブックを成果物とする」方向性で近いが、動作前提が根本的に異なる。

| 比較軸 | Google Colab MCP Server | JupyterSandbox エージェントレーン（本設計） |
|---|---|---|
| **実行基盤** | クラウド VM（オンラインの Google Colab ランタイム） | ローカル PC 上の **Pyodide (`314.0.5`) WASM**（ブラウザ／WebView 内） |
| **ネットワーク / 隔離** | オンライン必須・Google アカウント必須・`pip` による外部パッケージ取得を許容 | **完全オフライン・STRICT 隔離**（外部通信遮断、ホスト FS 非到達、同梱 wheel のみ） |
| **ブラウザ常駐要件** | 利用者がブラウザタブを開いて接続することが前提（Session Proxy） | **窓なし（ヘッドレス）自動起動・自動破棄が必須要件**。デスクトップアプリの起動常駐を前提にできない |
| **人間との協調・引き継ぎ** | 同一ライブセッション上で目視・リアルタイム手動引き継ぎ | 隔離レーンで検証完了した **実行済み `.ipynb` + 生成ファイル** をローカル／Discord 経由で引き渡し、人間は窓ありアプリで開いて引き継ぐ |
| **出力契約と巨大出力対策** | 出力スキーマの文書化が弱く、未接続時の回復ガイダンスも限定的と指摘あり | **`RunResult` JSON スキーマを明示仕様化**し、カーネル側 `stdout` 上限（Phase B）を含む 3 層切り詰めと `policy_audit` を必須組み込み |
| **セッション分離** | 1 ライブブラウザタブへ接続 | **1 Run = 1 一時 `EJS_DATA_DIR` + 1 隔離 Rust サーバ + 1 ヘッドレスブラウザ** で並列実行も完全分離 |

### 9.3 借りる価値のある部分と本設計への取り込み方

1. **「操作されるノートブックそのものが成果物」というモデル**
   * 単なるコード片やテキスト回答ではなく、利用者がそのまま開いて再現・手動編集へ引き継げる `.ipynb` を第一級成果物とする思想は、本製品のゴール（「実行確認済みノートブックを利用者に渡す」）と完全に合致する。本設計ではこれを「実行済み `.ipynb`（出力・グラフ埋め込み済み）＋生成ファイル＋構造化検証レポート」のセットとして具体化している（第 3 章）。
2. **ローカル stdio で動く薄い MCP ブリッジ構成**
   * `uvx` 等でローカルに stdio の MCP サーバを軽く立てる構成は、ポート開放・認証トークン・CORS/CSRF の問題を根本回避できる点で合理的である。本設計の第 5.1 章で採用した「コア CLI + 薄い MCP (stdio) ラッパー」の裏付けとなる。
3. **セル粒度のツール面（安定した `cell_id` と CRUD＋単体実行）**
   * Phase 1/2 の基本であるバッチ実行（`sandbox_run_notebook`）は完全隔離と相性が良い一方、セル数の多いノートブックで末尾の 1 セルだけ修正・再実行したい場合に毎回プリロードからやり直すオーバーヘッドが生じる。
   * 将来拡張（Phase 2 後半〜Phase 3 オプション、第 7 章 分岐 8）として、**隔離ヘッドレスセッションを明示的に開閉する方式**（`sandbox_open_session` / `sandbox_close_session`）の上に、Colab MCP に倣った安定した `cell_id`（nbformat 4.5 標準 `cell.id`）ベースのセル粒度ツール（`get_cells`, `add_code_cell`, `add_markdown_cell`, `update_cell`, `delete_cell`, `move_cell`, `run_code_cell`）を併設する価値がある。
   * ただし、このセッション型でも実行実体は必ず隔離ヘッドレス環境とし、タイムアウト TTL による自動破棄と同時セッション数上限を強制する。
4. **セッションライフサイクルに応じたツール解放の考え方（注意点つき）**
   * Colab MCP の `notifications/tools/list_changed` による動的登録は「セッション未確立時に無効なセル操作ツールをエージェントへ見せない」設計意図として参考になる。
   * **取り込み時の制約（要注意）**: 動的登録は MCP クライアント側の `list_changed` 対応を要求するため、未対応クライアント（BlackClaw / HermesBot の MCP 実装状況は未確認）ではツールが使えなくなるリスクがある。したがって本製品では、**(a) 既定のバッチツール（`sandbox_run_notebook` 等）は常に静的公開** とし、**(b) 将来セル粒度セッションツールを追加する場合も静的公開＋「未接続時は `sandbox_open_session` を呼ぶこと」を明示する機械可読エラー回復ガイダンスを基本** とし、`list_changed` はクライアント対応が確認できた場合の最適化オプションに留める。

### 9.4 借りられない部分（意図的に採用しない設計）

1. **利用者のブラウザタブへの常駐 WebSocket プロキシ（Session Proxy 方式）**
   * **理由**: 本製品は Discord 経由等の自律バッチ検証（窓なしヘッドレス実行）を要件としており、人間がデスクトップアプリを開いて待機することを前提にできない。また窓あり Tauri WebView への相乗りは `tauri-plugin-single-instance` の競合・人間の編集中ノートブックとの衝突・セッション隔離崩壊を招く（第 2.4 章・第 8 章）。
2. **クラウド実行・オンライン必須・外部 `pip` インストール許容**
   * **理由**: 完全ローカル・完全オフライン・STRICT ネットワーク遮断（`docs/architecture/security-network-policy.md`）は本製品の看板であり、いかなる形でも緩められない。パッケージは同梱オフライン wheel（`wheels/`・`jupyterlite/pypi/`）の範囲内に厳格限定し、不足パッケージはオンライン取得せず `sandbox_list_capabilities` で事前にエージェントへ通知する。
3. **文書化・上限の弱い出力形式と曖昧なエラー回復**
   * **理由**: Colab MCP の弱点として指摘されている出力スキーマ未整備をそのまま真似ると、本製品では `docs/archive/tauri-migration/RESULTS.md` で実証された **`stdout` 洪水（~290 KB〜2.9 MB）による実行パイプライン停滞** および LLM コンテキスト溢れに直結する。本設計では第 3 章の通り、バージョン付き `RunResult` JSON スキーマ、カーネル側 `stdout`/`stderr` 上限（Phase B）を含む 3 層キャップ、切り詰めフラグ・理由・参照ファイルパス、およびエラー時の明確な構造化コード（`status` + `error.traceback_clean`）を必須仕様とする。
4. **GPU 等の外部ランタイム切替（`change_runtime` 相当）**
   * **理由**: 単一のオフライン Pyodide WASM ランタイム上で動作するため対象外である（設定可能なのは `config.json` による同梱プリロードパッケージの選択と上限パラメータのみ）。
