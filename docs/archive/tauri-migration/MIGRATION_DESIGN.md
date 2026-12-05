# Electron → Tauri 2 本番移行設計書（main 統合用）

本書は、`spike/tauri-shell` ブランチで完了・Windows 実機検証 PASS 済みの Tauri 2 シェル試作を `main` ブランチへ統合し、`electron-jupyter-sandbox` の正式なデスクトップ殻を Electron から Tauri 2 へ切り替えるための移行 PR 設計文書です。

- 参照元（設計の根拠とした現行資産）:
  - Tauri スパイク設計・検証記録: `tauri-spike/DESIGN.md`, `PHASE2_DESIGN.md`, `PHASE5_DESIGN.md`, `PHASE6_DESIGN.md`, `RESULTS.md`
  - Tauri 設定・実装: `tauri-spike/src-tauri/tauri.conf.json`, `tauri-spike/src-tauri/Cargo.toml`, `tauri-spike/src-tauri/src/{main,config,server,contents,bridge,menu,log}.rs`, `shim.js`
  - Electron 現行資産: `src/*.js`, `src/policy.json`, `package.json`, `jupyter_lite_config.json`, `pyproject.toml`
  - CI / リリース管理: `.github/workflows/{ci,release,tauri-windows}.yml`, `release-please-config.json`, `.release-please-manifest.json`

---

## 1. リポジトリ構成

### 1.1 `src-tauri/` の最終配置と `tauri-spike/` 配下の行き先

#### 決定
`tauri-spike/src-tauri/` を **リポジトリルート直下の `src-tauri/`** へ移設し、移行 PR 完了時点で `tauri-spike/` ディレクトリ自体は廃止（削除）する。`tauri-spike/` 配下の全資産は以下のとおり再配置または削除する。

| 現在のパス (`spike/tauri-shell`) | 移行後のパス (`main`) | 扱い・変更内容 |
| :--- | :--- | :--- |
| `tauri-spike/src-tauri/` | `src-tauri/` | 本番 Tauri シェルとして昇格。`tauri.conf.json` の `bundle.resources` を `"../../jupyterlite": "jupyterlite"` → `"../jupyterlite": "jupyterlite"` へ更新、`build.frontendDist` を `"./dist"` へ更新。`src-tauri/Cargo.lock` はバイナリクレートのため Git 追跡を維持。 |
| `tauri-spike/dist/index.html` | `src-tauri/dist/index.html` | Tauri ビルド要件用の最小プレースホルダー HTML。ルート直下の `dist/` は `.gitignore` 対象（リリース成果物置き場）のため、`src-tauri/dist/` に収めて衝突を回避する。 |
| `tauri-spike/portable/portable.marker`<br>`tauri-spike/portable/README.txt` | `build/portable/portable.marker`<br>`build/portable/README.txt` | 既存の `build/icon.*` や `build/win-extras/` と配布素材を一元化。`README.txt` は本番名・最新仕様へ更新する。`build/win-extras/01_同梱ライブラリと使い方.txt` はポータブル同梱資料として継続活用し、Electron 専用起動 `.bat`（`00_JupyterSandbox起動.bat` 等）は削除する。 |
| `tauri-spike/scripts/e2e_webkit.py`<br>`tauri-spike/scripts/check_font_auto.py`<br>`tauri-spike/scripts/check_network_block.py` | `tests/e2e/e2e_webkit.py`<br>`tests/e2e/check_font_auto.py`<br>`tests/e2e/check_network_block.py` | 本番回帰テスト（CI 実行対象）へ昇格。参照バイナリパスを `src-tauri/target/...` へ更新する。 |
| `tauri-spike/scripts/smoke_tauri.sh` | `scripts/smoke_tauri.sh` | Linux Xvfb スモーク確認用スクリプトとして保持（バイナリパスを更新）。 |
| `tauri-spike/scripts/check_coep.py`<br>`tauri-spike/scripts/webkit2_direct_test.py`<br>`tauri-spike/scripts/ocr_find.py`<br>`tauri-spike/scripts/x_root_shot.py` | **削除** | Phase 1〜2 の WebKitGTK / Xvfb 単発調査スクリプトであり役割終了済み。Git 履歴（および `spike/tauri-shell`）で参照可能。 |
| `tauri-spike/DESIGN.md`<br>`tauri-spike/PHASE2_DESIGN.md`<br>`tauri-spike/PHASE5_DESIGN.md`<br>`tauri-spike/PHASE6_DESIGN.md`<br>`tauri-spike/RESULTS.md`<br>`tauri-spike/MIGRATION_DESIGN.md` | `docs/archive/tauri-migration/` 配下へ移設 | 移行の意思決定経緯・検証エビデンス（ADR 相当）として保全し、通常ディレクトリから分離する。 |

また、`.gitignore` に以下を追記する：
- `src-tauri/target/`（Rust ビルド生成物）
- `src-tauri/gen/`（Tauri 自動生成スキーマ等。ただし `capabilities` は追跡維持）
- `portable-stage/`（ポータブル組立て用一時ディレクトリ）

#### 根拠
- Tauri CLI (`@tauri-apps/cli`) はデフォルトでカレントディレクトリ配下の `src-tauri/` を探索するため、ルート直下配置にすることで `working-directory: tauri-spike` のような特殊指定が全ワークフロー・開発コマンドから消え、標準ドキュメントどおりに扱える。
- `tauri-spike/dist/index.html` をルート `dist/` に置くと `.gitignore` の `dist/` 行と衝突し、リリース成果物ディレクトリ（`release.yml` が `dist/*.exe`, `dist/*.zip` をスキャン・ハッシュ計算する場所）と混在する事故を招くため、`src-tauri/dist/` への配置が安全。
- 調査用ワンオフスクリプトと本番回帰テストを分離することで、テスト資産の保守境界が明確になる。

---

### 1.2 ビルドフローと `package.json` scripts 再編

#### 決定
1. **アセットビルドと Tauri ビルドを 2 段階に分離維持する**:
   - `npm run build` は現行どおり `npm run build:ext && npm run build:jupyter`（3つの JupyterLab 拡張機能＋446 MB の JupyterLite 静的ツリー生成）とする。
   - `src-tauri/tauri.conf.json` の `build.beforeBuildCommand` / `build.beforeDevCommand` は **設定しない（空）**。
2. **`@tauri-apps/cli` を `devDependencies` に固定追加する**:
   - CI での `npx -y @tauri-apps/cli@2`（毎回ネットワーク取得）をやめ、`"devDependencies": { "@tauri-apps/cli": "^2.x" }` として `package-lock.json` で厳密固定する。
3. **`package.json` scripts 再編案**:

```jsonc
{
  "scripts": {
    // --- アセットビルド（変更なし） ---
    "build:ext": "npm run --workspace=@electron-jupyter-sandbox/ai-copy-extension build && npm run --workspace=@electron-jupyter-sandbox/preload-extension build && npm run --workspace=@electron-jupyter-sandbox/host-drive-extension build",
    "build:jupyter": "uv run jupyter lite build --config jupyter_lite_config.json",
    "build": "npm run build:ext && npm run build:jupyter",

    // --- 開発起動 ---
    "dev": "tauri dev",
    "dev:server": "node -e \"const {spawnSync}=require('child_process'); process.exit(spawnSync('cargo',['run','--manifest-path','src-tauri/Cargo.toml'],{stdio:'inherit',env:{...process.env,EJS_SERVER_ONLY:'1'}}).status ?? 1)\"",

    // --- パッケージング（前提: jupyterlite/ がビルド済み） ---
    "package:win": "tauri build --bundles nsis",
    "package:linux": "tauri build --bundles deb,appimage",
    "package:mac": "tauri build --bundles dmg",
    "package:win:full": "npm run build && npm run package:win",

    // --- テスト・検証 ---
    "test:rust": "cargo test --manifest-path src-tauri/Cargo.toml",
    "test:js": "node --test tests/prompt.test.js tests/jupyterlite-integrity.test.js",
    "test:wheels": "uv run pytest tests/test_wheels.py -v",
    "test": "npm run test:rust && npm run test:js",
    "test:all": "npm run test && npm run wheels:verify && npm run test:wheels",

    // --- Wheel 管理（変更なし） ---
    "wheels:add": "uv run python scripts/add_wheels.py",
    "wheels:preset:office": "uv run python scripts/add_wheels.py --preset office",
    "wheels:verify": "uv run python scripts/verify_wheels.py",
    "wheels:audit": "uv run python scripts/add_wheels.py --audit"
  }
}
```

#### 根拠
- `jupyter_lite_config.json` による `npm run build:jupyter` は Pyodide 展開と 446 MB の出力を伴い数分を要する。これを `beforeBuildCommand` / `beforeDevCommand` に紐付けると、Rust 側の 1 行修正ごとに数分待たされるため開発反復が破綻する。
- `dev:server` を `node -e` 経由の環境変数設定にしておけば、Linux / macOS / Windows PowerShell のいずれでもシェル構文差（`EJS_SERVER_ONLY=1` vs `$env:EJS_SERVER_ONLY=1`）なく同じコマンドで起動できる。
- `tauri build` 実行前に `jupyterlite/` が存在しない場合、Tauri の `bundle.resources` 解決と `config.rs` の起動時検証の双方で明確にエラーとなるため、誤って空パッケージを作るリスクもない。

---

### 1.3 開発時の起動方法

#### 決定
開発時の起動パスは以下の 2 系統を正式サポートする。

1. **通常デスクトップ開発 (`npm run dev` = `tauri dev`)**:
   - 初回または拡張機能・Wheel 変更時のみ `npm run build` を実行して `jupyterlite/` を生成。
   - 以降、`npm run dev` を実行すると `src-tauri/src/config.rs` の祖先ディレクトリ探索 (`find_jupyterlite_in_ancestors`) がリポジトリルートの `jupyterlite/` を自動検出し、デバッグビルド（Windows でもコンソール出力有効：`#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]`）で Tauri ウィンドウが起動する。
2. **ローカル HTTP サーバー単体起動 (`npm run dev:server` / `EJS_SERVER_ONLY=1`)**:
   - 現行 `main.rs` の `EJS_SERVER_ONLY=1` 分岐と `EJS_SERVER_URL=http://127.0.0.1:<port>` の標準出力プロトコルを本番仕様として維持する。
   - Playwright E2E（`tests/e2e/*.py`）、Contents API 回帰テスト、外部ブラウザ DevTools からのフロントエンド拡張デバッグはすべてこのモードを利用する。

#### 根拠
- GUI を伴わない `EJS_SERVER_ONLY=1` モードは、Linux CI（ディスプレイなし）上で Rust 実装の HTTP サーバー・CSP・Contents API・Pyodide 連携をそのまま E2E 検証できる最大の強みであり、スパイクでも検証基盤の中核として機能した。

---

## 2. 名前の扱い

### 2.1 暫定名 `ejs-tauri-spike` を残すか中立名へ寄せるか

#### 決定
**暫定名 `ejs-tauri-spike` / `com.ejs.tauri-spike` は `main` 統合時に完全に廃止し、既存の Electron 配布物ですでに使われている技術非依存の中立製品名 `JupyterSandbox` 系へ寄せる。**

具体的な識別子マッピングは以下のとおりとする。

| 項目 | 現行 Electron (`main`) | 現行 Spike (`spike/tauri-shell`) | 本番移行時の設定値（決定） |
| :--- | :--- | :--- | :--- |
| **`productName`** (`tauri.conf.json`) | `JupyterSandbox` | `ejs-tauri-spike` | **`JupyterSandbox`** |
| **Cargo package 名 / バイナリ名** (`Cargo.toml`) | `JupyterSandbox.exe` | `ejs-tauri-spike` | **`jupyter-sandbox`**（または Windows 出力と統一して `JupyterSandbox` を `[[bin]]` に指定。Linux/Rust 慣例との整合からパッケージ名は `jupyter-sandbox`、必要なら Windows 向け表示名・インストーラー名は `productName: "JupyterSandbox"`） |
| **App `identifier`** (`tauri.conf.json`) | `com.example.electron-jupyter-sandbox` | `com.ejs.tauri-spike` | **`io.github.chottokun.jupyter-sandbox`** |
| **Documents データフォルダ名** | （なし: `<appRoot>/data`） | `<Documents>/ejs-tauri-spike` | **`<Documents>/JupyterSandbox`** |
| **Bootstrap 設定ファイル** | （なし: `config.json` 兼用） | `<config_dir>/ejs-tauri-spike/settings.json` | **`<config_dir>/JupyterSandbox/settings.json`** |
| **ウィンドウタイトル / About 表示名** | `Electron Jupyter Sandbox` | `Electron Jupyter Sandbox` | **`JupyterSandbox`** |
| **`welcome.ipynb` 初期テンプレート** | 日本語版（`src/main.js`） | 英語スパイク版（`config.rs`） | **日本語本番版**（`src/main.js` ベースで保存先説明を現行仕様に更新） |
| **`shim.js` フラグ** | `isElectron: true` | `isElectron: false, isTauri: true, isTauriSpike: true` | **`isElectron: false, isTauri: true`**（`isTauriSpike` 削除） |

> **実装上の注意（定数一元化）**: `config.rs` ではデータフォルダ名・設定フォルダ名・Linux バンドルリソース探索パス（`lib/<name>/jupyterlite`, `share/<name>/jupyterlite`）が文字列ハードコードされている。移行時に `pub const APP_DATA_DIR_NAME: &str = "JupyterSandbox";` と `env!("CARGO_PKG_NAME")` を定数化し、将来の改名が発生しても 1 箇所で追従できる構造にする。

#### 根拠
1. **「spike 名を `main` に残さない」理由**:
   - `ejs-tauri-spike` のまま `main` からリリースすると、一般ユーザーの `%APPDATA%\ejs-tauri-spike\settings.json` や `Documents\ejs-tauri-spike` に「spike」を含むパスが永続生成されてしまう。後日リポジトリ改名・製品名確定した際に、**全本番ユーザーに対する 2 回目のパス移行**が必要になり負債が増える。
2. **「`JupyterSandbox` を選ぶ」理由**:
   - `package.json` の `build.productName` は Electron 時代からすでに `JupyterSandbox` であり、`build/win-extras/00_はじめにお読みください.txt` でもユーザー向け名称として定着している。
   - 「Electron」も「Tauri」も「spike」も含まない技術中立名のため、所有者が後日リポジトリを改名（例: `electron-jupyter-sandbox` → `jupyter-sandbox` 等）しても、**アプリ側の識別子・データディレクトリを改名し直す必要がない**。
3. **Electron 既存 `appId` (`com.example.electron-jupyter-sandbox`) を引き継がない理由**:
   - `com.example.*` は RFC 2606 の例示用ドメインであり、`electron-` も含んでいる。Tauri 2 の `identifier` は Windows WebView2 の既定ユーザーデータフォルダ名や macOS Bundle ID、Linux デスクトップ識別子に使われるため、本番移行のタイミングで実在の所有者に紐づく中立識別子 `io.github.chottokun.jupyter-sandbox` に正規化しておくのが最もクリーンである。

---

### 2.2 旧ユーザーデータの迷子防止（旧パス互換チェーン）

#### 決定
**旧パス互換チェーンを `config.rs` に組み込む（非破壊・ワンタイム自動移行／自動昇格）。** 対象は Phase 4〜6 スパイク試用ユーザーおよび既存 Electron インストール版ユーザーの両方とする。ポータブルモード（`exe_dir/portable.marker` または `exe_dir/data/`）は従来どおり外部パスを参照せず自己完結を維持する。

#### 互換チェーンの具体的な解決仕様

1. **Bootstrap 設定 (`settings.json`) の互換読み込み（Priority (b)）**:
   - まず新パス `<config_dir>/JupyterSandbox/settings.json` を読む。
   - 新パスが **存在しない** 場合のみ、旧スパイクパス `<config_dir>/ejs-tauri-spike/settings.json` を確認する。
   - 旧スパイクパスに有効な `dataDir` があればそれを採用し、新パス `<config_dir>/JupyterSandbox/settings.json` へベストエフォートで自動昇格（コピー書き込み）する。
   - これにより、Phase 6 でメニュー「データ保存先フォルダを変更...」を実行済みのユーザーのデータ保存先設定が引き継がれる。

2. **ポータブルモード（Priority (c)）**:
   - `exe_dir/portable.marker` または `exe_dir/data/` による `exe_dir/data` 解決はアプリ名非依存のため、そのまま変更なしで継続。
   - Electron ポータブル ZIP 利用者（旧展開フォルダの `.\data\`）は、新ポータブル ZIP 展開先へ `.\data\` フォルダをコピーするだけで引き継ぎ可能（`README.txt` に手順を明記）。

3. **旧 `config.json` のカスタム `dataDir` リダイレクト（Priority (c.5) `LegacyConfigRedirect`）**:
   - Priority (a)(b)(c) がすべて未設定の場合、以下の順で旧データディレクトリの `config.json` にカスタム `dataDir` が残っていないか確認し、見つかった最初の値を新 `settings.json` へ自動昇格する：
     1. `<Documents>/ejs-tauri-spike/config.json`（Phase 6）
     2. `<local_data_dir>/ejs-tauri-spike/data/config.json`（Phase 4/5）
     3. `<electron_user_data>/config.json`（Windows: `%APPDATA%\electron-jupyter-sandbox\config.json`、Linux: `~/.config/electron-jupyter-sandbox/config.json`、macOS: `~/Library/Application Support/electron-jupyter-sandbox/config.json`）

4. **Documents デフォルト (`<Documents>/JupyterSandbox`) 初回起動時の非破壊データ移行（Priority (d)）**:
   - `is_fresh_data_dir("<Documents>/JupyterSandbox")` が `true` のときのみ、以下の優先順で最初に `legacy_dir_has_migratable_files()` が真となるディレクトリ 1 つを移行元として採用する：
     1. `<Documents>/ejs-tauri-spike`（Phase 6 試用ユーザー）
     2. `<local_data_dir>/ejs-tauri-spike/data`（Phase 4/5 試用ユーザー）
     3. `<electron_user_data>/data`（Electron UAC 保護環境・インストール版ユーザー）
   - **安全規約（Phase 6 実装をそのまま継承）**:
     - `notebooks/`（再帰）と `config.json`（さらに存在すれば `settings/overrides.json`）のみコピーする。
     - `logs/` および Electron の Chromium プロファイル残骸（`Cache/`, `IndexedDB/` 等）はコピーしない。
     - 元ファイルは一切移動・削除しない（非破壊）。
     - 出力先は `OpenOptions::new().write(true).create_new(true)` で原子的に作成し、既存ファイルは絶対に上書きしない。
     - シンボリックリンクはスキップし、個別エラーは `MigrationReport` に記録して起動を止めない。

#### 根拠
- 製品名を `ejs-tauri-spike` → `JupyterSandbox` へ変える際の唯一の実害は「Phase 6 で移行・設定済みの実機テストユーザーや既存 Electron ユーザーのデータが見えなくなること」である。
- Phase 6 で既に非破壊・原子的コピーの移行フレームワークと単体テスト群が `config.rs` に実装済みのため、移行元候補リストを拡張するだけで低リスクかつ確実に迷子をゼロにできる。

---

## 3. Electron 資産の扱い

### 3.1 削除か legacy 残置かの判断と保全策

#### 決定
**事前保全（Git タグ＋アーカイブブランチ）を行った上で、移行 PR 内で Electron 資産を完全に削除する（`legacy/` としての残置はしない）。**

#### 事前保全手順（移行 PR マージ前に実施）
1. 移行直前の `main` HEAD（v2.1.0 Electron 最終状態）に注釈付きタグ `legacy/electron-v2.1.0` を打ってリモートへ push する。
2. 必要に応じて保護ブランチ `archive/electron-v2` を同コミットから切る。
3. これにより、万が一 Electron 版の参照や v2.x 緊急修正が必要になっても、`git checkout legacy/electron-v2.1.0` で全ソース・`package-lock.json`・CI・ビルド手順をバイト単位で完全復元できる。

#### 根拠
- Electron 資産を `legacy/` に残すと、`package.json` と `package-lock.json` に `electron` (^44.9.1) および `electron-builder` (^26.15.3) を抱え続けることになる。現行 `package.json` には既に `app-builder-lib` / `@electron/universal` / `tar` / `minimatch` 向けの `overrides` が多数入っており、使われない Electron 依存の `npm audit` 脆弱性対応コストが継続発生する。
- 二重実装が残ると、将来の変更時に「Node 側と Rust 側の両方を直すのか」という曖昧さが生じ、コードベースの保守性を損なう。
- Git 履歴＋タグ保全により復元可能性は 100% 保証されるため、作業ツリー上に残す技術的理由がない。

---

### 3.2 `src/` 配下 11 ファイルの棚卸しと運命

| Electron ファイル | 役割 | 運命 | Tauri 側の対応先 / 備考 |
| :--- | :--- | :---: | :--- |
| `src/main.js` | アプリ起動、単一インスタンス、ウィンドウ生成、IPC、Import/Export | **削除** | `src-tauri/src/main.rs`, `bridge.rs` |
| `src/server.js` | ローカル HTTP サーバー、静的配信、CSP/COOP/COEP、`jupyter-lite.json` 注入 | **削除** | `src-tauri/src/server.rs`（※注1） |
| `src/contents-api.js` | Jupyter Contents REST API + チェックポイント | **削除** | `src-tauri/src/contents.rs`（※注2） |
| `src/config.js` | `config.json` 読書き、データ dir、プリロードパッケージ分類、`windowBounds` | **削除** | `src-tauri/src/config.rs` |
| `src/menu.js` | ネイティブメニュー、フォルダオープン、コンテキストメニュー | **削除** | `src-tauri/src/menu.rs` |
| `src/security.js` | `session.webRequest` ネットワーク遮断・ヘッダー書換え | **削除** | `main.rs` (`on_navigation` / `on_new_window`) + `server.rs` (厳格 CSP) |
| `src/policy.js`<br>`src/policy.json` | ビルド時 `STRICT` / `CONFIGURABLE` 判定 | **削除** | Tauri 本番では当面 `STRICT` 固定（将来の 2 バリアント化は Cargo feature で実装予定、`RESULTS.md` Phase 6 §5 参照） |
| `src/settings.js` | `settings/overrides.json` 初期生成・読込 | **削除** | 移行 PR または直後のフォローアップで `server.rs` に `overrides.json` マージを追加（※注1） |
| `src/logger.js` | `logs/app.log` 出力・サイズローテーション | **削除** | `src-tauri/src/log.rs`（5 MiB × 3 世代で強化済み） |
| `src/preload.js` | `contextBridge` で `window.ElectronApp` 公開 | **削除** | `src-tauri/src/shim.js`（`initialization_script`） |

> **注記（移行 PR で意識すべき既知の軽微差分）**:
> - **※注1 (`server.rs`)**: スパイク版の `server.rs` は起動時に 1 回だけ `categorize_packages()` を実行して固定保持しており、`overrides.json` のマージも未実装。メニュー「ライブラリ」変更→再読み込みを即座に効かせるため、**移行 PR（または直前の仕上げコミット）で `handle_jupyter_lite_json` 実行時の動的再読込と `overrides.json` マージを補完することを強く推奨**。
> - **※注2 (`contents.rs`)**: `POST copy_from` はスパイクで `501` カット済み。JupyterLab のファイル複製に必要となるため、移行 PR または直後のフォローアップ Issue として管理する。

---

### 3.3 `package.json`・`tests/` の整理と移行後の CI 構成 (`ci.yml`)

#### 決定
1. **`package.json` から削除するもの**:
   - `"main": "src/main.js"`
   - `"build": { ... }` 節全体（`electron-builder` 設定）
   - `devDependencies` の `"electron"`, `"electron-builder"`
   - `overrides` のうち `electron-builder` 専用エントリ（`app-builder-lib`, `@electron/universal` 等。JupyterLab 拡張ビルドに必要な `katex`, `@jupyter/builder`, `sanitize-html` 等は `npm audit` 結果を見て残す）
2. **`tests/` 配下の仕分け**:
   - **削除**（`src/*.js` を直接 `require` する Node 単体テスト・旧 E2E ラッパー）:
     - `tests/config.test.js`, `tests/server.test.js`, `tests/server.adversarial.test.js`, `tests/contents-api.test.js`, `tests/security.test.js`, `tests/logger.test.js`, `tests/settings.test.js`, `tests/policy.test.js`, `tests/simulation.js`
     - `scripts/test_e2e_runner.py`, `tests/e2e/kernel-preload.e2e.test.js`, `tests/e2e/playbook-execution.test.js`, `tests/e2e/kernel-preload.e2e.py`, `tests/e2e/playbook-execution.e2e.py`
   - **継続保持**（Electron 非依存でそのまま価値があるテスト）:
     - `tests/prompt.test.js`（`packages/ai-copy-extension` のプロンプト生成テスト）
     - `tests/jupyterlite-integrity.test.js`（JupyterLite ビルド成果物への不正パッチ混入検査）
     - `tests/test_wheels.py`（同梱オフライン Wheel の Pytest 検証 33 件）
   - **新規統合**（`tauri-spike/scripts/` から昇格）:
     - `tests/e2e/e2e_webkit.py`, `tests/e2e/check_font_auto.py`, `tests/e2e/check_network_block.py`
3. **移行後の `.github/workflows/ci.yml` 構成（3 ジョブ）**:
   - 全アクションを Node 24 対応メジャー（`actions/checkout@v7`, `actions/setup-node@v7`, `astral-sh/setup-uv@v7`）に統一する。
   - **Job 1: `security-audit`** (`ubuntu-latest`):
     - `npm audit --audit-level=high`
     - `uv run pip-audit`
   - **Job 2: `unit-and-integrity-tests`** (`ubuntu-latest`):
     - `npm ci` + `uv sync` + `npm run build`
     - `cargo test --manifest-path src-tauri/Cargo.toml`（Phase 6 時点の 26 件＋拡張分）
     - `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets`（警告検知）
     - `npm run test:js`（`tests/prompt.test.js` + `tests/jupyterlite-integrity.test.js`）
     - `npm run wheels:verify` + `npm run test:wheels`
   - **Job 3: `e2e-tauri-server`** (`ubuntu-latest`):
     - Rust バイナリをビルドし、`EJS_SERVER_ONLY=1` で起動した実サーバーに対して Playwright WebKit で `tests/e2e/e2e_webkit.py`・`check_font_auto.py`・`check_network_block.py` を実行（WebKit ランタイム依存を `uv run playwright install --with-deps webkit` で導入）。

#### 根拠
- Node サーバーの単体テストを削除しても、`cargo test`（パス解決・移行・ログ・OS オープン）＋実 Rust サーバーに対する Playwright E2E（プリロード・MEMFS 同期・日本語フォント・CSP ネットワーク遮断）＋Wheel/JupyterLite 整合性テストが CI で毎回回るため、品質保証の穴を作らずに実行環境を完全移行できる。
- `tests/server.adversarial.test.js` が担っていたパストラバーサル防御テストは、`contents.rs` のユニットテスト（`resolve_safe_path`）として Rust 側へ補強するのが最小コストかつ高速。

---

## 4. CI の正式化

### 4.1 Windows ビルドワークフロー（`tauri-windows.yml`）の正式化

#### 決定
`.github/workflows/tauri-windows.yml` を `main` 用の正式な Windows ビルド検証ワークフローとして改訂する。

- **トリガ設計**:
  ```yaml
  on:
    workflow_dispatch:
    push:
      branches: [main]
      paths:
        - "src-tauri/**"
        - "packages/**"
        - "wheels/**"
        - "build/**"
        - "jupyter_lite_config.json"
        - "package.json"
        - "package-lock.json"
        - "pyproject.toml"
        - "uv.lock"
        - ".github/workflows/tauri-windows.yml"
    pull_request:
      branches: [main]
      paths:
        - "src-tauri/**"
        - "packages/**"
        - "wheels/**"
        - "build/**"
        - "jupyter_lite_config.json"
        - "package.json"
        - "package-lock.json"
        - "pyproject.toml"
        - "uv.lock"
        - ".github/workflows/tauri-windows.yml"
  ```
- **ジョブ構成の変更点**:
  - `working-directory: tauri-spike` を撤去し、リポジトリルート基準で `npx tauri build --bundles nsis`（`devDependencies` の `@tauri-apps/cli` を使用）を実行。
  - `Swatinem/rust-cache@v2` の `workspaces` を `src-tauri` へ更新。
  - ポータブル組立て（`portable-stage/`）を共通スクリプト `scripts/package_windows_portable.ps1` に抽出し、CI 検証と `release.yml` の両方で同一ロジックを使う（バイナリ、`*.dll`、`jupyterlite/`、`build/portable/portable.marker`、`build/portable/README.txt`、`build/win-extras/01_同梱ライブラリと使い方.txt` を配置・必須ファイル存在アサート）。
  - `concurrency` を設定し、同一 PR への連続 push 時に古い Windows ビルドを自動キャンセルしてランナー消費を抑える。

#### 根拠
- `src-tauri/src/config.rs` の `#[cfg(windows)]` 分岐や `windows_subsystem` は Linux ランナーではコンパイルされないため、`pull_request` 時点で Windows ビルドを回すことがリグレッション防止に必須（Phase 4 で実際に Windows 専用分岐の検証が CI に依存した実績あり）。
- 一方で `docs/**` や `README.md` のみの更新時に 8〜10 分の Windows ビルドを走らせる必要はないため、ビルドに影響するパスのみをフィルタ対象とする。

---

### 4.2 `release.yml`（`release-please`）と Tauri ビルドの接続

#### 決定
**現行 `release.yml` の「`release-please` ＋ タグ駆動リリース」アーキテクチャをそのまま維持し、ビルド工程のみを `electron-builder` から Tauri 2（Windows NSIS インストーラー ＋ ポータブル ZIP）へ差し替える。**

1. **バージョン一元管理 (`release-please-config.json`)**:
   `extra-files` に以下 2 件を追加し、`package.json`・`pyproject.toml`・`.release-please-manifest.json` と計 5 ファイルを自動同期させる：
   ```json
   "extra-files": [
     { "type": "toml", "path": "pyproject.toml", "jsonpath": "$.project.version" },
     { "type": "toml", "path": "src-tauri/Cargo.toml", "jsonpath": "$.package.version" },
     { "type": "json", "path": "src-tauri/tauri.conf.json", "jsonpath": "$.version" }
   ]
   ```
2. **リリースビルド〜公開フロー (`build-and-release` ジョブ on `windows-latest`)**:
   - トリガは現行どおり：`release-please` が新リリース作成時 / `v*.*.*` タグ push 時 / `workflow_dispatch`（スナップショットプレリリース）。
   - アクション群を Node 24 対応メジャー（`actions/checkout@v7`, `actions/setup-node@v7`, `astral-sh/setup-uv@v7`, `actions/attest-build-provenance@v2` 等）へ更新。
   - ビルドと成果物生成（すべて `dist/` へ集約）：
     1. `npm ci && uv sync && npm run build`
     2. `npm run package:win` → `src-tauri/target/release/bundle/nsis/*-setup.exe` を `dist/JupyterSandbox-${version}-windows-setup.exe` へ配置
     3. `scripts/package_windows_portable.ps1` でステージ生成後、`Compress-Archive` で単一 ZIP `dist/JupyterSandbox-${version}-windows-portable.zip` を作成（※`tauri-windows.yml` は `upload-artifact` が自動 ZIP 化していたが、GitHub Releases 添付用には明示的な `.zip` 生成が必要）
   - 信頼性検証・公開（現行 `release.yml` のセキュリティ要件を **100% 継承**）：
     1. **Microsoft Defender スキャン**（`MpCmdRun.exe -Scan -ScanType 3 -File dist`）
     2. **`SHA256SUMS.txt` 生成**（`dist/*.exe`, `dist/*.zip`）
     3. **SLSA Provenance 付与**（`actions/attest-build-provenance` を `dist/*.exe`, `dist/*.zip` に適用）
     4. **GitHub Release 添付**（`softprops/action-gh-release@v2` で `.exe`, `.zip`, `SHA256SUMS.txt` をアップロード）

#### 根拠
- 現行の `release.yml` には Microsoft Defender スキャン・SHA-256 チェックサム・SLSA Artifact Attestations・SmartScreen 案内といった OSS 配布信頼性パイプラインがすでに完成している。これを壊さずビルドステップだけを Tauri 2 へ差し替えることで、移行直後から同等のサプライチェーン保証を維持できる。
- `release-please` が `Cargo.toml` と `tauri.conf.json` を自動バンプする構成にすることで、NSIS インストーラーのファイル名・About ダイアログのバージョン表示・GitHub Release タグの食い違いを構造的に防げる。

---

### 4.3 Linux ビルド CI の要否

#### 決定
**当面は「Linux 向け配布バンドル（`.deb` / `AppImage`）のビルド CI およびリリース添付は行わない」。代わりに `ci.yml` の `ubuntu-latest` 上で `cargo test`・`cargo clippy`・`EJS_SERVER_ONLY=1` 実バイナリのビルドおよび Playwright E2E を毎回必須実行する。**

#### 根拠
- 当面の主対象は Windows であり、Linux `.deb` / `AppImage` は 446 MB の JupyterLite を再圧縮するためビルド時間・ランナー負荷が大きい（特に `AppImage` は `linuxdeploy` / WebKitGTK ライブラリ解決など Linux 固有の保守コストが発生する）。
- `ci.yml` で Linux 上の `cargo test` とサーバーバイナリのコンパイル＋E2E を毎回通しておけば、Rust コードのクロスプラットフォーム健全性は十分に担保される。将来 Linux 配布を再開する必要が出た場合も、`src-tauri/tauri.conf.json` の `bundle.targets` と `npm run package:linux` がそのまま使えるため拡張障壁はない。

---

## 5. バージョン提案

### 提案
**移行後の初回正式リリース版番号として `3.0.0` を提案する。**

#### `release-please` との整合を保つ具体的手順
1. **移行 PR 内**:
   - `package.json`, `pyproject.toml`, `.release-please-manifest.json` は現行の **`2.1.0`** のまま手動変更しない。
   - `src-tauri/Cargo.toml` と `src-tauri/tauri.conf.json` の版番号を `0.1.0` から現行に揃えて **`2.1.0`** に合わせる。
   - `release-please-config.json` に `src-tauri/Cargo.toml` と `src-tauri/tauri.conf.json` を `extra-files` として追加する。
   - 移行 PR のマージコミット（Squash merge 等）に Conventional Commits の破壊的変更ヘッダを含める：
     ```text
     feat!: migrate desktop shell from Electron to Tauri 2

     BREAKING CHANGE: Replaces the Electron shell with Tauri 2 (requires Windows WebView2 runtime on Windows), relocates the default data directory to Documents/JupyterSandbox (with automatic non-destructive migration), and drops the Electron configurable-network build variant in favor of strict offline isolation.
     ```
2. **マージ後（自動）**:
   - `release-please` が `BREAKING CHANGE` を検知し、自動的に **`chore(main): release 3.0.0`** PR を起票する。
   - この PR が 5 ファイル（`package.json`, `pyproject.toml`, `.release-please-manifest.json`, `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`）を一括で `3.0.0` に更新し、`CHANGELOG.md` も生成する。
   - 所有者がその Release PR をマージすると `v3.0.0` タグが打たれ、`release.yml` が Windows NSIS インストーラーとポータブル ZIP を `3.0.0` として自動公開する。

#### 根拠
- **`0.1.0` へのリセットが不適な理由**: 既存リリース `v2.1.0` から版番号が逆行し、SemVer・Git タグ順序・`release-please` のマニフェスト管理が破綻する。
- **`2.2.0`（マイナー）より `3.0.0`（メジャー）が適する理由**:
  - 実行基盤が Chromium/Node (Electron) から OS WebView/Rust (Tauri 2) へ全面置換される（Windows では WebView2 ランタイムが前提条件になる）。
  - 既定データ保存先が `<Documents>/JupyterSandbox` へ変更され（自動移行付き）、配布形態に NSIS インストーラーが加わる。
  - セキュリティ制御が `webRequest` から CSP + `on_navigation` へ変わり、Electron 時代に存在した `CONFIGURABLE` ビルド（`package:win:configurable`）は一時非対応（完全隔離 `STRICT` 専用）となる。
  - これらはユーザーから見える前提条件・挙動の明確な破壊的変更（Major Change）であり、`3.0.0` とすることで「殻の全面刷新」を明確に伝えられる。
- **移行 PR で手動 `3.0.0` 書き換えをしない理由**: `.release-please-manifest.json` を手動で `3.0.0` に書き換えてしまうと、`release-please` が「`3.0.0` はリリース済み」と判定して `v3.0.0` タグおよび GitHub Release を生成しなくなるため、`2.1.0` 揃え＋`feat!:` による自動バンプが最も安全である。

> **注記**: 最終的なバージョン番号（`3.0.0` 採用の可否、および先行プレリリース `3.0.0-rc.1` を挟むか否か）は**所有者の最終決定**に従う。

---

## 付録: 移行 PR 実装チェックリスト（着手時の作業順序）

1. **事前保全**: 現行 `main` HEAD にタグ `legacy/electron-v2.1.0` を作成・push。
2. **ディレクトリ移設・リネーム**: `tauri-spike/src-tauri/` → `src-tauri/`、`tauri-spike/dist/` → `src-tauri/dist/`、`tauri-spike/portable/` → `build/portable/`、検証スクリプトを `tests/e2e/` と `scripts/` へ、設計文書群を `docs/archive/tauri-migration/` へ移動し、`tauri-spike/` を削除。
3. **識別子・互換チェーン反映**: `JupyterSandbox` / `jupyter-sandbox` / `io.github.chottokun.jupyter-sandbox` への統一、日本語 `welcome.ipynb` 反映、`config.rs` への旧スパイク＆Electron パス非破壊移行チェーン追加（およびユニットテスト追加）、`shim.js` から `isTauriSpike` 削除。
4. **Electron 資産撤去**: `src/`、Electron 向け `tests/*.test.js`、`package.json` の Electron 依存・`build` 節を削除し、`@tauri-apps/cli` 追加と scripts 再編を実施。
5. **CI / リリース接続**: `ci.yml`, `tauri-windows.yml`, `release.yml`, `release-please-config.json`, `scripts/package_windows_portable.ps1`, `.gitignore` を更新（バージョンは `2.1.0` で統一）。
6. **検証**: `npm run build` → `npm run test:all` → Playwright E2E → PR 上の `ci.yml` + `tauri-windows.yml` 全緑を確認後、`feat!:` コミットで `main` へ統合。


---

## 6. ドキュメント更新範囲

本節では、Tauri 2 移行に伴い更新・再編すべきリポジトリ内ドキュメント（`README.md` / `README.en.md`、`walkthrough.md`、`docs/` 配下、配布同梱テキスト）の対象範囲と方針を定義する。

### 6.1 `README.md` / `README.en.md` の更新設計

#### 盛り込むべき内容（Tauri 2 本番版として必須の構成）
従来の開発者中心の構成から、**エンドユーザー向け（Windows 配布物の利用方法）＋開発者向け（ビルド・検証）** の二部構成へ整理し、`README.md`（日本語）と `README.en.md`（英語）を同一構成で同期更新する。

1. **概要・動作環境（WebView2 前提の明記）**:
   - WebAssembly (Pyodide) ベースの JupyterLite を **Tauri 2 (Rust + OS WebView)** でラップした完全隔離型デスクトップアプリ `JupyterSandbox` である旨を明記。
   - **Windows 動作要件**: Windows 10 / 11 (64-bit) および **Microsoft Edge WebView2 ランタイム** が前提条件であることを明記（Windows 11 は標準同梱。未導入環境では Microsoft 公式からランタイムを導入する案内を記載）。
2. **使い方（インストーラー版とポータブル版）**:
   - **インストーラー版 (`JupyterSandbox-<version>-windows-setup.exe`)**: NSIS インストーラーで導入。データは標準で `ドキュメント\JupyterSandbox\` に保存。
   - **ポータブル版 (`JupyterSandbox-<version>-windows-portable.zip`)**: インストール不要・展開して実行するだけ。exe と同階層の `portable.marker` により自動ポータブルモードとなり、データは `.\data\` に自己完結保存（`jupyterlite/` フォルダおよび `portable.marker` を移動・削除しない注意書きを併記）。アンインストールは展開フォルダ削除のみ。
   - SmartScreen 警告時の手順・`SHA256SUMS.txt` および `gh attestation verify` による整合性確認（ファイル名例を `JupyterSandbox-<version>-windows-setup.exe` / `-windows-portable.zip` へ更新）。
3. **データ保存先と変更方法**:
   - 既定パス（通常/インストーラー版: `<Documents>/JupyterSandbox`、ポータブル版: `<exe_dir>/data`）と内部構成（`notebooks/`, `logs/`, `config.json`, `settings/`）。
   - 変更方法: メニュー「設定 → データ保存先フォルダを変更...」で `<config_dir>/JupyterSandbox/settings.json`（Windows: `%APPDATA%\JupyterSandbox\settings.json`）へ永続化し、再起動で反映。
   - 解決優先順位（4 段階）: `EJS_DATA_DIR` 環境変数 ＞ `settings.json` の `dataDir` ＞ ポータブルモード（`portable.marker` または `.\data\`） ＞ `<Documents>/JupyterSandbox`。
4. **ログの場所**:
   - `<data_dir>/logs/app.log` にタイムスタンプ付きで自動出力（5 MiB でサイズローテーション、最大 3 世代 `app.log.1`〜`.3`、合計約 20 MiB 上限）。
   - メニュー「ヘルプ → ログファイルを開く (app.log) / ログフォルダを開く」から直接開ける導線を明記。
5. **セキュリティ・STRICT 遮断ポリシーの説明**:
   - v3.0.0 時点では **完全隔離 (`STRICT`) 専用**（メニュー「外部ネットワーク接続: 完全隔離 (変更不可)」固定、`CONFIGURABLE` バリアントは一時非提供）。
   - 遮断の仕組み: 組み込み Rust HTTP サーバーの厳格 CSP（`connect-src 'self' blob: data: http://127.0.0.1:<port> ws://127.0.0.1:*`）＋ Tauri WebView の `on_navigation`（ローカルサーバーオリジンと `about:blank` のみ許可）＋ `on_new_window`（全面 `Deny`）の多層防御。
   - 実機での確認手順（`await pyfetch("https://example.com")` の失敗および外部リンク遷移拒否）。
6. **同梱サンプルノートブック一覧**:
   - 初回起動時に `notebooks/` へ自動生成される `welcome.ipynb` と初心者向けサンプル 4 本（§7 参照: `01_basic_python.ipynb` 〜 `04_file_read_write.ipynb`）の一覧と、オフライン実行・自動ファイル同期の概要。
7. **旧 Electron 版（v2.x）・スパイク版からの移行案内**:
   - **通常/インストーラー版**: 初回起動時に旧保存先（`<Documents>/ejs-tauri-spike`、`%LOCALAPPDATA%\ejs-tauri-spike\data`、Electron `%APPDATA%\electron-jupyter-sandbox\data`）から `notebooks/` と `config.json` を**非破壊・非上書きで自動コピー移行**（元データは削除しない、`logs/` は除外）。
   - **ポータブル版**: 旧 Electron ポータブル展開フォルダ内の `.\data\` を、新ポータブル ZIP 展開フォルダ直下へコピーするだけで引き継ぎ可能。
   - 旧 Electron v2.1.0 のソース参照が必要な場合は Git タグ `legacy/electron-v2.1.0` を案内。
8. **開発者向けクイックスタート（ビルド・テスト）**:
   - 前提条件に **Rust stable toolchain (`cargo` / `rustc`)**（Linux ローカル GUI 開発時は WebKitGTK 開発パッケージ）を追加。
   - コマンドを §1.2 の新 scripts へ更新（`npm run build`, `npm run dev`, `npm run dev:server`, `npm test`, `npm run test:all`, `npm run package:win` 等）。

#### 現行 `README.md` / `README.en.md` で削除・書き換え対象となる Electron 前提記述
行番号は現行 `README.md`（および対応する `README.en.md`）基準：

| 現行箇所 (`README.md` / `README.en.md`) | 現行の記述（Electron 前提） | 扱い | 移行後の記述方針 |
| :--- | :--- | :---: | :--- |
| L3, L11 | `# Electron Jupyter Sandbox` / 「**Electron** でラップ」 | **書換** | 製品名を `JupyterSandbox` とし、Tauri 2 (Rust + OS WebView) ラップへ更新（リポジトリ URL/バッジは現行リポジトリ名に追従） |
| L20-23 | 前提条件が Node.js と Python/`uv` のみ | **追記** | Rust stable toolchain（および Windows WebView2 / Linux WebKitGTK）を追加 |
| L40-43 | `npm start` | **書換** | `npm run dev`（GUI 起動）および `npm run dev:server`（HTTP サーバー単体起動）へ更新 |
| L45-58 | Node.js 単体テスト 42 件、`npm run test:e2e:runner`（Chromium） | **書換** | `npm test`（`cargo test` + JS テスト）、`npm run test:all`、Playwright WebKit E2E（`tests/e2e/e2e_webkit.py` 等）へ更新 |
| L60-72 | `dist/` 出力、`npm run package:win:configurable`、`package:linux` (AppImage のみ) | **削除・書換** | **`package:win:configurable` の記載を削除**。Tauri 2 出力先（`src-tauri/target/release/bundle/`）と `package:win` (NSIS) / ポータブル組立て（`scripts/package_windows_portable.ps1`）へ更新 |
| L74-76 | 「完全隔離モードと設定可能モードの多層防御〜」 | **書換** | 現行は完全隔離（STRICT）専用である旨へ調整 |
| L93 | `Get-FileHash .\electron-jupyter-sandbox-setup.exe` | **書換** | `JupyterSandbox-<version>-windows-setup.exe` / `JupyterSandbox-<version>-windows-portable.zip` へ更新 |
| L110 | `[Electron パッケージング手順書]` | **書換** | `[パッケージング手順書 (Tauri 2)]` へ表記更新 |
| L122 | 「Electron の `webRequest` フィルターにより〜物理的に遮断」 | **削除・書換** | **誤記となるため必ず削除**。Tauri 2 の厳格 CSP + `on_navigation` / `on_new_window` による多層遮断へ書き換え |

---

### 6.2 `walkthrough.md` と `docs/` 配下・配布テキストの扱い

#### `walkthrough.md`（リポジトリルート直下）の扱い
- **決定**: **リポジトリルートから削除する**（`legacy/electron-v2.1.0` タグで完全保全）。
- **根拠**: 現行 `walkthrough.md` は Electron メニュー・`src/config.js`・`src/server.js` 時代の Layer 1〜5 検証記録であり、旧ローカル検証パス（`/home/jules/verification/...`）も含まれている。Tauri 移行後の検証エビデンスは `docs/archive/tauri-migration/RESULTS.md`（§1.1 決定）が担うため、ルート直下に残すと構成誤認の原因になる。

#### `docs/` 配下の更新優先度・仕分け一覧
現行 `docs/`（OKF v0.2 構造）全ファイルを Electron 依存度に応じて 4 区分へ整理する。

| 区分 | 対象ファイル | 扱い・更新内容 |
| :--- | :--- | :--- |
| **A. 移行 PR 内で必須更新**<br>（読者が最初に参照し、Electron 記述が残ると致命的な誤解を生む文書） | `docs/architecture/system-overview.{md,en.md}` | Electron Main/Preload/Node HTTP サーバー図 → Tauri 2 (Rust) / `tiny_http` / WebView2 / `shim.js` 構成へ全面改訂。 |
| | `docs/architecture/security-network-policy.{md,en.md}` | `session.webRequest`・`src/policy.json`・`CONFIGURABLE` 記述を改訂し、CSP + `on_navigation` / `on_new_window` による STRICT 隔離、残余ギャップ（`RESULTS.md` Phase 2 §3）、将来 2 バリアント化計画を明記。 |
| | `docs/architecture/version-matrix.{md,en.md}` | Electron / `electron-builder` / Node 欄を Rust / Tauri 2 / `jupyterlite-core 0.8.4` / `JupyterLab 4.6.4` / `Pyodide 314.0.5` へ更新。 |
| | `docs/playbooks/packaging-guide.{md,en.md}` | `electron-builder` 手順を Tauri 2（NSIS + `scripts/package_windows_portable.ps1` + GitHub Actions `tauri-windows.yml` / `release.yml`）へ全面改訂。 |
| | `docs/log.md` | Tauri 2 本番移行およびドキュメント改訂の履歴エントリを追記。 |
| **B. 移行 PR または直後フォローアップで更新**<br>（実装詳細・運用ガイド） | `docs/components/contents-api-and-host-drive.{md,en.md}` | バックエンド参照を `src/contents-api.js` → `src-tauri/src/contents.rs`、`preload.js` → `src-tauri/src/shim.js` + `bridge.rs`（`pending_export_targets` 許可リスト強化含む）へ更新。 |
| | `docs/components/pyodide-kernel.{md,en.md}` | 配信元を `src/server.js` → `src-tauri/src/server.rs` へ更新し、`preload-extension` の日本語フォント自動登録仕様（Phase 5）を追記。 |
| | `docs/playbooks/menu-and-icon-guide.md` | `src/menu.js` → `src-tauri/src/menu.rs`、アイコン配置を `src-tauri/icons/` へ更新。 |
| | `docs/playbooks/release-trust-guide.md` | 配布ファイル名・Node 24 アクション・Tauri ビルド工程に合わせて軽微更新。 |
| | `docs/references/troubleshooting.md` | WebView2 未導入エラー、データ保存先優先順位と自動移行、`logs/app.log` 確認、巨大出力時の対処（§8）を追加し、Electron 固有項目を削除。 |
| | `docs/playbooks/japanese-data-visualization.md` | Electron 表記 3 箇所を中立名へ更新し、`import japanize_noto_sans_jp` 不要の自動登録動作を反映。 |
| **C. アーカイブ移設** | `docs/references/best-practices-review.md` | Electron 構成に対する過去レビュー記録のため、先頭に履歴注記を付すか `docs/archive/electron-v2/` へ移設。 |
| | `tauri-spike/{DESIGN,PHASE2_DESIGN,PHASE5_DESIGN,PHASE6_DESIGN,RESULTS,MIGRATION_DESIGN}.md` | §1.1 既定のとおり `docs/archive/tauri-migration/` へ移設（`docs/README.{md,en.md}` および各セクション `README.{md,en.md}` のリンク整合を同時更新）。 |
| **D. 変更不要**<br>（シェル非依存資産） | `docs/components/ai-copy-extension.{md,en.md}`<br>`docs/playbooks/offline-wheels.{md,en.md}`<br>`docs/playbooks/localization.md`<br>`docs/references/bundled-packages.md` | Electron 非依存のため現行のまま継続維持。 |

> **配布同梱テキストとの整合（§1.1 補足）**:
> - `build/portable/README.txt`（旧 `tauri-spike/portable/README.txt`）は製品名 `ejs-tauri-spike` → `JupyterSandbox`、保存先 `ドキュメント\JupyterSandbox`、設定 `%APPDATA%\JupyterSandbox\settings.json`、サンプルノートブック 4 本の案内へ更新する。
> - `build/win-extras/00_はじめにお読みください.txt` は `.bat` 起動案内や Electron 固有の `locales/, resources/` 記述を含むため削除し、`build/portable/README.txt` へ一本化する（`build/win-extras/01_同梱ライブラリと使い方.txt` はポータブル同梱リファレンスとして継続利用）。

---

## 7. サンプルノートブック同梱

### 7.1 現行 seed 実装の確認と配置・seed 方式の決定

#### 現行実装の確認結果（`tauri-spike/src-tauri/src/config.rs`）
- 現行 `config.rs` では、単一の生文字列定数 `WELCOME_NOTEBOOK_JSON: &str`（L21〜55）をソース内にインライン定義している。
- `RuntimePaths::resolve()`（L170〜208）では以下の順序で初期化される：
  1. `migrate_legacy_data_dir()`（`DocumentsDefault` かつ `is_fresh_data_dir(&resolved.path)` が真のときのみ旧データから `notebooks/`・`config.json` をコピー）
  2. `fs::create_dir_all(&notebooks_dir)`
  3. `if !welcome_path.exists() { fs::write(&welcome_path, WELCOME_NOTEBOOK_JSON)?; }`

#### 決定：配置方式・ファイル名・原子的 seed 規約
1. **配置方式（別 `.ipynb` テンプレートファイル＋`include_str!` コンパイル時埋め込み）**:
   - `src-tauri/templates/notebooks/` に整形済み・有効な `nbformat 4.5` JSON ファイル（`.ipynb`）を 5 本配置し、`src-tauri/src/config.rs` から `include_str!` の静的配列 `SEED_NOTEBOOKS: &[(&str, &str)]` としてバイナリへ埋め込む。
   - **根拠**:
     - `config.rs` に 5 冊分の JSON を直接ベタ書きすると可読性・保守性が著しく低下し、エスケープミスを招く。
     - 一方、`bundle.resources` 経由の外部ファイル配置にすると開発時のパス探索やポータブル組立ての漏れリスクが増える。`include_str!` なら単一バイナリ（NSIS・ポータブル・`cargo run`・`EJS_SERVER_ONLY=1`）に完全内包され、外部欠損リスクがゼロになる。
     - リポジトリ上に実 `.ipynb` として置くため、JupyterLab で直接開いて動作確認でき、`cargo test` でも全 5 ファイルの JSON パースおよび必須フィールド（`nbformat == 4`, `cells` 非空）を自動検証できる。
2. **配置階層とファイル名・番号付け（`<data_dir>/notebooks/` 直下にフラット配置）**:
   - サブフォルダ（`samples/` 等）は作らず、すべて **`<data_dir>/notebooks/` 直下** に配置する（理由は §7.3 の同期仕様を参照）。
   - ファイル一覧：

   | ファイル名 | 役割 | 扱う内容 |
   | :--- | :--- | :--- |
   | `welcome.ipynb` | 入口・案内ノートブック（既存名維持） | 環境概要、保存先案内、サンプル 4 本への導線、初回動作確認 |
   | `01_basic_python.ipynb` | サンプル (a) | 基本の計算と日本語表示（標準ライブラリのみ） |
   | `02_japanese_graph.ipynb` | サンプル (b) | `matplotlib` の日本語グラフ（自動フォント登録の実演） |
   | `03_pandas_and_csv.ipynb` | サンプル (c) | `pandas` で表データを作成・表示し、CSV 書き出し＆読み直し |
   | `04_file_read_write.ipynb` | サンプル (d) | ノートブックフォルダ内でのテキストファイル作成・追記・読み戻し |

   - `welcome.ipynb` のファイル名は `packages/host-drive-extension/src/index.ts` L266 のエクスポートフォールバックおよび既存ユーザーの互換性のため維持する。
   - `01_`〜`04_` の 2 桁連番プレフィックスにより、JupyterLab 左ペインのファイル一覧で辞書順に 01 → 04 → `welcome.ipynb` と整然と並ぶ。
3. **seed 規約（`welcome.ipynb` と完全同格・原子的非上書き）**:
   - `RuntimePaths::resolve()` の `migrate_legacy_data_dir()` 実行**後**、`create_dir_all(&notebooks_dir)` の直後に `seed_initial_notebooks(&notebooks_dir)` を実行する（移行判定 `is_fresh_data_dir()` を阻害しない）。
   - 各ファイルは `OpenOptions::new().write(true).create_new(true)` で作成し、`ErrorKind::AlreadyExists` はサイレントスキップする（TOCTOU のない原子的「不在時のみ seed・既存ファイル絶対非上書き」保証）。
   - 既存ユーザー（Electron v2.1.0 や Spike Phase 6 からの移行後）の既存 `welcome.ipynb` は上書きせず、未存在の `01_`〜`04_` のみを安全に補完する。
   - **仕様上の留意点**: `welcome.ipynb` と同格仕様のため、ユーザーがサンプルを削除した場合は次回起動時に再生成される（編集して残した場合は上書きされない）。

---

### 7.2 プリロード既定パッケージとの整合（重要な設計変更）

#### 実コード・`pyodide-lock.json` の検証結果
- 現行の `DEFAULT_PRELOAD_PACKAGES`（`config.rs` L8〜12、`packages/preload-extension/src/index.ts` L154〜157 フォールバック）は以下 3 パッケージのみ：
  - `["japanize-noto-sans-jp", "matplotlib", "openpyxl"]`
- ローカル `jupyterlite/static/pyodide/pyodide-lock.json` の実測依存関係：
  - `matplotlib 3.10.8` → 依存: `contourpy`, `cycler`, `fonttools`, `kiwisolver`, **`numpy` (`2.4.6`)**, `packaging`, `pillow`, `pyparsing`, `python-dateutil`, `pytz`
  - `pandas 3.0.2` → 依存: `numpy`, `python-dateutil`, `pytz`（**`matplotlib` の依存には含まれない**）
- したがって、現行の 3 パッケージ既定のまま初回起動すると、サンプル (c) `03_pandas_and_csv.ipynb` で `import pandas as pd` を実行した際に **`ModuleNotFoundError: No module named 'pandas'`** が発生する。

#### 決定
- `config.rs` の `DEFAULT_PRELOAD_PACKAGES`（および `menu.rs` の `PRESET_MINIMAL` との区別、`packages/preload-extension/src/index.ts` のフォールバック）を **`PRESET_STANDARD` 相当の 5 パッケージ** へ引き上げる：
  ```rust
  pub const DEFAULT_PRELOAD_PACKAGES: &[&str] = &[
      "japanize-noto-sans-jp",
      "matplotlib",
      "pandas",
      "numpy",
      "openpyxl",
  ];
  ```
- `config.rs` の `categorize_packages()` による分類結果：
  - **Pyodide `loadPackage`**: `["matplotlib", "pandas", "numpy"]`（すべて `jupyterlite/static/pyodide/` にローカル同梱済み。`numpy` は `matplotlib`/`pandas` 依存と重複するため追加コストなし）
  - **Piplite ローカル wheel**: `["japanize-noto-sans-jp", "openpyxl"]`（`jupyterlite/pypi/` にローカル同梱済み）
- これにより、**初回起動・設定変更なし・完全オフライン** の状態で、`welcome.ipynb` および 4 本すべてのサンプルが `piplite.install` や `pyodide.loadPackage` を手動実行することなくそのまま完走する。

---

### 7.3 Pyodide MEMFS ↔ ホスト `notebooks/` 同期の仕組みと書き方規約

実コード（`packages/host-drive-extension/src/index.ts`、`packages/preload-extension/src/index.ts`、`tauri-spike/src-tauri/src/contents.rs`）から確認したファイル同期経路と制約を以下に明記する。

#### 同期アーキテクチャとデータフロー
```mermaid
flowchart LR
    PY["Python コード<br/>open('sample_memo.txt', 'w')<br/>df.to_csv('sample_sales.csv')"] --> MEMFS["Pyodide MEMFS<br/>カレント作業ディレクトリ '.'"]
    MEMFS -- "セル終了時 2重トリガ<br/>1) IPython post_run_cell<br/>2) statusChanged(busy→idle)<br/>_push_memfs_files()" --> PUT["PUT /api/contents/{parentDir}/{fname}<br/>(UTF-8 text または base64)"]
    PUT --> RUST["Rust contents.rs<br/>handle_put()"]
    RUST --> HOST["ホスト OS ディスク<br/><data_dir>/notebooks/{parentDir}/{fname}"]
    HOST -- "起動時 _pull_host_files(only_new=False)<br/>セル後 _pull_host_files(only_new=True)" --> MEMFS
    RUST -- "filebrowser:refresh" --> UI["JupyterLab 左ペイン<br/>(HostDrive)"]
```

1. **ホスト側同期先ディレクトリの決定 (`preload-extension/src/index.ts` L55〜60, L174〜175)**:
   - 開いているノートブックのパスから親ディレクトリ `parentDir = getParentDir(panel)` を算出し、`dir_url = "{base_url}api/contents/{parent_dir}".rstrip("/")` を同期対象とする。
   - **サンプルを `<data_dir>/notebooks/` 直下に置く理由**: `parentDir` が空文字 `""` となり、`dir_url` が `{base_url}api/contents` になるため、Python からカレントディレクトリへ書いたファイルが **そのまま `<data_dir>/notebooks/`（ホストのノートブックフォルダ直下）** へ同期される。もし `samples/` サブフォルダ配下に置くと `<data_dir>/notebooks/samples/` へ同期されてしまい、初心者が「ノートブックフォルダにファイルが見つからない」と混乱する原因になる。
2. **同期タイミング (`preload-extension/src/index.ts` L78〜114, L233〜295, L323〜344)**:
   - **カーネル起動完了時**: `_sandbox_auto_preload()` が `_pull_host_files(only_new=False)` でホスト側ファイルを MEMFS の `"."` へ取り込み、続けて `_push_memfs_files()` を実行する（画面右下に `✅ ライブラリとデータの準備が完了しました` トースト表示）。
   - **セル実行完了時（2 重保証）**:
     1. IPython `post_run_cell` フックが非同期タスクとして `_push_memfs_files()` および `_pull_host_files(only_new=True)` を投入。
     2. フロントエンドの `sessionContext.statusChanged`（`busy` → `idle`）が `runBidirectionalSync()` で `await _sandbox_run_sync()` を実行し、完了後に `app.commands.execute('filebrowser:refresh')` で JupyterLab のファイル一覧を更新する。
   - **同一セル / 次セルでの読み戻し**: Python が `open()` / `to_csv()` で書いた直後からファイルは Pyodide MEMFS 上に即座に存在するため、同セル内・次セルでの `pd.read_csv()` や `open(..., "r")` は同期完了を待たずに確実に成功する。ホストフォルダおよび左ペインへの反映はセル実行完了直後（`idle` 遷移時）に自動完了する。
3. **実コード上の制約とサンプルでの回避策（必須順守事項）**:

   | 実コード上の制約 (`preload-extension/src/index.ts`) | 影響 | サンプルでの正しい書き方・回避策 |
   | :--- | :--- | :--- |
   | `_push_memfs_files()` は `os.listdir(".")` で `os.path.isfile(fname)` のみ走査（**非再帰**） | サブディレクトリ（例: `out/sales.csv`）への書き出しや `os.chdir()` 後の書き出しは **ホストへ同期されない** | **カレントディレクトリの単純相対パスのみ使う**（例: `"sample_sales.csv"`, `"sample_memo.txt"`）。`os.chdir()` は使わない。 |
   | `fname.startswith(".")` / `fname.endswith(".ipynb")` / `size > 20 MiB` はスキップ | ドットファイル・`.ipynb`・20 MiB 超ファイルは Python コードからホストへ同期されない | `.csv` / `.txt` 等の通常拡張子・非ドット名・数 KB 未満のファイルを使う。 |
   | テキスト判定は `\x00` 非含有かつ UTF-8 デコード可能なら `format: "text"`、それ以外は `format: "base64"` | Shift_JIS で書くと base64 経由になるが、UTF-8 ならテキストとして透過的に扱える | **UTF-8 を明示**（CSV は Windows Excel での文字化け防止のため `encoding="utf-8-sig"`、テキストは `encoding="utf-8"`）。 |
   | `_pull_host_files(only_new=True)` は MEMFS に同名ファイルが既にあると再取得しない | ホスト側で既存ファイルを外部編集しても実行中カーネルには即反映されない | サンプル内で「ホスト側で既存ファイルを書き換えた場合はカーネルを再起動すると再読込される」旨を 1 行補足する。 |

---

### 7.4 `welcome.ipynb` 導線およびサンプル 4 本のセル構成案

各サンプルは「Markdown の短い説明セル → 実行すれば結果が即座に見えるコードセル → 確認ポイント」の 3〜5 セル構成とし、実行時間は各数秒以内で完結させる。

#### 0. `welcome.ipynb`（日本語本番版・導線強化）
- **Cell 1 (Markdown)**:
  - 見出し: `# 🎉 JupyterSandbox へようこそ！`
  - 概要: 完全オフライン（WebAssembly / Pyodide）環境であること、保存先（通常版: `ドキュメント\JupyterSandbox\notebooks`、ポータブル版: `.\data\notebooks`）とメニュー「ファイル → ノートブックフォルダを開く」の案内。
  - **サンプルノートブック一覧表**（左のファイル一覧からダブルクリックして開く導線文言を明記）:
    - `01_basic_python.ipynb` — はじめての Python 計算と日本語表示
    - `02_japanese_graph.ipynb` — 日本語グラフの描画（matplotlib 自動フォント設定）
    - `03_pandas_and_csv.ipynb` — pandas 表データの作成と CSV 保存・読み込み
    - `04_file_read_write.ipynb` — ノートブックフォルダとのテキストファイル読み書き
  - 実行方法のヒント: 「コードセルを選択して **Shift + Enter** を押すと実行できます。初回は画面右下に『✅ ライブラリとデータの準備が完了しました』と出るまで数秒お待ちください。」
- **Cell 2 (Code)** — 初回動作確認:
  ```python
  import sys, pandas as pd, matplotlib

  print("JupyterSandbox の準備が整いました！")
  print(f"Python: {sys.version.split()[0]} / pandas: {pd.__version__} / matplotlib: {matplotlib.__version__}")
  ```

#### (a) `01_basic_python.ipynb` — 基本の計算と日本語表示
- **使用パッケージ**: 標準ライブラリのみ（プリロード不要でも動作）
- **Cell 1 (Markdown)**: `# 01. 基本の計算と日本語表示` / 四則演算・リスト集計・日本語テキスト出力の基本を確認するサンプル。
- **Cell 2 (Code)** — 基本計算と日本語出力:
  ```python
  price = 1280
  quantity = 3
  tax_rate = 0.10
  total = int(price * quantity * (1 + tax_rate))

  print(f"単価: {price:,}円 × {quantity}個")
  print(f"税込合計: {total:,}円")
  ```
- **Cell 3 (Markdown)**: `## リストと辞書の簡単な集計`
- **Cell 4 (Code)** — 複数項目の集計と整形表示:
  ```python
  scores = {"国語": 84, "数学": 92, "英語": 78, "理科": 88}
  avg = sum(scores.values()) / len(scores)

  for subject, score in scores.items():
      bar = "■" * (score // 10)
      print(f"{subject}: {score:3d}点 {bar}")
  print(f"\n平均点: {avg:.1f}点（最高: {max(scores, key=scores.get)}）")
  ```

#### (b) `02_japanese_graph.ipynb` — matplotlib の日本語グラフ（自動フォント登録の実演）
- **使用パッケージ**: `matplotlib`（プリロード済み）＋ `japanize-noto-sans-jp`（`preload-extension` がカーネル起動時に自動 import・`axes.unicode_minus = False` 設定済み）
- **Cell 1 (Markdown)**: `# 02. matplotlib で日本語グラフを描く` / 日本語フォント（Noto Sans JP）とマイナス記号表示は起動時に自動設定されているため、追加のフォント設定コードなしでそのまま日本語グラフが描けることを説明。
- **Cell 2 (Code)** — 自動設定されたフォント確認＋日本語タイトル・軸ラベル・凡例・負の値を含むグラフ描画:
  ```python
  import matplotlib as mpl
  import matplotlib.pyplot as plt

  print("適用中のフォント設定:", mpl.rcParams["font.family"])
  print("unicode_minus 設定:", mpl.rcParams["axes.unicode_minus"])

  months = ["1月", "2月", "3月", "4月", "5月", "6月"]
  sales = [120, 145, 138, 170, 195, 210]
  diff = [0, 25, -7, 32, 25, 15]

  fig, ax1 = plt.subplots(figsize=(7, 4))
  ax1.bar(months, sales, color="#4C78A8", alpha=0.8, label="売上（万円）")
  ax1.set_title("上半期の月別売上と前月差")
  ax1.set_xlabel("月")
  ax1.set_ylabel("売上（万円）")
  ax1.grid(axis="y", linestyle="--", alpha=0.4)

  ax2 = ax1.twinx()
  ax2.plot(months, diff, color="#E45756", marker="o", linewidth=2, label="前月差（万円）")
  ax2.axhline(0, color="gray", linewidth=0.8, linestyle=":")
  ax2.set_ylabel("前月差（万円）")

  lines1, labels1 = ax1.get_legend_handles_labels()
  lines2, labels2 = ax2.get_legend_handles_labels()
  ax1.legend(lines1 + lines2, labels1 + labels2, loc="upper left")
  plt.tight_layout()
  plt.show()
  ```
- **Cell 3 (Markdown)**: グラフの文字化けやマイナス記号の崩れがないことの確認ポイント、および画像保存したい場合は `fig.savefig("sample_graph.png", dpi=150)` と書くだけでノートブックフォルダに自動保存される旨のワンポイントヒント。

#### (c) `03_pandas_and_csv.ipynb` — pandas 表データ作成・CSV 書き出し＆読み直し
- **使用パッケージ**: `pandas`（§7.2 により既定プリロード済み）
- **Cell 1 (Markdown)**: `# 03. pandas で表データを作り CSV に保存・読み込みする` / カレントディレクトリ直下にファイル名だけで保存すると、セル実行後にホスト PC のノートブックフォルダへ自動同期されることを説明（サブフォルダではなく単純ファイル名で書くルールを明記）。
- **Cell 2 (Code)** — DataFrame の作成・集計・HTML テーブル表示:
  ```python
  import pandas as pd

  df = pd.DataFrame({
      "商品名": ["コーヒー", "緑茶", "サンドイッチ", "ケーキ"],
      "単価": [350, 200, 480, 520],
      "販売数": [42, 35, 28, 19],
  })
  df["売上金額"] = df["単価"] * df["販売数"]

  print(f"合計売上: {df['売上金額'].sum():,}円")
  df
  ```
- **Cell 3 (Markdown)**: `## CSV ファイルへ保存して読み直す` / Excel で開いても文字化けしにくい `utf-8-sig` で `sample_sales.csv` を出力する説明。
- **Cell 4 (Code)** — CSV 書き出し（相対パス・カレント直下）と読み戻し検証:
  ```python
  csv_name = "sample_sales.csv"
  df.to_csv(csv_name, index=False, encoding="utf-8-sig")
  print(f"保存しました: {csv_name}")

  loaded = pd.read_csv(csv_name, encoding="utf-8-sig")
  print(f"読み直し件数: {len(loaded)} 行")
  loaded
  ```
- **Cell 5 (Markdown)**: 確認ポイント — 「セル実行後、左のファイル一覧に `sample_sales.csv` が自動で現れます。メニュー『ファイル → ノートブックフォルダを開く』からエクスプローラーで実ファイルを確認でき、Excel でも開けます。」

#### (d) `04_file_read_write.ipynb` — ノートブックフォルダ内でのテキストファイル読み書き
- **使用パッケージ**: 標準ライブラリ (`pathlib`, `datetime`) のみ
- **Cell 1 (Markdown)**: `# 04. ノートブックフォルダでのファイル読み書き` / Python から作成したテキストファイルが自動同期でホスト PC のノートブックフォルダへ保存される流れ、および同期の制約（カレントディレクトリ直下の単純ファイル名を使う・サブフォルダは同期対象外・20 MB 上限）を平易に説明。
- **Cell 2 (Code)** — テキストファイルの作成と追記（カレント直下の相対パス）:
  ```python
  from pathlib import Path
  from datetime import datetime

  memo_path = Path("sample_memo.txt")
  now = datetime.now().strftime("%Y-%m-%d %H:%M:%S")

  memo_path.write_text(
      f"JupyterSandbox メモ\n作成日時: {now}\n1行目: 日本語テキストの保存テスト\n",
      encoding="utf-8",
  )

  with memo_path.open("a", encoding="utf-8") as f:
      f.write("2行目: 追記した内容も自動でホストへ同期されます。\n")

  print(f"書き込み完了: {memo_path.name} ({memo_path.stat().st_size} bytes)")
  ```
- **Cell 3 (Code)** — 読み戻しとカレントフォルダ内のファイル一覧確認:
  ```python
  content = memo_path.read_text(encoding="utf-8")
  print("--- ファイル内容 ---")
  print(content)

  print("--- 作業フォルダ内のファイル一覧 ---")
  for p in sorted(Path(".").iterdir(), key=lambda x: x.name):
      print(" -", p.name)
  ```
- **Cell 4 (Markdown)**: 確認ポイント — 「実行完了後、左のファイル一覧およびホストのノートブックフォルダに `sample_memo.txt` が作成されます。外部エディタでノートブックフォルダに新しいファイルを置いた場合は、セル実行時またはカーネル再起動時に Python からも `Path("ファイル名").read_text(encoding="utf-8")` で読み込めます（既存ファイルを外部で書き換えた場合はカーネル再起動で最新内容が取り込まれます）。」

---

## 8. 巨大出力への耐性（実地調査と対策設計）

本節は所有者の確認項目（移行のブロッカーではない）として、同梱 JupyterLite ビルドの実環境・実スキーマを調査した上で、巨大出力（数 MB 級テキスト、多数の図、大きな表）による WebView フリーズ／クラッシュへの対策を設計する。

### 8.1 ローカル環境の実測バージョン

本リポジトリの `.venv` (`uv pip list`) および生成済み `jupyterlite/` ビルド成果物から確認した実バージョンは以下のとおり：

| コンポーネント | 実測バージョン | 確認元 |
| :--- | :--- | :--- |
| **`jupyterlite-core`** | `0.8.4` | `uv pip list` / `jupyterlite/jupyter-lite.json` (`appVersion`) |
| **`jupyterlite-pyodide-kernel`** | `0.8.5` | `uv pip list` / `pyodide_kernel-0.8.5-py3-none-any.whl` |
| **`@jupyterlab/application` (JupyterLab)** | `4.6.4` | `uv pip list` / `jupyterlite/lab/package.json` / `jupyterlite/jupyter-lite.json` |
| **`@jupyter-notebook/application`** | `7.6.3`（スキーマのみ同梱、`lab` アプリには未ロード） | `jupyterlite/jupyter-lite.json` / `jupyterlite/lab/package.json` |
| **Pyodide / Python** | `314.0.5` / `Python 3.14.2` | `jupyter_lite_config.json` / `RESULTS.md` |
| **ビルド対象アプリ** | `["lab"]` のみ | `jupyter_lite_config.json` (`LiteBuildConfig.apps`) |

---

### 8.2 JupyterLab の `settingsOverrides` をこのビルドへ焼き込む手段

`jupyterlite_core/addons/settings.py`、`jupyterlite_core/addons/lite.py`、`jupyterlite/config-utils.js`、`jupyterlite/build/4191.1c0a36b.js`、`tauri-spike/src-tauri/src/server.rs` の実コードを裏取りした結果、本ビルドで JupyterLab プラグイン設定既定値を反映する経路は以下の 2 層（＋ユーザー変更層）となる。

#### (A) ビルド時焼き込み（推奨：製品全体の既定ガードレール）
1. **`overrides.json`（`SettingsAddon` 経由・推奨）**:
   - リポジトリルート（`LiteBuildConfig` の既定 `lite_dir = "."`）に `overrides.json`（または `lab/overrides.json`）を配置する。
   - `npm run build:jupyter`（`uv run jupyter lite build --config jupyter_lite_config.json`）実行時、`jupyterlite_core.addons.settings.SettingsAddon` が `pre_build` で `jupyterlite/overrides.json` へコピーし、`post_build` の `patch_one_overrides()` で `jupyterlite/jupyter-lite.json` の `jupyter-config-data.settingsOverrides` へ自動マージする。
   - さらに `uv run jupyter lite check` 実行時に `check_one_lite_file()` が各プラグインの実 JSON Schema に対して設定値をバリデーションできる（タイポ防止）。
   - ※補足：`jupyter_lite_config.json` 自体はビルドツール（`LiteBuildConfig` / `PyodideAddon` / `PipliteAddon`）の設定ファイルであり、JupyterLab 拡張の `settingsOverrides` を直接書く場所ではない。一方、ルートに `jupyter-lite.json` を置いて `LiteAddon` にマージさせることも技術的には可能だが、`SettingsAddon` による `overrides.json` のほうがスキーマ検証が効き管理も明快である。
2. **`server.rs` との共存性**:
   - 現行 `src-tauri/src/server.rs` の `handle_jupyter_lite_json()`（L189〜192）は、`jupyter-lite.json` を読み込んで `settingsOverrides["@jupyterlite/pyodide-kernel-extension:kernel"]` のみを差し替え、**他プラグイン（`@jupyterlab/notebook-extension:tracker` 等）のエントリはそのまま保持して配信する**。
   - したがって、ビルド時に `overrides.json` 経由で焼き込んだ `settingsOverrides` は現行 `server.rs` のままでも壊れずそのまま有効になる。

#### (B) 実行時オーバーライド（`<data_dir>/settings/overrides.json` → `server.rs` マージ）
- §3.2 注1 で挙げた `server.rs` への `<data_dir>/settings/overrides.json` マージを実装すると、以下の 3 段階の優先順位が成立する：
  1. **ビルド焼き込み `overrides.json`**（製品全体の安全既定値）
  2. **`<data_dir>/settings/overrides.json`**（実行時 `server.rs` が `settingsOverrides` 上へプラグイン単位で上書き）
  3. **ブラウザ IndexedDB (`JupyterLite Storage`)**（ユーザーが JupyterLab の設定エディタ UI で明示変更した値）

#### 実コードから判明した 2 つの重要仕様（落とし穴）
`jupyterlite/build/4191.1c0a36b.js` の実実装：
```js
r = JSON.parse(u.PageConfig.getOption("settingsOverrides") || "{}"),
o.override = function(e) {
  if (r[e.id])
    for (let [t, s] of (e.schema.properties || (e.schema.properties = {}), Object.entries(r[e.id] || {})))
      e.schema.properties[t].default = s;
  return e
}
```
1. **未定義キーは `TypeError` を起こす**: `e.schema.properties[t].default = s` に存在チェックがないため、スキーマに存在しないキー名を `overrides.json` に書くとプラグイン設定ロードが例外で失敗する。**実スキーマで裏取りしたキーのみ記述し、`jupyter lite check` で検証することが必須**。
2. **「スキーマ既定値の上書き」であり既存 IndexedDB 設定は上書きしない**: 既にユーザーが設定 UI から明示保存した項目は IndexedDB 側が勝つ。新規環境・未変更項目に対して即座に効く。

---

### 8.3 実スキーマ裏取り済みの出力・レンダリング制御キー一覧

`jupyterlite/build/schemas/` 内の実 JSON Schema ファイルから確認した、巨大出力・巨大ノートブックのレンダリング負荷に関わる設定キーの正確な仕様は以下のとおり：

| プラグイン ID | スキーマファイル | キー名 | 型 / 許容値 | 現行デフォルト | 効果と評価 |
| :--- | :--- | :--- | :--- | :---: | :--- |
| **`@jupyterlab/notebook-extension:tracker`** | `jupyterlite/build/schemas/@jupyterlab/notebook-extension/tracker.json` | **`maxNumberOutputs`** | `number` (`0` = 無制限) | **`50`** | 1 セル内で描画する**出力アイテム数**の上限。超過分は DOM に描画せず `TrimmedOutputs` 通知（「残りを表示」クリックで展開）に畳む。ループ内で数十〜数百回の `display()` や `plt.show()` を出すケースに直効する。**推奨: `20`〜`30`**。 |
| **`@jupyterlab/notebook-extension:tracker`** | 同上 | **`windowingMode`** | `string`<br>`"defer"` \| `"full"` \| `"none"` \| `"contentVisibility"` | **`"contentVisibility"`** | 画面外セルの描画抑制モード。JupyterLab 4.6.4 の既定はすでに **`"contentVisibility"`**（CSS `content-visibility` によるオフスクリーン描画スキップ）。さらに強いメモリ抑制が必要な場合は **`"full"`**（画面外セルを DOM からアンマウント）があるが、DOM 検索や一部拡張との副作用がある。**推奨: 既定 `"contentVisibility"` を維持**（超大型ノートブック多用時のみ `"full"` へ切替検討）。 |
| **`@jupyterlab/notebook-extension:tracker`** | 同上 | **`overscanCount`** | `number` (`minimum: 1`) | **`1`** | `windowingMode: "full"` 時にビューポート上下に余分に描画するセル数。既定 `1` で最小のため変更不要。 |
| **`@jupyterlab/notebook-extension:tracker`** | 同上 | **`showMinimap`** | `boolean` | **`false`** | ノートブックのミニマップ（仮想スクロールバー）表示。巨大ノートブックでは描画負荷になるため既定 `false` 維持が妥当。 |
| **`@jupyterlab/notebook-extension:tracker`** | 同上 | **`pasteCodeCellsWithoutOutput`** | `boolean` | **`false`** | コードセルをコピー＆ペーストする際に出力を省く設定。巨大出力セルの誤複製を防ぐ補助策（任意で `true` 検討）。 |
| **`@jupyterlab/application-extension:shell`** | `jupyterlite/build/schemas/@jupyterlab/application-extension/shell.json` | **`hiddenMode`** | `string`<br>`"display"` \| `"scale"` \| `"contentVisibility"` | **`"display"`** | ドックパネル内の非表示タブの隠蔽方式。スキーマ説明上 `"contentVisibility"` は Chromium 系（Windows WebView2）でタブ切替負荷を下げる効果があるが非 Chromium（Linux WebKitGTK）非対応と明記されているため、**既定 `"display"` 維持**を推奨。 |
| **`@jupyterlab/filebrowser-extension:browser`** | `jupyterlite/build/schemas/@jupyterlab/filebrowser-extension/browser.json` | **`maxAutoOpenSizeMB`** | `number` | **`50`** | ファイルアップロード時に自動オープンするファイルサイズ上限（MB）。巨大ファイルの誤自動オープン防止に利用可能（例: `10`〜`20` MB）。 |

#### 裏取りで判明した「本ビルドでは無効なキー」（誤適用防止）
- **`@jupyter-notebook/notebook-extension:scroll-output` の `autoScrollOutputs`** (`boolean`, default `true`):
  - `jupyterlite/build/schemas/@jupyter-notebook/notebook-extension/scroll-output.json` 自体は存在するが、`jupyterlite/lab/package.json` の `jupyterlab.extensions` に `@jupyter-notebook/notebook-extension` は含まれておらず、`jupyterlite/build/lab/bundle.js` にも `scroll-output` プラグインはロードされていない（`apps: ["lab"]` のため）。
  - したがって `overrides.json` に `autoScrollOutputs` を書いても **JupyterLab 上では一切機能しない**（JupyterLab ではセル単位の「出力のスクロールを有効化 (`notebook:toggle-output-scrolling`)」が手動コマンドとして提供されている）。

---

### 8.4 設定だけでは防げない限界と多層対策の推奨方針

#### 実コード確認で見えた限界（設定の「穴」）
1. **`maxNumberOutputs` は「出力アイテム数」の上限であり、単一出力のサイズ上限ではない**（`jupyterlite/build/jlab_core.a86436d.js` で確認）:
   - `for i in range(500_000): print(i)` のような連続 `stdout` 出力は 1 つの `stream` 出力モデルに連結されるため、`maxNumberOutputs: 20` でも **数 MB の単一テキストノードがそのまま DOM に描画** され、WebView が固まり得る。
   - 同様に、単一の巨大 HTML 表（例: `pd.set_option("display.max_rows", None)` での数万行 DataFrame）や超高解像度 PNG/SVG 単発出力も 1 アイテム扱いとなる。
2. **`pyodide_kernel 0.8.5` の `LiteStream.write()` に流量・サイズ上限がない**（`pyodide_kernel/display.py` で確認）:
   - `LiteStream.write(text)` は呼び出しごとに無制限に `publish_stream_callback(self.name, text)` を発火する。

#### 段階的な対策方針（移行のブロッカーにせず、効果対コスト順に適用）

1. **フェーズ A（最小変更・移行 PR または直後に適用可能）— `overrides.json` によるビルド時焼き込み**:
   リポジトリルートに以下内容の `overrides.json` を配置し、`npm run build:jupyter` で焼き込む（`uv run jupyter lite check` でスキーマ検証）：
   ```json
   {
     "@jupyterlab/notebook-extension:tracker": {
       "windowingMode": "contentVisibility",
       "maxNumberOutputs": 20,
       "showMinimap": false
     },
     "@jupyterlab/filebrowser-extension:browser": {
       "maxAutoOpenSizeMB": 20
     }
   }
   ```
   - 効果: 多数出力（ループ内プロット・多数 `display()`）による DOM 爆発と、巨大ファイル誤自動オープンをゼロ副作用で抑止。
2. **フェーズ B（任意フォローアップ・単一巨大 `stdout` 対策）— `preload-extension` でのカーネル側ガード**:
   - `packages/preload-extension/src/index.ts` の `_sandbox_auto_preload()` 内で、以下をオプション検討する：
     - **単一セルあたり `stdout` / `stderr` 出力バイト上限ラッパー**: `sys.stdout.write` を軽量ラップし、1 セル実行あたりの累積出力が上限（例: 512 KiB〜1 MiB）を超えた時点で以降の出力を破棄し、`"\n... [出力が大きすぎるため省略しました。ファイルへ書き出して確認してください] ...\n"` を 1 回だけ出して `pre_run_cell` フックでカウンタをリセットする（Worker→Main 間の `postMessage` 飽和と DOM フリーズの双方を根本遮断できる）。
     - **pandas 表示上限の確認**: `pandas` 標準既定（`max_rows=60`, `max_columns=20`）を維持し、必要ならサンプルやドキュメントで `df.head()` の利用を推奨する。
3. **フェーズ C（運用・ドキュメント連携）**:
   - `docs/references/troubleshooting.md`（§6.2）に、長大出力時の右クリックメニュー「出力のスクロールを有効化」、出力クリア（`Edit → Clear Outputs of All Cells`）、および万一 UI が重くなった場合の「表示 → 再読み込み」による復旧手順（ノートブック本体は `HostDrive` 経由でホストに保存されているため再読み込みで安全に復帰可能）を明記する。
