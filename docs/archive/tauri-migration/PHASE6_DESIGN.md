# Phase 6 Design — Documents Default Data Dir, Bootstrap Config, Portable Mode, and Legacy Migration

## 1. Overview & Goals

Relocate the default data directory from the OS app-data folder (`%LOCALAPPDATA%\ejs-tauri-spike\data` / `~/.local/share/ejs-tauri-spike/data`) to the user's Documents folder (`<Documents>/ejs-tauri-spike`), introduce a bootstrap settings file for user-configured overrides, add exe-adjacent portable mode for the portable ZIP distribution, and perform a safe, non-destructive one-time migration from the legacy default directory.

Inner data directory layout remains unchanged:
```text
<data_dir>/
├── notebooks/      # user notebooks + welcome.ipynb
├── logs/           # app.log (+ app.log.1..3)
├── config.json     # preloadPackages (and legacy dataDir)
└── settings/       # Jupyter overrides.json (optional)
```

---

## 2. Data Directory Resolution & Priority

### 2.1 Priority Order (Highest to Lowest)

| Priority | Source (`DataDirSource`) | Mechanism |
| --- | --- | --- |
| **(a)** | `EnvVar` | `EJS_DATA_DIR` environment variable (non-empty `OsString`) |
| **(b)** | `BootstrapSettings` | `dataDir` (camelCase, non-empty after `.trim()`) in `<config_dir>/ejs-tauri-spike/settings.json` |
| **(c)** | `Portable` | `exe_dir/portable.marker` is a file **OR** `exe_dir/data` is a directory $\implies$ `exe_dir/data` |
| **(c.5)** | `LegacyConfigRedirect` | One-time transition: `dataDir` in `<legacy_default>/config.json` (see §2.4) |
| **(d)** | `DocumentsDefault` | `<document_dir>/ejs-tauri-spike` with fallback chain (see §2.2) |

### 2.2 Default Documents Directory & Fallback Chain

Dependency: add `dirs = "6"` to [Cargo.toml](file:///mnt/hdd/shauna/ejs-tauri-spike/tauri-spike/src-tauri/Cargo.toml).

`documents_default_data_dir()` resolves in order:
1. `dirs::document_dir().map(|d| d.join("ejs-tauri-spike"))`
   - Windows: `FOLDERID_Documents\ejs-tauri-spike` (respects OneDrive / redirected Documents).
   - Linux: `$XDG_DOCUMENTS_DIR/ejs-tauri-spike` when `user-dirs.dirs` is configured.
   - macOS: `~/Documents/ejs-tauri-spike`.
2. **Fallback 1 (missing `user-dirs.dirs`, e.g., minimal Linux / `env -i`)**: `dirs::home_dir().map(|h| h.join("Documents").join("ejs-tauri-spike"))`.
   - Still classified as `DataDirSource::DocumentsDefault` so migration and layout remain consistent on headless/minimal Linux.
3. **Fallback 2 (no `HOME` / no `Documents`)**: `legacy_default_data_dir()` (Windows `%LOCALAPPDATA%\ejs-tauri-spike\data` or `%USERPROFILE%\AppData\Local\ejs-tauri-spike\data`; Unix `$XDG_DATA_HOME/ejs-tauri-spike/data` or `$HOME/.local/share/ejs-tauri-spike/data`).
   - If this fallback is hit, `effective == legacy_default`, so migration sees `same_path` and is a no-op.
4. **Error**: if all fail, return `Err("could not determine default data directory (no Documents, home, or local data directory found; set EJS_DATA_DIR)")`.

### 2.3 Bootstrap Settings File (`settings.json`)

- **Path (`bootstrap_settings_path() -> Option<PathBuf>`)**:
  1. `dirs::config_dir().map(|d| d.join("ejs-tauri-spike").join("settings.json"))`
     - Windows: `%APPDATA%\ejs-tauri-spike\settings.json`
     - Linux: `$XDG_CONFIG_HOME/ejs-tauri-spike/settings.json` or `~/.config/ejs-tauri-spike/settings.json`
     - macOS: `~/Library/Application Support/ejs-tauri-spike/settings.json`
  2. Fallback if `dirs::config_dir()` is `None`:
     - `#[cfg(windows)]`: `non_empty_env("APPDATA").map(|d| d.join("ejs-tauri-spike").join("settings.json"))`
     - `#[cfg(not(windows))]`: `non_empty_env("XDG_CONFIG_HOME").or_else(|| non_empty_env("HOME").map(|h| h.join(".config"))).map(|d| d.join("ejs-tauri-spike").join("settings.json"))`
- **Schema**:
  ```json
  {
    "dataDir": "C:\\Users\\alice\\Work\\notebooks-data"
  }
  ```
  - Field name: `dataDir` (camelCase), optional.
  - Missing file: silently ignored (no warning).
  - Empty or whitespace-only `dataDir`: treated as unset.
  - Unreadable file or invalid JSON: treated as unset, **never aborts startup**, pushes a warning string into `RuntimePaths.startup_warnings`.
  - Unknown fields: preserved on write (read-modify-write via `serde_json::Value` in `save_bootstrap_data_dir`, matching `menu.rs` style).

### 2.4 Decision: Legacy `dataDir` in Old Default `config.json`

**Decision: Honor legacy `dataDir` as a one-time transition at priority (c.5) (after portable mode, before Documents default).**

- **Rationale**:
  - Phase 4/5 users who used the menu item `設定 -> データ保存先フォルダを変更...` stored `{"dataDir": "..."}` in `<legacy_default>/config.json`. Ignoring it would silently orphan their custom data folder and create an empty Documents folder.
  - Placing it **after (c) Portable** guarantees that running a portable ZIP on a machine with an older installation stays self-contained and is never redirected by `%LOCALAPPDATA%`.
  - Placing it **after (b) Bootstrap** guarantees that once `settings.json` has `dataDir`, the old `config.json` is never consulted again.
- **One-time transition mechanics**:
  - Only evaluated if (a), (b), and (c) all return `None`.
  - Reads `<legacy_default>/config.json` and extracts `AppConfig.data_dir` (non-empty after `.trim()`).
  - If present:
    1. Resolves `data_dir` to that path with `DataDirSource::LegacyConfigRedirect`.
    2. Best-effort writes `dataDir` to `bootstrap_settings_path()` via `save_bootstrap_data_dir()` so subsequent startups hit priority (b) directly. If writing fails (e.g., read-only config dir), records a warning in `startup_warnings` and continues.
    3. Records an informational note in `startup_warnings` (or logs via `DataDirSource::LegacyConfigRedirect`) and **skips Documents migration** because the effective dir is not `DocumentsDefault`.

---

## 3. Portable Exe-Adjacent Mode & Hijack-Safety

### 3.1 Detection Rule

Given `exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf))`:

```rust
fn detect_portable_data_dir(exe_dir: &Path) -> Option<PathBuf> {
    let marker = exe_dir.join("portable.marker");
    let data_dir = exe_dir.join("data");
    if marker.is_file() || data_dir.is_dir() {
        Some(data_dir)
    } else {
        None
    }
}
```

- Portable ZIP ships `portable.marker` alongside `ejs-tauri-spike.exe`, `jupyterlite/`, and `README.txt`.
- On first launch of the unzipped portable folder, `portable.marker` triggers portable mode and `RuntimePaths::resolve()` creates `exe_dir/data/notebooks/welcome.ipynb`.
- Even if a user deletes `portable.marker` later, the existing `exe_dir/data/` directory keeps portable mode active so their notebooks are not unexpectedly detached. To intentionally opt out of portable mode, both `portable.marker` and `data/` are removed/moved.

### 3.2 Hijack-Safety Reasoning

1. **Anchored to `current_exe()`, never `current_dir()`**: CWD-based detection would allow a downloaded `portable.marker` or `data/` folder in `Downloads` to hijack an installed app launched with that CWD. Using `current_exe().parent()` prevents CWD hijacking completely.
2. **Privilege boundary on installed builds**:
   - System installs (NSIS per-machine under `C:\Program Files\...`, Linux `.deb` under `/usr/bin`) place the binary in a root/admin-owned directory; unprivileged users or untrusted processes cannot plant `portable.marker` or `data/` next to the executable.
   - Per-user installs (`%LOCALAPPDATA%\Programs\...`) are already user-owned; any process with write access there already has write access to `%USERPROFILE%\Documents` and `%APPDATA%`, so exe-adjacency introduces no new trust boundary.
3. **Installers never ship the marker**: NSIS, `.deb`, and AppImage bundles only bundle `jupyterlite/`, never `portable.marker` or `data/`.
4. **AppImage read-only mount safety**: On Linux AppImage, `current_exe()` resolves inside the read-only SquashFS mount (`/tmp/.mount_...`), which has neither `portable.marker` nor `data/`, so AppImage never attempts to write into its mount.
5. **Strict file-type checks**: `portable.marker` must be a file (`is_file()`) and `data` must be a directory (`is_dir()`). A stray regular file named `data` will not trigger portable mode or cause `create_dir_all` to fail.
6. **Admin/user escape hatch**: Priority `(a) EJS_DATA_DIR` and `(b) bootstrap settings.json` outrank `(c) Portable`, allowing explicit override when needed.

---

## 4. Legacy Data Migration

### 4.1 Trigger Conditions

Migration runs inside `RuntimePaths::resolve()` **before** `fs::create_dir_all(&notebooks_dir)` and **before** `welcome.ipynb` seeding, **only when ALL of the following hold**:

1. `resolved.source == DataDirSource::DocumentsDefault`.
2. `is_fresh_data_dir(&resolved.data_dir)` is `true`:
   - `!dir.exists()`, **OR**
   - `!dir.join("config.json").exists()` **AND** (`!dir.join("notebooks").exists()` OR `dir.join("notebooks")` is an empty directory).
   - If `read_dir` on `notebooks/` fails, conservatively return `false` (do not risk overwriting).
3. `legacy_default_data_dir()` succeeds (`old_dir`) and `!same_path(&old_dir, &resolved.data_dir)`.
4. `legacy_dir_has_migratable_files(&old_dir)` is `true`:
   - `old_dir.join("config.json").is_file()` **OR** (`old_dir.join("notebooks").is_dir()` and contains at least one entry).
   - If `old_dir` only contains `logs/` (or is empty / missing), migration is skipped (`None`).

### 4.2 Copy Semantics (Never Move, Never Overwrite, Non-Fatal)

- **Scope**:
  - `old_dir/notebooks/` $\to$ `new_dir/notebooks/` (recursive, preserving subdirectories and `.ipynb_checkpoints`).
  - `old_dir/config.json` $\to$ `new_dir/config.json`.
  - **Excluded**: `old_dir/logs/` (explicitly not copied).
- **Never move**: source files in `old_dir` are opened read-only and never renamed, modified, or deleted.
- **Never overwrite**: destination files are created with `OpenOptions::new().write(true).create_new(true).open(&dst)`.
  - If `ErrorKind::AlreadyExists`, increment `skipped_existing` and continue (atomic against TOCTOU races).
  - Otherwise stream bytes with `std::io::copy(&mut src_file, &mut dst_file)`.
- **Symlink safety**: inspect `entry.file_type()` (does not follow symlinks). If `ft.is_symlink()`, skip the entry and push a note to `errors` (prevents symlink loops or escaping `old_dir`).
- **Non-fatal error handling**:
  - Any I/O error (directory creation, `read_dir`, file open/copy) is pushed into `MigrationReport.errors` and migration continues best-effort with remaining files.
  - Migration **never** returns `Err` to `RuntimePaths::resolve()` and **never** aborts startup.
- **Welcome notebook interaction**:
  - Because migration runs *before* `welcome.ipynb` seeding, if the user already had `old_dir/notebooks/welcome.ipynb` (possibly edited), it is copied first, and the subsequent `if !welcome_path.exists()` check preserves the migrated copy.

### 4.3 Logging Route (Logger Inits After `RuntimePaths::resolve()`)

In [main.rs](file:///mnt/hdd/shauna/ejs-tauri-spike/tauri-spike/src-tauri/src/main.rs#L15-L17):
```rust
let paths = config::RuntimePaths::resolve().expect("failed to resolve paths");
log::init(&paths.data_dir);
```
Because `log::init` requires `paths.data_dir` first:
1. **During `RuntimePaths::resolve()`**:
   - Collect all migration results into `MigrationReport` and non-fatal config warnings into `Vec<String>`.
   - Emit `eprintln!` immediately when migration completes or encounters an error, so diagnostics are still visible on stderr if `resolve()` subsequently fails before `log::init` (e.g., `create_dir_all` on an unwritable `notebooks_dir`).
   - Attach `data_dir_source`, `migration_report`, and `startup_warnings` to `RuntimePaths`.
2. **In `main.rs`, immediately after `log::init(&paths.data_dir)`**:
   - Log `resolved data_dir: {} (source: {})` via `log_stderr_info!`.
   - Log each entry in `paths.startup_warnings` via `log_error!`.
   - If `let Some(ref report) = paths.migration_report`:
     - Log summary via `log_stderr_info!`: source, destination, `copied_files`, `skipped_existing`, `errors.len()`.
     - Log each error in `report.errors` via `log_error!`.
3. [log.rs](file:///mnt/hdd/shauna/ejs-tauri-spike/tauri-spike/src-tauri/src/log.rs) requires **no changes**.

---

## 5. Exact Data Structures & Function Signatures (`config.rs`)

### 5.1 Types

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataDirSource {
    EnvVar,
    BootstrapSettings,
    Portable,
    LegacyConfigRedirect,
    DocumentsDefault,
}

impl DataDirSource {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::EnvVar => "env:EJS_DATA_DIR",
            Self::BootstrapSettings => "bootstrap:settings.json",
            Self::Portable => "portable",
            Self::LegacyConfigRedirect => "legacy:config.json",
            Self::DocumentsDefault => "default:documents",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationReport {
    pub source_dir: PathBuf,
    pub target_dir: PathBuf,
    pub copied_files: usize,
    pub skipped_existing: usize,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct RuntimePaths {
    pub jupyterlite_dir: PathBuf,
    pub data_dir: PathBuf,
    pub notebooks_dir: PathBuf,
    pub data_dir_source: DataDirSource,
    pub migration_report: Option<MigrationReport>,
    pub startup_warnings: Vec<String>,
}

#[derive(Debug, Default, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct BootstrapSettings {
    pub data_dir: Option<String>,
}

// Pure resolution inputs (for deterministic unit testing without env mutation)
#[derive(Debug, Default, Clone)]
struct DataDirInputs {
    env_data_dir: Option<PathBuf>,
    bootstrap_data_dir: Option<PathBuf>,
    exe_dir: Option<PathBuf>,
    legacy_config_data_dir: Option<PathBuf>,
    documents_default: Option<PathBuf>,
    legacy_default: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ResolvedDataDir {
    path: PathBuf,
    source: DataDirSource,
}
```

### 5.2 Key Functions in `config.rs`

| Function | Visibility | Responsibility |
| --- | --- | --- |
| `bootstrap_settings_path() -> Option<PathBuf>` | `pub` | Returns `<config_dir>/ejs-tauri-spike/settings.json` (with env fallback). |
| `save_bootstrap_data_dir(new_dir: &Path) -> std::io::Result<PathBuf>` | `pub` | Reads or initializes `settings.json` as a JSON object, sets `"dataDir"`, creates parent dirs, writes pretty JSON, returns settings path. Errors with `io::ErrorKind::NotFound` if `bootstrap_settings_path()` is `None`. |
| `load_config(paths: &RuntimePaths) -> AppConfig` | `pub` | **Unchanged** — reads `paths.data_dir.join("config.json")`. |
| `documents_default_data_dir() -> Option<PathBuf>` | private | `dirs::document_dir()` $\to$ `dirs::home_dir()/Documents` joined with `"ejs-tauri-spike"`. |
| `legacy_default_data_dir() -> Result<PathBuf, String>` | private | Existing `default_data_dir()` logic (`LOCALAPPDATA`/`USERPROFILE` on Windows; `XDG_DATA_HOME`/`HOME` on Unix). |
| `detect_portable_data_dir(exe_dir: &Path) -> Option<PathBuf>` | private | Pure check for `portable.marker` file or `data` dir next to exe. |
| `parse_bootstrap_data_dir(raw: &str) -> Result<Option<PathBuf>, String>` | private | Pure JSON parser returning trimmed non-empty `dataDir` or parse error string. |
| `read_bootstrap_data_dir(path: &Path) -> (Option<PathBuf>, Option<String>)` | private | Reads `settings.json`; missing file $\to$ `(None, None)`, read/parse error $\to$ `(None, Some(warn))`. |
| `read_legacy_config_data_dir(legacy_dir: &Path) -> Option<PathBuf>` | private | Reads `legacy_dir/config.json` and returns trimmed non-empty `dataDir` if present. |
| `resolve_data_dir_from_inputs(inputs: &DataDirInputs) -> Result<ResolvedDataDir, String>` | private | Pure priority resolver implementing (a) > (b) > (c) > (c.5) > (d) > legacy fallback. |
| `is_fresh_data_dir(dir: &Path) -> bool` | private | Pure filesystem check for freshness (see §4.1). |
| `legacy_dir_has_migratable_files(old_dir: &Path) -> bool` | private | Checks `old_dir/config.json` or non-empty `old_dir/notebooks/`. |
| `same_path(a: &Path, b: &Path) -> bool` | private | Compares `fs::canonicalize` results, falling back to direct `Path` equality. |
| `copy_file_no_overwrite(src: &Path, dst: &Path) -> Result<bool, std::io::Error>` | private | Uses `OpenOptions::create_new(true)` + `io::copy`. Returns `Ok(true)` if copied, `Ok(false)` if `AlreadyExists`. |
| `copy_dir_recursive_no_overwrite(src: &Path, dst: &Path, report: &mut MigrationReport)` | private | Recursively copies files/dirs, skips symlinks, records errors in `report.errors`. |
| `migrate_legacy_data_dir(old_dir: &Path, new_dir: &Path) -> Option<MigrationReport>` | private | Checks freshness, `same_path`, and `legacy_dir_has_migratable_files`; copies `notebooks/` and `config.json` (never `logs/`). |

### 5.3 `RuntimePaths::resolve()` Flow

```text
1. jupyterlite_dir = resolve_jupyterlite_dir()?
2. Gather DataDirInputs:
   - env_data_dir           = non_empty_env("EJS_DATA_DIR")
   - bootstrap_data_dir     = bootstrap_settings_path().and_then(read_bootstrap_data_dir)  // capture warning
   - exe_dir                = current_exe().parent()
   - legacy_default         = legacy_default_data_dir().ok()
   - legacy_config_data_dir = legacy_default.as_deref().and_then(read_legacy_config_data_dir)
   - documents_default      = documents_default_data_dir()
3. resolved = resolve_data_dir_from_inputs(&inputs)?
4. If resolved.source == DataDirSource::LegacyConfigRedirect:
   - Best-effort save_bootstrap_data_dir(&resolved.path); on Err(e), push warning to startup_warnings.
5. migration_report = if resolved.source == DataDirSource::DocumentsDefault {
       if let Some(ref old_dir) = inputs.legacy_default {
           let report = migrate_legacy_data_dir(old_dir, &resolved.path);
           if let Some(ref r) = report {
               eprintln!("[migration] copied {} files ({} skipped, {} errors) from '{}' to '{}'", ...);
           }
           report
       } else { None }
   } else { None };
6. notebooks_dir = resolved.path.join("notebooks");
   fs::create_dir_all(&notebooks_dir)?;
7. Seed welcome.ipynb if !notebooks_dir.join("welcome.ipynb").exists().
8. Return Ok(RuntimePaths { ... }).
```

---

## 6. Edge Cases

| Edge Case | Handling |
| --- | --- |
| `dirs::document_dir()` is `None` (headless Linux / `env -i`) | Falls back to `dirs::home_dir()/Documents/ejs-tauri-spike`, then `legacy_default_data_dir()`, then descriptive `Err`. |
| `settings.json` is corrupt JSON or unreadable | Startup continues; warning recorded in `startup_warnings` and logged after `log::init`. |
| `settings.json` has `{"dataDir": "   "}` | Trimmed empty string is treated as unset; falls through to (c)/(d). |
| `EJS_DATA_DIR` set when user uses menu `change-data-dir` | `save_bootstrap_data_dir` still persists to `settings.json`; restart dialog appends a note that `EJS_DATA_DIR` currently overrides `settings.json`. |
| User runs portable ZIP then uses menu `change-data-dir` | Writes `settings.json` (priority (b) > (c)), so restart uses the newly chosen folder as expected. |
| `exe_dir/data` is a regular file, not a directory | `is_dir()` is `false`; does not trigger portable mode. |
| `exe_dir/portable.marker` is a directory, not a file | `is_file()` is `false`; does not trigger portable mode. |
| Old default has only `logs/app.log` (no notebooks, no `config.json`) | `legacy_dir_has_migratable_files()` returns `false`; migration is skipped. |
| `Documents/ejs-tauri-spike/` already exists and is empty | `is_fresh_data_dir()` returns `true`; migration runs. |
| `Documents/ejs-tauri-spike/notebooks/welcome.ipynb` already exists | `is_fresh_data_dir()` returns `false`; migration is skipped. |
| Nested folders or `.ipynb_checkpoints` inside `old_dir/notebooks/` | Copied recursively; relative directory structure preserved. |
| Symlink inside `old_dir/notebooks/` | Skipped safely (`file_type().is_symlink()`); warning recorded in `MigrationReport.errors`. |
| Permission error on one file during migration | Error recorded in `MigrationReport.errors`, remaining files still copied, startup succeeds. |
| Second launch after migration | `Documents/ejs-tauri-spike/notebooks/` is non-empty $\implies$ `is_fresh_data_dir()` is `false` $\implies$ migration does not re-run. |

---

## 7. Unit Test Plan (`config.rs`)

Matches the existing `#[cfg(test)] mod tests` pattern in [log.rs](file:///mnt/hdd/shauna/ejs-tauri-spike/tauri-spike/src-tauri/src/log.rs#L151-L220) and [menu.rs](file:///mnt/hdd/shauna/ejs-tauri-spike/tauri-spike/src-tauri/src/menu.rs#L577-L602): pure functions tested without mutating process env vars, using a `unique_temp_dir(label: &str)` helper (timestamp + PID + `AtomicUsize` counter) with cleanup.

1. **Priority matrix (`resolve_data_dir_from_inputs`)**:
   - `env_beats_all`: all inputs populated $\implies$ `EnvVar`.
   - `bootstrap_beats_portable_and_legacy_and_documents`: no env $\implies$ `BootstrapSettings`.
   - `portable_beats_legacy_redirect_and_documents`: exe_dir has `portable.marker` + legacy_config_data_dir set $\implies$ `Portable` (`exe_dir/data`).
   - `legacy_config_redirect_beats_documents`: no env/bootstrap/portable, legacy `dataDir` set $\implies$ `LegacyConfigRedirect`.
   - `documents_default_selected_when_no_overrides`: $\implies$ `DocumentsDefault`.
   - `fallback_to_legacy_default_when_documents_none`: `documents_default = None`, `legacy_default = Some(...)` $\implies$ `DocumentsDefault` pointing to `legacy_default`.
   - `error_when_all_sources_missing`: all `None` $\implies$ `Err`.
2. **Portable detection (`detect_portable_data_dir`)**:
   - `portable_detected_by_marker_file`
   - `portable_detected_by_data_dir`
   - `portable_ignored_when_marker_is_dir_or_data_is_file`
   - `portable_none_when_clean_exe_dir`
3. **Bootstrap parsing (`parse_bootstrap_data_dir` & `read_bootstrap_data_dir`)**:
   - `parses_valid_data_dir`
   - `ignores_missing_or_whitespace_data_dir`
   - `malformed_json_returns_warning_without_panic`
   - `missing_file_returns_none_and_no_warning`
4. **Freshness & Migration (`is_fresh_data_dir`, `migrate_legacy_data_dir`)**:
   - `freshness_checks_nonexistent_empty_logs_only_vs_config_or_notebooks`
   - `migration_copies_notebooks_nested_and_config_skips_logs_preserves_source`
   - `migration_skips_when_target_not_fresh`
   - `migration_never_overwrites_existing_destination_file` (tests `copy_file_no_overwrite` directly + via migration)
   - `migration_skips_when_old_dir_empty_or_logs_only`
   - `migration_skips_when_old_and_new_are_same_path`
   - `migration_skips_symlinks` (`#[cfg(unix)]`, verifies symlink inside `notebooks/` is skipped and reported in `errors`)

---

## 8. Exact File-by-File Edits

### 8.1 [tauri-spike/src-tauri/Cargo.toml](file:///mnt/hdd/shauna/ejs-tauri-spike/tauri-spike/src-tauri/Cargo.toml)
- Add under `[dependencies]`:
  ```toml
  dirs = "6"
  ```

### 8.2 [tauri-spike/src-tauri/src/config.rs](file:///mnt/hdd/shauna/ejs-tauri-spike/tauri-spike/src-tauri/src/config.rs)
- Add `DataDirSource`, `MigrationReport`, `BootstrapSettings`, `DataDirInputs`, `ResolvedDataDir`.
- Extend `RuntimePaths` with `data_dir_source`, `migration_report`, `startup_warnings`.
- Rename `default_data_dir()` $\to$ `legacy_default_data_dir()`.
- Add `documents_default_data_dir()`, `bootstrap_settings_path()`, `save_bootstrap_data_dir()`, `parse_bootstrap_data_dir()`, `read_bootstrap_data_dir()`, `read_legacy_config_data_dir()`, `detect_portable_data_dir()`, `resolve_data_dir_from_inputs()`.
- Add `same_path()`, `is_fresh_data_dir()`, `legacy_dir_has_migratable_files()`, `copy_file_no_overwrite()`, `copy_dir_recursive_no_overwrite()`, `migrate_legacy_data_dir()`.
- Update `RuntimePaths::resolve()` to follow §5.3.
- Keep `load_config(paths: &RuntimePaths) -> AppConfig` unchanged.
- Add `#[cfg(test)] mod tests` implementing §7.

### 8.3 [tauri-spike/src-tauri/src/main.rs](file:///mnt/hdd/shauna/ejs-tauri-spike/tauri-spike/src-tauri/src/main.rs)
- Right after `log::init(&paths.data_dir);` (line 16), add:
  ```rust
  log_stderr_info!(
      "resolved data_dir: {} (source: {})",
      paths.data_dir.display(),
      paths.data_dir_source.as_str()
  );
  for warn in &paths.startup_warnings {
      log_error!("startup config warning: {warn}");
  }
  if let Some(ref report) = paths.migration_report {
      log_stderr_info!(
          "migrated legacy data from '{}' to '{}': copied={}, skipped_existing={}, errors={}",
          report.source_dir.display(),
          report.target_dir.display(),
          report.copied_files,
          report.skipped_existing,
          report.errors.len()
      );
      for err in &report.errors {
          log_error!("migration error: {err}");
      }
  }
  ```
- Keep `bridge_state.config_path: paths.data_dir.join("config.json")` unchanged (used for `preloadPackages`).

### 8.4 [tauri-spike/src-tauri/src/menu.rs](file:///mnt/hdd/shauna/ejs-tauri-spike/tauri-spike/src-tauri/src/menu.rs)
- Remove private `update_config_data_dir()` (lines 103–112).
- In `handle_menu_event` for `"change-data-dir"` (lines 479–516):
  - Replace `update_config_data_dir(&config_path, &path)` with `crate::config::save_bootstrap_data_dir(&path)`.
  - If `std::env::var_os("EJS_DATA_DIR").is_some_and(|v| !v.is_empty())`, append a note to the confirmation dialog that `EJS_DATA_DIR` takes precedence while set.
- Keep `read_preload_packages` / `update_config_preload_packages` targeting `state.config_path` (`<effective_data_dir>/config.json`) unchanged.

### 8.5 [tauri-spike/src-tauri/src/log.rs](file:///mnt/hdd/shauna/ejs-tauri-spike/tauri-spike/src-tauri/src/log.rs) & [tauri-spike/src-tauri/src/bridge.rs](file:///mnt/hdd/shauna/ejs-tauri-spike/tauri-spike/src-tauri/src/bridge.rs)
- **No changes required.**

### 8.6 New file: `tauri-spike/portable/portable.marker`
- 1-line self-documenting marker file:
  ```text
  # Presence of this file enables portable mode (data stored in ./data next to ejs-tauri-spike.exe).
  ```

### 8.7 [tauri-spike/portable/README.txt](file:///mnt/hdd/shauna/ejs-tauri-spike/tauri-spike/portable/README.txt)
- Update **使い方**: mention `portable.marker` alongside `jupyterlite` (keep it in the same folder for portable mode).
- Update **データの保存場所**:
  - Portable ZIP runs in **ポータブルモード** because `portable.marker` is next to `ejs-tauri-spike.exe`: data is stored in `.\data` next to the exe (`data\notebooks\`, `data\logs\app.log`, `data\config.json`).
  - If both `portable.marker` and `data` folder are removed, the app uses the standard default: `ドキュメント\ejs-tauri-spike` (auto-migrating notebooks/config from `%LOCALAPPDATA%\ejs-tauri-spike\data` on first run if present).
  - Document override priority: `EJS_DATA_DIR` env var > `%APPDATA%\ejs-tauri-spike\settings.json` (`dataDir`, also configurable from menu `設定 -> データ保存先フォルダを変更...`) > portable (`portable.marker` / `data\`) > `ドキュメント\ejs-tauri-spike`.
- Update **アンインストール**: deleting the extracted folder removes both the app and its portable `data\` folder (unless a custom data dir was configured).

### 8.8 [.github/workflows/tauri-windows.yml](file:///mnt/hdd/shauna/ejs-tauri-spike/.github/workflows/tauri-windows.yml)
- In `Assemble portable package` (lines 69–72), add marker copy and verification:
  ```powershell
  Copy-Item 'portable/README.txt' "$stage/README.txt"
  Copy-Item 'portable/portable.marker' "$stage/portable.marker"
  if (!(Test-Path "$stage/portable.marker")) { throw 'portable stage missing portable.marker' }
  ```

### 8.9 [tauri-spike/RESULTS.md](file:///mnt/hdd/shauna/ejs-tauri-spike/tauri-spike/RESULTS.md) — Phase 6 Outline
Append a new `## Phase 6 — Documents default data dir, bootstrap config, portable mode, legacy migration` section covering:
1. **Design & Implementation Summary**: `dirs` crate addition, 4-tier (+ legacy one-time redirect) resolution priority, `settings.json` bootstrap path + `menu.rs` `change-data-dir` update, exe-adjacent portable mode (`portable.marker` / `data/`) and hijack-safety rationale, non-destructive `create_new` migration (`notebooks/` + `config.json`, excluding `logs/`) and post-`log::init` reporting.
2. **Unit Tests (`cargo test`)**: pass count and coverage list (priority matrix, portable detection, bootstrap parsing, freshness/migration/no-overwrite/symlink-skip, plus existing log/menu tests).
3. **Linux Analog Verification**:
   - Portable analog (`/tmp/portable-analog` with `portable.marker`): confirms `source: portable` and `exe_dir/data/{notebooks,logs}`.
   - Documents default + legacy migration analog (`env -i` with synthetic `~/.local/share/ejs-tauri-spike/data/{notebooks,config.json,logs}`): confirms copy to `Documents/ejs-tauri-spike`, `logs/` excluded, old files untouched, migration logged in `app.log`, second launch skips migration.
   - Bootstrap `settings.json` override & `EJS_DATA_DIR` precedence check.
   - Existing regression suite (`scripts/e2e_webkit.py` / Contents API).
4. **Windows CI & Manual Retest Checklist**: workflow run ID + artifact verification (`portable.marker` present in `ejs-tauri-windows-portable`), plus manual Windows checks (portable ZIP creates `.\data`, installer uses `Documents\ejs-tauri-spike` and migrates from `%LOCALAPPDATA%\ejs-tauri-spike\data`, menu `データ保存先フォルダを変更...` persists to `%APPDATA%\ejs-tauri-spike\settings.json`).
