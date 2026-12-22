#!/usr/bin/env bash
# Builds crawler-host-java into build/install/crawler-host (the classpath the Rust side spawns).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
GRADLE="${GRADLE:-}"
if [ -z "$GRADLE" ]; then
  GRADLE="$(command -v gradle || true)"
fi
if [ -z "$GRADLE" ]; then
  GRADLE="$(ls "$HOME"/.gradle/wrapper/dists/gradle-9.2.1-all/*/gradle-9.2.1/bin/gradle 2>/dev/null | head -1 || true)"
fi
if [ -z "$GRADLE" ]; then
  echo "gradle 9.2.1 not found; set GRADLE=/path/to/gradle" >&2
  exit 1
fi
cd "$ROOT/crawler-host-java"
exec "$GRADLE" --console=plain installDist
