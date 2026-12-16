# Sourced by build.sh. The unit separator preserves spaces in checkout paths.
if [[ -z "${CARGO_ENCODED_RUSTFLAGS:-}" && -n "${RUSTFLAGS:-}" ]]; then
    CARGO_ENCODED_RUSTFLAGS=${RUSTFLAGS// /$'\x1f'}
fi
for map in "$HOME=/home/build" "${CARGO_HOME:-$HOME/.cargo}=/cargo" "$PWD=/src/vortallum"; do
    CARGO_ENCODED_RUSTFLAGS="${CARGO_ENCODED_RUSTFLAGS:+$CARGO_ENCODED_RUSTFLAGS$'\x1f'}--remap-path-prefix=$map"
done
export CARGO_ENCODED_RUSTFLAGS
