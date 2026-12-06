#!/usr/bin/env bash
# Isolated GUI smoke test for CatPrint Studio.
# Usage: run.sh [screenshot.png] [app.log]
set -euo pipefail

ROOT="${CLAUDE_PROJECT_DIR:-$(git rev-parse --show-toplevel 2>/dev/null || pwd)}"
cd "$ROOT"

SHOT="${1:-/tmp/catprint-gui-smoke.png}"
LOG="${2:-/tmp/catprint-gui-smoke.log}"
BIN="$ROOT/target/release/catprint-studio"

for cmd in Xvfb xdotool import cargo; do
  if ! command -v "$cmd" >/dev/null 2>&1; then
    echo "gui-smoke: не найдена команда '$cmd'" >&2
    exit 1
  fi
done

echo "gui-smoke: сборка release"
cargo build --release

tmp="$(mktemp -d)"
app_pid=""
xvfb_pid=""
cleanup() {
  if [ -n "$app_pid" ]; then kill "$app_pid" 2>/dev/null || true; fi
  if [ -n "$xvfb_pid" ]; then kill "$xvfb_pid" 2>/dev/null || true; fi
  rm -rf "$tmp"
}
trap cleanup EXIT

display="${CATPRINT_DISPLAY:-101}"
while [ -e "/tmp/.X11-unix/X$display" ]; do
  display=$((display + 1))
done

Xvfb ":$display" -screen 0 1600x1000x24 >"$tmp/xvfb.log" 2>&1 &
xvfb_pid=$!

for _ in $(seq 1 50); do
  [ -e "/tmp/.X11-unix/X$display" ] && break
  sleep 0.1
done
if [ ! -e "/tmp/.X11-unix/X$display" ]; then
  echo "gui-smoke: Xvfb не поднялся" >&2
  cat "$tmp/xvfb.log" >&2
  exit 1
fi

export DISPLAY=":$display"
export WAYLAND_DISPLAY=
export WINIT_UNIX_BACKEND=x11
export XDG_CONFIG_HOME="$tmp/config"
export XDG_STATE_HOME="$tmp/state"
export WGPU_BACKEND=vulkan
export LIBGL_ALWAYS_SOFTWARE=1
export RUST_LOG=info,catprint_studio=debug
if [ -f /usr/share/vulkan/icd.d/lvp_icd.json ]; then
  export VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json
fi

"$BIN" >"$LOG" 2>&1 &
app_pid=$!

wid=""
for _ in $(seq 1 100); do
  wid="$(xdotool search --name "CatPrint Studio" 2>/dev/null | head -1 || true)"
  if [ -n "$wid" ]; then break; fi
  if ! kill -0 "$app_pid" 2>/dev/null; then break; fi
  sleep 0.1
done

if [ -z "$wid" ]; then
  echo "gui-smoke: окно не найдено (приложение упало?), лог:" >&2
  tail -60 "$LOG" >&2
  exit 1
fi

sleep 1
import -window "$wid" "$SHOT"

if grep -q "первый кадр предпросмотра отрендерен" "$LOG" && ! grep -qi "panic" "$LOG"; then
  echo "gui-smoke: OK"
  echo "  screenshot: $SHOT"
  echo "  log:        $LOG"
  echo "  display:    :$display (уже остановлен)"
else
  echo "gui-smoke: FAIL — проверьте $LOG" >&2
  tail -80 "$LOG" >&2
  exit 2
fi
