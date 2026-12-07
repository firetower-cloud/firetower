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

### `models.json` is written on the worker

The control plane states the connection in the session's environment, the same
channel `FIRETOWER_AGENT_SETTINGS` uses. The worker turns it into
`models.json`, because two of the three things in that file are only knowable
there: the key command's path, and what a custom endpoint serves.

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
an empty one.

It **cannot report a plan limit**, so `can_report_limits` is false. A key has no
window to run out of. pi can be *refused* — a provider answers 429 — and a
refusal is not a window, which is the distinction that field asks about.

## Not here yet

- **Approvals.** pi does not ask before a tool call by default. Routing one to a
  person goes through an extension's blocking `tool_call` hook and the
  `extension_ui_request` / `extension_ui_response` subprotocol.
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

# Spends a provider key. pi reads each provider's own variable, so swapping
# providers is one variable and no code change.
export OPENROUTER_API_KEY=…
cargo test -p ft-worker --test pi_live -- --ignored --nocapture \
    a_turn_streams_back_is_metered_can_be_stopped_and_is_remembered
```

`FIRETOWER_PI_BIN` points at a pi that is not on `PATH`;
`FIRETOWER_PI_MODEL` chooses the model as `<provider>/<id>`.
