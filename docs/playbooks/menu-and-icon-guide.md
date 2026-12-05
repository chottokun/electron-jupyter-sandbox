---
type: Playbook
title: Tauri メニュー・アイコンカスタマイズガイド
description: JupyterSandbox におけるアプリケーションメニュー、コンテキストメニュー、およびパッケージング用各種OSアイコン設定のベストプラクティス。
tags:
  - menu
  - icon
  - tauri
  - playbook
  - customization
status: stable
generated:
  by: agent:jules
  at: '2026-08-30T03:00:00Z'
---

# Tauri メニュー・アイコンカスタマイズガイド

本ガイドでは、本プロジェクト（`JupyterSandbox`）における **メニュー（アプリケーション・コンテキストメニュー）** および **アイコン（起動用・ウィンドウ・タスクバー/Dock）** の設計原則とカスタマイズのベストプラクティスを解説します。

---

## 1. メニュー設計のベストプラクティス

JupyterLite を Tauri 2（WebView2 / WKWebView / WebKitGTK）でラップする構成において、デスクトップネイティブの操作性と JupyterLab UI の両立が重要です。

### 1.1 OS別アプリケーションメニューの定義 (`src-tauri/src/menu.rs`)
- **macOS要件**: macOSではアプリケーションメニューに標準の `PredefinedMenuItem`（`copy`, `paste`, `select_all` など）を記述しないと、`Cmd+C` や `Cmd+V` などのキーボードショートカットが動作しません。
- **マルチプラットフォーム分岐**: `#[cfg(target_os = "macos")]` で分岐し、macOS専用のアプリ名サブメニュー（About, Hide, Quit）を追加します。
- **ファイルメニューと役割分担**:
  - **JupyterLab内**: 通常のノートブック保存（`Ctrl+S`）は `HostDrive` 経由で `src-tauri/src/contents.rs` に送信され、ホストの `notebooks/` へ直接保存されます。
  - **Tauriメニュー**: OS ファイルシステムとのデータ連携を担当（「ノートブックをインポート...」「ノートブックをエクスポート...」「終了 (CmdOrCtrl+Q)」）。
- **設定・運用メニュー**:
  - データ保存先変更、フォルダ表示、プリロードライブラリ選択・プリセット適用（`config.json` へ保存し次回リロード時に即時反映）、ログファイル閲覧 (`logs/app.log`) への直通ショートカットを提供。

### 1.2 コンテキストメニューと未保存ガード
- WebView2 等のネイティブコンテキストメニューに加え、JupyterLab 自体が独自コンテキストメニューを描画するため、セル操作や出力のスクロール有効化などは JupyterLab UI 上の右クリックメニューから利用できます。
- アプリケーション終了やリロード時は `WebviewWindowBuilder` と JupyterLab 標準の `beforeunload` / `HostDrive` 自動保存によりデータ損失を防ぎます。

---

## 2. アイコン設計のベストプラクティス

アイコン設定は、「**開発・実行時（ウィンドウ/タスクバー）**」と「**ビルド・パッケージング時（.exe / .app / AppImage）**」の2段階で管理します。

### 2.1 ディレクトリ構造 (`src-tauri/icons/`)
Tauri 2 の標準構成に従い、`src-tauri/icons/` ディレクトリに各OS向けアイコンアセットを配置します（生成元となる高解像度ロゴ素材を `build/icon.png` 等に保持し、`tauri icon` 等で各サイズへ展開します）。

```text
src-tauri/icons/
├── 32x32.png         # 小サイズ PNG
├── 128x128.png       # Linux / 標準 PNG
├── 128x128@2x.png    # 高DPI PNG
├── icon.png          # ベース PNG (512x512)
├── icon.ico          # Windows (.exe インストーラー / 実行ファイル用マルチサイズ ICO)
├── icon.icns         # macOS (.app / .dmg 用 ICNS)
└── Square*Logo.png   # Windows MSIX / Store 用アセット
```

### 2.2 OS別推奨フォーマット一覧

| プラットフォーム | ファイル形式 | 解像度 | 用途 |
| :--- | :--- | :--- | :--- |
| **Windows** | `.ico` | 16x16, 32x32, 48x48, 256x256 内包マルチサイズ | `.exe` アイコン、NSISインストーラー/アンインストーラー |
| **macOS** | `.icns` | 16x16 〜 1024x1024 (@2x) | Dock、Finder、DMGインストーラー |
| **Linux** | `.png` | 32x32, 128x128, 128x128@2x, 512x512 | deb / AppImage、デスクトップエントリー |

### 2.3 `src-tauri/tauri.conf.json` での設定
```json
{
  "productName": "JupyterSandbox",
  "version": "2.1.0",
  "identifier": "io.github.chottokun.jupyter-sandbox",
  "bundle": {
    "active": true,
    "icon": [
      "icons/32x32.png",
      "icons/128x128.png",
      "icons/128x128@2x.png",
      "icons/icon.icns",
      "icons/icon.ico",
      "icons/icon.png"
    ]
  }
}
```

### 2.4 実行時 Window アイコン (`src-tauri/src/main.rs`)
Tauri ビルド時は `tauri::generate_context!()` が `src-tauri/tauri.conf.json` の `bundle.icon` を埋め込むため、`WebviewWindowBuilder::new(...)` で生成されるメインウィンドウにも自動的にアプリアイコンが適用されます。

---

## 3. まとめ
1. **メニュー**: `src-tauri/src/menu.rs` に集約し、macOSショートカット互換性と Tauri ブリッジ（`bridge.rs`）連携を考慮したメニュー構造を維持する。
2. **アイコン**: `src-tauri/icons/` フォルダ以下に各OSに最適なアセットを配置し、`src-tauri/tauri.conf.json` の `bundle.icon` で紐付ける。
