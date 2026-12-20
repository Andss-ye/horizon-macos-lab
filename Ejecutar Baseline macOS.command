#!/bin/bash
set -euo pipefail

LAB_ROOT="$(cd "$(dirname "$0")" && pwd)"
source "$LAB_ROOT/lab/macos-common.sh"
lab_setup
lab_prepare_resources
python3 -c 'import sys; sys.exit(sys.version_info < (3, 9))' ||
    lab_error "Instala Python 3.9 o posterior."

options=()
model="$(sysctl -n hw.model 2>/dev/null || true)"
if [[ "$model" == VirtualMac* ]]; then
    options=(--offscreen)
else
    printf '\n¿Permitir powermetrics con sudo para medir potencia? [s/N] '
    answer=
    IFS= read -r answer || true
    if [[ "$answer" == [sS] ]] && /usr/bin/sudo -v; then
        :
    else
        options=(--skip-powermetrics)
    fi
fi

reports="$(python3 "$LAB_ROOT/lab/collect_baseline.py" --resources "$LAB_RESOURCES" \
    --horizon-bin "$LAB_BIN" "${options[@]+"${options[@]}"}")"
printf '%s\n' "$reports"
open -t "${reports##*$'\n'}"
