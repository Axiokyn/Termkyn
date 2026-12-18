#!/bin/bash
# Arma dist/Termkyn-<versión>-<procesador>.AppImage para cada procesador pedido (los dos, si no se
# dice). Baja el runtime oficial de AppImage (versión fija, verificada por SHA-256) y compila el
# ejecutable estático. Al terminar borra de dist/ las de otras versiones: quedan solo las nuevas.
#   ./empaquetar.sh [x86_64] [aarch64]
set -euo pipefail
cd "$(dirname "$0")"

RUNTIME_VER=20251108
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
mkdir -p descargas dist
for arch in ${@:-x86_64 aarch64}; do
    runtime=descargas/runtime-$arch-$RUNTIME_VER
    if [ ! -f "$runtime" ]; then
        # Cuál tiene que ser lo revisa crates/empaquetar, por su SHA-256.
        curl -fL --proto '=https' -o "$runtime" \
            "https://github.com/AppImage/type2-runtime/releases/download/$RUNTIME_VER/runtime-$arch"
    fi
    bin=$(./compilar.sh "$arch" | tail -1)
    nueva=Termkyn-$VERSION-$arch.AppImage
    cargo run -q --release -p empaquetar -- "$bin" "$runtime" "dist/$nueva"
    find dist -maxdepth 1 -type f -name "Termkyn-*-$arch.AppImage" ! -name "$nueva" -printf 'Se borra %p\n' -delete
done
