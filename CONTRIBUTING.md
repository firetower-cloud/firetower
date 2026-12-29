# Contributing

For installing Firetower, start with the [README](README.md). This guide
covers building it from source and contributing changes.

## Before you start

> [!WARNING]
> **Talk to us before you write anything beyond a small fix.**
> [Join the Discord](https://discord.gg/Y2HYVEhSc) or open an issue first.
>
> We accept contributions, but the project is still moving quickly and we don't
> want you to spend a weekend on something that is about to change underneath
> you, or that we won't merge. Adding a feature also isn't always the right
> answer — often the better fix is a smaller one, or none at all — and that is
> a much easier conversation to have before the code exists than after.

## Request for contribution

These are the areas where help is worth the most right now.

- **The website and the documentation.** Improving the site for SEO, adding translations, working on the brand identity (only if you're f*cking talented for this), and making sure the docs cover their blind spots.
- **Support for more AI providers.** Hermes, OpenCode, and more. Ideally one you use every day, so you can test it thoughtfully against a real workload instead of a hello world.
- **Support for more git providers.** GitHub, GitHub Enterprise Server, GitLab (including self-managed), Gitea and Forgejo are supported. Help us improve these integrations or add another provider.
- **Support for more task trackers.** GitHub and Linear are the two we read work from. More of them, or anything else that makes the development workflow around a session better.
- **Memory management.** Workers run on Macs and on Linux servers. Per-workspace memory management, reporting usage, and the like are going to matter as the project grows. Only take one of these on if you know what you're doing.

Each of these is bigger than a single pull request, so we want to organise them into working groups in the community — one per area, so that the people working on the same thing are talking to each other rather than building it twice. Tell us which one interests you when you join.

For everything else, come and talk to us in the [community](https://discord.gg/Y2HYVEhSc).

## Requirements

| | Why |
|---|---|
| **Rust** 1.90+ | Builds everything. `rustup` handles the rest — the toolchain is pinned. |
| **git** | Mirrors and worktrees. Already on most machines. |
| **tmux** | Holds the agent's terminal. This is the piece that keeps a session alive after you disconnect, so it isn't optional. |
| **Docker** | Postgres for the control plane. |
| **Node 22+ and pnpm** | Builds the interface, and the phone app. |
| **[just](https://github.com/casey/just)** | Task runner. Every command below assumes it. |
| **cargo-watch** | Rebuilds the control plane on save. Only needed for `just dev`. |

```sh
# macOS
brew install rust tmux node pnpm just
cargo install cargo-watch

# Debian / Ubuntu — pnpm and just aren't in apt
sudo apt install tmux
curl -fsSL https://sh.rustup.rs | sh
curl -fsSL https://get.pnpm.io/install.sh | sh -
cargo install just cargo-watch
```

Docker too, however you normally install it. `just doctor` will say if it isn't there.

## Getting started

```sh
git clone https://github.com/westlabs/firetower
cd firetower
just doctor     # checks you have the tools
just setup      # installs dependencies, once
just dev        # Postgres, control plane on :4400, interface on :5273
```

Open `http://localhost:5273` and give it `localhost:4400` when it asks where
your Firetower is. `just dev` starts Postgres with the rest — you don't start
the database by hand.

The first start makes an administrator and prints its password once. Sign in
with it and Firetower asks you to replace it. Authentication is on in
development too — there is one way in rather than a second, untested one that
only exists in production, and in development it matters *more*: the API sets
`access-control-allow-origin: *` so the interface on :5273 can reach it, which
means any page you visit could otherwise read your vault from your own browser.

Locked out? `cargo run -p ft-cli -- passwd admin`.

**Nothing can run until you add a machine.** Firetower runs no agents in its
own process — not in the image, and not under `just dev` either — so a fresh
database has an empty fleet, and Compute → **Add a machine** is the first
thing to do. On a laptop that machine can be the laptop, reached over ssh like
any other: turn Remote Login on (macOS: System Settings → General → Sharing),
put the key the Add dialog shows into your own `~/.ssh/authorized_keys`, and
add `you@localhost`. Run `just build-worker` first and "Install the worker"
sends the build from this checkout rather than fetching a release.

Workers keep what happened on the machine they run on (for a machine that is
your own laptop, that is `~/.firetower`). The control plane's cache is
Postgres. Drop the database and it rebuilds from the workers on reconnect, so
`just reset` is the cheap way back to a clean slate: it drops the database and
brings it back empty, and touches nothing else.

**Worker state is a separate command, and it is not a cache.** Once this
laptop is a machine in your own fleet, `~/.firetower/worker` holds the clone
of every repository and the live worktree of every session running here —
uncommitted work included, and not only the sessions you started. One laptop
measured 80GB across 60 worktrees. `just worker-wipe` is the recipe that
removes it, and it refuses while any worktree is still there rather than
asking; see #339 for why it has no override. Ending a session takes its
worktree with it, which is the ordinary way that directory gets smaller.

## Day to day

The interface has its own dev server, so development runs two processes:

```sh
just dev        # control plane on :4400, interface on :5273
just test
just gen        # regenerate the API contract and the typed client
just gen-check  # ...and fail if what is committed is not what they produce
just build-worker   # a worker tarball for this machine's shape, for a real host
```

The contract and the two clients generated from it are committed, which is
what lets a fresh clone typecheck without a Rust toolchain, and what puts the
blast radius of a renamed field into the diff a reviewer reads. The `contract`
workflow regenerates all of it on every pull request that could move it and
fails if the result differs — so forgetting `just gen` is caught rather than
merged. Running `just gen-check` before you push turns that into a local
failure instead of a red job.

**The API is additive-only.** No removing a path, no removing a field or query
parameter a client may read, no narrowing a type — including dropping an enum
variant the server used to accept — and no making an optional request field or
parameter required. The same `contract` workflow compares the contract your
branch produces against the one at its merge base and fails on any of those,
in request bodies, response bodies and parameters alike.

Two silences are deliberate rather than gaps, and both are argued at
`.github/scripts/additive-only.mjs`: a **response** may come to produce *fewer*
kinds of thing (a reader that coped with `string | null` copes with `string`),
and a response enum may gain a variant — which is safe only because clients are
required to tolerate values they do not know, and nothing checks that they do
(#461). A third silence is a known hole rather than either: a `$ref` parameter
is not compared at all (#462), which nothing in this contract can reach yet. This is not a style preference: channels let a desktop
copy and its control plane drift arbitrarily far apart in either direction, and
a copy is never downgraded, so nothing a client may already be reading can be
taken away. Add beside the old thing and leave it in place. See
[docs/channels.md](docs/channels.md).

While developing, the interface and the control plane are two processes on two
ports, so the interface cannot do what a page the control plane served does and
take its own origin as the API's address — :5273 is a bundler, not a
Firetower. A development tab asks *Where is your Firetower?* instead, the way
the desktop app does, and the answer is `localhost:4400`. `ownFiretowerFrom`
in `desktop/src/probe.ts` is where that is decided.

Don't edit Rust while a local session is cloning: `cargo watch` restarts the
control plane, which kills the local worker as its child and abandons the
fetch. If you change the shape of a protocol frame, bump `PROTOCOL_VERSION` in
`ft-proto` and reinstall the worker on any machine you are testing against —
an old worker fails the handshake with the stream closing.

The interface is pinned to pnpm, by `packageManager` in `desktop/package.json`.
Running `npm install` there would produce a second lockfile, so the pin refuses
it.

`.env.example` is for contributors. Nobody running Firetower needs one.

## Commit messages

**Every commit on `main` is read by [release-please].** It decides the next
version from them and writes `CHANGELOG.md` out of their subjects, so a commit
message is not only for the reviewer — it is the release note.

Write [Conventional Commits], `type(scope): subject`:

| type | what it does |
|---|---|
| `feat` | a minor bump, and a **Features** line |
| `fix` | a patch bump, and a **Bug Fixes** line |
| `perf` | a patch bump |
| `docs` `test` `refactor` `chore` `ci` `style` `build` | no bump, no line |
| `feat!`, or a `BREAKING CHANGE:` footer | pre-1.0, so a minor bump |

The scope is the area — `server`, `worker`, `desktop`, `mobile`, `design`,
`access`, `artifacts`, `skills`, `api` — and is left off for a change that
spans them.

**Pull requests are merged with a merge commit, so every commit you write lands
on `main` and every one of them is read. The pull request's title is not.**
Nothing turns a title into a commit message; a branch of twenty well-written
commits gives twenty changelog lines, and a branch of twenty prose subjects
gives none and ships no release at all. That has happened — #265, #267 and #268
merged with no conventional commit between them, and an authorization fix, an
API, a migration and a screen were invisible to the release until they were
restated by hand. `.github/workflows/commits.yml` is what now catches it, on
the pull request, before the merge.

Three more things worth knowing about the release:

* **An empty commit is not a way to fix a missed one.** release-please reads a
  commit's *files* to decide which package it belongs to, and the root package
  carries `exclude-paths: ["desktop/src-tauri", "mobile"]`. A commit with no
  files is excluded from every package and silently ignored. A recovery commit
  has to touch something.
* **Two packages, split by path, not by scope.** `.` and `mobile` version and
  tag separately, and a commit is attributed by the files it touches. A
  `fix(mobile):` that edits nothing under `mobile/` does not reach the phone's
  release.
* **`desktop/` is two things, and the exclusion above is what tells them
  apart.** `desktop/src` is the web application the control plane compiles into
  its binary, so a change to it belongs to the root package and bumps the
  server's version. `desktop/src-tauri` is the native shell, which the server
  does not ship and nothing in CI builds; it is excluded, so a change to it
  cuts no release at all. Deleting either half of that is a silent fault in one
  direction or the other, so both are asserted in
  `.github/scripts/release-please-shape.test.mjs`. The desktop had a package of
  its own until its installers were taken out of CI.
* **`Release-As: 1.2.3`** in a commit footer forces a version when you need
  one.

[release-please]: https://github.com/googleapis/release-please
[Conventional Commits]: https://www.conventionalcommits.org

## The tests and your database

Each test that touches Postgres works in a schema of its own, named
`test_<ulid>`, so the suite runs in parallel against one server without tests
seeing each other's rows. A run leaves one schema per test — around 130.

They are swept by the next run that starts, an hour or more later. That is
deliberately on the way *in* rather than on the way out: Rust has no teardown
hook, `Drop` cannot help because `Db` is cloned into half the crate and
dropping a schema is an async query, and anything that runs at the end is
skipped by exactly the test that panicked. Tidying up before starting survives
all of that.

If you want the space back now — or a tool pointed at that database is drowning
in them:

```sh
just db-clean     # drop them
just db-vacuum    # give the disk back
```

Left alone for three days of heavy use, this reached 1,117 schemas and 514 MB.

## The interface is one bundle inside the binary

`vite build` writes `desktop/dist`, and the control plane compiles it into the
binary — that is what makes a deployment one image and one origin. Four things
follow:

* The directory is not committed, and nor is a placeholder in it: a build
  empties it before writing, so anything committed there is deleted the first
  time somebody builds. `crates/ft-server/build.rs` creates it on the way into
  every build instead, so a clone that has never run `pnpm build` still
  compiles.
* `just build` builds it before the binary, and a binary built without it
  answers every path outside the API with a sentence saying what to run. That
  is deliberate; see `crates/ft-server/src/web.rs`.
* The application is a hash router, so its routes live after a `#` and never
  reach the server — which is why there is no single-page fallback, and why
  adding one would swallow the API, previews and artifacts. A path that is
  neither a file in the bundle nor the API is a 404. The three addresses the
  old administration site answered are the exception, kept so a bookmark still
  lands somewhere: `/login` and `/setup` redirect to `/`, and `/account` to
  `/#/account`.
* The bundle is served with a content policy, a frame refusal and `nosniff`,
  set in `web.rs` and nowhere else — the reverse proxy in `deploy/Caddyfile`
  sets none. The policy is derived from the one the desktop shell ships and is
  **a production-only failure class**: a directive that is too narrow is a
  feature that quietly does not work, for everybody except the person who
  wrote it. Tighten it only against a browser, never against the string.

## Images, and the worker

```sh
docker build -t firetower .                                # the control plane, interface and all
docker build -f Dockerfile.updater -t firetower-updater .  # the updater beside it
just build-worker                                          # the worker binary, packed as a release would
```

Neither image has a `just` recipe — `.github/workflows/images.yml` is what
builds and publishes them, and the two lines above are that by hand.

The two images and the worker binaries are published together on release: the
control plane compares its version against each worker's on every handshake,
and its API version against the updater's on every call, so shipping one
without the others tells everyone their fleet has drifted.

The worker is not an image. It is one binary per platform, installed into
`~/.firetower/worker/bin` on a machine by `install/worker.sh` — the same
script whether a person runs it with `curl | sh` or the control plane runs it
over ssh. To try a checkout on a real machine without a release, `just
build-worker` packs a tarball into `target/artifacts`, and `just dev` starts
the control plane with `FIRETOWER_WORKER_ARTIFACTS` pointing there, so
"Install the worker" sends that build to a machine of the same shape.

## Adding a variable the deployment requires

`deploy/.env.example` is the operator's file, and the CLI is what writes their
`.env` from it — at `firetower install`, and again when `firetower upgrade`
re-derives the deployment. So an uncommented line added there is not a
documentation change: nothing puts it on an existing machine, and nothing puts
it on a new one either unless the CLI knows to generate it.

Adding one means all three, together:

1. the line in `deploy/.env.example`, and its use in `deploy/firetower.yml`;
2. a CLI that writes it, released;
3. `deploy/cli.json` bumped to that CLI, with the `reason` saying what an
   older one gets wrong.

The `minimumCli` bump is the part that is easy to forget and the only part
anyone finds out about. Without it the release is installable by a CLI that
cannot produce a working deployment, and the failure surfaces later, somewhere
unrelated — `FIRETOWER_UPDATER_TOKEN` shipped this way and turned up months
afterwards as an Updates screen that would not upgrade anything.

`env_missing` on the Updates screen does not cover this. It compares the new
release's `.env.example` against the previous one, so it names a key added
*since* the machine was installed and never one that was already there and
never written.

## Docker inside a session

A session can run `docker compose up` when the machine has Docker. It is the
machine's daemon: a stack a session brings up is published on the machine's
`127.0.0.1`, which is where `tunnel.rs` connects, and therefore what makes a
preview reach a compose service.

Two things follow, and neither is hidden from the agent — both are written into
the `AGENTS.md` a session starts with:

* **The daemon is shared by every session on that machine.** Published ports
  are shared — two sessions both mapping `3000:3000` collide — and `docker ps`
  in one session lists another's containers.
* **Teardown is by label.** Each session gets its own Compose project name and
  everything carrying it is removed when the session ends. A bare `docker run`
  is only cleared up if it carries
  `--label com.firetower.session=$FIRETOWER_SESSION`.

The boundary is the machine. Anything a session runs has the account's access
to it, so give a worker a VM of its own when that is what you want.

To check any of this, run it from inside a session:

```sh
just session-check       # tools, daemon, a compose stack, a build, teardown
```

The one check it cannot do for you is the preview, because a session cannot
derive its own preview hostname — the control plane signs it. Copy the URL for
port 8080 from the session and pass it in:

```sh
PREVIEW_URL=https://<session>-8080-<sig>.<domain> just session-check
```

If loopback answers and the preview does not, the daemon is publishing into the
wrong network namespace, and the design is wrong rather than the deployment.
