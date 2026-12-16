#!/usr/bin/env bash
set -eu
root="$(cd -- "$(dirname -- "$(readlink -f -- "$0")")" && pwd -P)"
bin="$root/target/release/vortallum"
if [[ ! -x "$bin" ]]; then
    echo "vortaLLum • Build required: ./scripts/build.sh" >&2
    exit 1
fi
export VORTALLUM_ROOT="$root"
exec "$bin" "$@"
