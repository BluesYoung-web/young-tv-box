#!/usr/bin/env bash
# Cargo wrapper that records the native nsh Linux runner command so the ARM32
# release build can rerun the exact same feature selection.
set -euo pipefail

if [[ "$1" == "build" && "$*" == *rust-linux* ]]; then
  : "${YOUNGTV_ARM32_COMMAND_FILE:?YOUNGTV_ARM32_COMMAND_FILE is required}"
  printf '%s\n' "$@" > "$YOUNGTV_ARM32_COMMAND_FILE"
fi

exec cargo "$@"
