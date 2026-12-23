#!/usr/bin/env bash
# Builds the Young TV Box Linux ARM32 (armv7hf) runner and a matching JRE in a
# Debian 12 armhf container. Run after `nsh package --target linux` generated
# the app directory and the `.nsh/rust` workspace.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="${OUT:-$ROOT/.nsh/out}"
APP_DIR="${APP_DIR:-$(find "$OUT" -maxdepth 2 -type d -name 'Young TV Box' | head -1)}"
EXECUTABLE="${YOUNGTV_EXECUTABLE:-$(python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); print("".join(c for c in d["name"] if c.isalnum()))' "$ROOT/nsh.json")}"
JRE_OUT="${ARM32_JRE_OUT:-$ROOT/.arm32-jre}"
TARGET_DIR="${ARM32_CARGO_TARGET_DIR:-$ROOT/.arm32-cargo-target}"
CARGO_HOME="${ARM32_CARGO_HOME:-$HOME/.cargo-arm32}"
COMMAND_FILE="${YOUNGTV_ARM32_COMMAND_FILE:-$ROOT/.arm32-cargo-command}"
IMAGE="${ARM32_IMAGE:-young-tv-box-arm32-builder:ci}"
TARGET_TRIPLE="${ARM32_TARGET_TRIPLE:-armv7-unknown-linux-gnueabihf}"
MODULES="java.base,java.compiler,java.datatransfer,java.desktop,java.instrument,java.logging,java.management,java.management.rmi,java.naming,java.net.http,java.prefs,java.rmi,java.scripting,java.security.jgss,java.security.sasl,java.sql,java.transaction.xa,java.xml,jdk.crypto.ec,jdk.httpserver,jdk.unsupported,jdk.zipfs"

fail() {
  echo "$*" >&2
  exit 1
}

command -v docker >/dev/null 2>&1 || fail "docker is required to build the Linux ARM32 package"
[ -n "$APP_DIR" ] && [ -d "$APP_DIR" ] || fail "Linux app directory not found under $OUT"
[ -f "$COMMAND_FILE" ] || fail "captured cargo command not found: $COMMAND_FILE"

mapfile -t CARGO_ARGS < "$COMMAND_FILE"
[ "${#CARGO_ARGS[@]}" -gt 0 ] || fail "captured cargo command is empty"
printf '%s\n' "${CARGO_ARGS[@]}" | grep -q -- '--target' || CARGO_ARGS+=(--target "$TARGET_TRIPLE")

mkdir -p "$TARGET_DIR" "$CARGO_HOME"

echo "==> building the Linux ARM32 runner"
docker run --rm \
  --user "$(id -u):$(id -g)" \
  --env HOME=/tmp \
  --env CARGO_HOME=/tmp/cargo-home \
  --env CARGO_TARGET_DIR=/tmp/cargo-target \
  --env RUSTUP_HOME=/usr/local/rustup \
  --volume "$ROOT:$ROOT" \
  --volume "$CARGO_HOME:/tmp/cargo-home" \
  --volume "$TARGET_DIR:/tmp/cargo-target" \
  --workdir "$ROOT" \
  "$IMAGE" \
  cargo "${CARGO_ARGS[@]}"

RUNNER="$(find "$TARGET_DIR/$TARGET_TRIPLE/runner" -type f -name '*rust-linux' | head -1)"
[ -n "$RUNNER" ] || fail "Linux ARM32 runner not found under $TARGET_DIR/$TARGET_TRIPLE"
file "$RUNNER" | grep -E 'ELF 32-bit.*ARM' >/dev/null \
  || fail "built runner is not an ARM32 executable: $RUNNER"
echo "==> installing $RUNNER as $APP_DIR/$EXECUTABLE"
cp -f "$RUNNER" "$APP_DIR/$EXECUTABLE"
chmod 0755 "$APP_DIR/$EXECUTABLE"

echo "==> building the Linux ARM32 runtime"
JRE_PARENT="$ROOT/.arm32-jre-parent"
rm -rf "$JRE_OUT" "$JRE_PARENT"
mkdir -p "$JRE_PARENT"
docker run --rm \
  --user "$(id -u):$(id -g)" \
  --env HOME=/tmp \
  --volume "$ROOT:$ROOT" \
  --volume "$JRE_PARENT:/tmp/jlink-parent" \
  --workdir "$ROOT" \
  "$IMAGE" \
  jlink \
  --add-modules "$MODULES" \
  --strip-debug \
  --no-header-files \
  --no-man-pages \
  --output /tmp/jlink-parent/jre
mv "$JRE_PARENT/jre" "$JRE_OUT"
rmdir "$JRE_PARENT"

[ -x "$JRE_OUT/bin/java" ] || fail "Linux ARM32 JRE not found at $JRE_OUT"
file "$JRE_OUT/bin/java" | grep -E 'ELF 32-bit.*ARM' >/dev/null \
  || fail "bundled java runtime is not ARM32: $JRE_OUT/bin/java"
echo "arm32 runner: $APP_DIR/$EXECUTABLE"
echo "arm32 jre: $JRE_OUT"
