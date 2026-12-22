#!/bin/bash
# Makes dist/Termkyn-<version>-<arch>.AppImage for each architecture asked for (both by default).
# Downloads the official AppImage runtime (fixed version, checked by SHA-256) and builds the static
# executable. At the end it deletes the ones of other versions from dist/: only the new ones stay.
#   scripts/package.sh [x86_64] [aarch64]
set -euo pipefail
cd "$(dirname "$0")/.."

RUNTIME_VER=20251108
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
mkdir -p downloads dist
for arch in ${@:-x86_64 aarch64}; do
    runtime=downloads/runtime-$arch-$RUNTIME_VER
    if [ ! -f "$runtime" ]; then
        # crates/packager checks that it is the right one, by its SHA-256.
        curl -fL --proto '=https' -o "$runtime" \
            "https://github.com/AppImage/type2-runtime/releases/download/$RUNTIME_VER/runtime-$arch"
    fi
    bin=$(scripts/build.sh "$arch" | tail -1)
    new=Termkyn-$VERSION-$arch.AppImage
    cargo run -q --release -p packager -- "$bin" "$runtime" "dist/$new"
    find dist -maxdepth 1 -type f -name "Termkyn-*-$arch.AppImage" ! -name "$new" -printf 'Deleting %p\n' -delete
done
