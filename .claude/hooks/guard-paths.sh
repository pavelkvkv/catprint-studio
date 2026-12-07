#!/usr/bin/env bash
# PreToolUse (Edit|Write): protect generated/spec/vendored files from direct edits.
set -euo pipefail

payload="$(cat)"
path="$(printf '%s' "$payload" | jq -r '.tool_input.file_path // empty')"

# docs/ТЗ_CatPrint_Studio.md был защищён как источник истины; пользователь
# явно разрешил прямую правку 2026-12-07, поэтому путь убран из списка.
case "$path" in
  Cargo.lock|*/Cargo.lock|\
  vendor/egui-winit/*|*/vendor/egui-winit/*)
    echo "Прямая правка запрещена: Cargo.lock меняется через cargo; vendor/egui-winit — осознанный локальный патч." >&2
    exit 2
    ;;
esac

exit 0
