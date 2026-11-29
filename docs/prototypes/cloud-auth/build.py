#!/usr/bin/env python3
"""Assemble the prototype into one self-contained file, and publish it.

The artifact has to be a single HTML file served from an origin with no
network access, so everything — the fonts, the tokens, the component rules —
is inlined. `extract.py` beside this produces the three generated parts from
`desktop/src`; this concatenates them with the hand-written ones in order and
writes the result twice:

* `docs/prototypes/cloud-auth/index.html`, which is in the repository beside
  the other prototypes, and
* `.firetower/artifacts/cloud-auth/index.html`, which is the one URL a
  reviewer opens. That path sits outside git on purpose.

Order matters. The token blocks come before the component rules that read
them, and the hand-written utility layer comes after both so a utility beside
a component class on the same element wins — which is Tailwind's own layer
order, and what the client's markup is written against.
"""
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
PARTS = os.path.join(HERE, "parts")
# The workspace root holds the checkout; the artifact path is its sibling.
ROOT = os.path.normpath(os.path.join(HERE, "../../../.."))

GENERATED = {
    "10-fonts.css": "fonts",
    "20-tokens.css": "tokens",
    "30-components.css": "components",
    "31-keyframes.css": "keyframes",
}

ORDER = [
    "00-head.html",
    "10-fonts.css",
    "20-tokens.css",
    "31-keyframes.css",
    "30-components.css",
    "40-utils.css",
    "50-chrome.css",
    "55-mid.html",
    "60-first.html",
    "70-door-a.html",
    "71-door-b.html",
    "72-door-c.html",
    "73-door-d.html",
    "74-door-e.html",
    "80-panes.html",
    "81-panes2.html",
    "85-mobile.html",
    "90-docs.html",
    "99-tail.html",
]


def regenerate():
    for name, mode in GENERATED.items():
        out = subprocess.run(
            [sys.executable, os.path.join(HERE, "extract.py"), mode],
            check=True, capture_output=True, text=True,
        ).stdout
        with open(os.path.join(PARTS, name), "w") as f:
            f.write(out)


def assemble():
    chunks = []
    for name in ORDER:
        path = os.path.join(PARTS, name)
        if not os.path.exists(path):
            print(f"  (missing {name}, skipped)")
            continue
        chunks.append(open(path).read())
    return "\n".join(chunks)


if __name__ == "__main__":
    if "--no-regen" not in sys.argv:
        regenerate()
    html = assemble()
    here = os.path.join(HERE, "index.html")
    with open(here, "w") as f:
        f.write(html)
    art = os.path.join(ROOT, ".firetower/artifacts/cloud-auth")
    os.makedirs(art, exist_ok=True)
    with open(os.path.join(art, "index.html"), "w") as f:
        f.write(html)
    print(f"{len(html) / 1024:.0f} KB → {here}")
    print(f"{len(html) / 1024:.0f} KB → {os.path.join(art, 'index.html')}")
