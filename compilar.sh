#!/bin/sh
# Compila Termkyn en un solo ejecutable estático (musl): no usa ninguna biblioteca del sistema,
# así que anda igual en cualquier distribución.
#   ./compilar.sh [x86_64|aarch64] [perfil]
set -eu
cd "$(dirname "$0")"
arch="${1:-x86_64}"
perfil="${2:-release}"
sys="$(./preparar.sh "$arch" | tail -1)"
host="$(rustc -vV | sed -n 's/^host: //p')"
t="$arch-unknown-linux-musl"
CARGO_ENCODED_RUSTFLAGS="$(printf '%s\037' --sysroot "$sys" -C "linker=$sys/lib/rustlib/$host/bin/rust-lld" \
    -C linker-flavor=ld.lld -C link-self-contained=yes | sed 's/\o037$//')"
export CARGO_ENCODED_RUSTFLAGS
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-target/musl}"
cargo build --locked --target "$t" --profile "$perfil" -p termkyn >&2
echo "$CARGO_TARGET_DIR/$t/$perfil/termkyn"
