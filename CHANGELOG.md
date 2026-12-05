# Changelog

## [3.1.0](https://github.com/chottokun/jupyter-sandbox/compare/v3.0.0...v3.1.0) (2026-12-05)


### Features

* add agent bridge extension and preload completion signal (agent lane phase 1) ([a57fd6c](https://github.com/chottokun/jupyter-sandbox/commit/a57fd6c39fa941830ac2cda6c914b5937f22e408))
* add headless agent runner CLI with session support (agent lane phase 1) ([328a07b](https://github.com/chottokun/jupyter-sandbox/commit/328a07bb4fe9bf2352b132a17e39edc799debf23))
* add per-cell kernel stdout/stderr caps and EJS_NO_SEED (agent lane phase 0) ([4c6dbbc](https://github.com/chottokun/jupyter-sandbox/commit/4c6dbbcc1c283c04cd49b8279227dd7849ddda7b))
* agent lane phase 0 - kernel stdout/stderr caps and seed suppression ([94f8a18](https://github.com/chottokun/jupyter-sandbox/commit/94f8a18194243faea8b5a63e9d692a75a7a230ae))
* agent lane phase 1 - headless runner CLI, agent bridge, and docs ([11bee6e](https://github.com/chottokun/jupyter-sandbox/commit/11bee6ebf01b5698ae199ba423df9d4b1da36a22))


### Dependencies & Build

* **deps:** bump dompurify from 3.4.17 to 3.5.1 ([5217aae](https://github.com/chottokun/jupyter-sandbox/commit/5217aae2d04ed72c00352f3311d4329fbfa6b5a7))


### Documentation

* add agent lane API reference and agent guide ([383930c](https://github.com/chottokun/jupyter-sandbox/commit/383930c1d094e891089b43cdbafd0828053cce41))
* add agent lane architecture design ([f908235](https://github.com/chottokun/jupyter-sandbox/commit/f90823561a273a805af15ec3fd71f25dcbb3d526))
* approve agent lane design; add CLI cell sessions, correction use case, docs deliverables ([89e8d2a](https://github.com/chottokun/jupyter-sandbox/commit/89e8d2acb160fe4f08616d75da755bffa64f8f1f))
* update repository links to jupyter-sandbox ([872a755](https://github.com/chottokun/jupyter-sandbox/commit/872a755e9e38462f5e09ff709cdf3b90ad7c710d))
* update repository links to jupyter-sandbox ([9a99baa](https://github.com/chottokun/jupyter-sandbox/commit/9a99baadf536cb5004614bd9c3f26b4245235438))
* update repository links to jupyter-sandbox ([aa8e4f9](https://github.com/chottokun/jupyter-sandbox/commit/aa8e4f9b6173401c6bd5a95c1248e7ee99e40c08))

## [3.0.0](https://github.com/chottokun/jupyter-sandbox/compare/v2.1.0...v3.0.0) (2026-12-05)


### Features

* adopt JupyterSandbox identity with legacy data compatibility ([cc70c7d](https://github.com/chottokun/jupyter-sandbox/commit/cc70c7d482de857e84182b2a11ca1fec9bcafc8c))
* **server,contents:** reload config dynamically and implement copy_from ([110cbf4](https://github.com/chottokun/jupyter-sandbox/commit/110cbf4d27b82a327be83fe5747f5b064277b002))


### Bug Fixes

* **deps:** clear remaining npm audit vulnerabilities ([d1e0313](https://github.com/chottokun/jupyter-sandbox/commit/d1e0313e127b18a8b489c1a452b8ef49575bb87b))
* **deps:** Dependabot が更新できない glob / katex / sanitize-html を overrides で解決 ([cfa458d](https://github.com/chottokun/jupyter-sandbox/commit/cfa458d1c1f4372d8fe133d4037d0c2c5b52ebf3))
* **deps:** resolve Dependabot security updates for glob, katex, sanitize-html ([3c0ddbf](https://github.com/chottokun/jupyter-sandbox/commit/3c0ddbf483158c9c3daf340975675d6c699da1ba))
* restore automatic Japanese font registration in preload extension ([8ced153](https://github.com/chottokun/jupyter-sandbox/commit/8ced153f4b14f264027a441cc38c3809559e9803))


### Code Refactoring

* relocate Tauri shell to repository root layout ([a7ffedc](https://github.com/chottokun/jupyter-sandbox/commit/a7ffedc62a4675d53c3f73c94e7e481178a458c4))


### Continuous Integration

* formalize Tauri build and release workflows ([445eea7](https://github.com/chottokun/jupyter-sandbox/commit/445eea7f13d3bfe5aaab2339dbbfd2dcccbdeb90))


### Documentation

* record production migration results, stress test, and future items ([3d5db97](https://github.com/chottokun/jupyter-sandbox/commit/3d5db971b247addaa5d66ecfd3a9a8ef29d6a415))
* update B-tier docs for Tauri 2, archive Electron review, and clean win-extras ([0e600a4](https://github.com/chottokun/jupyter-sandbox/commit/0e600a48369988fd2324d2680d91d9139d334fe9))
* update README and core architecture docs for Tauri 2 ([86578af](https://github.com/chottokun/jupyter-sandbox/commit/86578af8586d00f15cdfd81409f000558ca21e35))


### Miscellaneous Chores

* designate 3.0.0 as the next release ([5e778c2](https://github.com/chottokun/jupyter-sandbox/commit/5e778c2e74fd4af603d35e40ed8d3915d059d841))

## [2.1.0](https://github.com/chottokun/electron-jupyter-sandbox/compare/v2.0.1...v2.1.0) (2026-11-21)


### Features

* add bidirectional file sync, native import/export IPC, AI context copy, and UX presets ([7390214](https://github.com/chottokun/electron-jupyter-sandbox/commit/73902146639fb2d6e0e2e9c846b5b0f7266a3a75))


### Continuous Integration

* **release:** automate version bump and release PR creation with Release Please ([a58fae5](https://github.com/chottokun/electron-jupyter-sandbox/commit/a58fae532cfa7250e104705b7929f439334601b6))
