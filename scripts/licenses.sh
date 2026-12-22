#!/bin/bash
# Rebuilds THIRD-PARTY-LICENSES.md with the fonts and libraries that go inside the executable.
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p target
cargo metadata --locked --format-version 1 > target/metadata.json
cargo tree --locked -p termkyn -e normal,no-proc-macro --target all --prefix none -f '{p}' |
    sed 's/ (.*//' | grep -v '^termkyn' | sort -u > target/libraries.txt
python3 - <<'PY' > THIRD-PARTY-LICENSES.md
import json, re
from pathlib import Path

F = Path("crates/termkyn-core/fonts")
used = {tuple(l.split()) for l in open("target/libraries.txt")}
pkgs = sorted((p for p in json.load(open("target/metadata.json"))["packages"] if (p["name"], "v" + p["version"]) in used), key=lambda p: p["name"])
text = lambda p: p.read_text(errors="replace").replace("\r", "").strip()

print("# Licenses of what goes inside Termkyn\n")
print("Termkyn is free software under the MIT license (see `LICENSE`). It carries these fonts and libraries, each under its own.\n\n## Fonts")
for name, file in [("JetBrains Mono", "JetBrainsMono-OFL.txt"), ("Symbols Nerd Font Mono", "NerdFonts-LICENSE.txt")]:
    print(f"\n### {name}\n\n```\n{text(F / file)}\n```")
print("\n## Rust libraries\n\n| Library | Version | License |\n| --- | --- | --- |")
texts = {}
for p in pkgs:
    print(f"| {p['name']} | {p['version']} | {p['license']} |")
    d = Path(p["manifest_path"]).parent
    files = sorted(f for f in d.iterdir() if re.match(r"(?i)(licen[cs]e|copying|unlicense)", f.name) and f.is_file())
    # With two to choose from, one is enough: MIT if it is there.
    pick = [f for f in files if "mit" in f.name.lower()] or [f for f in files if "apache" not in f.name.lower()] or files[:1]
    for f in pick[:1]:
        texts.setdefault(text(f), []).append(p["name"])
print("\n## Texts")
for t, names in sorted(texts.items(), key=lambda x: x[1]):
    print(f"\n### {', '.join(names)}\n\n```\n{t}\n```")
PY
