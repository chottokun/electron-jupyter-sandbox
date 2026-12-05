---
type: Playbook
title: OSS配布における信頼性確保 & リリースガイド
description: 高額な商用コード署名証明書を購入せずに、信頼性を担保する3大アプローチ、CI自動化フロー、およびSmartScreen対応手順。
tags:
  - release
  - security
  - trust
  - packaging
  - github-actions
  - playbook
status: stable
generated:
  by: agent:antigravity
  at: '2026-08-30T03:00:00Z'
---

# OSS配布における信頼性確保 & リリースガイド

個人やコミュニティ主導のOSSプロジェクトでは、高額な商用EV/OVコード署名証明書を購入せずに、「ビルド来歴の透明性」「OSS向け無償署名/検証基盤」「パッケージマネージャー活用」によって信頼性を担保するのが現実的かつ標準的なアプローチです。

---

## 🛡️ OSS配布における信頼性確保の3大アプローチ

| アプローチ | 具体的な手法 | コスト / メリット |
| --- | --- | --- |
| **OSS向け無償コード署名** | **SignPath Foundation**（オープンソース支援プログラム）の審査を受け、無料の署名サービスをGitHub Actionsに統合する。 | **無料**。SmartScreenの警告を根本から解消・軽減できる。 |
| **ビルド来歴証明（Provenance）** | GitHub Actionsの **Artifact Attestations**（SLSA準拠）を利用し、リポジトリのCIから直接ビルドされた改ざんのないバイナリであることを署名・証明する。 | **無料**。CLIやGitHub上で誰でもソースコードとバイナリの一致を検証可能。 |
| **公式リポジトリ経由の配布** | **Windows Package Manager (`winget`)** や **Scoop** の公式マニフェストに登録する。 | **無料**。パッケージマネージャー側の自動検証を通ることで、ユーザーへの信頼性が向上する。 |

---

## 🚀 推奨されるGitHub Actions自動化フロー

### 1. タグトリガーによる自動ビルド & パッケージング
`v*.*.*` タグのプッシュをトリガーに、Windows環境のランナー上で Tauri CLI（`tauri build --bundles nsis`）およびポータブル版組立てスクリプト（`scripts/package_windows_portable.ps1`）を実行し、インストーラー（`JupyterSandbox-<version>-windows-setup.exe`）およびポータブル版（`JupyterSandbox-<version>-windows-portable.zip`）を生成します。

### 2. ローカル Defender スキャン・チェックサム生成・SLSA 署名

1. **Microsoft Defender CLI スキャン**: Windows ランナー上の `MpCmdRun.exe` で成果物（`dist` ディレクトリ）を直接スキャンし、マルウェア混入を事前に防御します。
2. **SHA-256 チェックサム生成**: 各成果物のハッシュ値を計算して `SHA256SUMS.txt` を自動生成し、Release アセットとして添付します。
3. **SLSA Provenance (Artifact Attestations)**: GitHub公式の OIDC 署名機構（`actions/attest-build-provenance`）を用いて、CIビルドの真正性を暗号学的に証明・記録します。

### 3. GitHub Releases への公開

* インストーラー（`JupyterSandbox-<version>-windows-setup.exe`）
* ポータブル版（解凍するだけで動く `JupyterSandbox-<version>-windows-portable.zip`）
* `SHA256SUMS.txt`
* リリースノート（SLSA Provenance 検証手順、PowerShell ハッシュ検証コマンド、SmartScreen 注意事項）

---

## 📋 メンテナー向けリリース時運用チェックリスト

未署名または新規署名のOSSバイナリでは、Windows SmartScreenによる警告画面が表示される場合があります。リリース時にはメンテナーが以下の運用手順を実施することを推奨します。

### 1. ユーザー向けガイドの確認・周知
* READMEやリリースノートに、初回起動手順（「詳細情報」→「実行」）およびPowerShellハッシュ検証手順（`Get-FileHash`）が記載されていることを確認します。

```powershell
Get-FileHash .\JupyterSandbox-<version>-windows-setup.exe -Algorithm SHA256
```


### 3. Microsoftへの誤検知申請（False Positive Submission）手順
新規リリース直後、必要に応じて以下の手順で Microsoft にバイナリを送信し、安全判定を促進させます。
1. **申請フォームにアクセス**: [Microsoft Security Intelligence 誤検知申請ポータル](https://www.microsoft.com/en-us/wdsi/filesubmission) にアクセスします。
2. **ファイル送信**: 「Software Developer」を選択し、生成されたビルドバイナリ（`.exe`）を添付して送信します。
3. **反映の確認**: 数日以内に Windows Defender / SmartScreen での安全判定が更新されます。

