#!/usr/bin/env python3
"""Writes src/icons.rs from the Lunicons SVGs in assets/icons (added with `lunicons add ... --format svg`)."""
import pathlib
import re

root = pathlib.Path(__file__).resolve().parent.parent
out = ["//! Lunicons (lunicons.app), vendored from assets/icons by scripts/icons.py. Don't edit by hand.", "", "use rune::Icon;", ""]
for svg in sorted((root / "assets" / "icons").glob("*.svg")):
    text = svg.read_text()
    head = re.search(r"<svg([^>]*)>", text).group(1)
    view = float(re.search(r'viewBox="0 0 (\S+) ', head).group(1))
    attrs = " ".join(f'{k}="{v}"' for k, v in re.findall(r'(fill|stroke|stroke-width|stroke-linecap|stroke-linejoin)="([^"]*)"', head))
    inner = " ".join(line.strip() for line in text.split(">", 1)[1].rsplit("</svg>", 1)[0].strip().splitlines())
    name = svg.stem.upper().replace("-", "_")
    out.append(f'pub static {name}: Icon = Icon {{ name: "lunicons-{svg.stem}", view: {view:.1f}, body: r#"<g {attrs}>{inner}</g>"# }};')
(root / "src" / "icons.rs").write_text("\n".join(out) + "\n")
