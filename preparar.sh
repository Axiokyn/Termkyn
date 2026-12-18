#!/bin/bash
# Deja listo el compilador para hacer un ejecutable estático (musl), que anda en cualquier Linux.
# Baja de rust-lang.org la biblioteca estándar que falta (la de la versión de rustc instalada,
# verificada por SHA-256) a descargas/ y arma ahí un sysroot con enlaces al del sistema: no toca
# nada fuera del proyecto. Con rustup alcanza `rustup target add`, y esto no hace falta.
set -euo pipefail
cd "$(dirname "$0")"
VER=$(rustc -vV | sed -n 's/^release: //p')
BASE=$(env -u RUSTFLAGS rustc --print sysroot)
SYS=$PWD/descargas/sysroot-$VER
declare -A SHA=(
    [1.98.0-x86_64]=1a76f782db2d540e1cd16ea47829b323f4a8f4dda64bca4b23be189109c510f8
    [1.98.0-aarch64]=36f82e96e86ec8a02d0a0a66574f4b7be086771cec41bb8e9d40ba5cbd64c93a
)
mkdir -p "$SYS/lib/rustlib" descargas
for d in "$BASE"/lib/rustlib/*; do ln -sfn "$d" "$SYS/lib/rustlib/$(basename "$d")"; done
for a in "${@:-x86_64}"; do
    t=$a-unknown-linux-musl
    [ -e "$BASE/lib/rustlib/$t" ] && continue
    [ -d "$SYS/lib/rustlib/$t" ] && continue
    f=rust-std-$VER-$t.tar.xz
    [ -f "descargas/$f" ] || { curl -fL --proto '=https' -o "descargas/$f.part" "https://static.rust-lang.org/dist/$f"; mv "descargas/$f.part" "descargas/$f"; }
    sha=${SHA[$VER-$a]:-$(curl -fsSL --proto '=https' "https://static.rust-lang.org/dist/$f.sha256" | cut -d' ' -f1)}
    echo "$sha  descargas/$f" | sha256sum -c - >&2
    tar -xJf "descargas/$f" -C "$SYS" --strip-components=2 "rust-std-$VER-$t/rust-std-$t/lib"
done
echo "$SYS"
