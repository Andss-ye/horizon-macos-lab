#!/usr/bin/env bash
set -euo pipefail

phase=$1
shift
if [ "${HOSTED:-false}" != true ]; then
  exec "$@"
fi

unit="horizon-rust-$phase-$$.scope"
# A pre-existing sccache daemon would compile outside the scope.
socket="$RUNNER_TEMP/ssc-$phase-$$.sock"
# Leave the runner and sampler outside the memory cap. sudo resets PATH even with -E.
status=0
sudo -n -E /usr/bin/systemd-run --scope --quiet --unit="$unit" \
  -p MemoryMax=12G -p MemorySwapMax=3G -p OOMPolicy=kill \
  --uid="$(id -u)" --gid="$(id -g)" -- \
  /usr/bin/env "PATH=$PATH" "HOME=$HOME" "SCCACHE_SERVER_UDS=$socket" "$@" || status=$?
if [ "$status" -ne 0 ]; then
  echo "::error::Rust $phase scope $unit exited with status $status" >&2
  sudo -n journalctl --no-pager -u "$unit" -n 15 >&2 || true
  sudo -n journalctl --no-pager -k --grep="oom_memcg=/system.slice/$unit," -n 5 >&2 || true
fi
if [ -S "$socket" ]; then
  sudo -n systemctl stop "$unit" || true
fi
rm -f -- "$socket" "$socket.lock"
exit "$status"
