#!/usr/bin/env python3
"""Check the copy table against the screens, so the table cannot quietly drift.

Every row in `Copy` names a string. This pulls each one out, strips the markup
and the entities, and looks for it in the rest of the document. A string in the
table that is on no screen is a table that has stopped being the contract it
claims to be — which is the failure a hand-written copy table always eventually
has, and the only way to not have it is to check.

A table marked `data-offscreen` is skipped: an API refusal is a string with no
screen by construction, so looking for it on one would report every row missing
and teach the next person to switch the check off. They are counted instead.

Rows that describe rather than quote — "the provider's own text, verbatim" —
are skipped by the `<i>` they are written in. A row that joins a label to its
sub-line, or a heading to its body, is split on the join and each half is
checked: if the whole is on a screen then so is each half, and splitting is
what lets one table row stand for a row of UI rather than one string.

Two haystacks, because half of these strings live in attributes.
A placeholder and an `aria-label` are customer-facing and are not in the text
of the document, so a tag-stripped haystack alone reports every one of them
missing.
"""
import html as H
import re
import sys

doc = open("index.html").read()

# The copy view, and everything that is not it.
start = doc.index('id="copy"')
end = doc.index('id="components"')
table = doc[start:end]
screens = doc[:start] + doc[end:]


def plain(s):
    s = re.sub(r"<[^>]+>", "", s)
    s = H.unescape(s)
    s = s.replace("’", "'").replace("‘", "'")
    s = re.sub(r"\s+", " ", s).strip()
    return s


def normal(s):
    return plain(s).replace("'", "’").lower()


# Prose, with the markup taken out so a string split across a <b> still
# matches. And the raw document with only its entities resolved, so a
# placeholder or an aria-label is reachable.
hay = normal(screens)
hay_attr = H.unescape(screens).replace("\u2019", "'").lower()

JOINS = re.compile(r" · | — | / |: ")
checked = missing = skipped = offscreen = 0

# Drop the off-screen tables before looking for anything.
for block in re.findall(r"<table data-offscreen>.*?</table>", table, re.S):
    offscreen += len(re.findall(r'<td class="say">', block))
    table = table.replace(block, "")

for row in re.finditer(r'<td class="say">(.*?)</td>', table, re.S):
    cell = row.group(1)
    if "<i>" in cell:
        skipped += 1
        continue
    for part in JOINS.split(plain(cell)):
        part = re.sub(r"\(placeholder\)", "", part).strip()
        if len(part) < 3:
            continue
        checked += 1
        if normal(part) not in hay and part.lower() not in hay_attr:
            missing += 1
            print("NOT ON ANY SCREEN:", part)

print(
    f"{checked} strings checked · {missing} missing · "
    f"{skipped} rows describe rather than quote · "
    f"{offscreen} are API refusals with no screen"
)
sys.exit(1 if missing else 0)
