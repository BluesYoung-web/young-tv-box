#!/usr/bin/env bash
# Packages Young TV Box for macOS with a bundled minimal JRE (jlink) and
# the crawler JVM host jars.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="${OUT:-$ROOT/.nsh/out}"
APP="$OUT/Young TV Box.app"
RES="$APP/Contents/Resources"

if [ ! -d "$ROOT/crawler-host-java/build/install/crawler-host/lib" ]; then
  "$ROOT/scripts/build-host.sh"
fi

echo "==> nsh package --target macos"
NSH_ARGS=(package --target macos --out "$OUT")
if [ -n "${APP_VERSION:-}" ]; then
  NSH_ARGS+=(--app-version "$APP_VERSION")
fi
(cd "$ROOT" && nsh "${NSH_ARGS[@]}")

if [ ! -d "$APP" ]; then
  echo "package output missing: $APP" >&2
  exit 2
fi

echo "==> staging runtime in $RES"
rm -rf "$RES/jre" "$RES/host" "$RES/lib" "$RES/licenses" "$RES/checksums.txt"
mkdir -p "$RES/host/lib" "$RES/licenses"

python3 "$ROOT/scripts/bundle_macos_dylibs.py" "$APP"

cp -R "$ROOT/crawler-host-java/build/install/crawler-host/lib/." "$RES/host/lib/"
cp "$ROOT/LICENSE" "$RES/licenses/LICENSE"
cp "$ROOT/THIRD_PARTY_NOTICES.md" "$RES/licenses/THIRD_PARTY_NOTICES.md"
cp -R "$ROOT/LICENSES" "$RES/licenses/LICENSES"

JAVA_HOME_PATH="$(java -XshowSettings:properties -version 2>&1 | awk -F' = ' '/java.home =/{print $2; exit}')"
if [ -z "${JAVA_HOME_PATH:-}" ] || [ ! -x "$JAVA_HOME_PATH/bin/jlink" ]; then
  echo "jlink not found; set JAVA_HOME to a JDK 17" >&2
  exit 2
fi
MODULES="java.base,java.compiler,java.datatransfer,java.desktop,java.instrument,java.logging,java.management,java.management.rmi,java.naming,java.net.http,java.prefs,java.rmi,java.scripting,java.security.jgss,java.security.sasl,java.sql,java.transaction.xa,java.xml,jdk.crypto.ec,jdk.httpserver,jdk.unsupported,jdk.zipfs"
if ! "$JAVA_HOME_PATH/bin/jlink" \
  --add-modules "$MODULES" \
  --strip-debug --no-header-files --no-man-pages \
  --output "$RES/jre" >/dev/null 2>&1; then
  echo "jlink minimal runtime failed; copying full JDK runtime" >&2
  rm -rf "$RES/jre"
  cp -R "$JAVA_HOME_PATH" "$RES/jre"
fi
if [ -d "$JAVA_HOME_PATH/legal" ]; then
  cp -R "$JAVA_HOME_PATH/legal" "$RES/licenses/jdk-legal"
fi

cat > "$RES/licenses/README.txt" <<'EOF'
Young TV Box bundles third-party runtimes:
- OpenJDK 17 runtime and its legal notices (licenses/jdk-legal)
- crawler JVM host dependencies (dex-translator/dex2jar, gson, okhttp, jsoup, android-json, bcprov)
- native NSH runtime and Rust crates
- bundled libmpv and its Homebrew dylib dependencies (licenses/libmpv* and dependency license files)

See LICENSE, THIRD_PARTY_NOTICES.md and LICENSES/.

See checksums.txt for SHA-256 checksums of all bundled runtime files.
EOF

echo "==> ad-hoc code signing"
for dylib in "$RES/lib"/*.dylib; do
  [ -e "$dylib" ] || continue
  codesign --force --sign - "$dylib" >/dev/null
done
codesign --force --sign - "$APP/Contents/MacOS/YoungTVBox" >/dev/null

(cd "$RES" && find jre host -type f | LC_ALL=C sort | while IFS= read -r file; do
  shasum -a 256 "$file"
done) > "$RES/checksums.txt"

# checksums.txt lives in Resources, so re-seal the outer bundle after writing it.
codesign --force --sign - "$APP" >/dev/null
codesign --verify --deep --strict "$APP"

if [ -n "${DMG_OUT:-}" ]; then
  echo "==> creating DMG $DMG_OUT"
  mkdir -p "$(dirname "$DMG_OUT")"
  STAGE="$(mktemp -d)"
  trap 'rm -rf "$STAGE"' EXIT
  cp -R "$APP" "$STAGE/"
  ln -s /Applications "$STAGE/Applications"
  rm -f "$DMG_OUT"
  hdiutil create -volname "Young TV Box" -srcfolder "$STAGE" -ov -format UDZO "$DMG_OUT" >/dev/null
  hdiutil verify "$DMG_OUT" >/dev/null
  echo "dmg: $DMG_OUT"
fi

echo "packaged: $APP"
du -sh "$APP"
