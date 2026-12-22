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

NSH_ARGS=(package --target linux --out "$OUT")
if [ -n "${APP_VERSION:-}" ]; then
  NSH_ARGS+=(--app-version "$APP_VERSION")
fi
(cd "$ROOT" && nsh "${NSH_ARGS[@]}")
APP_DIR="${APP_DIR:-$(find "$OUT" -maxdepth 2 -type d -name 'Young TV Box' | head -1)}"
if [ -z "${APP_DIR:-}" ] || [ ! -d "$APP_DIR" ]; then
  echo "linux package directory not found under $OUT" >&2
  exit 2
fi

rm -rf "$APP_DIR/jre" "$APP_DIR/host" "$APP_DIR/checksums.txt"
mkdir -p "$APP_DIR/host/lib" "$APP_DIR/licenses"
cp -a "$JRE_SRC" "$APP_DIR/jre"
cp -a "$HOST_SRC/." "$APP_DIR/host/lib/"
cp "$ROOT/LICENSE" "$APP_DIR/licenses/LICENSE"
cp "$ROOT/THIRD_PARTY_NOTICES.md" "$APP_DIR/licenses/THIRD_PARTY_NOTICES.md"
rm -rf "$APP_DIR/licenses/LICENSES"
cp -R "$ROOT/LICENSES" "$APP_DIR/licenses/LICENSES"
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
