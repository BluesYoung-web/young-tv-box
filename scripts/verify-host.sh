#!/usr/bin/env bash
# Integration check through the JVM HTTP host protocol using a user-supplied config:
#   ./scripts/verify-host.sh <config-url> <csp_Api>
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
CONFIG="${1:-}"
API="${2:-}"
if [ -z "$CONFIG" ] || [ -z "$API" ]; then
  echo "usage: $0 <config-url> <csp_Api>" >&2
  exit 2
fi
HOST_CP="$ROOT/crawler-host-java/build/install/crawler-host/lib/*"
if [ ! -d "$ROOT/crawler-host-java/build/install/crawler-host/lib" ]; then
  echo "crawler-host not built; run: ./scripts/build-host.sh" >&2
  exit 2
fi
if [ -z "${CARGO_TARGET_DIR:-}" ] && [ -d "$ROOT/target/debug" ]; then
  BIN="$ROOT/target/debug/examples/verify_host"
else
  BIN="${CARGO_TARGET_DIR:-$ROOT/target}/debug/examples/verify_host"
fi
if [ ! -x "$BIN" ]; then
  (cd "$ROOT" && cargo build -p tvbox-jvm --example verify_host >&2)
fi
export YOUNGTV_ROOT="$ROOT"
export YOUNGTV_HOST_CP="${YOUNGTV_HOST_CP:-$HOST_CP}"
WORK="${YOUNGTV_VERIFY_WORKDIR:-$ROOT/.cache/verify-host}"
exec "$BIN" "$CONFIG" "$API" "$WORK"
