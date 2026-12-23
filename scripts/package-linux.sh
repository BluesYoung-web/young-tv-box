#!/usr/bin/env bash
# Packages Young TV Box for Linux with a bundled runtime directory.
# Provide a Linux JRE via:
#   YOUNGTV_LINUX_JRE=/path/to/jre
# Optional HOST_CP overrides crawler-host-java/build/install/crawler-host/lib.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="${OUT:-$ROOT/.nsh/out}"
JRE_SRC="${YOUNGTV_LINUX_JRE:-${JAVA_HOME:-}}"
HOST_SRC="${YOUNGTV_HOST_CP_DIR:-$ROOT/crawler-host-java/build/install/crawler-host/lib}"

if [ -z "$JRE_SRC" ] && [ -d "$ROOT/runtime/linux/jre" ]; then
  JRE_SRC="$ROOT/runtime/linux/jre"
fi
if [ -z "$JRE_SRC" ] || [ ! -d "$JRE_SRC" ]; then
  echo "YOUNGTV_LINUX_JRE must point to a Linux JRE directory (bin/java)" >&2
  exit 2
fi
if [ ! -d "$HOST_SRC" ]; then
  "$ROOT/scripts/build-host.sh"
fi

if [ "${SKIP_NSH:-0}" != "1" ]; then
  NSH_ARGS=(package --target linux --out "$OUT")
  if [ -n "${APP_VERSION:-}" ]; then
    NSH_ARGS+=(--app-version "$APP_VERSION")
  fi
  (cd "$ROOT" && nsh "${NSH_ARGS[@]}")
fi
APP_DIR="${APP_DIR:-$(find "$OUT" -maxdepth 2 -type d -name 'Young TV Box' | head -1)}"
if [ -z "${APP_DIR:-}" ] || [ ! -d "$APP_DIR" ]; then
  echo "linux package directory not found under $OUT" >&2
  exit 2
fi

rm -rf "$APP_DIR/jre" "$APP_DIR/host" "$APP_DIR/checksums.txt"
mkdir -p "$APP_DIR/host/lib" "$APP_DIR/licenses"
MODULES="java.base,java.compiler,java.datatransfer,java.desktop,java.instrument,java.logging,java.management,java.management.rmi,java.naming,java.net.http,java.prefs,java.rmi,java.scripting,java.security.jgss,java.security.sasl,java.sql,java.transaction.xa,java.xml,jdk.crypto.ec,jdk.httpserver,jdk.unsupported,jdk.zipfs"
if [ "${SKIP_JLINK:-0}" = "1" ]; then
  cp -a "$JRE_SRC" "$APP_DIR/jre"
elif [ -x "$JRE_SRC/bin/jlink" ]; then
  if ! "$JRE_SRC/bin/jlink" \
    --add-modules "$MODULES" \
    --strip-debug --no-header-files --no-man-pages \
    --output "$APP_DIR/jre" >/dev/null 2>&1; then
    echo "jlink minimal runtime failed; copying full JDK runtime" >&2
    rm -rf "$APP_DIR/jre"
    cp -a "$JRE_SRC" "$APP_DIR/jre"
  fi
else
  cp -a "$JRE_SRC" "$APP_DIR/jre"
fi
cp -a "$HOST_SRC/." "$APP_DIR/host/lib/"
cp "$ROOT/LICENSE" "$APP_DIR/licenses/LICENSE"
cp "$ROOT/THIRD_PARTY_NOTICES.md" "$APP_DIR/licenses/THIRD_PARTY_NOTICES.md"
rm -rf "$APP_DIR/licenses/LICENSES"
cp -R "$ROOT/LICENSES" "$APP_DIR/licenses/LICENSES"
if [ -d "$JRE_SRC/legal" ]; then
  cp -R "$JRE_SRC/legal" "$APP_DIR/licenses/jdk-legal"
fi
find "$APP_DIR/jre" -name 'LICENSE*' -o -name 'COPYING*' | while IFS= read -r f; do
  cp "$f" "$APP_DIR/licenses/$(basename "$f")" 2>/dev/null || true
done
cat > "$APP_DIR/licenses/README.txt" <<'EOF'
Bundled runtime: OpenJDK JRE legal notices, crawler JVM host dependencies
(dex-translator/dex2jar, gson, okhttp, jsoup, android-json, bcprov), and the
native NSH runtime. See LICENSE, THIRD_PARTY_NOTICES.md and LICENSES/.
EOF
(cd "$APP_DIR" && find jre host -type f | LC_ALL=C sort | while IFS= read -r f; do
  sha256sum "$f"
done > checksums.txt)

BUNDLE_TGZ="$OUT/Young TV Box-linux-bundled.tar.gz"
echo "==> writing $BUNDLE_TGZ"
COPYFILE_DISABLE=1 tar -czf "$BUNDLE_TGZ" -C "$(dirname "$APP_DIR")" "$(basename "$APP_DIR")"
echo "packaged: $APP_DIR"
echo "archive: $BUNDLE_TGZ"

if [ -n "${DEB_OUT:-}" ]; then
  if ! command -v dpkg-deb >/dev/null 2>&1; then
    echo "dpkg-deb is required to build the Debian package" >&2
    exit 2
  fi
  APP_ID="${YOUNGTV_APP_ID:-$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["id"])' "$ROOT/nsh.json")}"
  EXECUTABLE="${YOUNGTV_EXECUTABLE:-$(python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); print("".join(c for c in d["name"] if c.isalnum()))' "$ROOT/nsh.json")}"
  DEB_ARCH="${DEB_ARCH:-$(dpkg --print-architecture)}"
  DEB_STAGE="$(mktemp -d)"
  trap 'rm -rf "$DEB_STAGE"' EXIT
  ROOTFS="$DEB_STAGE/root"
  LIB_DIR="$ROOTFS/usr/lib/$APP_ID"
  mkdir -p "$LIB_DIR" "$ROOTFS/usr/bin" "$ROOTFS/usr/share/applications" \
    "$ROOTFS/usr/share/metainfo" "$ROOTFS/DEBIAN"
  if [ ! -f "$APP_DIR/$EXECUTABLE" ]; then
    echo "Linux executable missing: $APP_DIR/$EXECUTABLE" >&2
    exit 2
  fi
  cp -a "$APP_DIR/." "$LIB_DIR/"
  rm -f "$LIB_DIR/$APP_ID.desktop" "$LIB_DIR/$APP_ID.png" "$LIB_DIR/$APP_ID.metainfo.xml"
  ln -s "../lib/$APP_ID/$EXECUTABLE" "$ROOTFS/usr/bin/$EXECUTABLE"
  if [ -f "$APP_DIR/$APP_ID.desktop" ]; then
    cp "$APP_DIR/$APP_ID.desktop" "$ROOTFS/usr/share/applications/$APP_ID.desktop"
  fi
  if [ -f "$APP_DIR/$APP_ID.png" ]; then
    mkdir -p "$ROOTFS/usr/share/icons/hicolor/256x256/apps"
    cp "$APP_DIR/$APP_ID.png" "$ROOTFS/usr/share/icons/hicolor/256x256/apps/$APP_ID.png"
  fi
  if [ -f "$APP_DIR/$APP_ID.metainfo.xml" ]; then
    cp "$APP_DIR/$APP_ID.metainfo.xml" "$ROOTFS/usr/share/metainfo/$APP_ID.metainfo.xml"
  fi
  DEB_VERSION="${APP_VERSION:-0.0.1}"
  INSTALLED_KIB="$(du -sk "$LIB_DIR" | awk '{print $1}')"
  cat > "$ROOTFS/DEBIAN/control" <<EOF
Package: young-tv-box
Version: $DEB_VERSION
Architecture: $DEB_ARCH
Maintainer: Young TV Box <noreply@young-tv-box.local>
Installed-Size: $INSTALLED_KIB
Depends: libgtk-4-1, libwebkitgtk-6.0-4
Section: misc
Priority: optional
Homepage: https://github.com/BluesYoung-web/young-tv-box
Description: TVBox-compatible desktop client for Linux
 Young TV Box is a TVBox-compatible desktop client with a local JVM spider
 host and embedded player support.
EOF
  mkdir -p "$(dirname "$DEB_OUT")"
  rm -f "$DEB_OUT"
  echo "==> writing $DEB_OUT"
  dpkg-deb --root-owner-group --build "$ROOTFS" "$DEB_OUT" >/dev/null
  dpkg-deb --info "$DEB_OUT" >/dev/null
  echo "deb: $DEB_OUT"
fi
