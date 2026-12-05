Here is the concrete, unit-level implementation plan for all three fixes.

---

## FIX 1: Windows Console Window Suppression + File Logging

### Files to Change
- **New:** `tauri-spike/src-tauri/src/log.rs`
- **Modify:**
  - [main.rs](file:///mnt/hdd/shauna/ejs-tauri-spike/tauri-spike/src-tauri/src/main.rs)
  - [config.rs](file:///mnt/hdd/shauna/ejs-tauri-spike/tauri-spike/src-tauri/src/config.rs)
  - [server.rs](file:///mnt/hdd/shauna/ejs-tauri-spike/tauri-spike/src-tauri/src/server.rs)
  - [menu.rs](file:///mnt/hdd/shauna/ejs-tauri-spike/tauri-spike/src-tauri/src/menu.rs)
  - [bridge.rs](file:///mnt/hdd/shauna/ejs-tauri-spike/tauri-spike/src-tauri/src/bridge.rs)
  - ([contents.rs](file:///mnt/hdd/shauna/ejs-tauri-spike/tauri-spike/src-tauri/src/contents.rs) has no `println!`/`eprintln!` sites; no changes needed. [Cargo.toml](file:///mnt/hdd/shauna/ejs-tauri-spike/tauri-spike/src-tauri/Cargo.toml) already includes `chrono` with `clock` + `std` features; no new dependencies needed.)

### Concrete Code-Level Changes

#### 1. Suppress Windows console window in [main.rs](file:///mnt/hdd/shauna/ejs-tauri-spike/tauri-spike/src-tauri/src/main.rs#L1-L6)
Add at line 1 (crate root) and declare `mod log;`:
```rust
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bridge;
mod config;
mod contents;
mod log;
mod menu;
mod server;
```

#### 2. Minimal logger module (`tauri-spike/src-tauri/src/log.rs`)
- **Log path:** `<dataDir>/logs/app.log` (matches [menu.rs](file:///mnt/hdd/shauna/ejs-tauri-spike/tauri-spike/src-tauri/src/menu.rs#L424) and [menu.rs](file:///mnt/hdd/shauna/ejs-tauri-spike/tauri-spike/src-tauri/src/menu.rs#L492)).
- **Rotation scheme (concrete numbers):**
  - `MAX_LOG_BYTES: u64 = 5 * 1024 * 1024` (5 MiB per file)
  - `MAX_LOG_BACKUPS: usize = 3` (`app.log.1`, `app.log.2`, `app.log.3` → max ~20 MiB total)
  - **Why size-based rotation over startup truncation:** Preserves logs from a crashed previous run when the user restarts to inspect `app.log`. At ~100 bytes per HTTP request line, 5 MiB holds ~50,000 requests before rotating.
  - **High-frequency server log performance:** Track `bytes_written: u64` in memory (initialized from existing file length on open) inside the mutex rather than calling `fs::metadata()` on every request. Write each formatted line in a single `write_all` call to `File` (unbuffered `File` avoids lost lines on crash and ensures `app.log` is immediately readable from the menu).
- **Tee behavior (Linux harness compatibility):**
  - Write the **raw, unprefixed message** to `stdout` (`info`) or `stderr` (`error`) so test harnesses parsing `EJS_SERVER_URL=http://127.0.0.1:<port>` on Linux see byte-for-byte identical console output.
  - Write the **timestamped line** `[2026-12-05T02:46:05.123Z] [INFO] <msg>\n` (UTC via `chrono::Utc::now()`) to `app.log`.
  - Safe to call before `log::init()` (falls back to console-only without panicking).

```rust
use chrono::Utc;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

pub const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024; // 5 MiB
pub const MAX_LOG_BACKUPS: usize = 3;

static LOGGER: OnceLock<Mutex<FileLogger>> = OnceLock::new();

pub struct FileLogger {
    path: PathBuf,
    file: Option<File>,
    bytes_written: u64,
    max_bytes: u64,
    max_backups: usize,
}

impl FileLogger {
    pub fn open(path: PathBuf, max_bytes: u64, max_backups: usize) -> io::Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let existing_len = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let mut logger = Self {
            path,
            file: None,
            bytes_written: existing_len,
            max_bytes,
            max_backups,
        };
        if logger.bytes_written >= logger.max_bytes {
            logger.rotate()?;
        } else {
            logger.open_append()?;
        }
        Ok(logger)
    }

    fn open_append(&mut self) -> io::Result<()> {
        let f = OpenOptions::new().create(true).append(true).open(&self.path)?;
        self.file = Some(f);
        Ok(())
    }

    fn backup_path(&self, index: usize) -> PathBuf {
        let mut os = self.path.as_os_str().to_os_string();
        os.push(format!(".{index}"));
        PathBuf::from(os)
    }

    fn rotate(&mut self) -> io::Result<()> {
        // Close handle first (required on Windows before renaming).
        self.file = None;
        if self.max_backups > 0 {
            let oldest = self.backup_path(self.max_backups);
            let _ = fs::remove_file(&oldest);
            for i in (1..self.max_backups).rev() {
                let src = self.backup_path(i);
                let dst = self.backup_path(i + 1);
                if src.exists() {
                    let _ = fs::rename(&src, &dst);
                }
            }
            if self.path.exists() {
                let _ = fs::rename(&self.path, self.backup_path(1));
            }
        }
        let f = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&self.path)?;
        self.file = Some(f);
        self.bytes_written = 0;
        Ok(())
    }

    pub fn write_entry(&mut self, level: &str, msg: &str) {
        let ts = Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ");
        let line = format!("[{ts}] [{level}] {msg}\n");
        let len = line.len() as u64;
        if self.bytes_written + len > self.max_bytes {
            let _ = self.rotate();
        }
        if let Some(f) = self.file.as_mut() {
            if f.write_all(line.as_bytes()).is_ok() {
                self.bytes_written += len;
            }
        }
    }
}

pub fn init(data_dir: &Path) {
    let log_path = data_dir.join("logs").join("app.log");
    match FileLogger::open(log_path, MAX_LOG_BYTES, MAX_LOG_BACKUPS) {
        Ok(logger) => {
            let _ = LOGGER.set(Mutex::new(logger));
        }
        Err(e) => {
            eprintln!("failed to initialize file logger: {e}");
        }
    }
}

fn append_file(level: &str, msg: &str) {
    if let Some(lock) = LOGGER.get() {
        if let Ok(mut guard) = lock.lock() {
            guard.write_entry(level, msg);
        }
    }
}

pub fn info(msg: &str) {
    println!("{msg}");
    append_file("INFO", msg);
}

pub fn error(msg: &str) {
    eprintln!("{msg}");
    append_file("ERROR", msg);
}

#[macro_export]
macro_rules! log_info {
    ($($arg:tt)*) => {
        $crate::log::info(&format!($($arg)*))
    };
}

#[macro_export]
macro_rules! log_error {
    ($($arg:tt)*) => {
        $crate::log::error(&format!($($arg)*))
    };
}
```

#### 3. Init timing & complete call-site inventory
Initialize immediately after `RuntimePaths::resolve()` in [main.rs](file:///mnt/hdd/shauna/ejs-tauri-spike/tauri-spike/src-tauri/src/main.rs#L11-L15) (before `EJS_SERVER_ONLY` check so server-only runs also log):

| File | Current Site | Replacement |
|---|---|---|
| [config.rs](file:///mnt/hdd/shauna/ejs-tauri-spike/tauri-spike/src-tauri/src/config.rs#L182) | `eprintln!("resolved jupyterlite_dir: {}", dir.display());` | **Remove** (moved to `main.rs` right after `log::init(&paths.data_dir)` so it lands in `app.log`) |
| [main.rs](file:///mnt/hdd/shauna/ejs-tauri-spike/tauri-spike/src-tauri/src/main.rs#L12-L13) | After `RuntimePaths::resolve()` | Add `log::init(&paths.data_dir);` and `log_error!("resolved jupyterlite_dir: {}", paths.jupyterlite_dir.display());` (or add a `log::stderr_info` if you want `[INFO]` in the file while keeping stderr on console so `stdout` stays clean for harnesses) |
| [main.rs](file:///mnt/hdd/shauna/ejs-tauri-spike/tauri-spike/src-tauri/src/main.rs#L17) | `println!("EJS_SERVER_URL=http://127.0.0.1:{port}");` | `log_info!("EJS_SERVER_URL=http://127.0.0.1:{port}");` |
| [main.rs](file:///mnt/hdd/shauna/ejs-tauri-spike/tauri-spike/src-tauri/src/main.rs#L48) | `println!("EJS_SERVER_URL=http://127.0.0.1:{port}");` | `log_info!("EJS_SERVER_URL=http://127.0.0.1:{port}");` |
| [server.rs](file:///mnt/hdd/shauna/ejs-tauri-spike/tauri-spike/src-tauri/src/server.rs#L77) | `println!("{method} {path} -> {status}");` | `crate::log_info!("{method} {path} -> {status}");` |
| [menu.rs](file:///mnt/hdd/shauna/ejs-tauri-spike/tauri-spike/src-tauri/src/menu.rs#L378) | `eprintln!("failed to set updated menu: {e}");` | `crate::log_error!("failed to set updated menu: {e}");` |
| [menu.rs](file:///mnt/hdd/shauna/ejs-tauri-spike/tauri-spike/src-tauri/src/menu.rs#L382) | `eprintln!("failed to rebuild menu: {e}");` | `crate::log_error!("failed to rebuild menu: {e}");` |
| [bridge.rs](file:///mnt/hdd/shauna/ejs-tauri-spike/tauri-spike/src-tauri/src/bridge.rs#L244) | `eprintln!("failed to create notebooks_dir: {e}");` | `crate::log_error!("failed to create notebooks_dir: {e}");` |
| [bridge.rs](file:///mnt/hdd/shauna/ejs-tauri-spike/tauri-spike/src-tauri/src/bridge.rs#L289-L293) | `eprintln!("failed to copy ...: {e}", ...);` | `crate::log_error!("failed to copy '{}' to '{}': {e}", src_path.display(), dest_path.display());` |

*(Tip: adding `pub fn stderr_info(msg: &str)` / `log_stderr_info!` for `resolved jupyterlite_dir` keeps `[INFO]` in `app.log` while keeping it on `stderr` on Linux, matching existing behavior.)*

### Risks / Edge Cases
- **Windows file-lock during rotation:** Dropping `self.file = None` before `fs::rename` is mandatory on Windows. If another process (e.g., an external editor holding an exclusive lock on `app.log`) blocks `rename`, `rotate()` ignores the rename error and truncates/reopens cleanly without panicking.
- **Mutex contention across 8 worker threads in [server.rs](file:///mnt/hdd/shauna/ejs-tauri-spike/tauri-spike/src-tauri/src/server.rs#L48-L56):** Format the timestamped string *before* locking `LOGGER` if you want minimal lock hold time; even inside the lock, a single ~100-byte write takes microseconds.
- **Single-instance / read-only `data_dir`:** `log::init()` must never panic if `logs/app.log` cannot be opened.

### Verification Steps
1. **Unit tests (`cargo test` on Linux):** Test `FileLogger::open` + `write_entry` in a temp dir with `max_bytes = 128`, `max_backups = 3`: verify lines are timestamped, rotation creates `app.log.1`..`app.log.3`, oldest is dropped, and active `app.log` stays `<= max_bytes` (or single oversized line).
2. **Linux integration:** Run with `EJS_SERVER_ONLY=1`; verify `stdout` still emits exact `EJS_SERVER_URL=http://127.0.0.1:<port>` and `<dataDir>/logs/app.log` contains startup + HTTP request lines.
3. **Windows-pending:** Build release binary (`cargo build --release`), launch `.exe`, verify no console window opens, and verify `%LOCALAPPDATA%\ejs-tauri-spike\data\logs\app.log` is created and populated.

---

## FIX 2: matplotlib Japanese Font Auto-Registration

### Files to Change
- **Modify:** [packages/preload-extension/src/index.ts](file:///mnt/hdd/shauna/ejs-tauri-spike/packages/preload-extension/src/index.ts)

### Design Rationale & Parity
- **Right injection point:** `_sandbox_auto_preload()` in [index.ts](file:///mnt/hdd/shauna/ejs-tauri-spike/packages/preload-extension/src/index.ts#L165-L289) is the only clean place:
  - *vs. IPython startup files:* Pyodide MEMFS is ephemeral per kernel worker, and IPython startup executes *before* `preload-extension` runs `await piplite.install(...)`, so `japanize_noto_sans_jp` is not yet installed at startup-file time.
  - *vs. server-side injection:* The HTTP server only serves static assets and `jupyter-lite.json`; it cannot run Python in the Pyodide WebWorker and would duplicate logic across Electron and Tauri.
- **Electron / Tauri parity:** `packages/preload-extension` compiles into the shared `jupyterlite/` static build used by **both** Electron and Tauri shells, guaranteeing identical behavior across both.
- **Fallback path coverage:** Lines [154–157](file:///mnt/hdd/shauna/ejs-tauri-spike/packages/preload-extension/src/index.ts#L154-L157) populate `pyodidePackages = ['matplotlib']` and `piplitePackages = ['japanize-noto-sans-jp', 'openpyxl']` when config is empty, *before* `pip_pkgs` is serialized into `pyScript` at line [179](file:///mnt/hdd/shauna/ejs-tauri-spike/packages/preload-extension/src/index.ts#L179). Checking `pip_pkgs` inside `_sandbox_auto_preload()` therefore covers both configured and fallback paths automatically.
- **Ordering in `_sandbox_auto_preload()`:**
  1. `await pyodide.loadPackage(py_pkgs)` (loads `matplotlib`)
  2. `await piplite.install(pip_pkgs, keep_going=True)` (installs `japanize-noto-sans-jp`)
  3. **`importlib.invalidate_caches()` + conditional `import japanize_noto_sans_jp` + `matplotlib.rcParams["axes.unicode_minus"] = False`**
  4. Register `_sandbox_pull_host_files` / `_sandbox_push_memfs_files` and IPython `post_run_cell` hook
  5. Initial `await _pull_host_files(only_new=False)` and `await _push_memfs_files()`
  - Placing step 3 right after `piplite.install` guarantees fonts are registered even if host-file sync encounters an error, completes before `future.done` resolves (before user cells run), and keeps imported symbols local to `_sandbox_auto_preload()` so the notebook's global namespace is not polluted.

### Concrete Code-Level Changes
In [packages/preload-extension/src/index.ts](file:///mnt/hdd/shauna/ejs-tauri-spike/packages/preload-extension/src/index.ts#L167-L190), import `importlib.util` (or `importlib` + `importlib.util`) and add the guarded font registration block right after `piplite.install`:

```python
    if pip_pkgs:
        try:
            await piplite.install(pip_pkgs, keep_going=True)
        except Exception as e:
            print(f"[Preload Warning] Piplite install failed: {e}")
        importlib.invalidate_caches()
        if any(p.lower().replace("_", "-") == "japanize-noto-sans-jp" for p in pip_pkgs):
            try:
                import importlib.util as _importlib_util
                if _importlib_util.find_spec("matplotlib") is not None:
                    import japanize_noto_sans_jp  # noqa: F401
                    import matplotlib as _mpl
                    _mpl.rcParams["axes.unicode_minus"] = False
            except Exception as e:
                print(f"[Preload Warning] japanize_noto_sans_jp init failed: {e}")
```

*(Note: Because `pyScript` is a JS template literal, no extra escaping is needed for the snippet above. Keep the existing `importlib.invalidate_caches()` at line 286 as well, or leave it as a harmless second call.)*

### Risks / Edge Cases
- **Presets without `matplotlib` (e.g., `PRESET_OFFICE` in [menu.rs](file:///mnt/hdd/shauna/ejs-tauri-spike/tauri-spike/src-tauri/src/menu.rs#L46-L55)):** `japanize-noto-sans-jp` is in `piplite_pkgs` while `matplotlib` is not in `pyodide_pkgs`. Guarding with `_importlib_util.find_spec("matplotlib") is not None` avoids a spurious `ModuleNotFoundError` warning; the outer `try/except` guarantees kernel startup can never fail regardless.
- **Kernel restart:** [index.ts](file:///mnt/hdd/shauna/ejs-tauri-spike/packages/preload-extension/src/index.ts#L315-L319) deletes `sid` from `executedSessionIds` on `restarting`/`autorestarting`, so `runPreload` re-runs and re-registers the font on every fresh kernel.
- **Spelling variants:** `.lower().replace("_", "-") == "japanize-noto-sans-jp"` handles PEP 503 variants (`japanize_noto_sans_jp`, mixed case).
- **Build step:** Remember to rebuild `packages/preload-extension` and regenerate the `jupyterlite/` bundle so the updated JS is actually served.

### Verification Steps
1. **Build:** Rebuild `packages/preload-extension` and the JupyterLite static output.
2. **Linux / Playwright or manual check:**
   - Open a notebook with default preset (`japanize-noto-sans-jp` + `matplotlib`), wait for the "✅ ライブラリとデータの準備が完了しました" toast.
   - Run a cell **without** manually importing `japanize_noto_sans_jp`:
     ```python
     import matplotlib.pyplot as plt
     print(plt.rcParams["font.family"], plt.rcParams["axes.unicode_minus"])
     plt.plot([-1, 0, 1], [-1, 0, 1])
     plt.title("日本語タイトル − テスト")
     plt.show()
     ```
   - Assert `axes.unicode_minus` is `False`, no `Glyph ... missing from font(s) DejaVu Sans` warnings, and Japanese text + minus signs render cleanly.
3. **Negative / regression check:** Uncheck `japanize-noto-sans-jp` (or apply `PRESET_OFFICE`), reload, confirm kernel starts cleanly with no unhandled errors.

---

## FIX 3: Windows Menu "Open Notebook Folder" (`xdg-open` Failure)

### Option Evaluation & Choice
- **Option A (`tauri-plugin-opener`):** Uses `ShellExecuteW` on Windows via `app.opener().open_path(...)` (no exit-code-1 trap, no console flash). For Rust-side `OpenerExt::open_path` calls from menu handlers, [capabilities/default.json](file:///mnt/hdd/shauna/ejs-tauri-spike/tauri-spike/src-tauri/capabilities/default.json) does **not** need an opener permission (Tauri v2 ACL only gates WebView IPC, and withholding it keeps the WebView sandbox tighter). However, it adds a new crate dependency (`Cargo.toml` + `Cargo.lock` churn, requires crates.io/vendor access) and requires a live `AppHandle` to test.
- **Option B (`cfg`-gated `std::process::Command::spawn`):** Zero new dependencies, `explorer` on Windows is a GUI binary (no console window flash), `.spawn()` without `.wait()`/`.status()` avoids `explorer.exe`'s exit-code-1-on-success trap, and the command-selection logic is a pure function directly unit-testable on Linux.
- **Recommendation: Pick Option B.** It keeps the crate minimal/offline-buildable, fixes all three OSes cleanly, and gives deterministic unit test coverage on Linux.

### Files to Change
- **Modify:** [tauri-spike/src-tauri/src/menu.rs](file:///mnt/hdd/shauna/ejs-tauri-spike/tauri-spike/src-tauri/src/menu.rs)
- *(No changes to `Cargo.toml`, `main.rs`, or `capabilities/default.json`.)*

### Concrete Code-Level Changes

#### 1. Pure platform command builder + `open_directory` / `open_file` helpers in [menu.rs](file:///mnt/hdd/shauna/ejs-tauri-spike/tauri-spike/src-tauri/src/menu.rs#L358-L366)
Replace `open_with_xdg` with:

```rust
use std::ffi::OsString;

fn open_command_for_os(target_os: &str, path: &Path) -> (&'static str, Vec<OsString>) {
    let arg = path.as_os_str().to_os_string();
    match target_os {
        "windows" => ("explorer", vec![arg]),
        "macos" => ("open", vec![arg]),
        _ => ("xdg-open", vec![arg]),
    }
}

fn spawn_open(path: &Path) -> std::io::Result<()> {
    let (program, args) = open_command_for_os(std::env::consts::OS, path);
    // Spawn only — never wait/check exit code (Windows explorer.exe returns 1 on success).
    let _child = Command::new(program).args(args).spawn()?;
    Ok(())
}

fn open_directory(app: &AppHandle, path: &Path) {
    if let Err(e) = fs::create_dir_all(path) {
        crate::log_error!("failed to create directory '{}': {e}", path.display());
        show_error(app, &format!("ディレクトリを作成できませんでした: {e}"));
        return;
    }
    if let Err(e) = spawn_open(path) {
        crate::log_error!("failed to open directory '{}': {e}", path.display());
        show_error(app, &format!("パスを開けませんでした: {e}"));
    }
}

fn open_file(app: &AppHandle, path: &Path, missing_message: &str) {
    if path.exists() {
        if let Err(e) = spawn_open(path) {
            crate::log_error!("failed to open file '{}': {e}", path.display());
            show_error(app, &format!("パスを開けませんでした: {e}"));
        }
    } else {
        show_error(app, missing_message);
    }
}
```

#### 2. Update menu event arms in [menu.rs](file:///mnt/hdd/shauna/ejs-tauri-spike/tauri-spike/src-tauri/src/menu.rs#L406-L435)
- **Directory targets** (call `open_directory` — creates dir if missing):
  - `"open-notebooks-folder" | "settings-open-notebooks"` → `open_directory(app, &state.notebooks_dir);`
  - `"open-data-dir"` → `open_directory(app, &state.data_dir);`
  - `"open-settings-dir"` → `open_directory(app, &state.data_dir.join("settings"));`
  - `"open-log-dir"` → `open_directory(app, &state.data_dir.join("logs"));`
- **File targets** (call `open_file` — preserve missing-file dialog):
  - `"open-overrides"` → `open_file(app, &state.data_dir.join("settings").join("overrides.json"), "設定ファイルが見つかりません。");`
  - `"open-log-file"` → `open_file(app, &state.data_dir.join("logs").join("app.log"), "ログファイルがまだ作成されていないか、存在しません。");`

### Risks / Edge Cases
- **Windows `explorer.exe` with files (`app.log`, `overrides.json`):** `explorer <file_path>` delegates to the shell association (opening `.log`/`.json` in the default editor). Paths produced by `PathBuf::join` on Windows use standard `\` separators (no `\\?\` verbatim prefix), which `explorer.exe` handles cleanly even with spaces or Japanese characters. If a user ever configures a `dataDir` with forward slashes in `config.json`, `explorer.exe` rejects `/`—if desired, normalize on Windows with `path.to_string_lossy().replace('/', "\\")` inside `open_command_for_os` when `target_os == "windows"`.
- **Child process reaping on Linux:** Spawning `xdg-open` without waiting is identical to current behavior; `xdg-open` exits quickly after handing off to the desktop file manager.

### Verification Steps
- **Verifiable on Linux (`cargo test`):**
  1. Unit-test `open_command_for_os("windows", Path::new(r"C:\Users\u\notebooks"))` → `("explorer", [r"C:\Users\u\notebooks"])` (plus forward-slash normalization if added).
  2. Unit-test `open_command_for_os("linux", Path::new("/tmp/nb"))` → `("xdg-open", ["/tmp/nb"])`.
  3. Unit-test `open_command_for_os("macos", Path::new("/tmp/nb"))` → `("open", ["/tmp/nb"])`.
  4. Manual Linux smoke test: trigger File → Open Notebook Folder, Settings → Open Settings Folder (when `settings/` does not exist yet — verify it is created and opened), and Help → Open Log File (verify `app.log` opens after Fix 1).
- **Windows-pending:**
  1. Click File → Open Notebook Folder, Settings → Open Data/Settings Folder, Help → Open Log Folder: verify Windows Explorer opens each folder with no error dialog and no console flash.
  2. Click Help → Open Log File: verify `app.log` opens in the default text editor; click Settings → Open `overrides.json` when absent: verify the missing-file dialog still appears.
