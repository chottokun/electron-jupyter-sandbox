# Phase 2 Design — ElectronApp shim, menu/dialogs, network policy, single instance

## Enumerated ElectronApp surface (from src/preload.js, src/main.js, packages/host-drive-extension/src/index.ts)
- openFile(): invoke dialog:openFile -> {filename,path,content}|null. No in-repo caller found outside preload.
- saveFile(defaultName,data): invoke dialog:saveFile {defaultName,data} -> {success,filePath?}. No in-repo caller found.
- onFileImported(cb): event app:file-imported {fileNames,openFile?}; returns unsubscribe. Used by host-drive: refresh file browser, openOrReveal(openFile).
- onRequestExportData(cb): event app:request-export-data {targetPath}. Used by host-drive: resolve current doc, save if dirty, drive.get(content), then completeExportFile.
- completeExportFile(targetPath,content,format): invoke dialog:completeExportFile -> writes text utf8 or base64-decoded binary; {success,filePath|error}.
- isElectron: true (boolean flag).
Menu-side flows in main.js/menu.js: import (open dialog multi, filters ipynb/py/csv/xlsx/xls/docx/pptx/pdf/json/txt/md, copy into notebooks dir with _N dedupe, emit file-imported), export (save dialog default notebook.ipynb, emit request-export-data), change data dir (open directory dialog, save config, prompt relaunch), open notebooks/data/settings/log folders via shell.openPath, preload-package checkboxes + presets writing config.json, external-network toggle only when policy configurable.

## Proposed Tauri mapping
1. Shim via WebviewWindowBuilder initialization_script, using window.__TAURI__.core.invoke and window.__TAURI__.event.listen (app.withGlobalTauri=true in tauri.conf.json). isElectron:false, isTauri:true, isTauriSpike:true (truthful; only host-drive consumes the object and it only feature-checks the functions).
2. Rust commands (main process, tauri-plugin-dialog blocking dialogs):
   - ejs_open_file -> Option<{filename,path,content}> (utf8 read, mirrors Electron)
   - ejs_save_file{defaultName,data} -> {success,filePath}
   - ejs_complete_export_file{targetPath,content,format} -> {success,filePath|error}; base64 decode when format==base64. Guard: targetPath must be absolute.
3. Native menu (tauri menu API): File: Open notebooks folder (xdg-open), Import (Ctrl+O), Export (Ctrl+Shift+S), Quit; Edit: predefined undo/redo/cut/copy/paste/selectAll; View: Reload (eval location.reload), fullscreen predefined; Library: preload checkboxes for the same package list + 3 presets, persisted to config.json via existing config module extended with allowExternalNetwork/preload mutation helpers, menu rebuilt after change; Settings: change data dir (dialog, write config.json, emit ejs:restart-hint event / dialog message via plugin message), open folders; Help: About message with version+dataDir.
   Import/export implemented in Rust mirroring main.js exactly (filters, dedupe _N, first .ipynb as openFile), then window.emit app:file-imported / app:request-export-data so the unmodified host-drive extension works.
4. Network policy: policy.json in main repo is {configurable:false} = STRICT (src/policy.js). Decision: Tauri shell hard-enforces STRICT: (a) WebviewWindowBuilder.on_navigation allows only 127.0.0.1/localhost/about/data/blob, blocks+logs others; (b) Rust server CSP already mirrors server.js strict variant (connect/script/img-src without *); (c) no network toggle in menu, menu shows disabled STRICT item. Basis: WebKitGTK has no webRequest equivalent; navigation+CSP is the closest layered equivalent; subresource fetches to external origins are denied by CSP connect-src/img-src/script-src. Residual gap vs Electron: non-CSP-covered channels (e.g. DNS, websocket via allowed blob workers still bound by connect-src) — recorded, not claimed equivalent.
5. Single instance: tauri-plugin-single-instance; second launch focuses existing window. Shutdown: server is in-process threads; process exit ends it (Electron closed HTTP server on will-quit; equivalent because threads are not detached daemons — verify no orphan port after exit).
6. Config: extend Rust AppConfig with allow_external_network (ignored under STRICT except logged), window bounds persistence deferred (recorded gap).
