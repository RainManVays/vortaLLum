# Source from the repository root before a local development build.
if [ -x "$PWD/.local/cargo/bin/cargo" ]; then
    export CARGO_HOME="$PWD/.local/cargo" RUSTUP_HOME="$PWD/.local/rustup"
    export PATH="$CARGO_HOME/bin:$PATH"
fi
if [ -d "$PWD/.local/pc" ]; then
    export PKG_CONFIG_PATH="$PWD/.local/pc${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
fi
export CARGO_BUILD_JOBS=8
