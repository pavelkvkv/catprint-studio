#!/usr/bin/env bash
# Build a .deb, commit the version/build bump, tag, push and publish a GitHub release.
#
#   scripts/release.sh [--bump major|minor|patch] [--private|--public]
#                      [--repo owner/name] [--skip-tests] [--no-push]
#
# Token: GH_TOKEN / GITHUB_TOKEN, otherwise the git credential store for
# github.com (the personal-account token configured on this machine).
set -euo pipefail

ROOT="${CLAUDE_PROJECT_DIR:-$(git rev-parse --show-toplevel 2>/dev/null || pwd)}"
cd "$ROOT"

REPO="${GITHUB_REPO:-pavelkvkv/catprint-studio}"
VISIBILITY="${GITHUB_VISIBILITY:-private}"
BUMP=""
RUN_TESTS=1
PUSH=1

while [ $# -gt 0 ]; do
  case "$1" in
    --bump) BUMP="${2:-}"; shift 2 ;;
    --repo) REPO="${2:-}"; shift 2 ;;
    --private) VISIBILITY="private"; shift ;;
    --public) VISIBILITY="public"; shift ;;
    --skip-tests) RUN_TESTS=0; shift ;;
    --no-push) PUSH=0; shift ;;
    -h|--help)
      sed -n '2,12p' "$0" | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    *) echo "release: unknown argument: $1" >&2; exit 1 ;;
  esac
done

log() { echo "release: $*" >&2; }
die() { echo "release: $*" >&2; exit 1; }

[ -n "$REPO" ] || die "empty repository name"
[[ "$REPO" == */* ]] || die "--repo must be owner/name"

if [ -n "$(git status --porcelain)" ]; then
  die "working tree is not clean; commit changes before releasing"
fi

if [ "$RUN_TESTS" = 1 ]; then
  log "cargo test --workspace"
  cargo test --workspace
fi

if [ -n "$BUMP" ]; then
  case "$BUMP" in major|minor|patch) ;; *) die "--bump expects major|minor|patch" ;; esac
  log "bumping $BUMP"
  "$ROOT/scripts/version.sh" bump "$BUMP" >/dev/null
fi

BUILD="$("$ROOT/scripts/version.sh" bump-build)"
VERSION="$("$ROOT/scripts/version.sh" version)"
DEB_VERSION="${VERSION}-${BUILD}"
TAG="v${VERSION}+${BUILD}"

git rev-parse -q --verify "refs/tags/$TAG" >/dev/null && die "tag $TAG already exists"

log "version $VERSION, build $BUILD ($TAG)"
DEB="$("$ROOT/scripts/build-deb.sh")"
[ -f "$DEB" ] || die "package was not produced"
SHA_FILE="$DEB.sha256"
sha256sum "$DEB" | awk '{print $1}' >"$SHA_FILE"

git add Cargo.toml Cargo.lock BUILD_NUMBER
git commit -m "Релиз $TAG"
git tag -a "$TAG" -m "CatPrint Studio $TAG"

if [ "$PUSH" = 0 ]; then
  log "local-only mode: package $DEB, tag $TAG created; nothing pushed"
  echo "$DEB"
  exit 0
fi

token=""
if [ -n "${GH_TOKEN:-}" ]; then
  token="$GH_TOKEN"
elif [ -n "${GITHUB_TOKEN:-}" ]; then
  token="$GITHUB_TOKEN"
elif [ -r "${HOME}/Credentials/github_api.txt" ]; then
  # Personal-account token (not the organisation one).
  token="$(tr -d '\r\n' <"${HOME}/Credentials/github_api.txt")"
else
  token="$(printf 'protocol=https\nhost=github.com\n\n' \
    | GIT_TERMINAL_PROMPT=0 git credential fill 2>/dev/null \
    | sed -n 's/^password=//p')"
fi
[ -n "$token" ] || die "no GitHub token (GH_TOKEN, ~/Credentials/github_api.txt or git credential store)"

tmp="$(mktemp -d)"
cleanup() { rm -rf "$tmp"; }
trap cleanup EXIT

# Git must use this personal token, not a stored token with narrower access.
export GITHUB_TOKEN="$token"
askpass="$tmp/askpass.sh"
cat >"$askpass" <<'ASKPASS'
#!/bin/sh
case "$1" in
  *Username*) printf '%s\n' x-access-token ;;
  *Password*) printf '%s\n' "${GITHUB_TOKEN:-}" ;;
  *) printf '\n' ;;
esac
ASKPASS
chmod 700 "$askpass"
git_auth() {
  GIT_ASKPASS="$askpass" GIT_TERMINAL_PROMPT=0 git -c credential.helper= "$@"
}

api() {
  local method="$1" url="$2" data="${3:-}" out="$4"
  local args=(-sS -X "$method" -H "Authorization: Bearer $token"
              -H "Accept: application/vnd.github+json"
              -H "X-GitHub-Api-Version: 2022-11-28"
              -o "$out" -w '%{http_code}')
  if [ -n "$data" ]; then
    args+=(-H "Content-Type: application/json" -d "$data")
  fi
  curl "${args[@]}" "$url"
}

# ------------------------------------------------------------------
# Repository (create under the personal account if missing)
# ------------------------------------------------------------------
code="$(api GET "https://api.github.com/repos/$REPO" "" "$tmp/repo.json")"
if [ "$code" = "404" ]; then
  name="${REPO#*/}"
  private=false
  [ "$VISIBILITY" = "private" ] && private=true
  payload="$(jq -n --arg name "$name" --argjson private "$private" '{
    name: $name,
    description: "CatPrint Studio — editor and driver for YHK/WalkPrint thermal printers",
    private: $private,
    has_issues: true,
    has_wiki: false,
    has_projects: false,
    auto_init: false
  }')"
  code="$(api POST "https://api.github.com/user/repos" "$payload" "$tmp/create.json")"
  case "$code" in
    200|201) log "created repository $REPO ($VISIBILITY)" ;;
    *) cat "$tmp/create.json" >&2; die "could not create repository (HTTP $code)" ;;
  esac
elif [ "$code" != "200" ]; then
  cat "$tmp/repo.json" >&2
  die "could not read repository (HTTP $code)"
fi

remote_url="https://github.com/$REPO.git"
if git remote get-url origin >/dev/null 2>&1; then
  git remote set-url origin "$remote_url"
else
  git remote add origin "$remote_url"
fi

branch="$(git symbolic-ref --short HEAD)"
log "pushing $branch and $TAG to $REPO"
git_auth push -u origin "$branch"
git_auth push origin "$TAG"

# ------------------------------------------------------------------
# GitHub Release + assets
# ------------------------------------------------------------------
code="$(api GET "https://api.github.com/repos/$REPO/releases/tags/$TAG" "" "$tmp/existing.json")"
if [ "$code" = "200" ]; then
  die "release for $TAG already exists"
fi

prev_tag="$(git tag --sort=-creatordate | grep -vx "$TAG" | head -1 || true)"
if [ -n "$prev_tag" ]; then
  commits="$(git log --pretty=format:'- %s' "$prev_tag..HEAD")"
else
  commits="$(git log --pretty=format:'- %s' -n 40)"
fi

notes="$tmp/notes.md"
{
  echo "## CatPrint Studio $TAG"
  echo
  echo "Debian package: \`$(basename "$DEB")\`"
  echo
  echo "### Changes"
  echo
  printf '%s\n' "$commits"
  echo
  echo "### Installation"
  echo
  echo '```bash'
  echo "sudo apt install ./$(basename "$DEB")"
  echo '```'
  echo
  echo "---"
  echo
  echo "## CatPrint Studio $TAG"
  echo
  echo "Пакет Debian: \`$(basename "$DEB")\`"
  echo
  echo "### Изменения"
  echo
  printf '%s\n' "$commits"
  echo
  echo "### Установка"
  echo
  echo '```bash'
  echo "sudo apt install ./$(basename "$DEB")"
  echo '```'
} >"$notes"

payload="$(jq -n \
  --arg tag "$TAG" \
  --arg target "$branch" \
  --arg name "CatPrint Studio $TAG" \
  --rawfile body "$notes" \
  '{tag_name: $tag, target_commitish: $target, name: $name, body: $body, draft: false, prerelease: false}')"

code="$(api POST "https://api.github.com/repos/$REPO/releases" "$payload" "$tmp/release.json")"
case "$code" in
  200|201) ;;
  *) cat "$tmp/release.json" >&2; die "could not create release (HTTP $code)" ;;
esac

release_id="$(jq -r '.id' "$tmp/release.json")"
release_url="$(jq -r '.html_url' "$tmp/release.json")"
[ "$release_id" != "null" ] || die "release response has no id"

upload_asset() {
  local file="$1" content_type="$2" name
  name="$(basename "$file")"
  code="$(curl -sS -X POST \
    -H "Authorization: Bearer $token" \
    -H "Accept: application/vnd.github+json" \
    -H "Content-Type: $content_type" \
    --data-binary @"$file" \
    -o "$tmp/asset.json" -w '%{http_code}' \
    "https://uploads.github.com/repos/$REPO/releases/$release_id/assets?name=$name")"
  case "$code" in
    200|201) log "uploaded $name" ;;
    *) cat "$tmp/asset.json" >&2; die "could not upload $name (HTTP $code)" ;;
  esac
}

upload_asset "$DEB" "application/vnd.debian.binary-package"
upload_asset "$SHA_FILE" "text/plain"

log "release published: $release_url"
echo "$release_url"
echo "$DEB"
