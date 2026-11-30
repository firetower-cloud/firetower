# The cloud authentication prototype

`index.html` is the artifact. It is one self-contained file — open it.

It covers the door (`Connect`, `Setup`, `ReplacePassword` and everything the
new sign-in methods add to them), the five Organisation panes the feature
needs, and the phone at its four real widths. Seventy-three states, each with a
stable name and a `data-testid`; the implementation tickets reference those
names, so the *Named states* tab is a deliverable rather than a contents page.

## The feature, in four sentences

- **Self-hosted keeps its password, alone.** It gains an emailed code after the
  password once SMTP is configured and an administrator turns it on.
- **Cloud adds a step rather than replacing one.** A password, then an
  eight-digit code — one sequence, both parts. Or Google, in one step.
- **No link ever signs anybody in.** One link survives, in Account, for
  changing your address.
- **There is no verification step.** A code typed back from an address proves
  it; so does Google. The method that signed you in is the proof.

**The first slice is three tickets:** mail, policy, and the password-then-code
sequence. Google, the browser round trip and invitations are a second slice —
drawn, marked, deferred rather than cut. Microsoft is further out still.

The design moved twice — once on the security review, once at gate review, in
opposite directions. *Assumptions* carries both, marked, so a reviewer can see
what changed and why each time.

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

## Two findings for `styles.css`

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

### `.first .card`'s `max-width: 100%` does nothing

It is `width: 420px; max-width: 100%`, which reads as *420, or the screen if
that is smaller*. It is not. `.first` is a grid, its single implicit column is
`auto` — `minmax(auto, max-content)` — and the card's 420 *is* its max-content.
The track grows to 420, the grid area is 420, and the `max-width` resolves to
420.

Measured at the 390 pose: the card lays out **420 wide inside a 354 content
box** and the door's text is clipped by the window's own `overflow: hidden`.
A browser tab at 390 is a real way to meet that screen, so it is reachable
today — and silent, because the declaration that should have caught it is
present and inert. One line fixes it:
`.first { grid-template-columns: minmax(0, auto) }`.

Found by drawing the eight-digit code field, which is the only thing in the
feature wide enough to make the clipping obvious. Six cells fit inside the
overflow and nothing looked wrong.

## Numbers that have to agree

A sign-in code is **eight digits**, lasts **5 minutes**, and allows **five
guesses**; a 60-second resend cooldown; an invitation code lasts **7 days**;
an address-change link **24 hours**; a browser round trip **5 minutes**; a
step-up is good for **10 minutes of secrets**. They are in the copy table
rather than only in the screens, which is how each ruling has been applied in
one diff.

Every name, address, code and timestamp inside is invented. **The QR code is a
fixed bit pattern and does not scan** — an artifact that rendered a real seed
would be an artifact handing out a credential.
