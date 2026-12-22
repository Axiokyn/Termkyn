#!/bin/bash
# Gets the compiler ready to make a static executable (musl), which runs on any Linux.
# Downloads the missing standard library from rust-lang.org (the one for the installed rustc,
# checked by SHA-256) into downloads/ and sets up a sysroot there with links to the system one: it
# touches nothing outside the project. With rustup, `rustup target add` is enough instead.
set -euo pipefail
cd "$(dirname "$0")/.."
VER=$(rustc -vV | sed -n 's/^release: //p')
BASE=$(env -u RUSTFLAGS rustc --print sysroot)
SYS=$PWD/downloads/sysroot-$VER
mkdir -p "$SYS/lib/rustlib"
for d in "$BASE"/lib/rustlib/*; do ln -sfn "$d" "$SYS/lib/rustlib/$(basename "$d")"; done
for a in "${@:-x86_64}"; do
    t=$a-unknown-linux-musl
    [ -e "$BASE/lib/rustlib/$t" ] && continue
    [ -d "$SYS/lib/rustlib/$t" ] && continue
    f=rust-std-$VER-$t.tar.xz
    [ -f "downloads/$f" ] || { curl -fL --proto '=https' -o "downloads/$f.part" "https://static.rust-lang.org/dist/$f"; mv "downloads/$f.part" "downloads/$f"; }
    sha=$(curl -fsSL --proto '=https' "https://static.rust-lang.org/dist/$f.sha256" | cut -d' ' -f1)
    echo "$sha  downloads/$f" | sha256sum -c - >&2
    tar -xJf "downloads/$f" -C "$SYS" --strip-components=2 "rust-std-$VER-$t/rust-std-$t/lib"
done
echo "$SYS"
