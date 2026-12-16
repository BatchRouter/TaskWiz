#!/usr/bin/env bash
set -euo pipefail

scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT
tar -xzf "$1" -C "$scratch" twz taskwiz

xvfb-run -a bash -euo pipefail -c '
    export LIBGL_ALWAYS_SOFTWARE=1
    export WINIT_UNIX_BACKEND=x11
    unset WAYLAND_DISPLAY
    for binary in "$1/twz" "$1/taskwiz"; do
        "$binary" --demo desktop &
        child=$!
        trap "kill $child 2>/dev/null || true" EXIT
        timeout 20s xdotool search --sync --onlyvisible --name "^TaskWiz$"
        kill "$child"
        wait "$child" || true
        trap - EXIT
    done
' _ "$scratch"
