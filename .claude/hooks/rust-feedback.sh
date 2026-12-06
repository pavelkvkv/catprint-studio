#!/usr/bin/env bash
# PostToolUse (Edit|Write): format and compile-check after Rust edits.
set -euo pipefail

payload="$(cat)"
path="$(printf '%s' "$payload" | jq -r '.tool_input.file_path // empty')"

# Only Rust files, and never generated/vendored code.
case "$path" in
  *.rs) ;;
  *) exit 0 ;;
esac
case "$path" in
  */target/*|*/vendor/*) exit 0 ;;
esac

cd "${CLAUDE_PROJECT_DIR:-$(git rev-parse --show-toplevel)}"

# `cargo fmt` is available even when the rustfmt binary is not on PATH.
cargo fmt --all >/dev/null 2>&1 || true

# Advisory compile check: a failure is surfaced to Claude, not blocking.
timeout 120 cargo check --workspace --quiet
