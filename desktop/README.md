# Firetower for macOS, Windows and Linux

A native window onto your Firetowers, one at a time. It connects to a control
plane over the mesh VPN, keeps a token per server, and talks to every server
through the same generated client the web application uses.

## Run it

```sh
pnpm install
pnpm app        # the Mac app (Tauri)
pnpm dev        # or just the renderer, in a browser tab
```

Both want a control plane to talk to. Without one:

```sh
pnpm mock       # a stand-in control plane on :4401, in another terminal
pnpm dev        # then connect the app to http://localhost:4401
```

The mock answers the handful of reads a workspace makes. It is for looking at
the client, not for testing it.

`⌘K` palette · `⌘P` go to a file · `⌘1`–`⌘6` the rail's destinations ·
`⌘,` settings · `⌘\` the panel, or the inspector inside a workspace ·
`⌃2` the inspector's Files tab · `⌘N` a new workspace · `⌘J` shell ·
`⌘W` close a tab.

The inspector's tabs are on **Control**, not Command: the rail's six
destinations took the global number row, and two things cannot have it. There
were three of them. `⌃1` was Diff and `⌃3` was Ship, both tabs have been
removed, and both chords are left unbound rather than renumbered — so `⌃2`
stays where anybody's fingers already have it.

The style guide is in the rail while developing.

## The contract, and the tokens

This client and the phone are generated from the same contract,
`api/openapi.json`. `orval.config.ts` here writes this client's SDK into
`src/api/generated/` with `src/client/http.ts` as the mutator, which is how the
desktop gets a *current server*: a Mac that has connected to several needs one
base URL and one token per server, not one in module scope.

Everything the desktop once resolved out of `../web` — the old administration
site, since deleted — lives here: the API helpers in `src/api/`, `Signal`,
`AgentMark`, `Markdown` and the `ui/` primitives in `src/components/`, and the
tokens in `src/globals.css`. That sheet is the source now rather than a copy:
`mobile/scripts/tokens.mjs` generates the phone's tokens from it.

## Several servers, not one

`src/servers.ts` is the registry — url, the Firetower's id from
`/bootstrap`'s `installationId`,
organisation, user, token — and `src/fleet.ts` asks each one for its sessions
so the strip's counts, the palette, `#/fleet` and the dock badge can read
across all of them; each server's own screens are on its event stream. A
server is forgotten from Configuration or the Account page; nothing on the
server changes.

## Layout

```
src/
  shims/      the hash router (`navigate`, `usePathname`, `Link`), plus the
              history patch that makes the shell own addresses
  api/        the generated SDK and the hand-written helpers over it
  components/ Signal, AgentMark, Markdown, WhereItRuns, Steps, the ui/ primitives
  client/     the mutator, with a current server
  servers.ts  the registry of connected servers; fleet.ts reads across them
  preview/    the picker bridge, notes, port suggestions
  ui/         Rail, Dashboard, TasksPage, Workbench (+ Chat, Composer,
              Inspector, FileTab, Tabs, QuickOpen, Shell, PreviewTab),
              NewWorkspace, Configuration (+ config/), Connect, Fleet,
              ServerStrip, Titlebar, Palette, StylePage
  syntax.ts   ordered regexes, not a parser — enough to read code by
src-tauri/    the shell: window, vibrancy, dock badge, notifications
```

## The profile editor's Skills section

`ui/config/SkillSources.tsx` draws what a profile will load as the **union of
three additive sources** — the owner's always-on set, their defaults for the
repositories the child checks out, and the profile's own list on top — one
switch per inheritable source and a count for each. `docs/skills.md` §7 is the
model; this is the screen for it.

Two things the screen owes the person reading it:

* **The breakdown's arithmetic is true in every state, and it names what it
  left out.** A profile can be over the agent's budget before a repository's
  defaults are even counted, two skills can share a name — in which case
  neither is sent — and a source can be on and contribute nothing. Each of
  those says so on the line under the section rather than leaving a number
  that does not add up.
* **A draft states both switches as a plain `boolean`.** The wire type is
  `Option<bool>`, where absent means *leave it as it is*; an editor that draws
  a switch has nothing to draw for absent, so `role-draft.ts` settles them on
  load and the editor never round-trips an omission into a change nobody made.
  That hazard fired once already.

## The reader behind the badges

`src/skills.ts` parses a dropped `SKILL.md` here, in the client, so the review
screen can say what a bundle does before anything is uploaded — `split` for the
frontmatter, `riskOf` for the four categories the badges are earned from.

**It decides nothing.** The server reads the same bytes and is what enforces
the answer. But a badge is the human gate, and a badge that is *wrong* is worse
than one that is absent: `allowed-tools : Bash(curl:*)`, with one space before
the colon, was a key neither reader saw and Claude Code honours, so the screen
read "no tools, no hooks" about a bundle carrying both. So this reader refuses a
line it cannot read rather than skipping it, and the rule it applies is the
server's — see `docs/skills.md` §1 and §2, where the measurements are. The two
readers agreeing is the property worth keeping; a change to either is a change
to both.

## What is Tauri-specific

`src/bridge.ts` — eight calls. Everything else is shell-agnostic, which is what
keeps a swap to Electron a day rather than a week.

## Previews

A session's port opens in a tab (the globe in the toolbar, or ⌘-less: the
port picker reads addresses out of the conversation). The frame points at the
session's preview hostname, served by the control plane; the app is the
picker's *panel* — the picker the control plane injects into the page accepts
the window that embeds it as the panel when that window is the configured
interface (`#__firetower_ui=`), so notes are written here and kept through the
annotations API. The webview's CSP allows `frame-src http: https:` for this.

An artifact opens the same way, in `ArtifactTab`. `⌘F` searches it, as it does
the conversation — the page is another origin, so the bar is drawn here and the
search runs in the injected picker, which hands back the count and lights each
match in place (`ui/FindBar`, `preview/bridge`, and the find half of
`crates/ft-server/src/preview/annotations.js`). `scripts/find-in-artifact.mjs`
drives the real runtime in Chrome against a page with known counts.

## The shell

`⌘J` opens a shell in the session's workspace — the web's protocol (a
WebSocket to `sessions/{id}/pty`, bytes both ways) in `src/ui/Shell.tsx`, with
what an editor's terminal adds: paths in the output open the file at the line,
`⌘F` searches the scrollback, `⌘K` clears. The worker ends the shell when its
viewer detaches, so hiding the panel keeps the terminal mounted; only closing
it lets go. Paths the agent writes in the conversation open the same way
(`src/paths.ts`): found in the text, checked against the workspace with
`find_files`, then opened.

## Weighing the inspector

`scripts/mock-server.mjs` answers with an empty diff unless `FT_MOCK_DIFF` asks
for one: `FT_MOCK_DIFF=8x6000` is eight files of six thousand changed lines, and
`FT_MOCK_DIFF_CHURN=1` moves a line every answer, which is what an agent that is
still working does to the poll. The mock answers `?namesOnly=true` the way the
control plane does — counts and `fresh`, no hunks — and cuts any one patch to
`MOST_OF_A_PATCH`, so both halves of what the server now does are reachable
without a worker. That is the state issue #198 was reported in, and
these probes measure it rather than argue about it:

    FT_MOCK_DIFF=8x6000 FT_MOCK_DIFF_CHURN=1 node scripts/mock-server.mjs 4471 &
    pnpm build && pnpm preview --port 5374 &
    MOCK_PORT=4471 DEV_PORT=5374 node scripts/<probe>.mjs

- `weigh` — heap, node count and keystroke cost with the pane closed, open, and
  after every file has been opened in turn.
- `watch` — the same, sampled every second, so a freeze that lands between two
  polls is still seen.
- `churn` — typing for forty seconds while the diff moves underneath: keystroke
  percentiles, frames over 100 ms, and the megabytes the poll pulled.
- `reflow` — what the composer's autosize costs, which is a whole-document
  layout, against a page with the diff open and with it closed.
- `scrub` — correctness, not speed: scrubs the pane top to bottom and checks the
  drawn rows are the ones the patch has at those positions, that the end of the
  diff is reachable, and that exactly one "ask for a change" control exists.
  Exits non-zero when it is not so, which is the one to run after touching the
  window.
- `stalls` / `profile` — the same run, attributed: `long-animation-frame`
  entries by script, and a CPU profile by self time.
- `when` — the poll against the socket, on one clock. Needs
  `FT_MOCK_EDITS=<ms>`, which makes the mock report a `FileChange` on the
  conversation stream that often; it prints when each edit was announced,
  when each poll answered, and which polls came back byte-identical to the
  one before. `TAB=file` runs it with a file open instead of the
  conversation, which is where the refresh in `Chat.tsx` stops happening.
  `FT_MOCK_EDITS_KIND=McpToolCall` reports the same edit the way a file
  written through an MCP server arrives, which that refresh does not count —
  the poll is what finds those, so it is not redundant.

Measure against `pnpm preview`, not `pnpm dev`: the development build's
`jsxDEV` and prop validation are most of its render cost and none of the
shipped app's.

## Installers

**No installer is built in CI any more, on any platform.** The shell under
`src-tauri/` stays in the tree and nothing compiles it: no workflow runs
`cargo` against it, `desktop.yml` is types and tests over `src/` alone, and
there is no release workflow.

Of 87 `desktop-v*` releases the oldest 59 all carried installers, with no
gaps, and the 28 most recent carry none. The last upload was on 14 December
2026, onto `desktop-v0.52.0`. Two days later `desktop-v0.53.0` reached the
signing jobs and stopped at the `release` environment's manual approval, which
was never given; every release since queued behind it on `desktop-release.yml`'s
`desktop-release` concurrency group and never started. They worked for 59
releases and then stood still for a fortnight — not a thing nobody used.

`scripts/build-mac.sh` still builds the `.dmg` on this Mac (`--universal` for
one file that runs on Apple Silicon and Intel), unsigned. Windows and Linux
could only ever be built on their own platform, and nothing builds them now.

`desktop/linux/` is a Docker harness for looking at the Linux build from a
Mac: it builds, installs and photographs it under a window manager. What the
Linux build cannot do is written down for the people who downloaded it, in
[`docs/linux.md`](../docs/linux.md).

**What a reinstatement needs.** The build, the signing, the release workflow
and the `desktop` release-please package were removed in one commit and come
back the same way. `cargo clippy` and `cargo test` over `src-tauri/` went with
them, and that crate is not in the root Cargo workspace, so it has no lint or
test anywhere until they do.

## Windows

The same app: Tauri on WebView2. The window has no frame there, so the title
bar draws its own buttons; the modifier reads `Ctrl` wherever a shortcut is
written (`src/platform.ts`); in the shell, `Ctrl` is the pty's and the app's
keys are `Ctrl+Shift`; the panels are solid, there being no vibrancy to show
through (`tauri.macos.conf.json` holds what is macOS-only). Tokens are in the
OS keychain on every platform (`bridge.secrets`).

## Releasing

**The app is not released.** It has no release-please package, no `desktop-v*`
tags are cut, and `desktop/package.json`, `src-tauri/Cargo.toml` and
`src-tauri/tauri.conf.json` keep the version they were last bumped to.
`desktop/CHANGELOG.md` is frozen history.

A conventional commit touching a file under `desktop/` now reaches the **root**
package, which is the control plane's, and that is correct for everything
except `src-tauri/`: `desktop/src` is compiled into the control plane's binary
and ships with it. `src-tauri/` is excluded from the root package in
`release-please-config.json` for the same reason — the server does not ship it,
so a change to it must not cut a server release. Both halves are asserted in
`.github/scripts/release-please-shape.test.mjs`.

**What an installed copy does.** It keeps the version it has. It still checks
`desktop-latest` after start and every ten minutes after that, and that address
is frozen at the last version published to it, so the check finds nothing and
offers nothing. See `src/update.ts`.

`desktop.yml` runs on pull requests and by hand (`gh workflow run desktop.yml`)
and is `pnpm install`, `pnpm tsc --noEmit` and `pnpm test` over `src/` on one
Linux runner. It produces no artifact.
