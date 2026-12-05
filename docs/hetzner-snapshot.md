# The golden snapshot

Firetower Cloud sells rented machines. Provisioning one is: create a Hetzner
server from a snapshot with the customer's two ssh public keys already on it,
return the address, and then the tenant's **own** control plane does what it
already does for a machine somebody attached by hand — ssh in, run
`worker.sh`, register a `Compute::Server`. `backend` never connects to a
machine.

The snapshot is what makes that second step take two seconds instead of
forty-four. A cold install is ~44s and only ~2s of it is the worker; the rest
is fetching agent binaries. Baking those is the whole point.

**The deliverable is the script, not the image.** The agent binaries go stale —
Claude Code is told not to update itself, so a baked copy stays where it was —
and packages drift. An image nobody can reproduce is a liability, so the image
is rebuilt rather than kept.

```sh
export HCLOUD_TOKEN=...                      # read-write, from Secret Manager
deploy/hetzner/build-snapshot.sh --retire-old
deploy/hetzner/verify-snapshot.sh <image-id>
```

## The three scripts

`deploy/hetzner/build-snapshot.sh` talks to Hetzner's API and nothing else:
it creates one server, pipes the other two scripts into it over ssh,
snapshots the stopped disk and deletes the server. It deletes the server on
every exit path, including a failure and a Ctrl-C, because a forgotten build
server bills until somebody notices. `--clean` deletes what a previous run
left behind, which is also the first thing every run does — that is what makes
it safe to re-run rather than tidy up by hand.

`deploy/hetzner/bake.sh` is the half with no credentials in it. It runs as
root on the build server and knows about apt, Docker's repository and the
agents' own download services. It never sees the Hetzner token.

`deploy/hetzner/seal.sh` is the last thing that can reach the machine over
ssh, because it removes the key it arrived on. Then it powers off.

`deploy/hetzner/verify-snapshot.sh` checks a finished image before anything is
sold from it. Run it every time.

## What is on the image

The machine contract in [host-execution.md](host-execution.md) is `git`,
`tmux`, a POSIX shell, `curl`, `tar` and an sshd — *"nothing else, not Node,
not Docker."* That is the contract for a machine somebody owns. A machine we
provision needs more, because the agent on it works unattended.

* **The six contract tools**, so `worker.sh --skip-packages` has nothing to do.
* **Docker**, from Docker's own repository rather than Ubuntu's `docker.io`.
  Sessions can run Docker if the machine has it, and a session that wants a
  dev database wants it. The `firetower` account is in the `docker` group, so
  it needs no sudo for ordinary container work.
* **The agents**, pre-fetched into `~/.firetower/worker/agents` —
  `claude-code` and `codex`. Fetched by the worker's own `agents add` rather
  than by this script reimplementing publisher URLs that would then rot in two
  places.
* **Swap sized to RAM**, made on first boot. Not baked: the image is built on
  the smallest shape and restored onto the largest, so a swapfile written at
  bake time would be the build machine's 4 GB wherever it landed.
  `vm.swappiness` is 10 — this is insurance against a build spike becoming an
  OOM, not somewhere to run from.

  **It costs RAM-sized disk**, and disk is the binding constraint on these
  machines: measured on an 8 GB restore, the image goes from 2.6 GB used to
  9.8 GB, nearly all of it the 7.6 GiB swapfile. On the shapes we sell that is
  5% of a 640 GB disk and 5% of a 160 GB one, so it is affordable — but if
  disk ever gets tight, capping swap at 8 GiB would absorb the same spike for
  a quarter of the space on the largest shape. One line in
  `/usr/local/sbin/firetower-swap`.

**The `firetower-worker` binary is deliberately not on the image.** It is
version-coupled to the control plane, so baking one pins a version that
refuses to start against the next upgrade. `worker.sh --version` puts the
right one there in about two seconds, which is the part that was already fast.
`bake.sh` installs a worker only to call `agents add` with it, then deletes
the binary and keeps the agents.

### Passwordless sudo, and why it is not a contradiction

The agent account has `ALL=(ALL) NOPASSWD:ALL`, in one file —
`/etc/sudoers.d/90-firetower`, mode 0440, checked with `visudo -cf` before it
counts, because an unparseable drop-in locks sudo for everyone.

host-execution.md says Firetower never runs sudo on a machine, and it still
does not. The exception is for the **agent**, which has to install a library,
kill something that ran away, and prune a `target/` directory to get its disk
back — and disk is the binding constraint on these machines. On a machine
somebody owns, that person has the password and the readiness panel hands them
the command. On a machine we rent them, nobody is watching.

This is a deliberate departure from the written policy for provisioned
machines only. It is here rather than buried in a script comment so that it
reads as a decision.

### Where an injected key lands, and why the image cannot decide

Both ways of putting a key on a new Hetzner server — its own `ssh_keys`
resources and cloud-init's `ssh_authorized_keys` in `user_data` — write to
cloud-init's *default user*, which on a Hetzner Ubuntu image is **root**. That
is the wrong account: the control plane connects as the account the agents run
as, and that is the account with the pre-fetched agents in its home.

**An image cannot change this.** Hetzner's metadata service serves vendor-data
on every boot that contains

```yaml
system_info:
  default_user:
    name: root
```

and vendor-data outranks everything in `/etc/cloud/cloud.cfg.d`. A drop-in
there is ignored whatever it is called — `90-` and `99-` were both tried, and
both lost. Only `user_data` outranks vendor-data, and `user_data` belongs to
whoever provisions the machine, not to the image.

So the image carries `firetower-authorize.service`, which runs on every boot,
after `cloud-init.service` has placed the keys and before sshd accepts a
connection, and appends anything in root's `authorized_keys` that the agent
account does not already have. It is append-only and idempotent, so it never
removes a key somebody added by hand. A provisioner needs to know nothing: it
injects two keys the ordinary way and they arrive on `firetower` as well.

Root keeps its copy. On a single-tenant machine, the customer's own key
reaching root is not a risk they do not already have through the agent
account's passwordless sudo — and removing it would mean a bug in that unit
leaves a machine nobody can reach.

### Connect as the agent account, never as root

A Hetzner server created with `user_data` alone — no `ssh_keys` resources —
gets a generated root password that Hetzner marks **expired**. PAM then
refuses every non-interactive ssh command as root: key authentication
succeeds and the session is still rejected with *"password change required but
no TTY available"*. `build-snapshot.sh` sidesteps it by registering a real
`ssh_keys` resource for the build, which makes Hetzner set no root password at
all. Provisioning should connect as `firetower`, which has no password to
expire.

## The base image

**`ubuntu-24.04`.** `ubuntu-26.04` is also available and not deprecated, and
Docker does publish a `resolute` suite for it, so it is a real option. 24.04
is the choice because nothing we need is newer than it and the whole
ecosystem an agent will `apt-get install` from targets it today. The gain from
26.04 is a longer support tail, which matters less than it looks when the
image is rebuilt on a schedule anyway. Revisit when 26.04.1 has been out for
a few months.

## What the snapshot must never share between two machines

A snapshot copies the whole disk, so three things have to be removed before it
is taken, and `seal.sh` removes them:

1. **The sshd host keys.** Without this, every machine we ever sell presents
   the same host key, and any customer could impersonate any other machine to
   any other customer's control plane. This is the most important check in the
   job and `verify-snapshot.sh` proves it by fingerprinting two machines
   restored from the finished image.
2. **The build key in `authorized_keys`.** Leaving it means whoever ran the
   build can ssh into every machine ever sold from the image.
3. **The machine id**, and the systemd random seed.

## Rebuilding: how often, and what to check

**Monthly, and whenever an agent ships something the fleet needs.** The agent
binaries are the perishable part: a baked Claude Code does not update itself,
so the gap between the image and current grows at exactly the rate the
publishers ship. A month-old image costs a customer one `agents add` on first
use, which is the 42 seconds the image exists to avoid.

Rebuild immediately when:

* an agent publishes something the fleet needs, or a baked build is found
  broken;
* Ubuntu ships a kernel or OpenSSH security update — the image carries the
  packages as of its build date and nothing upgrades them before a customer
  gets it;
* `install/worker.sh` changes what it expects of a machine.

After every rebuild, run `verify-snapshot.sh` and read four things:

* **The two host-key fingerprints differ.** If they match, the image is not
  safe to sell and the script fails rather than reports.
* **The root filesystem grew** to each disk size, rather than staying at the
  40 GB it was built on.
* **`worker.sh --yes --skip-packages --authorize <key> --agent claude-code`
  finishes clean** and `--skip-packages` has nothing to report.
* **Create-to-worker-hello**, against the last build. That number drifting
  upward is how you find out an agent got bigger or a fetch got slower.

Then retire the previous snapshot — `--retire-old` does it as part of a build
— so there is one current image and the storage bill stays one image's worth.

## Does disk or memory bind first on Linux?

The per-session figures — 202 MB steady, 258 MB peak, ~1.45 GB per worktree,
9.4 GB at the largest seen — were measured on macOS. This image did not
re-measure them: that needs a signed-in model subscription and a real session,
which is a different job. What it does give is the Linux overhead to subtract,
measured on restored machines:

* the image itself is **2.6 GB** of disk, of which **744 MB** is the two agent
  binaries (claude-code 409 MB, codex 335 MB);
* the first-boot swapfile takes another **RAM-sized** slice.

Put together, on the shapes we sell:

| Shape | usable RAM | sessions at 202 MB | usable disk | worktrees at 1.45 GB | at 9.4 GB |
| --- | --- | --- | --- | --- | --- |
| `cpx32` 4/8/160 | 7.7 GB | 38 | ~149 GB | 103 | 15 |
| `cpx42` 8/16/320 | 15.2 GB | 77 | ~301 GB | 207 | 32 |
| `cpx62` 16/32/640 | 30.5 GB | 157 | ~605 GB | 417 | 64 |

So **it depends on the repository, and the answer is not the one the macOS
measurement suggests.** These shapes carry roughly 20 GB of disk per GB of
RAM, while an average session wants about 7 GB of disk per GB of RAM and a
big one about 36. Average repositories make **memory** the binding
constraint; a repository at the large end of what has been seen makes **disk**
bind, and hard — 32 of them fills a `cpx42`. The crossover sits inside the
observed range, which is the real finding: neither can be ignored, and the
`target/` and `node_modules/` pruning an agent with sudo can do is what keeps
the disk side from binding.

The first paying machine settles this properly. Until then, treat both as
live.

## The token

`HCLOUD_TOKEN`, from the environment, and nowhere else. In production the
Hetzner token is a GCP Secret Manager secret created empty by Terraform, its
version added by a human, and injected into Cloud Run as an environment
variable — exactly as `stripe_secret_key` is. These scripts read the same
variable so there is one way to hold a provider credential rather than two.

The token is passed to `curl` as an argument, so on a shared machine it is
briefly visible in the process table. That is acceptable for an operator
script on a laptop, and it is not how the control plane will call this API.

## Cost discipline

One server at a time, never two, and deleted as soon as it has answered. Both
scripts delete on every exit path and print the id of everything they created.
Nothing else is ever created: no volumes, no floating IPs, no networks, no
load balancers, no firewalls, and no Hetzner `ssh_keys` resource — the build
key is generated per run into a temporary directory and injected through
cloud-init.

If a run is interrupted hard enough that the trap does not fire,
`build-snapshot.sh --clean` finds the server by its label and deletes it.
