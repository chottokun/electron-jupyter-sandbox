[English](version-matrix.en.md) | [日本語](version-matrix.md)

---
type: Reference Matrix
title: バージョン整合性マトリクス
description: 本システムで動作検証済みの各コンポーネント（Rust, Tauri 2, Node, JupyterLite, Pyodide）のバージョン一覧と選定ルール。
tags:
  - version
  - matrix
  - compatibility
  - dependencies
status: stable
generated:
  by: agent:antigravity
  at: '2026-12-05T07:00:00Z'
---

# バージョン整合性マトリクス

本ドキュメントは、本システム（JupyterSandbox / Tauri 2 版）で動作検証済みのツール・ライブラリのバージョン一覧および、バージョン選定時の重要な整合性ルールをまとめたものです。

## 1. 動作確認済みバージョン一覧

| レイヤー / コンポーネント | パッケージ名 | 推奨・検証済みバージョン | 備考 |
|---|---|---|---|
| **デスクトップシェル / IPC** | Tauri (`tauri`, `tauri-build`) | `2` 系 | Rust 製ネイティブシェル＋OS WebView (WebView2 / WebKitGTK) |
| **Tauri CLI** | `@tauri-apps/cli` | `^2` | `devDependencies` で固定（NSIS / `.deb` / `AppImage` / `.dmg` 生成） |
| **Rust ツールチェーン** | `rustc` / `cargo` | `stable` | `src-tauri/` ビルド（edition 2021） |
| **組み込み HTTP サーバー** | `tiny_http` | `0.12` | `127.0.0.1` 静的配信・CSP 付与・Contents API |
| **ランタイム管理 (Node)** | Volta | `2.0.2` | `package.json` でバージョン固定 |
| **Node.js** | Node | `22.14.0` (LTS) | JupyterLab 拡張ビルド (`build:ext`) および `@tauri-apps/cli` 実行 |
| **パッケージマネージャー** | npm | `10.9.2` | workspaces 機能で `packages/*` を管理 |
| **Python 管理** | uv | `>=0.4.0` | `.venv` / `pyproject.toml` / `uv.lock` 管理 |
| **JupyterLite コア** | `jupyterlite-core` | `0.8.4` | JupyterLab `4.6.4` / Notebook `7.6.2` |
| **Pyodide カーネル** | `jupyterlite-pyodide-kernel` | `0.8.5` | `piplite 0.8.5` 内包 |
| **Wasm ランタイム** | Pyodide | `314.0.5` | Python 3.14 Wasm (互換性最重要) |
| **必須 Python パッケージ** | `comm` | `0.2.3` (pure-python whl) | カーネル初期化に必須 (`wheels/`) |
| **E2E 自動検証基盤** | `playwright` | `1.58.0+` | WebKit による実 Tauri サーバー対向 E2E 検証 (`tests/e2e/*.py`) |
| **JupyterLab 拡張** | `@jupyterlab/application` 等 | `^4.0.0` | `packages/ai-copy-extension`, `preload-extension`, `host-drive-extension` |

## 2. バージョン整合性における重要ルール

### ① `jupyterlite-pyodide-kernel` と `Pyodide` のバージョン一致
`jupyterlite-pyodide-kernel 0.8.5` を使用する場合、Pyodide は **`314.0.5`** を指定する必要があります。旧系の `0.26.x` / `0.27.x` などを指定すると `ImportError: cannot import name 'CompatibilityLayer'` が発生します。

### ② `comm` パッケージの事前ローカル同梱
完全オフライン環境（外部通信遮断状態）では PyPI からダウンロードできないため、`wheels/comm-*-py3-none-any.whl` を事前に `wheels/` に配置し、`jupyter_lite_config.json` の `PipliteAddon.piplite_urls: ["wheels"]` にて同梱しておく必要があります。

### ③ `overrides.json` と JupyterLab スキーマの整合性
リポジトリルートの `overrides.json` に記述したキーは、`jupyterlite/build/schemas/` の実 JSON Schema に存在する項目のみ指定する必要があります（未定義キーは実行時 `TypeError` となるため、`uv run jupyter lite check --config jupyter_lite_config.json` での検証を推奨）。
