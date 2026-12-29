#!/bin/bash
# Makes dist/Termkyn-<version>-<arch>.flatpak for each architecture asked for (both by default), with
# the same static executable as the AppImage: nothing is compiled inside, so the SDK is not needed.
# At the end it deletes the ones of other versions from dist/.
#   scripts/flatpak.sh [x86_64] [aarch64]
set -euo pipefail
cd "$(dirname "$0")/.."

ID=com.axiokyn.Termkyn
# Only `flatpak-spawn` is used from it: Termkyn goes outside the sandbox as soon as it opens.
RUNTIME=org.freedesktop.Platform
RUNTIME_VER=25.08
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
mkdir -p dist target
work=$(mktemp -d target/flatpak.XXXXXX)
trap 'rm -r "$work"' EXIT
for arch in ${@:-x86_64 aarch64}; do
    bin=$(scripts/build.sh "$arch" | tail -1)
    app=$work/$arch
    cargo run -q --release -p packager -- "$bin" "$app/files"
    printf '[Application]\nname=%s\nruntime=%s\nsdk=%s\n' "$ID" "$RUNTIME/$arch/$RUNTIME_VER" \
        "org.freedesktop.Sdk/$arch/$RUNTIME_VER" > "$app/metadata"
    # The list with which the stores show it.
    if appstreamcli compose --help > /dev/null 2>&1; then
        appstreamcli compose --no-net --prefix=/ --origin="$ID" --components="$ID" --result-root="$app/files" \
            --data-dir="$app/files/share/app-info/xmls" --icons-dir="$app/files/share/app-info/icons/flatpak" \
            "$app/files" >&2
    fi
    flatpak build-finish "$app" --command=termkyn --talk-name=org.freedesktop.Flatpak >&2
    # The icon is our own: there is no need to check it in a sandbox apart.
    flatpak build-export --disable-sandbox --arch="$arch" "$work/repo" "$app" stable >&2
    new=Termkyn-$VERSION-$arch.flatpak
    flatpak build-bundle --arch="$arch" --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo \
        "$work/repo" "dist/$new" "$ID" stable >&2
    find dist -maxdepth 1 -type f -name "Termkyn-*-$arch.flatpak" ! -name "$new" -printf 'Deleting %p\n' -delete
    sha256sum "dist/$new"
done
