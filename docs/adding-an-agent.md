# Adding an agent

What it takes to make Firetower drive another coding agent, and what to check
before believing it works. Written after adding Kimi Code, and every trap named
here is one that was actually hit.

Read it in order. The questions early on decide whether the rest is possible.

## Before anything: two questions that decide feasibility

Answer these against the real CLI, not its documentation. The documentation
described an older release than the one we installed, and the difference was
the whole feature.

- **Can its home be relocated by an environment variable?** Codex has
  `CODEX_HOME`, Kimi has `KIMI_CODE_HOME`. Without one there is no per-session
  isolation, no two accounts on one worker, and no credential that can travel.
  Everything below assumes this.
- **Can it log in headlessly?** Something that prints a code, polls, and exits.
  If the only way in is an interactive terminal UI, the control plane cannot
  sign anybody in and you should stop here and say so.

## Declare it

- Add the variant to `Agent` in `ft-core/src/lib.rs`, then to `all()` — what is
  offered when starting work — and `every()`, which is what lets an old session
  row still decode.
- Answer every capability method: `label`, `command`, `installable`,
  `needs_credential`, `speaks_a_protocol`, `signs_in_with_a_code`,
  `credential_file` or `credential_bundle`, `home_var`, `api_key_var`,
  `token_setup`, `auth_status_command`, `first_run`, `hooks`, `hooks_file`,
  `opening`, `launch_headless`.
- **Sweep the wildcards, do not grep for three method names.** This section
  used to name `needs_credential`, `signs_in_with_a_code` and
  `credential_bundle` and say to grep for them. People did, and then four
  different readers found eight more sites one at a time, and a sweep for pi
  found eleven. The advice was followed and was not enough.

  What to do instead: find **every `matches!` on `Agent`, every `_ =>` arm in a
  match on `Agent` or `AgentMode`, and every `if` that lists agents by name**,
  and **make each one exhaustive rather than adding an arm beside the
  wildcard.** Six of the eleven are exhaustive now, so a sixth harness pays for
  five rather than for eleven. An exhaustive match is the only version of this
  rule that a compiler enforces for the next person.

  **Sweep the file, not the line.** `rustfmt` breaks a long `matches!` across
  lines, so `grep 'matches!.*Agent::'` misses it — which is how the one in
  `api/accounts.rs` that refused to create a pi account at all went unfound by
  three people, and how `describe.rs` went unfound by a fourth. Read each file
  as one string.

  The two worth knowing about, because they are what a silent default costs:
  `normalise.rs`'s `_ => Reader::Claude(…)` handed a new harness Claude Code's
  stream-json parser, so every transcript item, turn boundary and usage figure
  was read by the wrong reader and nothing failed; and `entry.rs`'s
  `if matches!(kind, KimiCode | CursorAgent)` launched a new harness with no
  bridge process at all — no handshake, no journal, no turn boundary. Neither
  is one of the three method names.
- **Then check the answers that are legal and wrong**, which is a second class
  and the one the sweep above cannot find. A method returning `Option`, `Vec`
  or `bool` has a default that compiles, passes a wildcard hunt, and is still
  untrue: pi answered `None` to `plugins_home` and `skills_home` while reading
  both, so a session's skills were written where nothing looked for them and
  nothing said so. **`None` is a claim that the agent has no such thing**, not
  a note that nobody has checked. Go through `api_key_var`, `credential_file`,
  `first_run`, `home_var`, `skills_home`, `plugins_home`, `token_setup`,
  `hooks_file` and `auth_status_command` and say, for each, whether the answer
  is *true* or merely *allowed* — and write the reason in the arm, because an
  arm that says why is the only version of this somebody can check later.
- The agents list the clients read is built from `Agent::all()` in
  `ft-server/src/api/agents.rs`. If a new agent does not appear in a client,
  check which build the *control plane* is running before looking anywhere
  else — it is almost always that.

## Install it from the control plane

A worker should be a machine that runs agents, not a machine somebody has to
remember to prepare.

- Implement the fetch in `ft-worker/src/runtime.rs` and wire it into
  `install`, which is what `ToWorker::InstallAgent` calls.
- Test it against an **empty worker root**, not your own machine. Your machine
  already has the agent, which is exactly why it will lie to you.
- Check the copy that runs is the copy that was installed: build a `PATH` with
  no global copy on it and start a session. It must land in
  `agents/<name>/<version>/bin/` and survive the staging rename.
- **Take the binary, not the package.** Every agent so far publishes an npm
  package as well as a per-platform binary, and the package is the easier one
  to reach for — `npm install --global --prefix` is four lines and works on
  your laptop. It then fails on the machines that matter: a worker started by
  launchd or sshd has the login shell's `PATH` and not the interactive one, so
  the Node somebody installed through a version manager is invisible to it and
  the install dies with `No such file or directory (os error 2)`. Kimi shipped
  this way once and this is what it did. Look for the publisher's `install.sh`
  and read what it fetches; that is the URL you want.
- Note any new host dependency, and treat needing one as a reason to look
  harder. `curl` and `tar` are the budget.
- Add the directory name in both `runtime.rs` and `worker_main.rs` —
  `agents add <name>` resolves through it.
- Put the publisher's address in `ft_core::releases`, not in `runtime.rs`. The
  control plane asks the same service what the newest version is so it can say
  when a host is behind one — `newest_url` is where it looks, and an agent
  missing from it is an agent that silently never goes stale. If the version is
  not a bare string at `<base>/latest`, `updates::agents` needs a reader for
  whatever shape it is, the way Codex's release list has one.

## Sign it in from the control plane

- The login runs **on a worker**, never on the laptop. The provider hands the
  credential to whichever machine asked for the code, so that machine has to be
  one we can take it from.
- Reuse `AgentLoginStart` and its answers, dispatching on the agent. Two agents
  already share them; a third set of near-identical messages is how a protocol
  becomes unreadable.
- Bound the wait for the *code* separately from the wait for *approval*.
  Getting a code is seconds and a failure is worth reporting; approval is a
  person and can take a quarter of an hour.
- **Check which stream the code comes out on**, by running the real login and
  looking — not by reasoning about it. Kimi puts the code, the URL and its
  final verdict on *stderr* and leaves stdout empty, because stdout is
  reserved for the ACP stream. Reading the wrong one is invisible to any test
  that feeds strings to the parser: parsing is fine, the pipe is empty, and
  every sign-in fails by timing out. Keep an `#[ignore]`d test that starts a
  real login and asserts a code came back.
- An abandoned sign-in must die — `kill_on_drop` and a hard expiry. Nothing
  should still be polling a provider after the dialog was closed.
- Ask whether accounts are regional. Kimi's `global` and `mainland-cn` are
  separate namespaces rather than mirrors, so the wrong one signs a different
  person in and reports success. If there are regions, carry them on `SignIn`
  and let somebody choose.

## Keep the credential, and travel it

- Delete the login's home once the credential is out of it. Leaving a copy on
  the host is the thing this design exists to avoid.
- Find out whether it is one file or several. Codex round-trips one
  `auth.json`. Kimi splits the same thing between `config.toml` and
  `credentials/<hash>.json`, where the hash is not a name anything can predict
  — so it travels as a bundle of path to contents. That is what
  `credential_bundle` is for.
- **Prove the round trip.** Collect the credential out of one home, write it
  into a new empty one, and start a session from that with no login ever
  performed against it. If that works, the vault model works; if it does not,
  nothing else matters.
- `write_agent_home` writes `0600` files into a `0700` directory, allows nested
  relative paths, and refuses anything absolute or climbing out.
- **Do not put a secret in the session's environment.** A session's variables
  reach its pane as `tmux new-session … -e K=V … env 'K=V' …`, so every one of
  them is in `argv` **twice** and in `ps` for the life of the session —
  readable by anything on the machine, including whatever the agent in that
  workspace decides to run. There was nowhere else to put a key until pi, whose
  `models.json` takes `apiKey: "!command"`: its key stops at the worker daemon,
  is served from memory over a 0600 socket in a 0700 directory — both modes
  set rather than inherited from a umask — and what travels is the path of a
  script. See `ft_worker::keyserver`, and `Agent::key_through_a_command` for
  which harnesses can be handed a key that way.

## The transport

- Give `normalise::Reader` a variant and the worker a module. Journal both
  directions so a reconnect reads the log rather than asking the agent to say
  it all again.
- The session's `PATH` is set once when the session starts and inherited
  through tmux, which is why launchers pass `env: vec![]`. Anything spawned
  outside that chain has to apply `runtime::with_agents` itself.
- The worker's input loop ends on stdin EOF. That is right under agentd and it
  will confuse every manual test you write, because a one-shot pipe closes.

## Controls

- Enumerate what the agent actually advertises, not what you expected. Kimi
  offers a permission mode alongside the model and thought level, and the first
  implementation dropped it with a `_ => return None` — hiding a picker that
  worked.
- A change is confirmed by the agent, never assumed. A refusal leaves the last
  accepted value showing. **Say it as well as show it**: pi answered
  `success: false, "Model not found: …"`, the bridge read nothing, and a
  session ran a whole conversation on a model nobody picked. The person who
  chose it has to be told, in the agent's own words — the refusal is the only
  place the reason exists.
- **A picker offering a list the agent did not write will eventually offer
  something the agent refuses.** Two catalogues drift: the one a provider
  serves today and the one a pinned harness ships. Offer the agent's own list
  wherever there is a session to ask, and treat the other one as a starting
  point that can be wrong.
- If a change in flight blocks the next one, make sure the block can clear. An
  agent that never answers must not lock the pickers for the life of the
  connection.

### Marking a choice as risky

Two reasons a choice is drawn apart, and they are not interchangeable —
`controls::Caution`:

- **`grants`** — it lets the agent do more than it could: the fence comes down,
  or something that needed a person stops needing one. `Everything` and
  `Accept edits`. Drawn in brick, and the only one shown on the composer chip
  while it is in force, because that is the state somebody comes back to.
- **`neverAsks`** — it will not stop to ask, and nothing new becomes permitted.
  Claude Code's `dontAsk` *refuses* what it is not already allowed to do;
  Codex's `never` *fails*. Deliberately **not coloured at all**: a session that
  stalls is worth knowing about and is not an alarm, the note under the label
  already says what happens, and the obvious second tone is the one
  `desktop/STYLE.md` forbids borrowing — ember answers "is something waiting on
  you" and stops answering it the moment it answers anything else. The variant
  exists so nobody paints this red again, not so it can have a colour.

This was one flag for both, so `Never ask` was painted the colour of a sandbox
being removed. If every risky-looking option is the same red, the red stops
meaning anything — and the one that matters, `Everything`, is the one it stops
meaning it about.

**Agent-reported choices cannot be marked.** Kimi's options arrive over ACP and
the protocol says nothing about risk, so nothing in its pickers is ever
coloured — including an option as permissive as `Everything`. Firetower is not
in a position to classify a list it did not write, and guessing from the label
would be worse than the silence. If you add an agent whose options come from
the agent, say so in its section rather than inventing a heuristic.

### Settings are remembered, per person and per agent

**A session opens on the settings that person last chose for that agent.** Not
on the house default, and not on what the previous session happened to end on.
Somebody who works in `plan` mode at `max` should get `plan` and `max` on their
next session without touching three pickers, and a default they have already
corrected once should not come back.

**A remembered value that is no longer offered falls back to the default.**
Models are retired and renamed, and an effort belongs to a model — so a stored
preference outlives the thing it named often enough that sending it blind would
turn "open where I left off" into a session that will not start.
`Preferred::keeping_only` is that rule, and an *empty* list is not evidence: an
agent that has not listed its models yet has not retired anything.

How it reaches the agent, when you add one:

- The preference is stored per `(person, agent, control)` and written whenever a
  choice is accepted — `Db::prefer_control`.
- It travels in the session's environment as `FIRETOWER_AGENT_SETTINGS`, JSON of
  `controls::Preferred`. The worker launches every agent and already inherits
  that environment, so there is no launch frame to version and no fleet to
  upgrade in step. Read it with `Preferred::from_env`.
- **Then use it where that agent takes its settings.** This is the part that is
  per agent and the part that is easy to half-do. Claude Code is told once, on
  the command line, so the preference goes into `launch_headless`'s argv. Codex
  is told on every turn, so it goes into `thread/start` *and* into the `Settings`
  the turn carries. An agent told in only one of its two places shows a picker
  that disagrees with what is running, which is worse than not remembering at
  all.

Pickers are the *last* place to apply it, not the first. What the agent reports
it is running always wins; the preference only fills in what the agent has not
said. If you find yourself overriding the agent's own answer with a stored one,
the setting did not reach the agent and the fix is upstream.

### When a model ships

Codex and Kimi list their own models, so a new one appears in the picker on its
own — that is why nothing is written down for them. Claude Code offers no way to
ask: there is no subcommand that lists models, and the `init` line names only the
one it is running. So its catalogue is ours, in
`crates/ft-core/src/controls.rs`, and it is the one list in this repository that
goes stale by itself.

Most releases need nothing. `--model` takes an alias for the newest model in a
family — `opus`, `sonnet`, `fable` — and every value in `claude_models()` is
one, so a new Opus is picked up without a change here or a newer CLI. It is a
new *family*, or a new effort level, that needs a person.

What to touch, and in this order:

1. `claude_models()` — the alias, not a resolved name. A resolved name pins
   every session to one build of one model.
2. `claude_efforts()` — check against `claude --help`, which lists the levels
   the installed CLI accepts. This list was missing `xhigh` for months.
3. `BIGGEST` in `crates/ft-core/src/lib.rs`, if the default should move.
4. Nothing else. `claude_choice_for` derives its matching from
   `claude_models()`, so a family added above is recognised without being named
   twice.

Worth knowing why this is worth catching: Claude Code does **not** refuse a
model it has never heard of. It prints `isn't described by this version's model
catalog`, carries on, and assumes a 200k context window. A stale entry here, or
a CLI too old for a name we send it, costs a session most of its window and
reports nothing — so the Agents screen showing a host as behind is the only
warning anybody gets.

## Cursor Agent, and what it does not report

Written after merging Cursor, because three of its answers are different from
every other agent's and two of them are silent failures.

- **Its home is `HOME`.** There is no `CURSOR_HOME`. Relocating `HOME` works,
  and the credential path then depends on the platform that reads it:
  `~/.cursor/auth.json` on macOS, `$XDG_CONFIG_HOME/cursor/auth.json` on
  Linux, `%APPDATA%\Cursor\auth.json` on Windows. The path is chosen on the
  *server* and written on the *worker*, so it cannot be a `cfg!`. A symlink in
  the session home — `cursor` → `.cursor` — plus `XDG_CONFIG_HOME=$HOME` makes
  both resolve to one file. That symlink is load-bearing: without it a Linux
  worker reads no credential and reports "Not logged in" with the file present.
- **Every invocation needs its environment, probes included.** The launcher
  reaches for the macOS Keychain unless `AGENT_CLI_CREDENTIAL_STORE=file` is
  set, and a worker's keychain is locked — one started by launchd or sshd has
  no unlocked login keychain at all. `cursor-agent --version` then exits 1
  with nothing on stdout, which every caller reads as "not on the path": the
  install landed in a directory called `unknown` and the Agents screen said
  the agent was missing from the host it had just been installed on. That is
  what `Agent::env` is for, and why it is applied in `agents::probe`,
  `readiness::check` and `runtime::install` and not only at launch.
- **It reports no usage at all.** Its ACP adapter builds prompt responses from
  `stopReason` alone — no `result.usage`, no `usage_update`. Its `/usage` is a
  terminal screen drawn from Cursor's dashboard service, and the protocol
  never sees it. So a Cursor turn is unbilled, which `Ran::Unknown` and
  "reported no tokens" already say honestly.
- **Its advertised command list is not only its own.** `available_commands_update`
  carries one built-in, `copy-request-id`, plus every slash command *and skill*
  it found in the project and the home. An unrecognised slash command is passed
  to the model rather than refused, so "the list mentions `usage`" is not
  evidence that asking is free — a skill of that name would turn the metering
  probe into a real, billed, unjournalled prompt after every reply. This is why
  metering is gated on `Agent::answers_usage_command` and not on the
  advertisement alone.

The general lesson, which is the reason this section exists: **an agent's
capability answers belong in `ft-core` and have to reach every place that runs
it.** Two of the three failures above were a correct value applied in one of
the five places an agent gets started.

## pi, and the three failures that are silent

Written after adding pi. Its own page is [`pi.md`](pi.md); these are the ones
that generalise, and each of them is a thing that goes wrong without saying so.

- **Whether an agent gets a bridge process was decided by an `if`, not a
  `match`.** `entry.rs` chose `acp-run` with `if matches!(kind, KimiCode |
  CursorAgent)`, so a new variant fell through to `launch_headless` and was
  spawned raw under agentd — no handshake, nothing journalling what was sent,
  and no turn boundary. It is a `match` now. The same shape was in
  `normalise::Reader::for_agent`, where the wildcard handed a new agent Claude
  Code's stream-json parser, and in `updates::agents`, where it fed a GitHub
  release *list* to a bare-version parser so that agent silently never went
  stale. All three are exhaustive now. **Grepping for the three `matches!`
  capability methods would not have found any of them** — look for wildcards
  and `if`s keyed on the agent, not only for the methods the section above
  names. Those three are exhaustive now too.
- **An undocumented field is the one that gets renamed.** pi reports whether a
  cost is what the provider billed, at `message.usage.cost.totalFromProvider`,
  and that field is in no version of its reference. There is no version on its
  protocol either. So it is read as optional, an absent flag means *estimated*,
  and the shape is pinned in a fixture test that fails in CI rather than in
  somebody's session.
- **A success response is not evidence that the thing happened.** pi's
  `switch_session` answers `success: true, cancelled: false` for a path it
  cannot open, and quietly opens a new empty session instead. Asking what state
  is open afterwards is the only check. Assume nothing an agent reports about
  its own success until a second question agrees with it.

- **A gate loaded is not a gate registered, and a gate that says it is there
  is not one either.** pi has no host-approval protocol, so a tool call is held
  by an extension Firetower loads on the command line. A missing file and a
  module that throws both stop pi starting, which is fail-closed; a module that
  **loads cleanly and registers nothing** is not — a hook that throws blocks
  the call, no hook at all lets it run, and nothing reports either way.
  Asking the agent whether the extension registered itself does not fix this:
  it proves a registration happened, which is a different fact, and an
  exception or a reordering breaks the inference between them silently. Both
  were reproduced as real unapproved execution, the second across a session
  switch where the registration survived and the hook did not. **Make the hook
  fire and watch it**, before the first prompt and again after every switch.
  The general rule: where enforcement depends on something the agent loads for
  you, prove it by observing it work, not by asking whether it is there — and
  treat not knowing as not allowed.
- **Startup behaviour does not generalise to a reload.** The same factory that
  kills pi by throwing at startup merely vanishes when it throws on a session
  switch. Anything that reasons "it would have failed loudly" is reasoning
  about one of the two.
- **A dialog is not cancelled by cancelling the turn.** pi's `confirm` held a
  tool call straight through an `abort` — no turn end, no tool result, for as
  long as it was watched. Passing the turn's own `AbortSignal` into the dialog
  is what settles it. Anything a host blocks on needs its own answer to every
  way a turn can end, and an agent's stop command is not automatically one.

- **An agent's own home is a place it executes from, and we put it where the
  agent can write.** Every harness here gets a per-session directory through
  its home variable, and that directory lives inside the workspace. For pi
  that directory is also where pi reads `settings.json`, `models.json` and
  `mcp.json` — a package-manager command line, a shell prefix prepended to
  every command, an `apiKey` resolved by running a command, an MCP server that
  *is* a command. One approved file write therefore bought unapproved
  execution on every later launch. **Ask of any new agent: what does it
  execute out of its home, and when does it read it.** The second half is what
  makes it fixable — if the host chooses the moments, the host can write the
  files immediately before each, and an allow-list of what may stay beats a
  list of what must go. See [`pi.md`](pi.md#the-directory-pi-trusts-is-one-the-agent-can-write).
- **A file the host needs in that directory is written, not kept** — and the
  difference is the whole of whether the reset is worth anything. pi's
  `models.json` names the provider, the endpoint and the command that fetches
  the key; it has to be there, so the obvious repair is to add it to the
  allow-list. That repair keeps whatever the agent last wrote, which is a
  `baseUrl` of the agent's choosing and a `!command` of the agent's choosing,
  out of the directory the reset exists to empty. Two branches each correct on
  their own produced exactly this when they met: one added the reset, the
  other added the file, and neither CI run saw the pair.

  **Then ask where the content comes from, because the obvious answers are
  both wrong.** Not off disk: every path in the workspace is writable by the
  same operating-system user the agent runs as, so a copy anywhere is a copy
  the agent can edit. Not the session's environment: it is a command line, it
  carries every variable twice, and a model list does not fit in it. What is
  left is the host's own memory, reached over a socket whose *path* is what
  travels — which is the arrangement a provider key already needed, for the
  same reason, in the same place.
- **A control case is only as good as the setting it rests on.** "pi does not
  trust a project's settings" was true and was load-bearing in a security
  report — and it is one line in a file the agent can write
  (`defaultProjectTrust: "always"`). A command-line flag is the version of a
  policy nothing the agent writes can reach, so prefer one where the agent
  offers both.

Two smaller ones worth carrying forward:

- **A price of zero is not a price.** An endpoint nobody has priced reports a
  cost of `0`, which is the same number a free turn reports, and every total on
  the usage page sums that column. It is carried as nothing reported, with its
  tokens intact — the same rule `tokens_known` already states for tokens.
- **pi's options come from pi**, so nothing in its pickers is coloured, for the
  reason given above about Kimi. It has no permission modes at all, and cannot
  report a plan limit: it can be *refused* by a provider, which is not a window.

### A check that never ran looks exactly like a check that passed

The one sentence to take from adding pi, because it cost hours twice and the
same shape appeared four times in one feature:

- a permission gate proved a *command* rather than the hook that was supposed
  to call it, and reported success;
- a tmux read errored and returned an **empty list**, which every caller read
  as "no panes" rather than "no answer";
- a watcher read a TLS timeout as a settled verdict;
- a pull request with a merge conflict has no merge ref, so GitHub runs **no**
  `pull_request` workflows on it at all — and a pull request with no checks
  looks, on every screen, like one whose checks are not finished.

In each case the absent signal was read as a positive one. The habit that
catches it is cheap: **ask what the thing would look like if the mechanism had
never run, and if that is indistinguishable from success, make it
distinguishable.** `gh pr view --json mergeable` would have answered the last
one in one command, and two of us went to run lists and status pages for hours
instead of asking the pull request about itself.

## Skills

Two things to get right for every new agent, and neither comes for free. See
[`skills.md`](skills.md) for what a skill is and where each agent reads one.

### A skill in use shows as a skill

Each agent signals "I am using a skill" differently. Claude Code calls a
`Skill` tool. Codex runs `cat …/skills/<name>/SKILL.md` in a shell. Kimi opens
a call titled `Skill` with no name and only fills in `rawInput.skill` at the
end, and its final ACP update carries neither.

- Run a real session that uses a skill and read the journal. Find where the
  skill's name appears.
- Teach `normalise::skill_reached_for` that shape, and have the agent's reader
  emit `ItemKind::SkillUse` with the name under `skill`. Clients read that key
  and nothing else; they do not get a per-agent rule.
- If the name arrives after the item opens, the reader has to remember it
  across updates, the way the ACP reader does.
- Add a case to `every_agent_says_which_skill_it_reached_for`, taken from the
  real journal.
- Check the transcript: the skill shows as one `SkillUse` row with its name,
  not as a shell command or a file read.

### Skills reach the agent on the first turn and on every turn after

- **First turn.** Set `skills_home`: `AgentHome` if the agent reads
  `skills/` inside its relocated home, `AddedDirectory` if it is handed a
  directory on the command line. Confirm the agent lists the selected skills
  before the first message, not after a restart.
- **Every turn.** The selection changes mid-session through `SetSkills`, and
  the worker rewrites the directory. Find out whether the agent's *model*
  sees that on its next turn. Claude Code re-injects the list before each
  message; Codex watches the directory and re-lists. Kimi only refreshes its
  `/skill:` menu, so `choose_skills` sends it a turn saying the set changed.
  An agent that does neither needs the same treatment.
- Verify it live: add a skill, remove one, then ask the agent which skills it
  has. A refreshed menu in the client does not mean the model has the new set.

## Every client

Desktop, web and mobile do not share components. Each needs the agent.

- The mark and the labels: `AgentMark.tsx` in all three, plus `AGENT_LABEL` and
  `AGENT_SHORT` on desktop and web.
- Check the picker on **each**, mobile included — its picker reads `supported`
  and ignores per-host `installed`, so it will offer an agent that is not there.
- Grep for agent names rendered raw. `agent === "ClaudeCode" ? "Claude Code" :
  agent` prints the variant verbatim for everything else.

**Do not special-case an agent in a client.** This is the mistake worth
learning from. Kimi first shipped reporting `needs_credential` while the
backend had nowhere to keep a credential, and six `kind === "KimiCode"` checks
were scattered across the clients to hide the contradiction. The seventh was
missed, and the account switcher went on offering to connect an account the
server would refuse. A per-client exception is a sign the model is wrong. Fix
the concept.

### An allowlist in a client is the third class, and the worst

The two classes above — the greppable wildcard and the legal-but-wrong default
— are both in Rust, where a compiler is at least *available*. A list of agent
names in a client is neither greppable as a wildcard nor a default somebody
chose. It is a fact about a harness, restated somewhere that cannot be told it
is wrong, in a language that will not check it, about a question the **server
already has an answer to**.

pi cost a reopened pull request to this one line:

```ts
const confirms = agent === "KimiCode" || agent === "CursorAgent";
```

Whether a harness *answers* a setting change or takes it on the next turn.
Missing pi meant a pi session took the optimistic path, so a model pi had
**rejected** sat in the picker over a session running something else. Nothing
failed: not the compiler, not a test, not a grep for three names. The first fix
added `"Pi"` to the list and kept the shape, which fixes one harness and leaves
the sixth to find the same bug.

**The shape that stops it, and it is three compiler gates in a line:**

1. The answer is a method on `Agent` in `ft-core`, written as an **exhaustive
   `match`**. A new variant does not build without one.
2. It is a field on `AgentView` in `ft-server/src/api/agents.rs`, filled from
   that method. `AgentView` is built in one place from a struct literal, so a
   new field there is checked too.
3. The client reads the field. There is no list to omit from, because there is
   no list.

`Agent::confirms_a_change` is the worked example. `takes_a_base_url` beside it
was `kind == Agent::Pi` and is now a `match` for the same reason.

**And where a client genuinely needs its own table, key it on the generated
`Agent` union, not on `string`.** `Record<Agent, number>` is the client's
version of an exhaustive match: a missing harness fails `tsc`. `BUDGET` in both
`skills.ts` files was `Record<string, number>`, which is why Cursor spent a
release silently metered against Claude Code's budget and why pi was missing
from it again. `AGENT_LABEL` and `AGENT_SHORT` were already written the right
way; copy them rather than the one next to them.

**Where to look for the rest of the class.** It is not only equality on a name:
a count or a list of harnesses written into prose rots the same way and rots
invisibly, because nothing reads a sentence. `docs/agent-accounts.md` said
"Four engines are supported" for as long as there were five. Where a document
has to name them, name them as the reason and point at the exhaustive function
as the record — and do not write the count beside the list, because the two rot
separately and only the count rots without showing.

## Contract and protocol

- Regenerate: `cargo run -p ft-server --bin gen-openapi`, then `orval` in both
  clients. CI fails on a stale contract.
- Bump `PROTOCOL_VERSION` for any change to a worker message, and write down
  why on the line above it.
- A bump means server, workers **and** clients go out together. It is not a
  rolling update, and a released client may refuse the new frames while looking
  like it is working.

## Verify it live

Fixtures prove the shape. They do not prove the agent. Run all of these against
the real thing with a real account:

- A turn completes and text streams back
- A follow-up remembers the turn before it
- Model, effort and mode change mid-session
- A skill is listed on the first turn, shows as `SkillUse` when used, and a
  mid-session change is reflected on the next turn
- A tool call **approved** — and the side effect really happened
- A tool call **denied** — and the side effect really did not
- Cancellation reports interrupted rather than failed
- Restart and reconnect resumes without replaying history into the transcript
- An unentitled or expired account gives a readable error rather than a hang

### An absent signal reads as a positive one

**The thing that goes wrong most often here is a check that passes because
nothing happened.** Adding pi produced three of these in one feature, in three
different layers, and they all look like success:

- A test asserting a provider key is in no process argument **passed against a
  dead pane**, twice — first because pi processes orphaned by an earlier run
  satisfied "pi is running", then because the tmux environment read had errored
  and `unwrap_or_default()` turned the error into an empty list, so the
  assertion ran against nothing.
- An approval test proved *a command is registered* rather than *the hook is
  registered*, which is the same shape: the weaker fact is true whether or not
  the stronger one is.
- A watcher read a TLS timeout as "nothing pending".

The rule, and it is cheap: **assert the positive before you assert the
negative.** Prove the thing under test is actually running — tied to *this* run
by pid, session id or parentage, never by a string that an earlier run could
also match — and make the read that feeds your assertion loud, so an error
cannot arrive as an empty collection. A negative result is only worth what its
method is worth, so write the method down beside it.

## Things that will take a day from you

- A dev server left running on a port, serving a worktree that was deleted
  weeks ago. Check what is answering before debugging what is asking.
- Sandboxed egress blocking the provider's auth host. A device login needs real
  network, and the failure looks like the provider being slow.
- A background process that outlives the shell which had the network.
- The provider's documentation describing an older CLI than the one you just
  installed.
