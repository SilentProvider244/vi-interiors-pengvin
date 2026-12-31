#!/bin/bash
# Builds the mod into dist/vi-interiors. The recipes there are those of the Windows release and its extensions "homes" and "shops".
set -e
cd "$(dirname "$(readlink -f "$0")")"
RUSTFLAGS="--remap-path-prefix=$HOME=/build" cargo build --release --locked -j4
cp target/release/libvi_interiors.so dist/vi-interiors/
! grep -aq "$HOME" dist/vi-interiors/libvi_interiors.so
