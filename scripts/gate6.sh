#!/usr/bin/env bash
# Gate #6 harness: system info + typing CPU bench + real-display window.
# Run on a real machine/display to close issue #6; under Xvfb the output
# is a headless baseline only (see docs/GATE6-REAL-DISPLAY.md).
set -u
cd "$(dirname "$0")/.."
echo "== gate6 system =="
uname -a
echo "DISPLAY=${DISPLAY:-} WAYLAND_DISPLAY=${WAYLAND_DISPLAY:-} XDG_SESSION_TYPE=${XDG_SESSION_TYPE:-}"
command -v lscpu >/dev/null && lscpu | grep -E 'Model name|^CPU\(s\)' || true
command -v nvidia-smi >/dev/null && nvidia-smi --query-gpu=name,driver_version,memory.used --format=csv || true
ls /dev/dri 2>/dev/null || echo "no /dev/dri"
echo "== gate6 bench-native (typing CPU, no window) =="
cargo run --locked -p wc-gate -- bench-native
bench_status=$?
if [ "$bench_status" -ne 0 ]; then
  echo "gate6 bench-native FAILED status=$bench_status; skipping real-display" >&2
  exit "$bench_status"
fi
echo "== gate6 real-display (GPUI window, scripted typing) =="
cargo run --locked -p wc-gate -- real-display
exit $?
