#!/usr/bin/env bash
# PreToolUse (Edit|Write): protect generated/spec/vendored files from direct edits.
set -euo pipefail

payload="$(cat)"
path="$(printf '%s' "$payload" | jq -r '.tool_input.file_path // empty')"

case "$path" in
  Cargo.lock|*/Cargo.lock|\
  docs/ТЗ_CatPrint_Studio.md|*/docs/ТЗ_CatPrint_Studio.md|\
  vendor/egui-winit/*|*/vendor/egui-winit/*)
    echo "Прямая правка запрещена: Cargo.lock меняется через cargo; docs/ТЗ_CatPrint_Studio.md — источник истины; vendor/egui-winit — осознанный локальный патч. Если изменение действительно нужно, попросите пользователя подтвердить и обновите правило." >&2
    exit 2
    ;;
esac

exit 0
