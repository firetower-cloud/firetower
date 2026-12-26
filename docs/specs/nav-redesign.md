# Navigation redesign — specification

**Approved by the owner on 2026-12-23**, against the artifact at
`.firetower/artifacts/nav-redesign/index.html`. That artifact is normative for
*structure*. This document is normative for *behaviour*. Where they disagree on
what gets stored or what a route resolves to, this document wins and the artifact
is redrawn.

## What this changes, and what it must not

**It changes navigation only.** The rail, the two foot menus, the Settings shell
and the Settings menu. The owner's words:

> Do not change the inner page contents because your prototype is not adapted.

So: **no page interior is edited.** A page that renders today renders identically
after. If a ticket finds itself editing what is inside a page, it has left scope —
stop and raise it.

**Qualified once, by the owner, in T7.** Having seen the result he asked for
Runs to live inside the Schedules page — *"la page run est dans la page schedule
c'est tout"* — which is a page interior by this rule's own definition. The rule
still binds every other ticket; T7 records the exception and why it was his to
make. A rule with an unrecorded exception is worse than one with a recorded
one, which is why this paragraph exists rather than the rule being quietly
dropped.

**No page may be orphaned.** The owner's words:

> make sure we don't miss any page, what I mean is no page must be orphan after
> the rewrite.

This is an acceptance criterion on every ticket, not a closing check.
`config/panes.ts:4` records that an indexed-looking-but-unreachable pane has
already cost one bug here — the Vault. Sixteen panes exist; the approved
Settings menu lists all sixteen; the arithmetic must stay exact.

**Self-hosters must not regress.** Standing constraint. **Two rows are
conditional, and they are mirror images of each other** — see *The two
conditional rows* below. Both are conditional *today*; nothing else may become so.

## The problem

Navigation is two panels: a 50px icon-only rail (`--rail`, `styles.css:59`) plus
a 252px second panel (`--panel`, `styles.css:60`) that appears on open or hover
and carries both sub-navigation *and* page indexes. The owner finds it
overwhelming and wants one straightforward always-open menu, closer to Claude
Code — everything reachable without a second surface.

## The target

### The main rail

One always-open rail at the panel's width, 252px. **Always icon plus name.**
No icon-only state, no hover-to-reveal, no keycaps.

```
Firetower ▸ [organisation]     → Dashboard, at /
  New                          → /new
  Tasks                        → /tasks
  Artifacts                    → /artifacts
  Schedules                    → /schedules
  Projects                 [+]  → /projects,  + → /projects/new
    [project] ▾                 grouped, folding
      [workspace]
    ─────
    [ungrouped workspace]
  ────────────────────────────
  [person]  ▸  Account · Updates · Appearance · Sign out
  ⚙         ▸  Settings · Invite people · Billing ·
               Get the mobile app · Switch organisation
```

- **No Search.** The owner: *"don't add it for now."* The row, the view and any
  placeholder page are absent, not hidden. `⌘K` keeps the job.
- **Tasks stays in the rail.** The tracker's removal is specified separately and
  deprioritised; until it lands, Tasks is a rail item and `trackers` is a Settings
  pane. Removing the tracker later deletes both — see `.firetower/artifacts/remove-tasks/`.
- **Projects group the workspaces**, and only projects do. The Status and
  Repository banding in today's `Workspaces` panel (`RailPanel.tsx:204`, `type By`)
  is **given up deliberately**. What is lost is *what is waiting on me across
  everything*; the Dashboard is now its only answer, which is why the Dashboard
  stays reachable.
- **The Dashboard has no rail item.** It is the organisation row at the top — mark,
  organisation name, pressing it opens `/`.
- **The organisation is named at the top and switched at the bottom.** Today's
  `OrgControl` does both at the top; the approved design splits them.

### The Settings page

Settings replaces the rail with its own menu. **All sixteen panes, flat.** No
second level, no hover. Labels are the ones already in `panes.ts:38` — do not
invent new ones.

| Group | Panes |
|---|---|
| Your setup | `repositories` Repositories · `environments` Environments · `git-hosts` Git hosts · `machines` Machines |
| Work | `trackers` Trackers |
| Make it yours | `agents` Agents · `roles` Profiles · `agent-teams` Agent teams · `plugins` Skills & MCP |
| Organisation | `people` People · `teams` Teams · `directories` Directories |
| What you pay | `billing` Billing |
| What it cost | `usage` Usage |
| Advanced | `vault` Vault · `server` This Firetower |

- **Settings opens on the first item in its own menu** — `repositories`. The owner:
  *"The first one of the left nav list. So any."* This resolves a disagreement in
  the code today: `panes.ts:145` says `FIRST = "repositories"` while
  `Configuration.tsx:141` uses `opensOn()`, which answers `people`. Both are
  tested; one of those assertions changes.
### The two conditional rows

An earlier draft of this spec said Billing was the only one. **That was wrong.**
`panesFor` (`organisation.ts:821`) gates **two**, and they are mirror images:

| Pane | Shown when | Where that is true |
|---|---|---|
| `billing` Billing | `mayManageBilling(billing)` — `/auth/me`'s `canManageBilling`, true when the installation sells organisations *and* this person administers this one | cloud, administrators |
| `server` This Firetower | `mayOperateDeployment(mode, me)` = `mode === "self-hosted" && mayAdminister(me)` | self-hosted, administrators |

A hosted tenant is deliberately **not** the operator — the comment at
`organisation.ts:772` is explicit that the proxy, the deployment and the
installation's telemetry all belong to whoever runs it.

**So no single person ever sees all sixteen rows.** The orphan criterion is
*"sixteen rows reach sixteen panes across the deployments and roles that exist"*,
not *"any one person sees sixteen"*. Counting sixteen on one screen is the wrong
check and would force one of these two gates open.

**One live caveat.** `deploymentMode()` (`organisation.ts:691`) is hardcoded to
`"self-hosted"`, so today *every* deployment answers self-hosted and
`This Firetower` is in fact listed for administrators everywhere, cloud included.
Its conditionality is latent rather than active. **Do not "fix" that here** — the
file says switching it on is a one-function change made deliberately, and doing it
inside a navigation rewrite would hide a behaviour change inside a layout change.
Implement the gate as written and leave the mode alone.

- **Usage is ungated by deliberate decision** — `/consumption` has no role check at
  all, narrowing reads by `filed_within` with no admin bypass
  (`organisation.ts:700`). Merging Billing and Usage into one row would cost every
  member and every self-hoster a page they have today. **They are two rows.**

### What is deliberately given up

Named here so no reviewer mistakes any of it for an oversight:

- The **grouping switch** (Status / Repository banding).
- The **⌘1–⌘8 shortcuts**. The owner: *"remove the shortcuts we don't care."*
  `destinations.ts` loses its `key` field. This **settles** the "second remap in
  three releases" hazard that file raises by name rather than incurring it.
  `⌘K`, `⌘N` survive; `⌘\` loses its subject with the panel.
- **Search**, for now.

## Technical decisions

1. **`destinations.ts` is the single route table and stays so.** `Rail.tsx:257`,
   `Palette.tsx:56` and `orgs.tsx:176` all map over `DESTINATIONS`. Eight entries
   become four (`home` folds into the organisation row; `customize`, `repos`,
   `machines` and `organisation` become Settings panes; `tasks`, `artifacts`,
   `schedules` stay). The file opens with 101 lines of prose arguing for the eight
   and the numbering — **that argument must be rewritten in the file**, not merely
   contradicted by the diff.

   **Four became five in T7**: `projects` is a destination, and the prose
   arguing it should not be is rewritten in `destinations.ts` and in
   `Routes.tsx` under the same rule. A file that argues against what it does is
   the thing this clause exists to prevent, whichever direction the argument
   runs.
2. **The Settings menu renders `PANES`.** Today three tables decide what a person
   sees — `PANES` (what resolves), `PANE_HOME` (which icon lights), and
   hand-written per-destination functions in `RailPanel.tsx:939–1120`. The Settings
   menu must be the *rendering* of `PANES`, so the index and the menu cannot
   disagree. `PANE_HOME` loses its purpose when the panel goes.
3. **`panes.ts`'s `MOVED` map stays.** Old addresses keep redirecting.
4. **No server change.** Nothing in `crates/` or `api/` is touched.
5. **`/schedules/runs` is reached from the Schedules *page*, not from the rail.**
   It is Schedules' own sub-page and not a configuration pane, so it is not in
   Settings either.

   **This read *sits under the Schedules rail item* and shipped that way in
   0.94.0.** The owner rejected it on sight — *"je veux qu'une seule page
   schedule dans le menu, la page run est dans la page schedule c'est tout"* —
   so the rail has one Schedules row and the door is a `Segmented` on the
   Schedules page that moves between the two faces. The address is unchanged
   and still resolves; what moved is which surface points at it.

6. **Projects is a rail destination.** `/projects` has a row among the five,
   with a `+` on it that opens `/projects/new`, revealed on hover **and on
   keyboard focus**. The project tree stays underneath it, folding as before.

   **This spec argued the opposite**, and so did `destinations.ts`: the rail
   was full, and Projects was a band with a rule through it over the tree. The
   owner: *"I want a PAGE, a link in the rail like we have a page for
   schedules."* A heading that reads as a label for the list under it is not a
   door, which is what the band turned out to be.

7. **No chrome over an empty list.** With no projects and no ungrouped
   workspaces the rail draws the Projects row and nothing beneath it: no *Not
   in a project* band, no *Nothing here.* The owner, on the shipped build:
   *"when it's an empty state I don't want to show 'Projects' 'Not in a
   project' 'nothing here' it's shitty as fuck."*

   The general rule, which applies past these two lines: **a sentence whose
   only job is to say a list is empty has no job.** The empty space already
   says it. That is why *Nothing here.* was deleted rather than reworded.

## Tickets

Seven. The first six were the redesign and are in order; T7 is the owner's
corrections to it, written after 0.94.0 shipped. Each cuts schema-to-UI for one
capability. Each carries a demo line.

### T0 — Make the Settings grouping data

**Why first:** it removes the need for two navigations to coexist. Once the
grouping is a property of `PANES` rather than a shape of `RailPanel`'s rendering,
the old panel and the new Settings menu read the same array and cannot drift.
Skip it and T1 and T4 must ship together or the product has two indexes.

Give `PANES` whatever it needs to be rendered directly as the approved grouping,
and render it. Nothing visible changes.

**Demo:** open `/configuration/repositories`, see every pane that resolved
before this ticket still resolving, under the approved headings.

**Correction, recorded after the fact.** T0's commit message says "nothing
visible changes" and an earlier draft of this demo line said "the same groups as
before". **Both are false and QA caught it.** On `main` there was no single
grouping — four per-destination panels in `RailPanel.tsx`, and most panes carried
no heading at all. Only five configuration headings were ever on screen:
`What you pay`, `What it cost`, `Credentials`, `This deployment` and
`Where work comes from`. Of the seven that ship, **two survived verbatim**
(`What you pay`, `What it cost`), **three old names collapsed into two**
(`Credentials` and `This deployment` → `Advanced`; `Where work comes from` →
`Work`), and **three are new over panes that previously had no heading**
(`Your setup`, `Make it yours`, `Organisation`) — with `machines` moving in from
its own destination. The end state is the owner's approved table; the claim that
nothing visible changed was wrong.

### T1 — The rail: four items, no keycaps, no Search

`DESTINATIONS` becomes `New`, `Tasks`, `Artifacts`, `Schedules`. The `key` field
goes. Keycaps go from `Rail.tsx:263` and `Palette.tsx:60`. The number handler at
`Rail.tsx:99` goes, with the `{ at: "go"; href }` variant of `RailKey` and its
branch — `go()` itself stays, the icons call it. `advertisedKey` survives for
`⌘N`, `⌘K`, `⌘\`, `⌘J`. Rewrite the file's header argument.

**Watch:** `installed-only.test.tsx:874` proves the wrong-modifier and
focused-terminal guards and **three of its four assertions press `⌘8`**. Once 8 is
unbound, `railKey` returns null for the trivial reason, the test stays green, and
neither guard is checked. **Re-point it at `⌘K`.** `:838` loses its subject
outright, and two tests have `for n of [1..8]` halves that become trivially true.
`destinations.test.ts` changes shape rather than losing rows: the order assertions
stay, `:49` retires, and `:63`'s `every(d => !!d.key)` **inverts** — keyless was
the thing it guarded against and is now the rule; its "no Settings, no Updates"
half is untouched.

**Demo:** open the app, see four named items with icons and no keycaps; press
`⌘1` and nothing happens; press `⌘K` and the palette opens.

**Four as of T1; five as of T7**, which adds `Projects`. The keycap half of
this ticket is untouched by that — the new row carries no number either.

### T2 — The rail is always open, at 252px

Retire the 50px icon-only state. Rail takes `--panel` width. No hover-to-reveal.

**Demo:** open the app at 1280 and at 380; the rail is open, named and 252px wide
at both, and nothing reveals on hover.

### T3 — The organisation row, and the two foot menus

Organisation row at the top opening `/`. Person row and gear at the foot with the
approved menus. `OrgControl` splits: named at the top, switched at the bottom via
**Switch organisation**. **Account, Updates, Appearance and Sign out must survive** —
they are not in the owner's five and dropping Sign out would be a regression.

**Demo:** press the organisation row and land on the Dashboard; open both foot
menus and reach Settings, Switch organisation and Sign out.

### T4 — The Settings page and its sixteen-row menu

Settings becomes its own page rendering `PANES` flat, in the approved groups,
opening on `repositories`. Reconcile `FIRST` and `opensOn()`.

**Acceptance — the orphan criterion:** every one of the sixteen panes is reachable
by pressing a row in this menu. Prove it by pressing all sixteen, not by reading
the table. Billing is absent for a self-hosted member and present for a cloud
administrator; Usage is present for both.

**Demo:** open Settings, press each of the sixteen rows in turn, land on sixteen
distinct panes.

### T5 — Projects in the rail, and `/schedules/runs`

Hoist the project-grouped workspace tree out of `RailPanel.tsx:343` into the rail.
Drop the `By` switch. Put Runs under Schedules.

**Demo:** see projects with their workspaces in the rail, fold one, open a
workspace; reach `/schedules/runs` from the Schedules item.

**Superseded in part by T7.** Runs under Schedules shipped and was rejected;
the tree in the rail stands and is not in question.

### T6 — Delete `RailPanel.tsx` and the indexes it carried

The panel's 1317 lines go. **Its page indexes must already have homes** — this is
where an orphan would surface, so T4's criterion is re-proved here against the
whole app.

**Demo:** no second panel exists anywhere; all sixteen panes and
`/schedules/runs` still reachable; `⌘\` is gone.

### T7 — The owner's three corrections to the shipped rail

0.94.0 went out and the owner reacted to it. Three changes, one commit, all in
the rail and the Schedules page:

1. **One Schedules row.** Delete the `/schedules/runs` child row and add the
   door inside the Schedules page, as a `Segmented` between its two faces. The
   address must keep resolving and must be where the control lands you.
2. **Projects becomes a destination**, with a `+` on the row revealed on hover
   and on keyboard focus.
3. **Nothing drawn over nothing** in the project tree.

**This is the ticket that breaks *no page interior is edited*.** It is the
owner's rule and he has asked for the opposite here: Runs belongs inside the
Schedules page, so the page's interior is where the control goes. Said out
loud rather than left to look like the rule was forgotten.

**Demo:** one `Schedules` row with nothing under it; press *All runs* on the
Schedules page and land on `/schedules/runs`; open that address directly and
land on the same screen with the same segment marked. Press `Projects` in the
rail and land on the list; tab to the `+` and watch it appear. Sign in with no
projects and no loose workspaces: the rail shows the Projects row and nothing
beneath it.

## Testing strategy

- **Every ticket:** the sixteen panes plus `/schedules/runs` are reachable by
  pressing rows. Mechanical, repeated, not inherited.
- **Every ticket:** self-hosted member and cloud administrator both exercised.
  Both conditional rows exercised per the table above, Usage never conditional.
- **No page interior changes.** A diff touching a page body is out of scope —
  **through T6.** T7 breaks this deliberately and on the owner's instruction:
  the Schedules page gains the control that replaced the rail row. It is the
  only page interior the redesign has edited, and it is named here so the
  exception stays visible rather than becoming the new rule.
- **The vacuous-test register.** `installed-only.test.tsx:874` is the known case.
  Any test that still passes but no longer checks anything must be re-pointed or
  retired with a note — not left green. This repository's recurring defect is a
  green signal over something that stopped being checked.
- Mutation testing is the bar.

## Assumptions

- Tasks stays in the rail until the tracker removal lands. Stated, not assumed.
- `/style`'s dev-only account-menu row stays.
- The Usage page's landing dimension is **not** this work's concern — it changes
  because `task` is deleted, and the removal spec owns it.
