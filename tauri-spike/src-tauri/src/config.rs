use serde::Deserialize;
use std::collections::HashSet;
use std::fs;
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

#[derive(Debug, Clone)]
pub struct RuntimePaths {
    pub jupyterlite_dir: PathBuf,
    pub data_dir: PathBuf,
    pub notebooks_dir: PathBuf,
}

#[derive(Debug, Default, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct AppConfig {
    pub data_dir: Option<String>,
    pub preload_packages: Option<Vec<String>>,
}

impl RuntimePaths {
    pub fn resolve() -> Result<Self, String> {
        let jupyterlite_dir = resolve_jupyterlite_dir()?;
        let data_dir = resolve_data_dir()?;
        let notebooks_dir = data_dir.join("notebooks");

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
            data_dir,
            notebooks_dir,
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

    eprintln!("resolved jupyterlite_dir: {}", dir.display());
    Ok(dir)
}

fn default_data_dir() -> Result<PathBuf, String> {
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

fn resolve_data_dir() -> Result<PathBuf, String> {
    if let Some(env_dir) = non_empty_env("EJS_DATA_DIR") {
        return Ok(env_dir);
    }

    let base_dir = default_data_dir()?;
    let cfg_path = base_dir.join("config.json");
    if cfg_path.is_file() {
        if let Ok(raw) = fs::read_to_string(&cfg_path) {
            if let Ok(cfg) = serde_json::from_str::<AppConfig>(&raw) {
                if let Some(override_dir) = cfg.data_dir.filter(|s| !s.trim().is_empty()) {
                    return Ok(PathBuf::from(override_dir));
                }
            }
        }
    }

    Ok(base_dir)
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
