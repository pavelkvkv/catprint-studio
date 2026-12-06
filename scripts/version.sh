#!/usr/bin/env bash
# Version/build helper for CatPrint Studio.
#
#   scripts/version.sh current            # 0.1.0+1
#   scripts/version.sh version            # 0.1.0
#   scripts/version.sh build              # 1
#   scripts/version.sh bump patch|minor|major
#   scripts/version.sh bump-build
#   scripts/version.sh set 1.2.3
#   scripts/version.sh set-build 7
set -euo pipefail

ROOT="${CLAUDE_PROJECT_DIR:-$(git rev-parse --show-toplevel 2>/dev/null || pwd)}"
CARGO_TOML="$ROOT/Cargo.toml"
BUILD_FILE="$ROOT/BUILD_NUMBER"

read_version() {
  python3 - "$CARGO_TOML" <<'PY'
import re, sys
text = open(sys.argv[1], encoding="utf-8").read()
m = re.search(r'(?ms)^\[workspace\.package\]\s*$(.*?)(?=^\[|\Z)', text)
if not m:
    sys.exit("version.sh: [workspace.package] not found")
v = re.search(r'(?m)^version\s*=\s*"([^"]+)"\s*$', m.group(1))
if not v:
    sys.exit("version.sh: version not found in [workspace.package]")
print(v.group(1))
PY
}

write_version() {
  python3 - "$CARGO_TOML" "$1" <<'PY'
import re, sys
path, new = sys.argv[1], sys.argv[2]
text = open(path, encoding="utf-8").read()
pat = re.compile(r'(?ms)(^\[workspace\.package\]\s*$.*?^\s*version\s*=\s*")[^"]+(")')
text, n = pat.subn(lambda m: m.group(1) + new + m.group(2), text, count=1)
if n != 1:
    sys.exit("version.sh: could not rewrite [workspace.package].version")
open(path, "w", encoding="utf-8").write(text)
PY
}

read_build() {
  if [ -f "$BUILD_FILE" ] && [[ "$(tr -d '[:space:]' <"$BUILD_FILE")" =~ ^[0-9]+$ ]]; then
    printf '%s\n' "$(tr -d '[:space:]' <"$BUILD_FILE")"
  else
    echo 0
  fi
}

write_build() {
  [[ "$1" =~ ^[0-9]+$ ]] || { echo "version.sh: build number must be an integer" >&2; exit 1; }
  printf '%s\n' "$1" >"$BUILD_FILE"
}

refresh_lock() {
  # `cargo metadata --no-deps` does not rewrite local package versions in the
  # lock file; a real check does.
  ( cd "$ROOT" && timeout 180 cargo check --workspace --quiet >/dev/null 2>&1 || true )
}

cmd="${1:-current}"
case "$cmd" in
  current)
    echo "$(read_version)+$(read_build)"
    ;;
  version)
    read_version
    ;;
  build)
    read_build
    ;;
  bump)
    kind="${2:-patch}"
    current="$(read_version)"
    IFS=. read -r major minor patch <<<"$current"
    [[ "$major" =~ ^[0-9]+$ && "$minor" =~ ^[0-9]+$ && "$patch" =~ ^[0-9]+$ ]] || {
      echo "version.sh: $current is not MAJOR.MINOR.PATCH" >&2
      exit 1
    }
    case "$kind" in
      major) major=$((major + 1)); minor=0; patch=0 ;;
      minor) minor=$((minor + 1)); patch=0 ;;
      patch) patch=$((patch + 1)) ;;
      *) echo "version.sh: bump expects major|minor|patch" >&2; exit 1 ;;
    esac
    new="$major.$minor.$patch"
    write_version "$new"
    refresh_lock
    echo "$new"
    ;;
  bump-build)
    next=$(( $(read_build) + 1 ))
    write_build "$next"
    echo "$next"
    ;;
  set)
    new="${2:-}"
    [[ "$new" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || {
      echo "version.sh: set expects MAJOR.MINOR.PATCH" >&2
      exit 1
    }
    write_version "$new"
    refresh_lock
    echo "$new"
    ;;
  set-build)
    write_build "${2:-}"
    read_build
    ;;
  *)
    echo "usage: version.sh current|version|build|bump major|minor|patch|bump-build|set X.Y.Z|set-build N" >&2
    exit 1
    ;;
esac
