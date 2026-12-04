#!/usr/bin/env bash
set -uo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SPIKE_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_ROOT="$(cd "$SPIKE_DIR/.." && pwd)"

BINARY="${1:-${EJS_TAURI_BIN:-$SPIKE_DIR/src-tauri/target/release/ejs-tauri-spike}}"
JUPYTERLITE_DIR="${2:-${EJS_JUPYTERLITE_DIR:-$REPO_ROOT/jupyterlite}}"
DATA_DIR="${3:-${EJS_DATA_DIR:-}}"

CREATED_TMP=0
if [ -z "$DATA_DIR" ]; then
    DATA_DIR="$(mktemp -d)"
    CREATED_TMP=1
fi

cleanup() {
    if [ "$CREATED_TMP" -eq 1 ] && [ -d "$DATA_DIR" ]; then
        rm -rf "$DATA_DIR"
    fi
}
trap cleanup EXIT

WEBKIT_DISABLE_DMABUF_RENDERER=1 \
WEBKIT_INSPECTOR_HTTP_SERVER=127.0.0.1:9222 \
EJS_JUPYTERLITE_DIR="$JUPYTERLITE_DIR" \
EJS_DATA_DIR="$DATA_DIR" \
timeout 25s xvfb-run -a "$BINARY"
rc=$?
exit "$rc"
