use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use chrono::{DateTime, Utc};
use percent_encoding::percent_decode_str;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use tiny_http::{Header, Method, Request, Response, StatusCode};

const EMPTY_NOTEBOOK_JSON: &str = r#"{"cells":[],"metadata":{},"nbformat":4,"nbformat_minor":5}"#;

#[derive(Serialize)]
pub struct ContentsModel {
    pub name: String,
    pub path: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub writable: bool,
    pub created: String,
    pub last_modified: String,
    pub mimetype: Option<String>,
    pub content: Option<serde_json::Value>,
    pub format: Option<String>,
    pub size: Option<u64>,
}

#[derive(Serialize)]
pub struct CheckpointModel {
    pub id: String,
    pub last_modified: String,
}

#[derive(Deserialize, Default)]
pub struct PutRequest {
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub format: Option<String>,
    pub content: Option<serde_json::Value>,
}

#[derive(Deserialize, Default)]
pub struct PostRequest {
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub ext: Option<String>,
    pub copy_from: Option<String>,
}

#[derive(Deserialize, Default)]
pub struct PatchRequest {
    pub path: Option<String>,
}

fn format_time(t: SystemTime) -> String {
    DateTime::<Utc>::from(t).to_rfc3339()
}

fn add_cors_headers<R: std::io::Read>(mut resp: Response<R>) -> Response<R> {
    let headers = [
        ("Access-Control-Allow-Origin", "*"),
        (
            "Access-Control-Allow-Methods",
            "GET, POST, PUT, PATCH, DELETE, OPTIONS",
        ),
        (
            "Access-Control-Allow-Headers",
            "Content-Type, Authorization, X-XSRFToken",
        ),
        ("Cache-Control", "no-cache"),
    ];
    for (k, v) in headers {
        if let Ok(h) = Header::from_bytes(k.as_bytes(), v.as_bytes()) {
            resp.add_header(h);
        }
    }
    resp
}

fn json_response<T: Serialize>(status: u16, value: &T) -> (u16, Response<std::io::Cursor<Vec<u8>>>) {
    let body = serde_json::to_string(value).unwrap_or_else(|_| "{}".to_string());
    let mut resp = Response::from_string(body).with_status_code(StatusCode(status));
    if let Ok(h) = Header::from_bytes("Content-Type", "application/json; charset=utf-8") {
        resp.add_header(h);
    }
    (status, add_cors_headers(resp))
}

fn empty_response(status: u16) -> (u16, Response<std::io::Cursor<Vec<u8>>>) {
    let resp = Response::from_data(Vec::new()).with_status_code(StatusCode(status));
    (status, add_cors_headers(resp))
}

fn error_response(status: u16, msg: &str) -> (u16, Response<std::io::Cursor<Vec<u8>>>) {
    let payload = serde_json::json!({ "message": msg });
    json_response(status, &payload)
}

pub fn resolve_safe_path(root: &Path, raw_rel: &str) -> Result<PathBuf, u16> {
    let decoded = percent_decode_str(raw_rel)
        .decode_utf8()
        .map_err(|_| 403u16)?;

    if decoded.contains('\0') {
        return Err(403);
    }

    let canonical_root = fs::canonicalize(root).map_err(|_| 500u16)?;
    let mut candidate = canonical_root.clone();

    for seg in decoded.split(['/', '\\']) {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return Err(403);
        }
        candidate.push(seg);
    }

    if candidate.exists() {
        let canonical_target = fs::canonicalize(&candidate).map_err(|_| 403u16)?;
        if !canonical_target.starts_with(&canonical_root) {
            return Err(403);
        }
        return Ok(canonical_target);
    }

    // Target does not exist yet: verify nearest existing ancestor is inside canonical_root.
    let mut ancestor = candidate.as_path();
    while !ancestor.exists() {
        match ancestor.parent() {
            Some(p) => ancestor = p,
            None => return Err(403),
        }
    }
    let canonical_ancestor = fs::canonicalize(ancestor).map_err(|_| 403u16)?;
    if !canonical_ancestor.starts_with(&canonical_root) {
        return Err(403);
    }

    Ok(candidate)
}

fn rel_api_path(canonical_root: &Path, target: &Path) -> String {
    let rel = target
        .strip_prefix(canonical_root)
        .unwrap_or_else(|_| Path::new(""));
    rel.components()
        .filter_map(|c| match c {
            std::path::Component::Normal(s) => s.to_str(),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn build_model(
    canonical_root: &Path,
    target: &Path,
    include_content: bool,
) -> Result<ContentsModel, (u16, String)> {
    let meta = fs::metadata(target).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            (404, "Not found".to_string())
        } else {
            (500, format!("Failed to stat path: {e}"))
        }
    })?;

    let rel_path = rel_api_path(canonical_root, target);
    let name = if rel_path.is_empty() {
        String::new()
    } else {
        target
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string()
    };

    let modified_sys = meta.modified().unwrap_or_else(|_| SystemTime::now());
    let created_sys = meta.created().unwrap_or(modified_sys);
    let created = format_time(created_sys);
    let last_modified = format_time(modified_sys);

    if meta.is_dir() {
        let (content, format) = if include_content {
            let mut children = Vec::new();
            let entries = fs::read_dir(target)
                .map_err(|e| (500, format!("Failed to read directory: {e}")))?;
            for entry in entries.flatten() {
                let fname = entry.file_name();
                if fname.to_string_lossy().starts_with('.') {
                    continue;
                }
                if let Ok(child_model) = build_model(canonical_root, &entry.path(), false) {
                    children.push(child_model);
                }
            }
            children.sort_by(|a, b| a.name.cmp(&b.name));
            (
                Some(serde_json::to_value(children).unwrap_or(serde_json::Value::Array(vec![]))),
                Some("json".to_string()),
            )
        } else {
            (None, None)
        };

        return Ok(ContentsModel {
            name,
            path: rel_path,
            kind: "directory".to_string(),
            writable: true,
            created,
            last_modified,
            mimetype: None,
            content,
            format,
            size: None,
        });
    }

    let is_notebook = target
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("ipynb"))
        .unwrap_or(false);

    let size = Some(meta.len());

    if is_notebook {
        let (content, format) = if include_content {
            let text = fs::read_to_string(target)
                .map_err(|e| (500, format!("Failed to read notebook: {e}")))?;
            let parsed: serde_json::Value = serde_json::from_str(&text)
                .map_err(|e| (500, format!("Invalid notebook JSON: {e}")))?;
            (Some(parsed), Some("json".to_string()))
        } else {
            (None, None)
        };

        return Ok(ContentsModel {
            name,
            path: rel_path,
            kind: "notebook".to_string(),
            writable: true,
            created,
            last_modified,
            mimetype: Some("application/x-ipynb+json".to_string()),
            content,
            format,
            size,
        });
    }

    let (content, format) = if include_content {
        let bytes =
            fs::read(target).map_err(|e| (500, format!("Failed to read file: {e}")))?;
        if bytes.contains(&0) {
            (
                Some(serde_json::Value::String(STANDARD.encode(&bytes))),
                Some("base64".to_string()),
            )
        } else {
            match std::str::from_utf8(&bytes) {
                Ok(text) => (
                    Some(serde_json::Value::String(text.to_string())),
                    Some("text".to_string()),
                ),
                Err(_) => (
                    Some(serde_json::Value::String(STANDARD.encode(&bytes))),
                    Some("base64".to_string()),
                ),
            }
        }
    } else {
        (None, None)
    };

    Ok(ContentsModel {
        name,
        path: rel_path,
        kind: "file".to_string(),
        writable: true,
        created,
        last_modified,
        mimetype: None,
        content,
        format,
        size,
    })
}

fn checkpoint_file_path(target: &Path) -> Result<PathBuf, u16> {
    let parent = target.parent().ok_or(403u16)?;
    let stem = target
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or(403u16)?;
    let ext = target
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{e}"))
        .unwrap_or_default();
    Ok(parent
        .join(".ipynb_checkpoints")
        .join(format!("{stem}-checkpoint-1{ext}")))
}

fn read_body_bytes(request: &mut Request) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    request
        .as_reader()
        .read_to_end(&mut buf)
        .map_err(|e| format!("failed to read request body: {e}"))?;
    Ok(buf)
}

fn parse_query_include_content(query: Option<&str>) -> bool {
    let Some(q) = query else {
        return true;
    };
    for pair in q.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == "content" && v == "0" {
                return false;
            }
        }
    }
    true
}

pub fn handle_request(
    mut request: Request,
    notebooks_dir: &Path,
    path_and_query: &str,
) -> u16 {
    let (raw_path, query) = match path_and_query.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (path_and_query, None),
    };

    if *request.method() == Method::Options {
        let (status, resp) = empty_response(204);
        let _ = request.respond(resp);
        return status;
    }

    let rel = raw_path
        .strip_prefix("/api/contents")
        .unwrap_or("")
        .trim_start_matches('/');

    let (status, resp) = dispatch(&mut request, notebooks_dir, rel, query);
    let _ = request.respond(resp);
    status
}

fn dispatch(
    request: &mut Request,
    notebooks_dir: &Path,
    rel: &str,
    query: Option<&str>,
) -> (u16, Response<std::io::Cursor<Vec<u8>>>) {
    let canonical_root = match fs::canonicalize(notebooks_dir) {
        Ok(p) => p,
        Err(e) => return error_response(500, &format!("notebooks root error: {e}")),
    };

    // Check for checkpoint sub-routes:
    //   <path>/checkpoints
    //   <path>/checkpoints/<id>
    let decoded_rel = match percent_decode_str(rel).decode_utf8() {
        Ok(s) => s.into_owned(),
        Err(_) => return error_response(403, "Invalid UTF-8 path"),
    };

    if let Some(target_rel) = decoded_rel.strip_suffix("/checkpoints") {
        return handle_checkpoints_root(request, &canonical_root, target_rel);
    }
    if let Some((target_rel, cp_id)) = decoded_rel.rsplit_once("/checkpoints/") {
        if !cp_id.contains('/') && !cp_id.is_empty() {
            return handle_checkpoint_item(request, &canonical_root, target_rel, cp_id);
        }
    }

    let target = match resolve_safe_path(&canonical_root, rel) {
        Ok(p) => p,
        Err(code) => return error_response(code, "Forbidden path"),
    };

    match request.method() {
        Method::Get => {
            let include_content = parse_query_include_content(query);
            match build_model(&canonical_root, &target, include_content) {
                Ok(model) => json_response(200, &model),
                Err((code, msg)) => error_response(code, &msg),
            }
        }
        Method::Put => handle_put(request, &canonical_root, &target),
        Method::Post => handle_post(request, &canonical_root, &target),
        Method::Patch => handle_patch(request, &canonical_root, &target),
        Method::Delete => handle_delete(&canonical_root, &target),
        _ => error_response(405, "Method not allowed"),
    }
}

fn handle_checkpoints_root(
    request: &mut Request,
    canonical_root: &Path,
    target_rel: &str,
) -> (u16, Response<std::io::Cursor<Vec<u8>>>) {
    let target = match resolve_safe_path(canonical_root, target_rel) {
        Ok(p) => p,
        Err(code) => return error_response(code, "Forbidden path"),
    };
    if !target.exists() {
        return error_response(404, "Target not found");
    }
    let cp_path = match checkpoint_file_path(&target) {
        Ok(p) => p,
        Err(code) => return error_response(code, "Forbidden checkpoint path"),
    };

    match request.method() {
        Method::Get => {
            if cp_path.is_file() {
                let modified = cp_path
                    .metadata()
                    .and_then(|m| m.modified())
                    .unwrap_or_else(|_| SystemTime::now());
                let list = vec![CheckpointModel {
                    id: "checkpoint-1".to_string(),
                    last_modified: format_time(modified),
                }];
                json_response(200, &list)
            } else {
                let empty: Vec<CheckpointModel> = Vec::new();
                json_response(200, &empty)
            }
        }
        Method::Post => {
            if !target.is_file() {
                return error_response(404, "Target file not found");
            }
            if let Some(cp_dir) = cp_path.parent() {
                if let Err(e) = fs::create_dir_all(cp_dir) {
                    return error_response(500, &format!("Failed to create checkpoints dir: {e}"));
                }
            }
            if let Err(e) = fs::copy(&target, &cp_path) {
                return error_response(500, &format!("Failed to create checkpoint: {e}"));
            }
            let modified = cp_path
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or_else(|_| SystemTime::now());
            let model = CheckpointModel {
                id: "checkpoint-1".to_string(),
                last_modified: format_time(modified),
            };
            json_response(201, &model)
        }
        _ => error_response(405, "Method not allowed"),
    }
}

fn handle_checkpoint_item(
    request: &mut Request,
    canonical_root: &Path,
    target_rel: &str,
    cp_id: &str,
) -> (u16, Response<std::io::Cursor<Vec<u8>>>) {
    let target = match resolve_safe_path(canonical_root, target_rel) {
        Ok(p) => p,
        Err(code) => return error_response(code, "Forbidden path"),
    };
    if cp_id != "checkpoint-1" {
        return error_response(404, "Checkpoint not found");
    }
    let cp_path = match checkpoint_file_path(&target) {
        Ok(p) => p,
        Err(code) => return error_response(code, "Forbidden checkpoint path"),
    };

    match request.method() {
        Method::Post => {
            if !cp_path.is_file() {
                return error_response(404, "Checkpoint not found");
            }
            if let Err(e) = fs::copy(&cp_path, &target) {
                return error_response(500, &format!("Failed to restore checkpoint: {e}"));
            }
            empty_response(204)
        }
        Method::Delete => {
            if cp_path.is_file() {
                if let Err(e) = fs::remove_file(&cp_path) {
                    return error_response(500, &format!("Failed to delete checkpoint: {e}"));
                }
            } else if !target.exists() {
                return error_response(404, "Target not found");
            }
            empty_response(204)
        }
        _ => error_response(405, "Method not allowed"),
    }
}

fn handle_put(
    request: &mut Request,
    canonical_root: &Path,
    target: &Path,
) -> (u16, Response<std::io::Cursor<Vec<u8>>>) {
    let existed = target.exists();
    let body_bytes = match read_body_bytes(request) {
        Ok(b) => b,
        Err(e) => return error_response(400, &e),
    };
    let req: PutRequest = if body_bytes.is_empty() {
        PutRequest::default()
    } else {
        match serde_json::from_slice(&body_bytes) {
            Ok(v) => v,
            Err(e) => return error_response(400, &format!("Invalid JSON body: {e}")),
        }
    };

    let kind = req.kind.as_deref().unwrap_or("");
    if kind == "directory" {
        if let Err(e) = fs::create_dir_all(target) {
            return error_response(500, &format!("Failed to create directory: {e}"));
        }
    } else {
        if let Some(parent) = target.parent() {
            if let Err(e) = fs::create_dir_all(parent) {
                return error_response(500, &format!("Failed to create parent directory: {e}"));
            }
        }

        let is_notebook = kind == "notebook"
            || (kind.is_empty()
                && target
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("ipynb"))
                    .unwrap_or(false));

        if is_notebook {
            let serialized = match &req.content {
                Some(val) => match serde_json::to_string_pretty(val) {
                    Ok(s) => s,
                    Err(e) => return error_response(400, &format!("Invalid notebook content: {e}")),
                },
                None => EMPTY_NOTEBOOK_JSON.to_string(),
            };
            if let Err(e) = fs::write(target, serialized.as_bytes()) {
                return error_response(500, &format!("Failed to write notebook: {e}"));
            }
        } else {
            let format = req.format.as_deref().unwrap_or("text");
            let bytes: Vec<u8> = match format {
                "base64" => {
                    let s = match req.content.as_ref().and_then(|v| v.as_str()) {
                        Some(s) => s,
                        None => return error_response(400, "Expected base64 string content"),
                    };
                    match STANDARD.decode(s) {
                        Ok(b) => b,
                        Err(e) => return error_response(400, &format!("Invalid base64: {e}")),
                    }
                }
                _ => match &req.content {
                    Some(serde_json::Value::String(s)) => s.as_bytes().to_vec(),
                    None => Vec::new(),
                    Some(other) => other.to_string().into_bytes(),
                },
            };
            if let Err(e) = fs::write(target, &bytes) {
                return error_response(500, &format!("Failed to write file: {e}"));
            }
        }
    }

    let status = if existed { 200 } else { 201 };
    match build_model(canonical_root, target, false) {
        Ok(model) => json_response(status, &model),
        Err((code, msg)) => error_response(code, &msg),
    }
}

fn handle_post(
    request: &mut Request,
    canonical_root: &Path,
    target_dir: &Path,
) -> (u16, Response<std::io::Cursor<Vec<u8>>>) {
    let body_bytes = match read_body_bytes(request) {
        Ok(b) => b,
        Err(e) => return error_response(400, &e),
    };
    let req: PostRequest = if body_bytes.is_empty() {
        PostRequest::default()
    } else {
        match serde_json::from_slice(&body_bytes) {
            Ok(v) => v,
            Err(e) => return error_response(400, &format!("Invalid JSON body: {e}")),
        }
    };

    if req.copy_from.is_some() {
        return error_response(501, "copy_from is not implemented in spike");
    }

    if !target_dir.exists() {
        return error_response(404, "Directory not found");
    }
    if !target_dir.is_dir() {
        return error_response(400, "Target is not a directory");
    }

    let kind = req.kind.as_deref().unwrap_or("file");
    let created_path = match kind {
        "directory" => {
            let mut idx = 0usize;
            loop {
                let name = if idx == 0 {
                    "Untitled Folder".to_string()
                } else {
                    format!("Untitled Folder {idx}")
                };
                let candidate = target_dir.join(&name);
                if !candidate.exists() {
                    if let Err(e) = fs::create_dir(&candidate) {
                        return error_response(500, &format!("Failed to create folder: {e}"));
                    }
                    break candidate;
                }
                idx += 1;
            }
        }
        "notebook" => {
            let mut idx = 0usize;
            loop {
                let name = if idx == 0 {
                    "Untitled.ipynb".to_string()
                } else {
                    format!("Untitled{idx}.ipynb")
                };
                let candidate = target_dir.join(&name);
                if !candidate.exists() {
                    if let Err(e) = fs::write(&candidate, EMPTY_NOTEBOOK_JSON.as_bytes()) {
                        return error_response(500, &format!("Failed to create notebook: {e}"));
                    }
                    break candidate;
                }
                idx += 1;
            }
        }
        _ => {
            let ext = match req.ext.as_deref() {
                Some("") => String::new(),
                Some(e) if e.starts_with('.') => e.to_string(),
                Some(e) => format!(".{e}"),
                None => ".txt".to_string(),
            };
            let mut idx = 0usize;
            loop {
                let name = if idx == 0 {
                    format!("untitled{ext}")
                } else {
                    format!("untitled{idx}{ext}")
                };
                let candidate = target_dir.join(&name);
                if !candidate.exists() {
                    if let Err(e) = fs::write(&candidate, b"") {
                        return error_response(500, &format!("Failed to create file: {e}"));
                    }
                    break candidate;
                }
                idx += 1;
            }
        }
    };

    match build_model(canonical_root, &created_path, false) {
        Ok(model) => json_response(201, &model),
        Err((code, msg)) => error_response(code, &msg),
    }
}

fn handle_patch(
    request: &mut Request,
    canonical_root: &Path,
    target: &Path,
) -> (u16, Response<std::io::Cursor<Vec<u8>>>) {
    if !target.exists() {
        return error_response(404, "Target not found");
    }

    let body_bytes = match read_body_bytes(request) {
        Ok(b) => b,
        Err(e) => return error_response(400, &e),
    };
    let req: PatchRequest = if body_bytes.is_empty() {
        PatchRequest::default()
    } else {
        match serde_json::from_slice(&body_bytes) {
            Ok(v) => v,
            Err(e) => return error_response(400, &format!("Invalid JSON body: {e}")),
        }
    };

    let final_target = if let Some(new_rel) = req.path {
        let new_target = match resolve_safe_path(canonical_root, &new_rel) {
            Ok(p) => p,
            Err(code) => return error_response(code, "Forbidden destination path"),
        };
        if new_target != target && new_target.exists() {
            return error_response(409, "Target already exists");
        }
        if let Some(parent) = new_target.parent() {
            if let Err(e) = fs::create_dir_all(parent) {
                return error_response(500, &format!("Failed to create parent dir: {e}"));
            }
        }
        if new_target != target {
            if let Err(e) = fs::rename(target, &new_target) {
                return error_response(500, &format!("Failed to rename: {e}"));
            }
        }
        new_target
    } else {
        target.to_path_buf()
    };

    match build_model(canonical_root, &final_target, false) {
        Ok(model) => json_response(200, &model),
        Err((code, msg)) => error_response(code, &msg),
    }
}

fn handle_delete(
    canonical_root: &Path,
    target: &Path,
) -> (u16, Response<std::io::Cursor<Vec<u8>>>) {
    if target == canonical_root {
        return error_response(403, "Cannot delete root directory");
    }
    if !target.exists() {
        return error_response(404, "Target not found");
    }
    let res = if target.is_dir() {
        fs::remove_dir_all(target)
    } else {
        fs::remove_file(target)
    };
    match res {
        Ok(()) => empty_response(204),
        Err(e) => error_response(500, &format!("Failed to delete: {e}")),
    }
}
