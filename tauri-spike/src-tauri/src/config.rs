use serde::Deserialize;
use serde_json::Value;
use std::collections::HashSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

pub const DEFAULT_PRELOAD_PACKAGES: &[&str] = &[
    "japanize-noto-sans-jp",
    "matplotlib",
    "openpyxl",
];

const STATIC_LOCAL_WHEELS: &[&str] = &[
    "japanize-noto-sans-jp",
    "openpyxl",
    "seaborn",
    "python-docx",
];

const WELCOME_NOTEBOOK_JSON: &str = r##"{
  "cells": [
    {
      "cell_type": "markdown",
      "id": "welcome-md",
      "metadata": {},
      "source": [
        "# Welcome to JupyterLite (Tauri Spike)\n",
        "\n",
        "This is the Tauri spike shell."
      ]
    },
    {
      "cell_type": "code",
      "execution_count": null,
      "id": "welcome-code",
      "metadata": {},
      "outputs": [],
      "source": []
    }
  ],
  "metadata": {
    "kernelspec": {
      "display_name": "Python (Pyodide)",
      "language": "python",
      "name": "python"
    },
    "language_info": {
      "name": "python"
    }
  },
  "nbformat": 4,
  "nbformat_minor": 5
}
"##;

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
pub struct AppConfig {
    pub data_dir: Option<String>,
    pub preload_packages: Option<Vec<String>>,
}

#[derive(Debug, Default, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct BootstrapSettings {
    pub data_dir: Option<String>,
}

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

impl RuntimePaths {
    pub fn resolve() -> Result<Self, String> {
        let jupyterlite_dir = resolve_jupyterlite_dir()?;
        let mut startup_warnings = Vec::new();

        let env_data_dir = non_empty_env("EJS_DATA_DIR");
        let bootstrap_data_dir = if let Some(settings_path) = bootstrap_settings_path() {
            let (dir, warn) = read_bootstrap_data_dir(&settings_path);
            if let Some(w) = warn {
                startup_warnings.push(w);
            }
            dir
        } else {
            None
        };
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf));
        let legacy_default = legacy_default_data_dir().ok();
        let legacy_config_data_dir = legacy_default
            .as_deref()
            .and_then(read_legacy_config_data_dir);
        let documents_default = documents_default_data_dir();

        let inputs = DataDirInputs {
            env_data_dir,
            bootstrap_data_dir,
            exe_dir,
            legacy_config_data_dir,
            documents_default,
            legacy_default: legacy_default.clone(),
        };

        let resolved = resolve_data_dir_from_inputs(&inputs)?;

        if resolved.source == DataDirSource::LegacyConfigRedirect {
            if let Err(e) = save_bootstrap_data_dir(&resolved.path) {
                startup_warnings.push(format!(
                    "failed to promote legacy dataDir '{}' to bootstrap settings: {e}",
                    resolved.path.display()
                ));
            }
        }

        let migration_report = if resolved.source == DataDirSource::DocumentsDefault {
            if let Some(ref old_dir) = inputs.legacy_default {
                let report = migrate_legacy_data_dir(old_dir, &resolved.path);
                if let Some(ref r) = report {
                    eprintln!(
                        "[migration] copied {} files ({} skipped, {} errors) from '{}' to '{}'",
                        r.copied_files,
                        r.skipped_existing,
                        r.errors.len(),
                        r.source_dir.display(),
                        r.target_dir.display()
                    );
                }
                report
            } else {
                None
            }
        } else {
            None
        };

        let notebooks_dir = resolved.path.join("notebooks");

        fs::create_dir_all(&notebooks_dir).map_err(|e| {
            format!(
                "failed to create notebooks directory '{}': {e}",
                notebooks_dir.display()
            )
        })?;

        let welcome_path = notebooks_dir.join("welcome.ipynb");
        if !welcome_path.exists() {
            fs::write(&welcome_path, WELCOME_NOTEBOOK_JSON).map_err(|e| {
                format!(
                    "failed to seed welcome notebook '{}': {e}",
                    welcome_path.display()
                )
            })?;
        }

        Ok(Self {
            jupyterlite_dir,
            data_dir: resolved.path,
            notebooks_dir,
            data_dir_source: resolved.source,
            migration_report,
            startup_warnings,
        })
    }
}

fn non_empty_env(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn is_valid_jupyterlite_dir(dir: &Path) -> bool {
    dir.join("lab").join("index.html").is_file() && dir.join("jupyter-lite.json").is_file()
}

fn bundled_jupyterlite_candidates(exe_dir: &Path) -> Vec<PathBuf> {
    let mut candidates = vec![exe_dir.join("jupyterlite")];
    if let Some(parent) = exe_dir.parent() {
        candidates.push(
            parent
                .join("lib")
                .join("ejs-tauri-spike")
                .join("jupyterlite"),
        );
        candidates.push(
            parent
                .join("share")
                .join("ejs-tauri-spike")
                .join("jupyterlite"),
        );
        candidates.push(parent.join("Resources").join("jupyterlite"));
        candidates.push(parent.join("resources").join("jupyterlite"));
    }
    candidates
}

fn find_jupyterlite_in_ancestors(start: &Path) -> Option<PathBuf> {
    for dir in start.ancestors() {
        let candidate = dir.join("jupyterlite");
        if is_valid_jupyterlite_dir(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn resolve_jupyterlite_dir() -> Result<PathBuf, String> {
    let dir = if let Some(env_dir) = non_empty_env("EJS_JUPYTERLITE_DIR") {
        env_dir
    } else {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf));

        let from_bundled = exe_dir.as_deref().and_then(|dir| {
            bundled_jupyterlite_candidates(dir)
                .into_iter()
                .find(|candidate| is_valid_jupyterlite_dir(candidate))
        });
        let from_cwd = std::env::current_dir()
            .ok()
            .and_then(|p| find_jupyterlite_in_ancestors(&p));
        let from_exe_ancestors = exe_dir
            .as_deref()
            .and_then(find_jupyterlite_in_ancestors);

        from_bundled
            .or(from_cwd)
            .or(from_exe_ancestors)
            .ok_or_else(|| {
                "could not locate jupyterlite directory (set EJS_JUPYTERLITE_DIR)".to_string()
            })?
    };

    if !dir.join("lab").join("index.html").is_file() {
        return Err(format!(
            "missing '<jupyterlite_dir>/lab/index.html' under '{}'",
            dir.display()
        ));
    }
    if !dir.join("jupyter-lite.json").is_file() {
        return Err(format!(
            "missing '<jupyterlite_dir>/jupyter-lite.json' under '{}'",
            dir.display()
        ));
    }

    Ok(dir)
}

fn legacy_default_data_dir() -> Result<PathBuf, String> {
    #[cfg(windows)]
    {
        if let Some(local_app_data) = non_empty_env("LOCALAPPDATA") {
            return Ok(local_app_data.join("ejs-tauri-spike").join("data"));
        }
        let user_profile = non_empty_env("USERPROFILE")
            .ok_or_else(|| "neither LOCALAPPDATA nor USERPROFILE is set".to_string())?;
        Ok(user_profile
            .join("AppData")
            .join("Local")
            .join("ejs-tauri-spike")
            .join("data"))
    }
    #[cfg(not(windows))]
    {
        if let Some(xdg) = non_empty_env("XDG_DATA_HOME") {
            return Ok(xdg.join("ejs-tauri-spike").join("data"));
        }
        let home = non_empty_env("HOME")
            .ok_or_else(|| "neither XDG_DATA_HOME nor HOME is set".to_string())?;
        Ok(home
            .join(".local")
            .join("share")
            .join("ejs-tauri-spike")
            .join("data"))
    }
}

fn documents_default_data_dir() -> Option<PathBuf> {
    dirs::document_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join("Documents")))
        .map(|d| d.join("ejs-tauri-spike"))
}

pub fn bootstrap_settings_path() -> Option<PathBuf> {
    if let Some(dir) = dirs::config_dir() {
        return Some(dir.join("ejs-tauri-spike").join("settings.json"));
    }
    #[cfg(windows)]
    {
        non_empty_env("APPDATA").map(|d| d.join("ejs-tauri-spike").join("settings.json"))
    }
    #[cfg(not(windows))]
    {
        non_empty_env("XDG_CONFIG_HOME")
            .or_else(|| non_empty_env("HOME").map(|h| h.join(".config")))
            .map(|d| d.join("ejs-tauri-spike").join("settings.json"))
    }
}

pub fn save_bootstrap_data_dir(new_dir: &Path) -> std::io::Result<PathBuf> {
    let settings_path = bootstrap_settings_path().ok_or_else(|| {
        std::io::Error::new(
            ErrorKind::NotFound,
            "could not determine bootstrap settings path",
        )
    })?;

    let mut val = match fs::read_to_string(&settings_path) {
        Ok(raw) => serde_json::from_str::<Value>(&raw)
            .ok()
            .filter(|v| v.is_object())
            .unwrap_or_else(|| serde_json::json!({})),
        Err(_) => serde_json::json!({}),
    };

    if let Some(obj) = val.as_object_mut() {
        obj.insert(
            "dataDir".to_string(),
            Value::String(new_dir.to_string_lossy().into_owned()),
        );
    }

    if let Some(parent) = settings_path.parent() {
        fs::create_dir_all(parent)?;
    }

    let formatted = serde_json::to_string_pretty(&val)
        .map_err(|e| std::io::Error::new(ErrorKind::InvalidData, e))?;
    fs::write(&settings_path, formatted)?;
    Ok(settings_path)
}

fn detect_portable_data_dir(exe_dir: &Path) -> Option<PathBuf> {
    let marker = exe_dir.join("portable.marker");
    let data_dir = exe_dir.join("data");
    if marker.is_file() || data_dir.is_dir() {
        Some(data_dir)
    } else {
        None
    }
}

fn parse_bootstrap_data_dir(raw: &str) -> Result<Option<PathBuf>, String> {
    let cfg: BootstrapSettings = serde_json::from_str(raw)
        .map_err(|e| format!("failed to parse bootstrap settings: {e}"))?;
    Ok(cfg.data_dir.and_then(|s| {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(PathBuf::from(trimmed))
        }
    }))
}

fn read_bootstrap_data_dir(path: &Path) -> (Option<PathBuf>, Option<String>) {
    match fs::read_to_string(path) {
        Ok(raw) => match parse_bootstrap_data_dir(&raw) {
            Ok(dir) => (dir, None),
            Err(err) => (None, Some(format!("{err} ('{}')", path.display()))),
        },
        Err(e) if e.kind() == ErrorKind::NotFound => (None, None),
        Err(e) => (
            None,
            Some(format!(
                "failed to read bootstrap settings '{}': {e}",
                path.display()
            )),
        ),
    }
}

fn read_legacy_config_data_dir(legacy_dir: &Path) -> Option<PathBuf> {
    let cfg_path = legacy_dir.join("config.json");
    let raw = fs::read_to_string(&cfg_path).ok()?;
    let cfg: AppConfig = serde_json::from_str(&raw).ok()?;
    cfg.data_dir.and_then(|s| {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(PathBuf::from(trimmed))
        }
    })
}

fn resolve_data_dir_from_inputs(inputs: &DataDirInputs) -> Result<ResolvedDataDir, String> {
    if let Some(ref env_dir) = inputs.env_data_dir {
        return Ok(ResolvedDataDir {
            path: env_dir.clone(),
            source: DataDirSource::EnvVar,
        });
    }
    if let Some(ref bootstrap_dir) = inputs.bootstrap_data_dir {
        return Ok(ResolvedDataDir {
            path: bootstrap_dir.clone(),
            source: DataDirSource::BootstrapSettings,
        });
    }
    if let Some(portable_dir) = inputs.exe_dir.as_deref().and_then(detect_portable_data_dir) {
        return Ok(ResolvedDataDir {
            path: portable_dir,
            source: DataDirSource::Portable,
        });
    }
    if let Some(ref legacy_override) = inputs.legacy_config_data_dir {
        return Ok(ResolvedDataDir {
            path: legacy_override.clone(),
            source: DataDirSource::LegacyConfigRedirect,
        });
    }
    if let Some(ref docs_dir) = inputs.documents_default {
        return Ok(ResolvedDataDir {
            path: docs_dir.clone(),
            source: DataDirSource::DocumentsDefault,
        });
    }
    if let Some(ref legacy_dir) = inputs.legacy_default {
        return Ok(ResolvedDataDir {
            path: legacy_dir.clone(),
            source: DataDirSource::DocumentsDefault,
        });
    }
    Err(
        "could not determine default data directory (no Documents, home, or local data directory found; set EJS_DATA_DIR)"
            .to_string(),
    )
}

fn same_path(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => a == b,
    }
}

fn is_fresh_data_dir(dir: &Path) -> bool {
    if !dir.exists() {
        return true;
    }
    if dir.join("config.json").exists() {
        return false;
    }
    let notebooks = dir.join("notebooks");
    if !notebooks.exists() {
        return true;
    }
    if !notebooks.is_dir() {
        return false;
    }
    match fs::read_dir(&notebooks) {
        Ok(mut entries) => entries.next().is_none(),
        Err(_) => false,
    }
}

fn legacy_dir_has_migratable_files(old_dir: &Path) -> bool {
    if old_dir.join("config.json").is_file() {
        return true;
    }
    let notebooks = old_dir.join("notebooks");
    if notebooks.is_dir() {
        if let Ok(mut entries) = fs::read_dir(&notebooks) {
            if entries.next().is_some() {
                return true;
            }
        }
    }
    false
}

fn copy_file_no_overwrite(src: &Path, dst: &Path) -> Result<bool, std::io::Error> {
    let mut src_file = fs::File::open(src)?;
    let mut dst_file = match fs::OpenOptions::new().write(true).create_new(true).open(dst) {
        Ok(f) => f,
        Err(e) if e.kind() == ErrorKind::AlreadyExists => return Ok(false),
        Err(e) => return Err(e),
    };
    std::io::copy(&mut src_file, &mut dst_file)?;
    Ok(true)
}

fn copy_dir_recursive_no_overwrite(src: &Path, dst: &Path, report: &mut MigrationReport) {
    if let Err(e) = fs::create_dir_all(dst) {
        report
            .errors
            .push(format!("failed to create directory '{}': {e}", dst.display()));
        return;
    }
    let entries = match fs::read_dir(src) {
        Ok(e) => e,
        Err(e) => {
            report
                .errors
                .push(format!("failed to read directory '{}': {e}", src.display()));
            return;
        }
    };
    for entry_res in entries {
        let entry = match entry_res {
            Ok(e) => e,
            Err(e) => {
                report.errors.push(format!(
                    "failed to read directory entry in '{}': {e}",
                    src.display()
                ));
                continue;
            }
        };
        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());
        let ft = match entry.file_type() {
            Ok(t) => t,
            Err(e) => {
                report.errors.push(format!(
                    "failed to inspect '{}': {e}",
                    src_path.display()
                ));
                continue;
            }
        };
        if ft.is_symlink() {
            report
                .errors
                .push(format!("skipped symlink '{}'", src_path.display()));
            continue;
        }
        if ft.is_dir() {
            copy_dir_recursive_no_overwrite(&src_path, &dst_path, report);
        } else if ft.is_file() {
            match copy_file_no_overwrite(&src_path, &dst_path) {
                Ok(true) => report.copied_files += 1,
                Ok(false) => report.skipped_existing += 1,
                Err(e) => report.errors.push(format!(
                    "failed to copy '{}' to '{}': {e}",
                    src_path.display(),
                    dst_path.display()
                )),
            }
        } else {
            report
                .errors
                .push(format!("skipped unsupported entry '{}'", src_path.display()));
        }
    }
}

fn migrate_legacy_data_dir(old_dir: &Path, new_dir: &Path) -> Option<MigrationReport> {
    if same_path(old_dir, new_dir) {
        return None;
    }
    if !is_fresh_data_dir(new_dir) {
        return None;
    }
    if !legacy_dir_has_migratable_files(old_dir) {
        return None;
    }

    let mut report = MigrationReport {
        source_dir: old_dir.to_path_buf(),
        target_dir: new_dir.to_path_buf(),
        copied_files: 0,
        skipped_existing: 0,
        errors: Vec::new(),
    };

    if let Err(e) = fs::create_dir_all(new_dir) {
        report.errors.push(format!(
            "failed to create target directory '{}': {e}",
            new_dir.display()
        ));
        return Some(report);
    }

    let old_notebooks = old_dir.join("notebooks");
    if old_notebooks.is_dir() {
        copy_dir_recursive_no_overwrite(
            &old_notebooks,
            &new_dir.join("notebooks"),
            &mut report,
        );
    }

    let old_cfg = old_dir.join("config.json");
    match fs::symlink_metadata(&old_cfg) {
        Ok(meta) if meta.file_type().is_symlink() => {
            report
                .errors
                .push(format!("skipped symlink '{}'", old_cfg.display()));
        }
        Ok(meta) if meta.is_file() => {
            match copy_file_no_overwrite(&old_cfg, &new_dir.join("config.json")) {
                Ok(true) => report.copied_files += 1,
                Ok(false) => report.skipped_existing += 1,
                Err(e) => report
                    .errors
                    .push(format!("failed to copy '{}': {e}", old_cfg.display())),
            }
        }
        _ => {}
    }

    Some(report)
}

pub fn load_config(paths: &RuntimePaths) -> AppConfig {
    let cfg_path = paths.data_dir.join("config.json");
    if let Ok(raw) = fs::read_to_string(&cfg_path) {
        if let Ok(cfg) = serde_json::from_str::<AppConfig>(&raw) {
            return cfg;
        }
    }
    AppConfig::default()
}

fn normalize_pkg_name(name: &str) -> String {
    name.to_lowercase().replace('_', "-")
}

fn discover_local_wheels(jupyterlite_dir: &Path) -> HashSet<String> {
    let mut set: HashSet<String> = STATIC_LOCAL_WHEELS
        .iter()
        .map(|s| normalize_pkg_name(s))
        .collect();

    let pypi_dir = jupyterlite_dir.join("pypi");
    if let Ok(entries) = fs::read_dir(&pypi_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("whl") {
                if let Some(file_name) = path.file_name().and_then(|n| n.to_str()) {
                    if let Some((dist_name, _)) = file_name.split_once('-') {
                        set.insert(normalize_pkg_name(dist_name));
                    }
                }
            }
        }
    }

    set
}

pub fn categorize_packages(paths: &RuntimePaths, cfg: &AppConfig) -> (Vec<String>, Vec<String>) {
    let local_wheels = discover_local_wheels(&paths.jupyterlite_dir);
    let packages: Vec<String> = match &cfg.preload_packages {
        Some(list) => list.clone(),
        None => DEFAULT_PRELOAD_PACKAGES
            .iter()
            .map(|s| (*s).to_string())
            .collect(),
    };

    let mut pyodide_pkgs = Vec::new();
    let mut piplite_pkgs = Vec::new();

    for pkg in packages {
        let norm = normalize_pkg_name(&pkg);
        if local_wheels.contains(&norm) {
            piplite_pkgs.push(pkg);
        } else {
            pyodide_pkgs.push(pkg);
        }
    }

    (pyodide_pkgs, piplite_pkgs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static TEST_COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn unique_temp_dir(label: &str) -> PathBuf {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let pid = std::process::id();
        let seq = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!("ejs-config-test-{label}-{pid}-{ts}-{seq}"))
    }

    #[test]
    fn env_beats_all() {
        let exe_dir = unique_temp_dir("env-beats-all");
        fs::create_dir_all(&exe_dir).unwrap();
        fs::write(exe_dir.join("portable.marker"), "marker").unwrap();

        let inputs = DataDirInputs {
            env_data_dir: Some(PathBuf::from("/tmp/from-env")),
            bootstrap_data_dir: Some(PathBuf::from("/tmp/from-bootstrap")),
            exe_dir: Some(exe_dir.clone()),
            legacy_config_data_dir: Some(PathBuf::from("/tmp/from-legacy-cfg")),
            documents_default: Some(PathBuf::from("/tmp/from-docs")),
            legacy_default: Some(PathBuf::from("/tmp/from-legacy-default")),
        };

        let resolved = resolve_data_dir_from_inputs(&inputs).unwrap();
        assert_eq!(resolved.source, DataDirSource::EnvVar);
        assert_eq!(resolved.path, PathBuf::from("/tmp/from-env"));

        let _ = fs::remove_dir_all(&exe_dir);
    }

    #[test]
    fn bootstrap_beats_portable_and_legacy_and_documents() {
        let exe_dir = unique_temp_dir("bootstrap-beats-portable");
        fs::create_dir_all(&exe_dir).unwrap();
        fs::write(exe_dir.join("portable.marker"), "marker").unwrap();

        let inputs = DataDirInputs {
            env_data_dir: None,
            bootstrap_data_dir: Some(PathBuf::from("/tmp/from-bootstrap")),
            exe_dir: Some(exe_dir.clone()),
            legacy_config_data_dir: Some(PathBuf::from("/tmp/from-legacy-cfg")),
            documents_default: Some(PathBuf::from("/tmp/from-docs")),
            legacy_default: Some(PathBuf::from("/tmp/from-legacy-default")),
        };

        let resolved = resolve_data_dir_from_inputs(&inputs).unwrap();
        assert_eq!(resolved.source, DataDirSource::BootstrapSettings);
        assert_eq!(resolved.path, PathBuf::from("/tmp/from-bootstrap"));

        let _ = fs::remove_dir_all(&exe_dir);
    }

    #[test]
    fn portable_beats_legacy_redirect_and_documents() {
        let exe_dir = unique_temp_dir("portable-beats-legacy");
        fs::create_dir_all(&exe_dir).unwrap();
        fs::write(exe_dir.join("portable.marker"), "marker").unwrap();

        let inputs = DataDirInputs {
            env_data_dir: None,
            bootstrap_data_dir: None,
            exe_dir: Some(exe_dir.clone()),
            legacy_config_data_dir: Some(PathBuf::from("/tmp/from-legacy-cfg")),
            documents_default: Some(PathBuf::from("/tmp/from-docs")),
            legacy_default: Some(PathBuf::from("/tmp/from-legacy-default")),
        };

        let resolved = resolve_data_dir_from_inputs(&inputs).unwrap();
        assert_eq!(resolved.source, DataDirSource::Portable);
        assert_eq!(resolved.path, exe_dir.join("data"));

        let _ = fs::remove_dir_all(&exe_dir);
    }

    #[test]
    fn legacy_config_redirect_beats_documents() {
        let exe_dir = unique_temp_dir("legacy-beats-docs");
        fs::create_dir_all(&exe_dir).unwrap();

        let inputs = DataDirInputs {
            env_data_dir: None,
            bootstrap_data_dir: None,
            exe_dir: Some(exe_dir.clone()),
            legacy_config_data_dir: Some(PathBuf::from("/tmp/from-legacy-cfg")),
            documents_default: Some(PathBuf::from("/tmp/from-docs")),
            legacy_default: Some(PathBuf::from("/tmp/from-legacy-default")),
        };

        let resolved = resolve_data_dir_from_inputs(&inputs).unwrap();
        assert_eq!(resolved.source, DataDirSource::LegacyConfigRedirect);
        assert_eq!(resolved.path, PathBuf::from("/tmp/from-legacy-cfg"));

        let _ = fs::remove_dir_all(&exe_dir);
    }

    #[test]
    fn documents_default_selected_when_no_overrides() {
        let inputs = DataDirInputs {
            env_data_dir: None,
            bootstrap_data_dir: None,
            exe_dir: None,
            legacy_config_data_dir: None,
            documents_default: Some(PathBuf::from("/tmp/from-docs")),
            legacy_default: Some(PathBuf::from("/tmp/from-legacy-default")),
        };

        let resolved = resolve_data_dir_from_inputs(&inputs).unwrap();
        assert_eq!(resolved.source, DataDirSource::DocumentsDefault);
        assert_eq!(resolved.path, PathBuf::from("/tmp/from-docs"));
    }

    #[test]
    fn fallback_to_legacy_default_when_documents_none() {
        let inputs = DataDirInputs {
            env_data_dir: None,
            bootstrap_data_dir: None,
            exe_dir: None,
            legacy_config_data_dir: None,
            documents_default: None,
            legacy_default: Some(PathBuf::from("/tmp/from-legacy-default")),
        };

        let resolved = resolve_data_dir_from_inputs(&inputs).unwrap();
        assert_eq!(resolved.source, DataDirSource::DocumentsDefault);
        assert_eq!(resolved.path, PathBuf::from("/tmp/from-legacy-default"));
    }

    #[test]
    fn error_when_all_sources_missing() {
        let inputs = DataDirInputs::default();
        let err = resolve_data_dir_from_inputs(&inputs).unwrap_err();
        assert!(err.contains("EJS_DATA_DIR"));
    }

    #[test]
    fn portable_detected_by_marker_file() {
        let exe_dir = unique_temp_dir("portable-marker");
        fs::create_dir_all(&exe_dir).unwrap();
        fs::write(exe_dir.join("portable.marker"), "# portable").unwrap();

        assert_eq!(
            detect_portable_data_dir(&exe_dir),
            Some(exe_dir.join("data"))
        );

        let _ = fs::remove_dir_all(&exe_dir);
    }

    #[test]
    fn portable_detected_by_data_dir() {
        let exe_dir = unique_temp_dir("portable-data-dir");
        fs::create_dir_all(exe_dir.join("data")).unwrap();

        assert_eq!(
            detect_portable_data_dir(&exe_dir),
            Some(exe_dir.join("data"))
        );

        let _ = fs::remove_dir_all(&exe_dir);
    }

    #[test]
    fn portable_ignored_when_marker_is_dir_or_data_is_file() {
        let exe_dir = unique_temp_dir("portable-wrong-types");
        fs::create_dir_all(exe_dir.join("portable.marker")).unwrap();
        fs::write(exe_dir.join("data"), "not a directory").unwrap();

        assert_eq!(detect_portable_data_dir(&exe_dir), None);

        let _ = fs::remove_dir_all(&exe_dir);
    }

    #[test]
    fn portable_none_when_clean_exe_dir() {
        let exe_dir = unique_temp_dir("portable-clean");
        fs::create_dir_all(&exe_dir).unwrap();

        assert_eq!(detect_portable_data_dir(&exe_dir), None);

        let _ = fs::remove_dir_all(&exe_dir);
    }

    #[test]
    fn parses_valid_data_dir() {
        let parsed = parse_bootstrap_data_dir(r#"{"dataDir": "  /tmp/custom-data  "}"#).unwrap();
        assert_eq!(parsed, Some(PathBuf::from("/tmp/custom-data")));
    }

    #[test]
    fn ignores_missing_or_whitespace_data_dir() {
        assert_eq!(parse_bootstrap_data_dir(r#"{}"#).unwrap(), None);
        assert_eq!(parse_bootstrap_data_dir(r#"{"dataDir": "   "}"#).unwrap(), None);
        assert_eq!(parse_bootstrap_data_dir(r#"{"dataDir": ""}"#).unwrap(), None);
    }

    #[test]
    fn malformed_json_returns_warning_without_panic() {
        let dir = unique_temp_dir("bootstrap-malformed");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        fs::write(&path, "{not valid json").unwrap();

        let (data_dir, warn) = read_bootstrap_data_dir(&path);
        assert_eq!(data_dir, None);
        assert!(warn.is_some());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_file_returns_none_and_no_warning() {
        let dir = unique_temp_dir("bootstrap-missing");
        let path = dir.join("settings.json");

        let (data_dir, warn) = read_bootstrap_data_dir(&path);
        assert_eq!(data_dir, None);
        assert_eq!(warn, None);
    }

    #[test]
    fn freshness_checks_nonexistent_empty_logs_only_vs_config_or_notebooks() {
        let base = unique_temp_dir("freshness");
        let nonexistent = base.join("nonexistent");
        assert!(is_fresh_data_dir(&nonexistent));

        let empty_dir = base.join("empty");
        fs::create_dir_all(&empty_dir).unwrap();
        assert!(is_fresh_data_dir(&empty_dir));

        let logs_only = base.join("logs-only");
        fs::create_dir_all(logs_only.join("logs")).unwrap();
        fs::write(logs_only.join("logs").join("app.log"), "hi").unwrap();
        assert!(is_fresh_data_dir(&logs_only));

        let empty_nb = base.join("empty-nb");
        fs::create_dir_all(empty_nb.join("notebooks")).unwrap();
        assert!(is_fresh_data_dir(&empty_nb));

        let with_cfg = base.join("with-cfg");
        fs::create_dir_all(&with_cfg).unwrap();
        fs::write(with_cfg.join("config.json"), "{}").unwrap();
        assert!(!is_fresh_data_dir(&with_cfg));

        let with_nb = base.join("with-nb");
        fs::create_dir_all(with_nb.join("notebooks")).unwrap();
        fs::write(with_nb.join("notebooks").join("a.ipynb"), "{}").unwrap();
        assert!(!is_fresh_data_dir(&with_nb));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn migration_copies_notebooks_nested_and_config_skips_logs_preserves_source() {
        let base = unique_temp_dir("migrate-ok");
        let old_dir = base.join("old");
        let new_dir = base.join("new");

        fs::create_dir_all(old_dir.join("notebooks").join("sub").join(".ipynb_checkpoints"))
            .unwrap();
        fs::create_dir_all(old_dir.join("logs")).unwrap();
        fs::write(old_dir.join("notebooks").join("welcome.ipynb"), "custom-welcome").unwrap();
        fs::write(
            old_dir.join("notebooks").join("sub").join("work.ipynb"),
            "work-nb",
        )
        .unwrap();
        fs::write(
            old_dir
                .join("notebooks")
                .join("sub")
                .join(".ipynb_checkpoints")
                .join("work-checkpoint.ipynb"),
            "ckpt",
        )
        .unwrap();
        fs::write(old_dir.join("config.json"), r#"{"preloadPackages":["numpy"]}"#).unwrap();
        fs::write(old_dir.join("logs").join("app.log"), "old-log").unwrap();

        let report = migrate_legacy_data_dir(&old_dir, &new_dir).expect("migration should run");
        assert_eq!(report.copied_files, 4);
        assert_eq!(report.skipped_existing, 0);
        assert!(report.errors.is_empty());

        assert_eq!(
            fs::read_to_string(new_dir.join("notebooks").join("welcome.ipynb")).unwrap(),
            "custom-welcome"
        );
        assert_eq!(
            fs::read_to_string(new_dir.join("notebooks").join("sub").join("work.ipynb")).unwrap(),
            "work-nb"
        );
        assert_eq!(
            fs::read_to_string(
                new_dir
                    .join("notebooks")
                    .join("sub")
                    .join(".ipynb_checkpoints")
                    .join("work-checkpoint.ipynb")
            )
            .unwrap(),
            "ckpt"
        );
        assert_eq!(
            fs::read_to_string(new_dir.join("config.json")).unwrap(),
            r#"{"preloadPackages":["numpy"]}"#
        );
        assert!(!new_dir.join("logs").exists());

        // Source is preserved untouched
        assert!(old_dir.join("notebooks").join("welcome.ipynb").is_file());
        assert!(old_dir.join("config.json").is_file());
        assert!(old_dir.join("logs").join("app.log").is_file());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn migration_skips_when_target_not_fresh() {
        let base = unique_temp_dir("migrate-not-fresh");
        let old_dir = base.join("old");
        let new_dir = base.join("new");

        fs::create_dir_all(old_dir.join("notebooks")).unwrap();
        fs::write(old_dir.join("notebooks").join("a.ipynb"), "old").unwrap();

        fs::create_dir_all(new_dir.join("notebooks")).unwrap();
        fs::write(new_dir.join("notebooks").join("existing.ipynb"), "new").unwrap();

        assert!(migrate_legacy_data_dir(&old_dir, &new_dir).is_none());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn migration_never_overwrites_existing_destination_file() {
        let base = unique_temp_dir("no-overwrite");
        fs::create_dir_all(&base).unwrap();

        // Direct test of copy_file_no_overwrite
        let src = base.join("src.txt");
        let dst = base.join("dst.txt");
        fs::write(&src, "new-content").unwrap();
        fs::write(&dst, "keep-me").unwrap();

        let copied = copy_file_no_overwrite(&src, &dst).unwrap();
        assert!(!copied);
        assert_eq!(fs::read_to_string(&dst).unwrap(), "keep-me");

        // Test via migration when target has an unrelated file in notebooks/ (not fresh -> skipped)
        // vs copy_dir_recursive_no_overwrite directly when a file already exists in dst
        let old_nb = base.join("old_nb");
        let new_nb = base.join("new_nb");
        fs::create_dir_all(&old_nb).unwrap();
        fs::create_dir_all(&new_nb).unwrap();
        fs::write(old_nb.join("same.ipynb"), "from-old").unwrap();
        fs::write(old_nb.join("extra.ipynb"), "extra-old").unwrap();
        fs::write(new_nb.join("same.ipynb"), "keep-existing").unwrap();

        let mut report = MigrationReport {
            source_dir: old_nb.clone(),
            target_dir: new_nb.clone(),
            copied_files: 0,
            skipped_existing: 0,
            errors: Vec::new(),
        };
        copy_dir_recursive_no_overwrite(&old_nb, &new_nb, &mut report);
        assert_eq!(report.copied_files, 1);
        assert_eq!(report.skipped_existing, 1);
        assert_eq!(
            fs::read_to_string(new_nb.join("same.ipynb")).unwrap(),
            "keep-existing"
        );
        assert_eq!(
            fs::read_to_string(new_nb.join("extra.ipynb")).unwrap(),
            "extra-old"
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn migration_skips_when_old_dir_empty_or_logs_only() {
        let base = unique_temp_dir("migrate-old-empty");
        let old_dir = base.join("old");
        let new_dir = base.join("new");

        // Missing old_dir
        assert!(migrate_legacy_data_dir(&old_dir, &new_dir).is_none());

        // Logs-only old_dir
        fs::create_dir_all(old_dir.join("logs")).unwrap();
        fs::write(old_dir.join("logs").join("app.log"), "log").unwrap();
        assert!(migrate_legacy_data_dir(&old_dir, &new_dir).is_none());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn migration_skips_when_old_and_new_are_same_path() {
        let base = unique_temp_dir("migrate-same-path");
        fs::create_dir_all(base.join("notebooks")).unwrap();
        fs::write(base.join("notebooks").join("a.ipynb"), "nb").unwrap();

        assert!(migrate_legacy_data_dir(&base, &base).is_none());

        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn migration_skips_symlinks() {
        let base = unique_temp_dir("migrate-symlink");
        let old_dir = base.join("old");
        let new_dir = base.join("new");
        let outside = base.join("outside.txt");

        fs::create_dir_all(old_dir.join("notebooks")).unwrap();
        fs::write(&outside, "secret").unwrap();
        fs::write(old_dir.join("notebooks").join("real.ipynb"), "ok").unwrap();
        std::os::unix::fs::symlink(&outside, old_dir.join("notebooks").join("link.ipynb")).unwrap();

        let report = migrate_legacy_data_dir(&old_dir, &new_dir).expect("migration should run");
        assert_eq!(report.copied_files, 1);
        assert_eq!(report.errors.len(), 1);
        assert!(report.errors[0].contains("skipped symlink"));
        assert!(new_dir.join("notebooks").join("real.ipynb").is_file());
        assert!(!new_dir.join("notebooks").join("link.ipynb").exists());

        let _ = fs::remove_dir_all(&base);
    }
}
