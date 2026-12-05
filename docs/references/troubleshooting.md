---
type: Troubleshooting Knowledge
title: トラブルシューティング & 既知の課題ナレッジベース
description: JupyterSandbox (Tauri 2 + WebView2 + JupyterLite) 環境における既知の課題、ログ解析手法、データ保存先仕様、および復旧手順の集約。
tags:
  - troubleshooting
  - knowledge
  - errors
  - debugging
status: stable
generated:
  by: agent:antigravity
  at: '2026-08-30T02:30:00Z'
---

# トラブルシューティング & ナレッジベース

本ドキュメントでは、JupyterSandbox（Tauri 2 + WebView2 + JupyterLite / Pyodide Wasm）環境において遭遇する特有の課題、ログの確認方法、および復旧手順をまとめています。

---

## 1. ログファイルによるデバッグ (`logs/app.log`)

アプリケーションの動作ログ（起動時のパス解決、旧データ移行結果、内部 HTTP サーバー、エラー情報）は、データ保存先ディレクトリ配下の **`logs/app.log`** に自動保存されます（上限サイズ到達時に `app.log.1`〜`app.log.3` へローテーションされます）。

* **メニューから開く**: アプリケーションメニューの「**ヘルプ**」（または設定系メニュー）→「**ログファイルを開く (app.log)**」から OS 既定のテキストエディタで直接開けます。
* **データ保存先フォルダを開く**: メニューから「**データフォルダを開く**」を選択し、`logs/app.log` を確認してください。

---

## 2. データ保存先の優先順位と旧版からの自動移行

ノートブック（`notebooks/`）や設定（`config.json`）、ログ（`logs/app.log`）が保存されるデータディレクトリは、以下の優先順位で決定されます：

1. **環境変数 `EJS_DATA_DIR`**（設定されている場合は最優先）
2. **ユーザー設定ファイル**（Windows: `%APPDATA%\JupyterSandbox\settings.json` の `dataDir`。メニューの「データ保存先を変更...」で設定）
3. **ポータブル版マーカー**（実行ファイルと同階層に `portable.marker` が存在する場合、同階層の `data/`）
4. **旧版カスタム設定**（旧 Electron 版 `electron-jupyter-sandbox` の `config.json` にカスタム `dataDir` が記録されている場合はそのパスを引き継ぎ）
5. **既定のドキュメントフォルダ**（Windows: `ドキュメント\JupyterSandbox`）

### 旧版（Electron 版）からの自動移行
* 上記 5 の既定フォルダ（`ドキュメント\JupyterSandbox`）が選択され、かつそのフォルダが新規状態（`notebooks/` 内にファイルが無く、`config.json` も存在しない）のときのみ、旧版のデータディレクトリから `notebooks/` および `config.json` が自動的にコピーされます（既存ファイルは上書きされません）。
* 移行の成否やコピー件数は `logs/app.log` に記録されます。環境変数 `EJS_DATA_DIR` が設定されている場合はそちらが優先されるため、メニューから保存先を変更しても `EJS_DATA_DIR` を削除するまで環境変数が優先されます。

---

## 3. 既知の課題と解決策一覧

### ① Windows で起動時に WebView2 エラーが出る／画面が表示されない
* **事象**: Windows 10 などの環境でアプリを起動した際、WebView2 Runtime が見つからない旨のエラーダイアログが表示される、またはウィンドウが描画されない。
* **原因**: Tauri 2 は OS の **Microsoft Edge WebView2 Runtime** を利用して JupyterLab UI を描画するため、未導入または破損している環境では起動できません。
* **解決策**: Microsoft 公式ページから「**WebView2 ランタイム（Evergreen ブートストラップ / スタンドアロン インストーラー）**」をダウンロードしてインストールしたうえで、再度 JupyterSandbox を起動してください。

### ② 長大な出力（大量の `print` や大きな表・画像）で UI が重くなる／固まったように見える
* **事象**: ループ内で大量のテキストを出力したり、巨大な DataFrame や高解像度グラフを連続描画した結果、画面のスクロールや操作が極端に重くなる。
* **解決策**:
  1. **出力のスクロールを有効化**: 対象セルの出力エリアを右クリックし、「**出力のスクロールを有効化 (Enable Scrolling for Outputs)**」を選択すると、長い出力が折りたたみスクロール枠に収まり描画負荷を抑えられます。
  2. **出力のクリア**: メニューバーの **`Edit` → `Clear Outputs of All Cells`**（すべてのセルの出力を消去）で肥大化した出力を破棄します。
  3. **表示の再読み込みによる復旧**: UI が応答しづらくなった場合は、アプリケーションメニューの「**表示** → **再読み込み**」を実行して画面をリフレッシュしてください。ノートブック本体は `HostDrive` 経由でホストの `notebooks/` に逐次保存されているため、再読み込み後も作業内容を安全に復帰できます。

### ③ カスタムプロトコル（`jupyter://`）ではなくローカル HTTP 配信を使う理由
* **背景**: Pyodide の `micropip` / `piplite` は `http://` または `https://` スキームのみをリモートフェッチ先として受け付け、JupyterLab の URL 推論も `http:` を前提としています。
* **構成**: 本アプリでは Rust (`tiny_http`) 製の内部ローカル HTTP サーバー（`src-tauri/src/server.rs`、`http://127.0.0.1:<port>`）が `COOP` / `COEP` / `CSP` ヘッダーを付与してアセットを配信しています。

### ④ `ImportError: cannot import name 'CompatibilityLayer' from 'micropip.package_index'`
* **事象**: Pyodide ランタイムロード中に `piplite` のインポートで失敗する。
* **原因**: `jupyterlite-pyodide-kernel` が内包する `piplite` と、Pyodide の `micropip` 内部 API のバージョン不整合。
* **解決策**: `jupyter_lite_config.json` の `PyodideAddon.pyodide_url` に想定バージョン（`314.0.5`）を指定して `npm run build:jupyter` で再ビルドする。

### ⑤ `ValueError: Can't find a pure Python 3 wheel for: 'comm'`
* **事象**: Pyodide 初期化時に `comm` パッケージの探索で PyPI（外部通信）にアクセスしようとして失敗する。
* **原因**: `comm` パッケージが Pyodide 標準バイナリに含まれておらず、オンデマンドで外部インデックスを参照しようとするため。
* **解決策**: `wheels/comm-*-py3-none-any.whl` を同梱し、`jupyter_lite_config.json` の `PipliteAddon.piplite_urls: ["wheels"]` でローカルインデックス化する（検証は `npm run wheels:verify` で実施）。
