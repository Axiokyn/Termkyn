#!/usr/bin/env python3
"""What changed in a version, for its page: its entry in the stores' file.
    scripts/release-notes.py 1.0.0"""
import pathlib
import sys
import xml.etree.ElementTree as ET

path = pathlib.Path(__file__).parent.parent / "crates/packager/data/metainfo.xml"
for release in ET.parse(path).iter("release"):
    if release.get("version") == sys.argv[1]:
        for e in release.find("description"):
            if e.tag == "p":
                print(" ".join(e.text.split()) + "\n")
            else:
                print("".join(f"- {' '.join(li.text.split())}\n" for li in e.iter("li")))
        break
else:
    sys.exit(f"{path}: version {sys.argv[1]} is not there")
