#!/usr/bin/env bash
# Dispatch packaging for the current host or a named target.
#   ./scripts/package.sh [macos|linux|windows]
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TARGET="${1:-}"
if [ -z "$TARGET" ]; then
  case "$(uname -s)" in
    Darwin) TARGET=macos ;;
    Linux) TARGET=linux ;;
    MINGW*|MSYS*|CYGWIN*) TARGET=windows ;;
    *) echo "unsupported host; pass macos|linux|windows" >&2; exit 2 ;;
  esac
fi
case "$TARGET" in
  macos) exec "$ROOT/scripts/package-macos.sh" ;;
  linux) exec "$ROOT/scripts/package-linux.sh" ;;
  windows)
    if command -v pwsh >/dev/null 2>&1; then
      exec pwsh -NoProfile -File "$ROOT/scripts/package-windows.ps1"
    elif command -v powershell.exe >/dev/null 2>&1; then
      exec powershell.exe -NoProfile -File "$ROOT/scripts/package-windows.ps1"
    else
      echo "PowerShell is required for Windows packaging" >&2
      exit 2
    fi
    ;;
  *) echo "usage: $0 [macos|linux|windows]" >&2; exit 2 ;;
esac
