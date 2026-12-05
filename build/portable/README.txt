JupyterSandbox ポータブル版 (Windows)
=====================================

インストール不要のポータブル版パッケージです。

使い方
------
1. zip を任意のフォルダに展開する
2. JupyterSandbox.exe をダブルクリックで起動する
   - exe と同じフォルダにある jupyterlite フォルダは消したり
     移動したりしないでください（アプリ本体の一部です）
   - exe と同じフォルダにある portable.marker をそのまま残しておくと、
     ポータブルモードとして動作します

動作環境
--------
- Windows 10 / 11 (64bit)
- Microsoft Edge WebView2 ランタイムが必要です。
  Windows 11 には標準で入っています。起動できない場合は
  Microsoft のサイトから WebView2 ランタイムを入れてください。

データの保存場所
----------------
ポータブル版は exe と同じフォルダに portable.marker があるため、
標準で「ポータブルモード」として動作し、同じフォルダ内の .\data に保存されます:
  .\data
  - data\notebooks\ にノートブックが入ります
  - data\logs\app.log にログが出力されます（5MB ごとにローテーションし、app.log.1〜.3 の最大 3 世代を保持します。不具合報告時はこちらをご確認ください）
  - data\config.json にプリロードパッケージ設定が保存されます

portable.marker と data フォルダの両方を削除すると、通常版と同じ標準の保存先:
  ドキュメント\JupyterSandbox
が使われます（初回起動時、旧保存先にノートブックや config.json がある場合は
上書きせず自動コピーで移行します）。

旧ポータブル版からのデータ引き継ぎ:
  旧版の展開フォルダにある .\data\ フォルダを、新しい展開フォルダへ
  そのままコピーしてから起動してください。

保存先の変更方法と優先順位（上が優先）:
  1. 環境変数 EJS_DATA_DIR
  2. %APPDATA%\JupyterSandbox\settings.json の "dataDir"
     （メニュー「設定 → データ保存先フォルダを変更...」からも設定できます）
  3. ポータブルモード（exe と同じフォルダの portable.marker または data\）
  4. ドキュメント\JupyterSandbox（標準の保存先）

ネットワーク遮断の確認方法（任意）
----------------------------------
このアプリは完全オフライン設計で、外部への通信は遮断されています。
実機で確認する場合は次の2点を試してください:

1. ノートブックで次のセルを実行する:
     from pyodide.http import pyfetch
     await pyfetch("https://example.com")
   → 例外（ネットワークエラー）になり、HTTP ステータスが返って
     こなければ遮断OKです。セルが実行中のまま戻らない場合も、
     外部からデータが届いていないことには変わりありません
     （停止ボタンで止めてください）。

2. JupyterLab 内の外部サイトへのリンク（Markdown セルや
   welcome.ipynb 内のリンクなど）をクリックする:
   → 何も開かず、画面が外部へ遷移しなければOKです
     （アプリ側で外部への遷移を禁止しています）。

WebGPU 利用可否の確認方法（任意）
---------------------------------
Windows / WebView2 環境で WebGPU が利用できるかを確認する場合は、
ノートブックで次のセルを実行してください:

  from js import navigator
  gpu = getattr(navigator, "gpu", None)
  print("WebGPU object:", gpu is not None)
  if gpu is not None:
      adapter = await gpu.requestAdapter()
      print("adapter available:", adapter is not None)

→ WebGPU object が False、または adapter available が False の場合、
  その環境では WebGPU は利用できません（これは Windows / WebView2 の
  環境確認用であり、アプリ動作の合否判定ではありません）。

アンインストール
----------------
展開したフォルダを削除するだけです（ポータブルモードの data\ フォルダも
一緒に削除されます）。カスタムの保存先を指定していた場合はそちらも
必要に応じて削除してください。

注意
----
- 初回起動時に welcome.ipynb が自動で作られます
- ネットワークは遮断されています（完全オフライン動作）
