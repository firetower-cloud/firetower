# The cloud authentication prototype

`index.html` is the artifact. It is one self-contained file — open it.

It covers the door (`Connect`, `Setup`, `ReplacePassword` and everything the
new sign-in methods add to them), the four Organisation panes the feature
needs, and the phone at its four real widths. Eighty-six states, each with a
stable name and a `data-testid`; the implementation tickets reference those
names, so the *Named states* tab is a deliverable rather than a contents page.

The reasoning behind it is in the artifact: *Decisions*, *Assumptions* and
*Coverage*. The specification it was built beside is `docs/cloud-auth/`.

## It is built on the real stylesheet, not a copy of it

`extract.py` lifts the token blocks, the component rules, the keyframes and
the three woff2 faces **verbatim** out of `desktop/src/globals.css`,
`desktop/src/styles.css` and `desktop/src/fonts/`. Nothing was rounded,
renamed or improved. `build.py` concatenates those with the hand-written parts
in `parts/` and writes the result twice — here, and to the Firetower artifact
path outside git.

```sh
python3 build.py          # regenerate the extracted parts, then assemble
python3 build.py --no-regen
python3 check.py          # every string in the copy table is on a screen
python3 shot.py who --plate 0 --pose 390   # photograph one plate, one pose
```

## Three harnesses, and what each one caught

- **`extract.py`** — both sheets mention `@theme` inside their own comments,
  so an unanchored match produced a fourth token block carrying dark values
  *after* the light override. Light rendered dark and nothing said why.
- **`check.py`** — reads every row of the copy table, strips the markup, and
  looks for the string on a screen. 250 strings, 0 missing. A hand-written
  copy table always eventually stops being the contract it claims to be.
- **`shot.py`** — photographs one plate at one pose with one click walked
  first, and reports every console error.

The states table is its own check: it writes the `data-testid` attributes and
renders the table from one list, so a state whose selector matches nothing is
drawn as *not found* rather than quietly omitted.

## One finding for `styles.css`

`.steps` names two different components. At `:3110` it is `.first .steps`, the
door's progress rules — a **row** of hairlines, declared for this feature's
ancestor and never drawn. At `:5654` it is `.steps`, `Updates.tsx`'s step list
— a **column**, and the one that ships.

The second sets `flex-direction: column`; the first sets no axis. Later wins,
so `.first .steps i` lays out **3px wide and 0px tall**. The rules are
invisible and nothing reports it. This prototype adds
`.first .steps { flex-direction: row }` to draw them; the fix belongs in
`styles.css`, where the door's rule should declare its own axis or one of the
two should be renamed.

Every name, address, code and timestamp inside is invented. **The QR code is a
fixed bit pattern and does not scan** — an artifact that rendered a real seed
would be an artifact handing out a credential.
