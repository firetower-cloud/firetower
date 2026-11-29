#!/usr/bin/env python3
"""Lift the real design system out of the client, verbatim, into one file.

The prototype is a single self-contained HTML file, so it cannot `@import`
`desktop/src/globals.css` the way the client does. This copies instead of
approximating, which is the whole point: every token value and every component
rule in the artifact is the byte-for-byte text from the sheet the app is built
on, and this script is the record of where each came from.

Three things come out:

* **Tokens.** Every `@theme { … }` body from `globals.css` and then
  `styles.css`, in that order, emitted as `:root`, plus the `[data-theme]`
  override blocks exactly where they sit in the source. Tailwind compiles
  `@theme` into `@layer theme`, which the unlayered `[data-theme]` blocks
  outrank; emitting both unlayered at equal specificity reproduces that by
  source order, which the two sheets already rely on.
* **Components.** Named rules out of `styles.css`'s `@layer components`
  blocks, selected by the classes the prototype actually draws. Not the whole
  237KB of it — the artifact uses about sixty of them.
* **Fonts.** The three checked-in woff2 faces, base64, because the artifact is
  served from an origin with no network access.
"""
import base64, os, re, sys

HERE = os.path.dirname(os.path.abspath(__file__))
SRC = os.path.normpath(os.path.join(HERE, "../../../desktop/src"))

# The classes the prototype draws. Anything whose selector mentions one of
# these comes across whole, with its comment, so the reasoning travels with
# the rule.
WANTED = """
first card mk go alt found bad steps typing
btn gbtn seg ttag face face2 lvl
pg pg-head lsec lrows r tx path said chip3 n sub note acts
fsheet whereto stale2 blank note2 settling
snav sgroup slabel sitems sitem
warnbar card1 aside1 form fld box hint
find filterline server-mark lift panel hairline scroll-slim
dlg dbody sh-foot mono q g drop
prow pband pscroll phead2 plg sw ttag
""".split()

TOKEN_SHEETS = ["globals.css", "styles.css"]
FONTS = [
    ("Archivo", "archivo.woff2", "100 900"),
    ("Archivo Narrow", "archivo-narrow.woff2", "100 900"),
    ("JetBrains Mono", "jetbrains-mono.woff2", "100 800"),
]


def balanced(text, open_at):
    """The index just past the `}` closing the brace that starts at open_at."""
    depth = 0
    i = open_at
    while i < len(text):
        if text[i] == "{":
            depth += 1
        elif text[i] == "}":
            depth -= 1
            if depth == 0:
                return i + 1
        i += 1
    raise ValueError("unbalanced")


def blocks(text, head):
    """Every top-level `head { … }`, as (start, body_start, end) triples.

    **Anchored to the start of a line**, which is not fussiness: both sheets
    mention `@theme` inside their own comments — `globals.css` has *"See the
    note in `@theme`"* in the light branch — and a plain `find` matched those
    too. The bogus block that produced carried the dark values and landed
    *after* the light override, so light rendered dark and nothing said why.
    """
    out = []
    for m in re.finditer(r"(?m)^" + re.escape(head) + r"\s*\{", text):
        k = text.index("{", m.start())
        out.append((m.start(), k + 1, balanced(text, k)))
    return out


def tokens():
    """The token layer, as `:root` and the theme overrides, in source order."""
    parts = []
    for name in TOKEN_SHEETS:
        text = open(os.path.join(SRC, name)).read()
        parts.append(f"/* ── {name}: tokens, verbatim ─────────────── */")
        # Every @theme body and every [data-theme=…] block, in the order they
        # appear, so an override that follows a default still follows it.
        marks = []
        for a, b, c in blocks(text, "@theme"):
            marks.append((a, b, c, ":root"))
        for sel in ('[data-theme="dark"]', '[data-theme="light"]'):
            for a, b, c in blocks(text, sel):
                marks.append((a, b, c, sel))
        for a, b, c, sel in sorted(marks):
            parts.append(sel + " {" + text[b : c - 1] + "}")
    return "\n\n".join(parts)


def components():
    """The component rules the prototype draws, out of styles.css, verbatim."""
    text = open(os.path.join(SRC, "styles.css")).read()
    keep, seen = [], set()
    for _, body_start, body_end in blocks(text, "@layer components"):
        body = text[body_start : body_end - 1]
        i = 0
        while i < len(body):
            brace = body.find("{", i)
            if brace < 0:
                break
            end = balanced(body, brace)
            head = body[i:brace]
            # The comment immediately above the selector belongs to it.
            selector = re.sub(r"/\*.*?\*/", "", head, flags=re.S).strip()
            classes = set(re.findall(r"\.([A-Za-z0-9_-]+)", selector))
            if classes & set(WANTED):
                rule = body[i:end].strip()
                if rule not in seen:
                    seen.add(rule)
                    keep.append(rule)
            i = end
    return "\n\n".join(keep)


# The animations the rules above name. They live inside `@layer components`
# in the source, so the selector pass does not see them.
MOTION = ["typing", "settling", "ember-pulse", "breathe"]


def keyframes():
    out = []
    for name in TOKEN_SHEETS:
        text = open(os.path.join(SRC, name)).read()
        for which in MOTION:
            for m in re.finditer(r"@keyframes\s+" + re.escape(which) + r"\s*\{", text):
                end = balanced(text, text.find("{", m.start()))
                rule = re.sub(r"\n\s+", "\n  ", text[m.start() : end])
                if rule not in out:
                    out.append(rule)
    return "\n".join(out)


def fonts():
    out = []
    for family, filename, weight in FONTS:
        raw = open(os.path.join(SRC, "fonts", filename), "rb").read()
        b64 = base64.b64encode(raw).decode()
        out.append(
            f'@font-face{{font-family:"{family}";'
            f"src:url(data:font/woff2;base64,{b64}) format('woff2');"
            f"font-weight:{weight};font-style:normal;font-display:block}}"
        )
    return "\n".join(out)


if __name__ == "__main__":
    which = sys.argv[1]
    print({"tokens": tokens, "components": components, "fonts": fonts, "keyframes": keyframes}[which]())
