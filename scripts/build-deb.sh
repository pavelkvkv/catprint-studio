#!/usr/bin/env bash
# Builds a Debian package into dist/.
#
#   scripts/build-deb.sh
#
# Output (stdout): path to the .deb. Human-readable progress goes to stderr.
set -euo pipefail

ROOT="${CLAUDE_PROJECT_DIR:-$(git rev-parse --show-toplevel 2>/dev/null || pwd)}"
cd "$ROOT"
umask 022

VERSION="$("$ROOT/scripts/version.sh" version)"
BUILD="$("$ROOT/scripts/version.sh" build)"
ARCH="$(dpkg --print-architecture)"
DEB_VERSION="${VERSION}-${BUILD}"
PKG="catprint-studio"
OUT="$ROOT/dist/${PKG}_${DEB_VERSION}_${ARCH}.deb"
STAGE="$ROOT/dist/stage"
MAINTAINER="$(git config user.name 2>/dev/null || echo Pavel) <$(git config user.email 2>/dev/null || echo pavelkv.kv@gmail.com)>"
REPO="${GITHUB_REPO:-pavelkvkv/catprint-studio}"

log() { echo "build-deb: $*" >&2; }

command -v cargo >/dev/null || { log "cargo not found"; exit 1; }
command -v dpkg-deb >/dev/null || { log "dpkg-deb not found"; exit 1; }

log "building release ${VERSION} (build ${BUILD})"
cargo build --release

rm -rf "$STAGE" "$OUT"
mkdir -p "$STAGE/DEBIAN"
mkdir -p "$STAGE/usr/bin"
mkdir -p "$STAGE/usr/share/applications"
mkdir -p "$STAGE/usr/share/icons/hicolor/scalable/apps"
mkdir -p "$STAGE/usr/share/mime/packages"
mkdir -p "$STAGE/usr/share/doc/$PKG"

install -Dm755 "$ROOT/target/release/catprint-studio" "$STAGE/usr/bin/catprint-studio"
if command -v strip >/dev/null 2>&1; then
  strip --strip-unneeded "$STAGE/usr/bin/catprint-studio" 2>/dev/null || true
fi

install -Dm644 "$ROOT/packaging/catprint-studio.desktop" \
  "$STAGE/usr/share/applications/catprint-studio.desktop"
for size in 16 24 32 48 64 128 256 512; do
  install -Dm644 "$ROOT/packaging/icons/hicolor/${size}x${size}/apps/catprint-studio.png" \
    "$STAGE/usr/share/icons/hicolor/${size}x${size}/apps/catprint-studio.png"
done
install -Dm644 "$ROOT/packaging/icons/catprint-studio.svg" \
  "$STAGE/usr/share/icons/hicolor/scalable/apps/catprint-studio.svg"
install -Dm644 "$ROOT/packaging/application-x-cprint.xml" \
  "$STAGE/usr/share/mime/packages/application-x-cprint.xml"

install -Dm644 "$ROOT/README.md" "$STAGE/usr/share/doc/$PKG/README.md"
install -Dm644 "$ROOT/README.ru.md" "$STAGE/usr/share/doc/$PKG/README.ru.md"
install -Dm644 "$ROOT/LICENSE" "$STAGE/usr/share/doc/$PKG/copyright"
install -Dm644 "$ROOT/NOTICE" "$STAGE/usr/share/doc/$PKG/NOTICE"
# The binary embeds DejaVu fonts under the Bitstream Vera license.
install -Dm644 "$ROOT/crates/cprint-render/assets/fonts/LICENSE-DejaVu.txt" \
  "$STAGE/usr/share/doc/$PKG/copyright-dejavu.txt"
for doc in ARCHITECTURE.md BACKLOG.md REQUIREMENTS_TRACE.md; do
  [ -f "$ROOT/docs/$doc" ] && install -Dm644 "$ROOT/docs/$doc" "$STAGE/usr/share/doc/$PKG/$doc"
done

{
  echo "$PKG ($DEB_VERSION) unstable; urgency=medium"
  echo
  git log --pretty=format:'  * %s' -n 25 2>/dev/null || echo "  * Release build"
  echo
  echo " -- $MAINTAINER  $(date -R)"
} | gzip -9n >"$STAGE/usr/share/doc/$PKG/changelog.Debian.gz"

INSTALLED_SIZE="$(du -sk "$STAGE/usr" | cut -f1)"

cat >"$STAGE/DEBIAN/control" <<EOF
Package: $PKG
Version: $DEB_VERSION
Architecture: $ARCH
Maintainer: $MAINTAINER
Installed-Size: $INSTALLED_SIZE
Depends: libc6, libgcc-s1, apt, pkexec | policykit-1
Recommends: bluez, libvulkan1, libwayland-client0, libwayland-cursor0, libwayland-egl1, libxkbcommon0, fonts-dejavu-core, hicolor-icon-theme
Section: graphics
Priority: optional
Homepage: https://github.com/$REPO
Description: editor and driver for YHK/WalkPrint thermal printers
 CatPrint Studio prepares and prints layouts on YHK/WalkPrint thermal
 tape printers over Classic Bluetooth RFCOMM.
 .
 Features: WYSIWYG 1-bit preview, images, text, shapes, Pix-to-pix,
 pencil/eraser, device/paper profiles, battery and paper telemetry,
 project files (.cprint), PNG and ESC/POS export.
EOF

cat >"$STAGE/DEBIAN/postinst" <<'EOF'
#!/bin/sh
set -e
if command -v update-mime-database >/dev/null 2>&1; then
  update-mime-database /usr/share/mime >/dev/null 2>&1 || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database /usr/share/applications >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -f -t /usr/share/icons/hicolor >/dev/null 2>&1 || true
fi
exit 0
EOF
cp "$STAGE/DEBIAN/postinst" "$STAGE/DEBIAN/postrm"
chmod 755 "$STAGE/DEBIAN/postinst" "$STAGE/DEBIAN/postrm"

( cd "$STAGE" && find usr -type f -print0 | sort -z | xargs -0 md5sum >DEBIAN/md5sums )

dpkg-deb --root-owner-group --build "$STAGE" "$OUT" >&2

log "package: $OUT"
if command -v lintian >/dev/null 2>&1; then
  lintian --no-tag-display-limit "$OUT" || true
fi

# Keep stdout clean for callers.
echo "$OUT"
