#!/bin/bash
# Rehace LICENCIAS.md con las fuentes y las bibliotecas que van adentro del ejecutable.
set -euo pipefail
cd "$(dirname "$0")"
cargo metadata --locked --format-version 1 > target/metadata.json
cargo tree --locked -p termkyn -e normal,no-proc-macro --target all --prefix none -f '{p}' |
    sed 's/ (.*//' | grep -v '^termkyn' | sort -u > target/bibliotecas.txt
python3 - <<'PY' > LICENCIAS.md
import json, re
from pathlib import Path

F = Path("crates/termkyn-core/fuentes")
used = {tuple(l.split()) for l in open("target/bibliotecas.txt")}
pkgs = sorted((p for p in json.load(open("target/metadata.json"))["packages"] if (p["name"], "v" + p["version"]) in used), key=lambda p: p["name"])
text = lambda p: p.read_text(errors="replace").replace("\r", "").strip()

print("# Licencias de lo que va adentro de Termkyn\n")
print("Termkyn es software libre con licencia MIT (ver `LICENSE`). Adentro lleva estas fuentes y bibliotecas, cada una con la suya.\n\n## Fuentes")
for name, file in [("JetBrains Mono", "JetBrainsMono-OFL.txt"), ("Symbols Nerd Font Mono", "NerdFonts-LICENSE.txt")]:
    print(f"\n### {name}\n\n```\n{text(F / file)}\n```")
print("\n## Bibliotecas de Rust\n\n| Biblioteca | Versión | Licencia |\n| --- | --- | --- |")
texts = {}
for p in pkgs:
    print(f"| {p['name']} | {p['version']} | {p['license']} |")
    d = Path(p["manifest_path"]).parent
    files = sorted(f for f in d.iterdir() if re.match(r"(?i)(licen[cs]e|copying|unlicense)", f.name) and f.is_file())
    # Con dos para elegir alcanza una: MIT si está.
    pick = [f for f in files if "mit" in f.name.lower()] or [f for f in files if "apache" not in f.name.lower()] or files[:1]
    for f in pick[:1]:
        texts.setdefault(text(f), []).append(p["name"])
print("\n## Textos")
for t, names in sorted(texts.items(), key=lambda x: x[1]):
    print(f"\n### {', '.join(names)}\n\n```\n{t}\n```")
PY
