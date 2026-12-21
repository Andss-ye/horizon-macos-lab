#!/bin/bash
set -euo pipefail

LAB_ROOT="$(cd "$(dirname "$0")" && pwd)"
source "$LAB_ROOT/lab/macos-common.sh"
lab_setup
lab_prepare_resources

game="$LAB_ROOT/.local/macos-lab-play"
mkdir -p "$game"
set -- --game-dir "$game" --home "$game" --resources "$LAB_RESOURCES"
if session_file="$(lab_cached_session)"; then
    set -- "$@" --session-file "$session_file"
fi
exec "$LAB_BIN" "$@"
