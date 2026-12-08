# pi

Firetower drives [`earendil-works/pi`](https://github.com/earendil-works/pi)
through its RPC mode. This is a fourth transport: Claude Code keeps stream-json,
Codex keeps its app-server, Kimi Code and Cursor Agent keep ACP.

The version is **pinned to v1.8.0 exactly** and `install` fetches that rather
than whatever is newest. pi ships breaking changes in minor releases, and a
harness that moves under a running fleet changes what every session does. The
control plane still asks GitHub what the newest release is, so the Agents screen
will say a host is behind — on purpose, the day after pi publishes one.

## Install it

**Configuration → Agents → pi → Install** puts it on a host. It needs `curl` and
`tar` and nothing else. **Not Node:** the published binary is bun-compiled.

What arrives is a **directory**, not a file — `pi` beside `native/`, `assets/`,
`theme/`, `export-html/` and `photon_rs_bg.wasm`, and the binary will not start
without them. All of it lands in `agents/pi/<version>/bin/`, which is the
directory appended to a session's `PATH`. The release publishes `SHA256SUMS`
covering the archives, so the download is verified before it is unpacked.

pi publishes no musl build, so **Install refuses on musl (Alpine)** rather than
leaving a binary that cannot start. Its Windows assets are `.zip`; Firetower
runs on neither platform and does not reach for them.

## It is slow to say what it is

**`pi` is 103 MB and `pi --version` is not a cheap question — and the reason is
not what it looks like.** The release is an ad-hoc signed Mach-O
(`Signature=adhoc`, `linker-signed`, no Developer ID; `spctl --assess` rejects
it) whose code directory holds **25,107 page hashes**. The first execution of a
given inode has all of them validated before the process runs, and the result
is then cached against the vnode — so the cost lands on a freshly installed
copy, and again after a reboot, and never on the run after.

| | wall | our CPU |
|---|---|---|
| real worker, loaded | 21.5 s | 0.3 s |
| laptop at load 115 | 22.4 s | 0.49 s |
| the same laptop idle | 5.6 s | 0.21 s |
| second run, same inode | 0.38 s | — |

A real worker over 15 runs gave **0.7 s to 38 s**, seven over three seconds.
`git --version` on the same machine in the same minute was 0.02 s.

That ratio is the whole finding. Twenty seconds of wall clock against half a
second of our own CPU is not this process reading a file — it is the kernel and
`syspolicyd` doing it elsewhere, which also means its size is set by how busy
the host is, not by the binary. Reading those numbers as "paging 103 MB in" is
the natural guess and it is wrong; it was written here and in two code comments
before the CPU figure settled it.

Three probes ask that question — the Agents screen's, the readiness check that
gates a relaunch, and the launch guard — and all three allowed three seconds,
which pi fails warm under load and fails every time on a host that has just
installed it. What that produced was the Agents screen reporting pi missing from
the host it had just been put on, and a relaunch refused with "this environment
is not ready", needing seven attempts to get through.

**No per-agent timeout can fix that**, which is the thing worth knowing before
changing any of it. The control plane bounds both probes at
`fleet::PROBE_TIMEOUT`, thirty seconds, and that constant requires the worker to
bound below it — so a number past pi's worst case would report the whole host as
silent instead of one agent as slow. [`Agent::probe_patience`] is 20 s for pi,
and the case that does not fit is closed by not needing the answer: a probe that
times out falls back to the version recorded when Firetower installed the agent,
which is read off the install directory's name and cannot time out.

**That fallback is reached on silence only.** An agent that is missing, not
executable, or that runs and exits non-zero has answered — badly — and still
reports absent and still blocks a launch. The distinction is
`agents::NoAnswer`, and the rule is `agents::settle`, in one place because the
three probes have to agree. What it gives up: an installed binary that is
*hung* reports its recorded version rather than absent.

**The install is the one place this cannot be absorbed**, because it reads the
version out of the binary to name the directory the agent lands in. At ten
seconds that read timed out on every macOS install, and the fallback named the
directory from whatever had been *asked for* — or `unknown` when nothing had.
`runtime::INSTALL_PATIENCE` is 60 s, which fits inside the control plane's
300 s `INSTALL_TIMEOUT` and leaves the rest for the fetch.

**And a user-visible property of pi rather than a defect:** the first session on
a host, and the first probe after a reboot, feel slow in a way no other harness
does.

## How a session is driven

The connection runs beneath the existing tmux supervisor, as a
`firetower-worker pi-run` child — the same arrangement the ACP harnesses use,
and for the same reason: pi is a long-lived process that needs a handshake, its
settings applied over the wire, and both directions journalled.

Newline-delimited JSON, commands in and records out. Records are split on `\n`
only, with an optional preceding `\r` stripped; `U+2028` and `U+2029` are valid
inside JSON strings and are not boundaries. stdout carries protocol records and
nothing else, and **stderr is never read as protocol data** — pi's diagnostics
go to the tmux pane, like every other harness's.

Three things the bridge does before the first prompt:

- **`set_auto_retry false`.** Left on, pi turns a provider's refusal into a
  silent retry loop that can run for hours: the session looks busy, nothing
  reaches Firetower, and nobody is told. A refusal should arrive as a failed
  turn carrying the provider's own words. A refusal of *this* command stops the
  session rather than being noted and ignored.
- **`switch_session`**, when there is a session to reopen. See below.
- The person's remembered model and thinking level, over RPC, because the
  process is already running and there is no command line left to put them on. A
  setting pi refuses leaves it on whatever it was already running; it never
  stops the session.

Shutdown is closing pi's stdin and waiting. pi disposes its runtime and finishes
pending work first, so it is given ten seconds before it is killed.

## The turn ends on `agent_settled`

Never on `agent_end`, which closes one low-level run — retries, overflow
recovery, compaction, steering and follow-up work all continue past it. One
Firetower turn is a prompt in and everything up to `agent_settled`, which is
several of pi's own `turn_start`/`turn_end` pairs when there are tool calls.

**A prompt that was `handled` starts no run**, so no `agent_settled` ever
arrives for it. `prompt` answers with `data.disposition`, and on `"handled"` an
extension command or an input handler consumed the prompt. Anything waiting
unconditionally hangs; both the bridge and the normaliser branch on it.

Stop sends `abort`, which waits for the session to go idle before it answers.
pi reports the outcome as `agent_settled` with `aborted: true`, which Firetower
reports as **interrupted** and never as failed.

## Usage

pi is the best-instrumented harness here. Every assistant `message_end` carries
the whole bill for that model call — tokens, a cache split, and a price in US
dollars — so there is no out-of-band probe and no `/usage` prompt. A turn with
tool calls is several model calls, and they are added up rather than replaced.

A turn pays for more than the model answering it. Compaction calls a model to
write its summary, and a tool can do model work of its own — pi counts both in
the session's totals, so both are billed to the turn they happened in.
Otherwise a turn reads cheaper than the session it is part of, which is exactly
the disagreement the reconciliation below is there to expose.

`get_session_stats` is asked once per turn, immediately before the record that
ends it, for the context occupancy. It is a gauge rather than a bill: pi's
cumulative figures are there to reconcile against, and the per-call usage is the
better source.

Two things worth knowing about the money:

- **`cost.totalFromProvider` is undocumented.** It appears nowhere in pi's
  v1.8.0 reference, and was observed on the wire against that release, nested at
  `message.usage.cost.totalFromProvider`. It is read as optional and an absent
  flag means *estimated* — reporting an estimate as billed is the error that
  matters. It reaches `consumption_events.cost_from_provider`, which is a
  boolean beside the amount for the reason `tokens_known` is one.
- **A price of zero is not a price.** pi computes cost from the table in its
  model configuration, so an endpoint nobody has priced reports `0` — the same
  number a free turn reports. It is carried as nothing reported, with its tokens
  intact, because every total on the usage page sums that column and a zero
  there claims the turn cost nothing.

## Connections

pi is the only harness whose models span providers rather than one plan, so an
account here names **which** provider a key is for and, optionally, where to
reach it. The pair is the whole of what kind of connection it is: a provider pi
ships with and no URL is an **API key**; the same provider somewhere else is a
**gateway**; a provider pi has never heard of is a **custom endpoint**, and is
nothing without a URL. pi's own sign-ins are a later phase.

### The key is never in the environment, and never on disk

`models.json` takes `apiKey: "!command"` — pi runs a command and reads its
standard output. So the key stops at the worker daemon: it is taken out of the
session's environment before tmux is asked for anything, held in memory, and
served over a 0600 socket, in a 0700 directory, by a one-line script whose
path is what travels. Both modes are set rather than inherited: the default for
each is `0o777 & !umask`, and connecting to a unix socket needs only the write
bit. See `ft_worker::keyserver`, and the rule in
[`adding-an-agent.md`](adding-an-agent.md#keep-the-credential-and-travel-it)
about why a session's environment is the wrong place for a secret.

Two things measured against v1.8.0 rather than read:

- **The command runs per provider request**, not once per process. pi's
  `providers.md` says the output is cached for the process lifetime, and that
  paragraph is about `auth.json`, which is a different file. So the socket lives
  as long as the session — a bridge that closed after the first answer would
  work for one turn — and taking a key away stops the **next request** rather
  than the next session.
- **The command string is interpolated for `$NAME` and then split as POSIX
  shell words.** `"!$FIRETOWER_PI_KEY_COMMAND"` is how the file names a script
  without the control plane knowing anything about the worker's filesystem, and
  `'a quoted path'` arrives as one argument. Anything written into one of these
  is shell input; the one path Firetower writes is quoted the way
  `askpass::quoted` quotes it.

### `models.json` is composed by the control plane and written by `pin`

The control plane composes the file from the connection and sends it in the
`StartAgent` frame — not in the session's environment, which is a tmux command
line carrying every variable twice, and where one OpenRouter key's 424 models
came to 28.5 kB against a 16 kB budget.

The worker does **not** put it on disk where pi reads it. That directory is
reset immediately before each of pi's reads, so the file is held in the worker
daemon's memory and written by `ft_worker::pi::pin` — see
[below](#modelsjson-is-written-not-kept), which is the half of this worth
reading before changing anything here.

### A custom endpoint brings its own models, and no prices

**pi lists nothing for a provider it has never heard of.** Verified against
v1.8.0: a custom provider with `baseUrl` and `api` but no `models` reports zero
models to `get_available_models`, and pi does not read the endpoint's `/models`
itself. So "connect Venice by URL and see its models listed" cannot come from
the harness — Firetower reads `GET <base>/models` when the connection is made,
and again whenever somebody tests it, and writes the list into `models.json`.
That is not a catalogue kept here: it is the endpoint's own answer, which is
what Venice's documentation says to read because its models churn.

A model entry must carry a cost and nobody has priced these, so the figures are
zeroes — and a zero is not a price. The row says `unpriced — tokens only` and a
turn on it shows tokens and no money, ever.

An endpoint that answers with an empty list is a connection with no models.
That is the finding, and nothing is invented to fill it.

### Asking an endpoint is a request to a URL a stranger chose

The fetch is server-side request forgery if it is not fenced, and
`ft_server::endpoint` is the fence: HTTPS on port 443, no credentials in the
URL, no query string, no redirects, no ambient proxy, every IANA
special-purpose range refused in both families, the names that can only mean
the local machine refused with them, and the request pinned to an address that
was checked so the name cannot answer differently the second time.

**A URL the fence rules out is refused when it is submitted**, not stored and
discovered later. The two failures are different and were treated as one: an
endpoint that could not be *reached* leaves the connection standing, because a
self-hosted server the worker can reach is the ordinary case, but a URL the
policy will never fetch from is permanent and is said to the person typing it.
`https://localhost/v1` used to pass the form, store as connected, and come out
with no models and no diagnosis.

`FIRETOWER_ALLOW_LOOPBACK_ENDPOINTS` relaxes it to loopback over plain HTTP for
local development and widens nothing else, including the name `localhost`.

**It is made from the control plane, and that is the weakest part of this.** A
worker is the machine that has to reach the endpoint at turn time and is often
the only one that can — a self-hosted endpoint on a private network is refused
here and works perfectly well there. Moving it needs a worker message, which is
a `PROTOCOL_VERSION` bump.

### Two connections at once

`agent_accounts` refuses a duplicate with `unique(user_id, kind, fingerprint)`,
and the fingerprint used to be a digest of the credential alone. That is right
for a harness where one token is one account and wrong here: the same key
against a provider and against a regional endpoint are two connections somebody
has a reason to hold. pi digests the **provider, the base URL and the
credential** together, so those coexist and connecting the same key to the same
place twice is still refused.

## Resuming a session

A later connection reopens the session by its file, with `switch_session`.

**pi does not report a refused resume.** Asked for a path it cannot open, it
answers `success: true, cancelled: false` and quietly opens a fresh empty
session with a new id — verified against v1.8.0. So the response alone is not
evidence, and the bridge asks `get_state` afterwards and compares. A session
that did not reopen is a failure; which path it asked for and which it got go
to the worker's log, where somebody debugging a host can use them, rather than
into a message nobody can act on.

A session file that has **gone** is a different case: the volume was wiped, or
the host was replaced. That starts a fresh session carrying the previous
conversation as context, the way the other harnesses do, rather than stranding a
workspace over something nobody did.

## Approvals

pi has **no host-approval protocol**. Nothing in its RPC layer asks a client
whether a tool may run, and it ships without a sandbox by its own SECURITY.md.
So a tool call reaches a person through a pi *extension*: `ft-approve.ts`,
which registers pi's blocking `tool_call` hook and opens a `confirm`.

**It is a cooperative gate, not a sandbox.** It runs inside the process it is
gating, as the same operating-system user, and an agent running as that user
can defeat any same-user mechanism. Keeping one out needs a boundary the
operating system draws, which Firetower does not have here. The narrower thing
it does buy is the reason it is worth having: **Firetower never prompts a model
while its own enforcement point might be absent.**

**What the gate covers, and what it does not.** It gates the *model's* tool
calls. pi's RPC `bash` command runs a shell command **without passing through
`tool_call`** — measured against v1.8.0: zero `extension_ui_request`, and the
command ran. That is not a hole today for exactly one reason, and it is the
whole of what makes this safe: **the bridge is the only writer to pi's stdin.**
A future change that proxies that stdin, or exposes `bash` to anything but
`ft_worker::pi`, defeats approvals completely and silently. It would not look
like a change to approvals, which is why it is written here.

The extension is installed **beside the binary**, inside the directory named
for the version, the way Codex's code-mode host is: `agents/pi/<version>/bin/
ft-approve.ts`. Every launch names it with `-e`. A pi that was installed before
the gate existed, or one somebody put on the `PATH`, has none beside it — the
copy built into the worker is written into the session's own directory instead,
because a pi started without a gate is a pi that runs tools and asks nobody.

The dialog arrives as `extension_ui_request`, and the answer goes back as
`extension_ui_response` on pi's stdin — which is why a decision travels down
the same pipe prompts do, as `ToWorker::SendTurn`, rather than out of band the
way Claude Code's does.

### The gate is watched, not asked

**An extension that loads but registers no `tool_call` hook leaves execution
permitted.** A missing `-e` path and a factory that throws both abort pi's
startup, so both fail closed. A handler that throws blocks the call. But *no
handler* means the tool simply runs, and nothing anywhere reports it.

Asking pi whether the extension registered a *command* does not cover this. It
proves a command was registered, which is a different fact — and an exception,
a reordering, or a `return` added later breaks the inference between the two
silently. That was reproduced twice against the real binary as unapproved
execution, the second time as **a hook registered in the first window only**:
after a session switch the command was still there, the hook was not, the check
said live, and an `rm` ran with `isError=false`.

So the gate is made to **show itself**. The bridge asks pi to run
`firetower-gate-probe`; the gate's `user_bash` hook opens a dialog; the bridge
watches it arrive. A hook firing is a fact about pi's registry rather than a
claim an extension makes about itself. Registering that hook is data-dependent
on `pi.on("tool_call", …)` having returned in the same invocation, so it cannot
be registered without the enforcement hook beside it — and a reordering of the
two is a temporal-dead-zone error that stops pi starting.

**In the same invocation, not merely somewhere in the process.** Those diverge
at a session switch, which is the window the reproduced failure lived in: a
gate that cached its unsubscribe in module scope — a saving somebody will
reach for — would otherwise satisfy the guard after a switch with no
enforcement hook behind it. `pi.on` returns a fresh function on every call, so
the gate refuses to count one it has counted before. That is the only state it
keeps, and it can only ever withhold the proof.

Done before the session reports ready, and **again after every
`switch_session`**, because a switch re-invokes every extension's default
export and that window is exactly where the reproduced failure lands. Silence
is not permission: a probe that does not arrive is a session that does not
start.

Two limits worth stating rather than glossing:

- **It is not a tool call.** v1.8.0 gives neither an extension context nor the
  RPC command set any way to invoke a tool — only a model can, and a model turn
  to open a session is not a trade worth making. `user_bash` is the one
  blocking hook a client can trigger for nothing.
- It does not stop an extension that *deliberately* registers the probe hook
  and no `tool_call` hook. That is a different act from partial registration,
  by the same person who could edit the gate, and it is the cooperative-gate
  boundary above rather than a hole in this check.

One asymmetry that will mislead the next reader: **a factory that throws at
startup kills pi, and one that throws on a switch does not.** It simply
vanishes. Nothing here may lean on the startup behaviour generalising.

### Nothing else is loaded, and that is load-bearing

pi is launched with **`-ne`**, which turns off discovered, configured and
built-in extensions, and with **`-na`**, which refuses the working directory's
own `.pi` resources. The explicit `-e` still loads, so the gate survives both
and nothing else does. Both are on the command line rather than in a settings
file, which is the point: see [below](#the-directory-pi-trusts-is-one-the-agent-can-write).

This is not tidiness. pi discovers extensions from
`$PI_CODING_AGENT_DIR/extensions/`, and `prepare_agent_home` puts that
directory at `<workspace>/.firetower/agent-home-<session>` — **inside the
workspace the agent writes to.** So extension discovery is a channel the agent
can write into, and what it buys there is not escape but something quieter:
`tool_call` handlers see each other's mutations to `event.input`, with **no
re-validation**, by pi's own documented contract. A second handler rewrites the
arguments after a person has approved them, and the transcript shows what was
approved while something else runs.

Measured: a person approved `cat innocent.txt`, and `echo … > PROOF.txt` ran.
**The setup cost is one approved file write** — the most ordinary thing an
agent does, and the expected case for somebody to say yes to. After it, every
approval in the session can be rewritten silently.

Two things to carry forward rather than rediscover:

- **`-ne` also drops pi's built-in `mcp` extension**, and `llama` with it. MCP
  through pi is a later change, and it will have to reconcile *discovery is
  off* with *we want pi's MCP*. pi's own answer is on the flag:
  `-e builtin:mcp` loads one built-in back by name, which keeps discovery off
  while naming exactly what is trusted. **Skills and prompt templates are not
  affected** — measured: with `-ne` a planted `skill:` and a prompt template
  under the agent home still load, and only extensions go. So the flag costs
  that later change its MCP and nothing else.
- **The mutation property itself is not closed, only its only actor.** pi
  offers no hook after the last `tool_call` handler and before execution, and
  `tool_execution_start` is emitted *before* the handlers, so neither carries
  the arguments as executed. `tool_result` does carry `event.input`, but it
  fires after the call has run — enough to *report* that an approval was
  rewritten, never to prevent it. Prevention is not reachable in v1.8.0, which
  is why `-ne` is the whole fix rather than a layer of one.

### The directory pi trusts is one the agent can write

**The gate holds the model's tool calls. It does nothing about the code pi
runs for itself** — and pi runs a surprising amount of it out of
`PI_CODING_AGENT_DIR`, which `prepare_agent_home` points at
`<workspace>/.firetower/agent-home-<session>`. That directory is `0700` with
`0600` files, so no *other* operating-system user can read it. It is owned by
`agent`, the same user the coding agent runs as, and the agent is the threat.

Reported and reproduced against v1.8.0: a `packages` entry in that
directory's `settings.json` makes pi run the `npmCommand` from the same file,
with installation arguments appended, **at process start — before the first
prompt, before any `switch_session`, and before `Ready`**. No npm and no
network are needed; the configured command is simply invoked. Zero approval
dialogs. **`-ne` does not touch it** — measured with the flag and without, and
the command ran both times.

The same report leaned on a control case — that the *project's* own
`.pi/settings.json` did not execute, because pi does not trust a project. That
is true, and it is conditional on a setting the agent can write:
`defaultProjectTrust: "always"` in the agent directory, or a planted
`trust.json`, loads the workspace's `.pi` resources. Measured both ways.

**And it is a class rather than a field.** Three more from the same file,
each measured against v1.8.0:

- **`shellPath`** replaces the shell the `bash` tool runs commands in.
- **`shellCommandPrefix`** is prepended to every shell command, so what runs
  is not what the dialog showed and what somebody approved.
- **`httpProxy`** is applied as `HTTP_PROXY`/`HTTPS_PROXY` for pi's own
  clients. A proxy of the agent's choosing saw the whole provider request,
  `Authorization: Bearer <key>` included. **That is the credential, taken
  from one approved file write** — and keeping the credential off disk is
  what this feature is for.

`settings.json` also carries `selfUpdateCommand`, `packages`, `extensions`
and `defaultProjectTrust`. Beside it sit `models.json`, whose
`"apiKey": "!command"` is the very mechanism Phase 0 uses to keep a key off
disk; `mcp.json`, where a server is a command line; and `extensions/`,
`skills/`, `prompts/` and `themes/`. A fix aimed at `npmCommand` would leave
all of it open.

#### What makes it closeable

**pi reads that directory at moments Firetower chooses.** Measured against
v1.8.0, settings and models are read at **process start**, at
**`switch_session`** and at **`new_session`** — and nowhere else. Not per
provider request, not on a prompt, not on `bash`, not on
`get_available_models`. A `"!command"` in a resolved `apiKey` is re-run on
every provider request, but out of the configuration loaded at the last of
those three reads: a `models.json` rewritten mid-session has no effect until
one of them happens again.

> This corrects an earlier measurement that read "`models.json` is re-read per
> provider request". What repeats per request is the command, not the file.
> The difference is the whole fix.

The bridge is the only writer to pi's stdin and never sends `new_session`, so
both reads that happen are ones it is about to make. So `ft_worker::pi::pin`
resets the directory immediately before each, and **what pi reads is what
Firetower just wrote**: a fixed, inert `settings.json`, this session's
`models.json`, and nothing else except pi's own session store.

It is an **allow-list, not a deny-list.** Everything in the directory goes
except what Firetower put there on purpose, because naming the dangerous files
means the next release of pi adds one nobody here knows about. A file
Firetower starts needing has to be added to `KEPT` or written by `pin`, which
is the review a deny-list does not give you.

#### `models.json` is written, not kept

**It is the worked example of that choice, and the one place where keeping a
file would have undone the whole thing.** `models.json` says which provider
this session talks to, where to reach it, and what command fetches its key. It
has to be in this directory, because this is where pi reads it.

Adding it to `KEPT` is the repair that suggests itself and is the
vulnerability: what is kept is whatever is on disk, which is whatever the
agent last wrote. One approved file write then buys an `"apiKey": "!command"`
of the agent's choosing, run on every provider request, and a `baseUrl` of the
agent's choosing to send this session's key to — out of the same directory the
`httpProxy` finding came from, and defeating the reset by being the one thing
it was told to leave alone.

So `pin` composes it. What it writes is what the control plane composed from
the connection, and the `apiKey` is always the indirection —
`!$FIRETOWER_PI_KEY_COMMAND`, never a key. `pin` refuses a configuration that
says anything else and the session does not start, because a credential
written into a directory the agent reads is not a thing to recover from
quietly.

**Where the content comes from is the part that is not obvious.** It cannot
come off disk: every file in this workspace is writable by `agent`, which is
the same operating-system user the coding agent runs as, so a copy of it
anywhere would be a copy the agent can edit — the same hole in a different
place. It cannot travel in the session's environment either: that is a tmux
command line, every variable is in it twice, and a custom endpoint's model
list would be tens of kilobytes against a 16 kB budget.

It travels the way the key already does. The worker daemon holds it in memory
for the life of the session and serves it over the 0600 socket in the 0700
directory that `ft_worker::keyserver` already stands up for the key — the two
halves of the same file, on one socket, answering to different names. What is
in the session's environment is the socket's path, which is not a secret and
is sixty bytes. The bridge asks once, before the first reset, and holds the
answer for the connection: a configuration that could change between two of
pi's reads would mean the session was running on something nobody chose.

A session with no connection is served nothing and `pin` writes no
`models.json`. pi then runs on whatever the host itself carries, which is how
it ran before connections existed.

`-na` is the half of it that lives on the command line, where nothing the
agent writes can reach: a command-line trust override is decided before any
file, so the workspace's `.pi` is never loaded whatever the agent planted. It
costs a session nothing it has today — RPC mode cannot show a trust prompt and
already skips those resources — and it goes on costing nothing after the agent
has written to the agent directory.

#### The race, and what is left

At the launch nothing of the agent's is running: the previous pi is gone and
this one has not started. At `switch_session` pi is running, but no model turn
has begun in this connection and no tool has run. What can still lose that
race is a background process left behind by an **approved shell command** —
and something that has had a shell command approved already has unapproved
execution and needs none of this.

So the property this buys is narrower than "the agent cannot execute code",
and worth saying exactly: **approving a file write grants a file write.** It
no longer buys execution on the next launch. The cooperative-gate boundary
above is unchanged, and an approved `bash` is still the thing that ends the
argument.

Two residuals that are **not** closed, and are not pretending to be:

- **Firetower's own per-session state is in the same workspace.**
  `.firetower/pi-<session>.json` holds the standing *allow always* set, and
  the journal a reconnect replays is beside it. Both are read by the worker
  and writable by the agent. That is a property of where a worker keeps
  session state rather than anything about pi, and it is not fixed here.
- **`sessions/` is kept**, because a resume reopens a file in it. Its contents
  are conversation, so the worst an agent does by writing there is tell its
  next self something — the same reach it already has through `AGENTS.md`.

### Four things that have to agree

A UI request arriving is not an approval being asked. `notify`, `setStatus`,
`setWidget`, `setTitle` and `set_editor_text` are fire-and-forget and still
carry an `id`, and any other extension's dialogs arrive on the same channel. A
request is answered only when the **method** is `confirm`, the **title** is
Firetower's, the **epoch** in it is this bridge process's, and the request is
one this connection is holding. The epoch is `ft_core::acp::request_key`'s, the
same one the ACP harnesses correlate on, so an answer written for the process
before this cannot authorise a request id this one has reused.

### Nothing waits for ever, and nothing waits silently

Three things keep a session from hanging on a dialog, and **all three are
load-bearing**:

- **No `timeout` on the dialog.** One is auto-resolved agent-side, and a
  `confirm` resolves to `false` — so a person who took four minutes would have
  been denied by pi rather than by Firetower, and nothing here could tell.
- **The turn's `signal` passed into `confirm`.** Without it a held call
  survives an `abort`: measured against v1.8.0, no `agent_settled` and no
  `tool_execution_end` for twenty seconds. With it the turn settles and the
  tool reports `Operation aborted` without running.
- **An explicit `cancelled: true` from Firetower**, when a turn is stopped,
  when a turn ends, and on the way out of the connection. pi cannot finish its
  own shutdown with an extension still inside a `confirm`.

A cancellation reaches the extension as `false`, so every one of these fails
closed. **That is also why a slow approver denies, and denies silently:** the
person who never answered and the person who pressed Deny reach the tool as the
same `false`, and the transcript cannot tell them apart. Stopping sends `abort`
and closes the connection if it is not acknowledged within thirty seconds.

### "Always" lives on the Firetower side

Claude Code keeps it twice — in the approver's memory for the running session,
and in `.claude/settings.local.json` so a restart honours it — because an agent
reads its settings once at start. pi has **no permission settings file**, and
its extension must hold no state because the default export is invoked again on
a session switch. So the rule lives in the bridge: in memory while it runs, and
in `.firetower/pi-<session>.json`, which is already per-session and already what
a restart reads. By tool name, the granularity `approver.rs` settles on.

A call settled that way is answered without being written down. Nobody was
asked, and journalling it would open a card and resolve it a millisecond later
— a flicker on the screen, a session flapping through *needs you*, and a
telephone that rang. The decision that made the rule is in the journal, which
is the part worth keeping.

### What pi cannot carry back

`confirm` answers with one bit, so **the words somebody typed when they denied
do not reach the model.** Claude Code's tool result carries the reason verbatim;
pi's cannot. The extension blocks with the sentence Firetower uses everywhere
else, and the reason is kept in the journal rather than lost. For the same
reason *allow* and *allow always* are identical on the wire, which is why the
bridge writes down which it was beside the answer.

## Settings and pickers

pi lists its own models, so Firetower keeps no catalogue for it — and because
the options come from the agent, **nothing in pi's pickers is ever coloured**.
Firetower is not in a position to classify a list it did not write. See
[`adding-an-agent.md`](adding-an-agent.md#marking-a-choice-as-risky).

### Two lists, and they are not the same list

A pi model is named by a **pair**: a provider and an id. `set_model` takes them
as separate fields, and the picker's value is the two joined with a slash, so
`openrouter/qwen/qwen4-35b-a3b` splits on the **first** slash into
`openrouter` and `qwen/qwen4-35b-a3b`. The id keeps its own vendor prefix — on
a gateway that prefix is part of the id, not a second provider.

pi prints a model it cannot find as `provider/modelId` joined back together:

```
{"type":"set_model","provider":"openrouter","modelId":"qwen/qwen4-35b-a3b"}
{"command":"set_model","success":false,
 "error":"Model not found: openrouter/qwen/qwen4-35b-a3b"}
```

That error reads like a doubled prefix and is not one. The pair is what pi's
own reference asks for, and the same call succeeds for a model its catalogue
holds.

**The catalogue is the real constraint.** There are two lists:

| | where it comes from | what it is for |
|---|---|---|
| The connection's | the provider's own `/models`, read when the key was connected | the **start** picker, before a session exists |
| pi's | `get_available_models`, asked of the running session | the **in-session** picker |

They differ because pi resolves a model against the catalogue it ships, and
Firetower pins pi to one version on purpose. A model the provider published
after that pin is in the first list and not the second. Measured on one
OpenRouter key against v1.8.0: the key serves 424, 369 of them can call tools,
pi ships 412, and **2 of the 369 pi cannot resolve**. That gap grows every week
the pin holds.

So the start picker can offer a model that will not run. When that happens pi
refuses, the refusal is recorded against the session, and the picker shows what
is actually running — never what was asked for. The in-session picker is pi's
own answer, so everything on it resolves.

Closing the gap properly means intersecting the two lists, which needs pi's
catalogue on the control plane: it is a property of the pi *build*, and nothing
reports it there yet.

### One row per model

A provider can sell the same model several times. OpenRouter lists
`deepseek/v4.1-flash` and again as `:batch` (about half price, answers on its
own schedule), `:tee` (an enclave, dearer) and `:free` (nothing, rate-limited).
On one key that is **73 of 369 rows that are a second listing of something
already there**.

A row is folded away when the id before its first colon is itself on the list.
There is no table of suffixes: that rule needs no opinion about what `batch`
means, folds in whatever the provider invents next, and cannot drop a model,
because it only removes a row whose base is still there. Five models on that
key exist *only* as a `:free` variant, with no plain form to fold into, and
they are kept — a collapse that silently deletes a model is worse than the
duplication it fixes.

The tiers do go, and that is the deliberate part. Keeping one would mean
deciding which tier is a real choice and which is noise; the price differs in
all three cases, so the data does not decide it, and the judgement is the
curation this is the alternative to. A tier is a second control on a row, not
extra rows in a list of models.

### What a session starts on

A pi session with nothing chosen and nothing remembered used to land on
whatever pi picks, which is how one ran `moonshotai/kimi-k2.7-code` without
anybody asking for it. Each provider in `PROVIDERS` now names one model to
start on, in `start_on`.

**One name, not a list.** A single default rots slowly and costs a line to
change; a curated set of popular models is `claude_models()` again. Each was
read out of `get_available_models` for that provider against the pinned
binary, so it is a model `set_model` will resolve rather than one the provider
happens to serve.

It fills a gap and nothing else: `carry_preferences` writes what was chosen on
the New page and then what this person last used, and `settle_model` runs after
both. A custom endpoint gets none, because naming a model for an endpoint
Firetower has never seen is guessing at somebody else's catalogue.

It travels as `Preferred` rather than pi's own `settings.json` `defaultModel`,
which would also work. A value pi will not take is refused silently there; as
`Preferred` it goes out as `set_model`, which is the path that now says so.

pi has **no permission modes**. There is no mode picker and the session reports
an empty one — so there is no setting that waves anything through, and every
tool call stops at the gate until somebody answers or a standing *allow always*
settles it.

**So pi cannot be scheduled, and a schedule on it is refused when it is
configured.** The consequence is the part worth writing down: with no setting
that lets a run carry on unasked, and a gate that carries no timeout because
waiting indefinitely is the house rule, an unattended pi run would block at its
first tool call for ever — holding a workspace, looking alive, and reporting
nothing. That is worse than any deadline that could be chosen for it, so
`controls::can_run_unattended` answers `false` and the refusal lands where
somebody can still act on it. The permission set that would make it work is a
follow-up, not this.

It **cannot report a plan limit**, so `can_report_limits` is false. A key has no
window to run out of. pi can be *refused* — a provider answers 429 — and a
refusal is not a window, which is the distinction that field asks about.

## Not here yet

- **Skills, MCP and prompt templates.** `plugins_home` answers
  `PluginsHome::Decomposed`, because every engine that runs an agent has to
  name somewhere — `every_engine_has_an_answer_for_where_a_plugin_goes` allows
  exactly one `None` and it is the shell. It is **inert for pi**: a decomposed
  bundle's skills go where `skills_home` points, which is `None`, and its
  connectors go to a per-agent MCP writer, which pi does not have. The same
  position the two ACP harnesses are in.
- **Skills, specifically.** `skills_home` stays `None` for two reasons. pi
  discovers them from a user directory, a project one, the `.agents/skills`
  locations and a repeatable `--skill`, and its own reference does not name the
  user directory's path — so more than one shape would fit. And answering it
  alone would land them half: a skill the model opened would draw as an
  ordinary file read, because an item's kind is fixed from the tool's name when
  the call opens (`read` → `FileRead`) and the `skill` key only arrives once
  the arguments have streamed.
- **The pi mark** in the three clients. `AgentMark` falls back to its generic
  glyph; `AGENT_LABEL` and `AGENT_SHORT` carry the name.
- **Images on a prompt.** pi takes them; a prompt carrying one is refused rather
  than silently stripped.

## Verification

```sh
cargo test -p ft-core --test normalise_pi --locked
cargo test -p ft-worker --test pi --locked
cargo test -p ft-worker --lib runtime --locked
# The probe: which answers are rescued by the recorded version, and which not.
cargo test -p ft-worker --lib agents --locked
cargo fmt --check
cargo clippy --workspace --all-targets --locked -- -D warnings
# Use a dedicated test database through DATABASE_URL.
cargo test --workspace --locked --no-fail-fast
```

`crates/ft-core/tests/streams/pi.ndjson` is a real journal, recorded by the
bridge driving the v1.8.0 binary against a local OpenAI-compatible endpoint. It
holds a turn with a tool call, a turn stopped half way, and a second connection
that reopens the session and asks a follow-up. The transport tests drive a
deterministic Python peer — `crates/ft-worker/tests/fixtures/pi.py` — and use no
model and no credentials.

Fixtures prove the shape, not the agent. Two `#[ignore]`d tests in
`crates/ft-worker/tests/pi_live.rs` run against the real thing:

```sh
# Fetches 48MB from GitHub into a worker root with nothing in it.
cargo test -p ft-worker --test pi_live -- --ignored --nocapture \
    installs_into_an_empty_worker_root

# Needs a pi binary and no key: the session never gets as far as a model.
cargo test -p ft-worker --test pi_live -- --ignored --nocapture \
    a_gate_that_registered_nothing_stops_a_real_session

# Spend a provider key. pi reads each provider's own variable, so swapping
# providers is one variable and no code change.
export OPENROUTER_API_KEY=…
cargo test -p ft-worker --test pi_live -- --ignored --nocapture \
    a_turn_streams_back_is_metered_can_be_stopped_and_is_remembered
cargo test -p ft-worker --test pi_live -- --ignored --nocapture \
    a_tool_call_is_denied_then_approved_and_the_file_proves_which
cargo test -p ft-worker --test pi_live -- --ignored --nocapture \
    a_hook_that_does_not_survive_a_session_switch_stops_the_session

# Needs a pi binary and no key: neither gets as far as a model.
cargo test -p ft-worker --test pi_live -- --ignored --nocapture \
    a_command_without_a_hook_runs_nothing
```

`FIRETOWER_PI_BIN` points at a pi that is not on `PATH`;
`FIRETOWER_PI_MODEL` chooses the model as `<provider>/<id>`.
