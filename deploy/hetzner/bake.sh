#!/bin/sh
# What a Firetower Cloud machine has on it. Runs as root on a build server.
#
# This is the half with no credentials in it: it talks to apt, to Docker's
# repository and to the agents' own download services, and to nothing of
# Hetzner's. `build-snapshot.sh` copies it over ssh and runs it.
#
# Idempotent. Running it twice on the same machine is how you fix a bake that
# stopped half way, and it is how `build-snapshot.sh --keep` is debugged.
#
# Environment:
#   FT_ACCOUNT     the account Firetower connects as       (default: firetower)
#   FT_AGENTS      agents to pre-fetch, space separated    (default: claude-code codex)
#   FT_NODE_MAJOR  Node.js major to install                (default: 26, the LTS)
#   FT_GO_VERSION  Go version, e.g. go1.27.4               (default: whatever
#                  go.dev calls current)
#   FT_SWAP_CAP_MB the most swap to make on first boot     (default: 8192)
#   FT_BASE_IMAGE  recorded in the manifest as what this was built from
#                  (build-snapshot.sh passes it; default: ubuntu-24.04)
#   FT_WORKER_SH   where to get the installer, for the agent fetch only
set -eu

ACCOUNT="${FT_ACCOUNT:-firetower}"
AGENTS="${FT_AGENTS:-claude-code codex}"
NODE_MAJOR="${FT_NODE_MAJOR:-26}"
GO_VERSION="${FT_GO_VERSION:-}"
SWAP_CAP_MB="${FT_SWAP_CAP_MB:-8192}"
WORKER_SH="${FT_WORKER_SH:-https://github.com/firetower-cloud/firetower/releases/download/worker-latest/worker.sh}"
MANIFEST=/etc/firetower-image.json

step() { printf '\n== %s\n' "$*"; }
die()  { printf 'error: %s\n' "$*" >&2; exit 1; }

[ "$(id -u)" -eq 0 ] || die "bake.sh runs as root on a build server"

export DEBIAN_FRONTEND=noninteractive

# ── let the image finish arriving ────────────────────────────────────
#
# cloud-init holds the apt lock on first boot. Racing it is the most common
# way this script fails, and the failure looks like a broken mirror.
step "waiting for cloud-init"
cloud-init status --wait >/dev/null 2>&1 || true
cloud-init status || true

# ── the machine contract, and sudo ───────────────────────────────────
#
# docs/host-execution.md: git, tmux, a POSIX shell, curl, tar and an sshd.
# `sudo` is not on that list and is deliberately here — see the account
# section below for why, and say so wherever this image is described.
step "the contract tools"
apt-get update -qq
apt-get install -y -qq --no-install-recommends \
    git tmux curl tar ca-certificates openssh-server sudo gnupg

# ── Docker ───────────────────────────────────────────────────────────
#
# "Sessions can run Docker if the machine has it", and a session that wants a
# dev database wants it. From Docker's own repository rather than Ubuntu's
# docker.io, because that is the build its publisher supports and the one a
# compose file written anywhere else expects.
step "Docker"
if ! command -v docker >/dev/null 2>&1; then
    install -m 0755 -d /etc/apt/keyrings
    curl -fsSL --retry 3 https://download.docker.com/linux/ubuntu/gpg \
        -o /etc/apt/keyrings/docker.asc
    chmod a+r /etc/apt/keyrings/docker.asc
    # shellcheck disable=SC1091 # /etc/os-release is the machine's, not ours
    codename="$(. /etc/os-release && echo "${UBUNTU_CODENAME:-$VERSION_CODENAME}")"
    printf 'deb [arch=%s signed-by=/etc/apt/keyrings/docker.asc] https://download.docker.com/linux/ubuntu %s stable\n' \
        "$(dpkg --print-architecture)" "$codename" > /etc/apt/sources.list.d/docker.list
    apt-get update -qq
    apt-get install -y -qq --no-install-recommends \
        docker-ce docker-ce-cli containerd.io docker-buildx-plugin docker-compose-plugin
fi
systemctl enable docker >/dev/null 2>&1 || true

# ── the toolchains an agent would otherwise install itself ───────────
#
# Not on the machine contract, and deliberately here: the contract describes a
# machine somebody owns, where whatever is missing is their business. On a
# machine we rent, the first thing an agent does with a bare image is spend
# minutes installing exactly these, and the point of a golden image is that it
# does not have to.
#
# **Each from its own publisher, never from Ubuntu's archive.** A stale
# toolchain is the reason people install their own in the first place: Ubuntu
# 24.04 ships Go 1.22 and Node 18, both of which an agent would immediately
# replace. What is installed here is what the publisher calls current, and the
# manifest at the end records exactly which version that turned out to be.

step "Node.js $NODE_MAJOR, npm and pnpm"
# NodeSource is the apt distribution nodejs.org itself points Debian and
# Ubuntu at, and it brings npm with it. The default is the current LTS rather
# than the newest release — an agent on a rented machine wants the boring one.
if ! command -v node >/dev/null 2>&1; then
    install -m 0755 -d /etc/apt/keyrings
    curl -fsSL --retry 3 https://deb.nodesource.com/gpgkey/nodesource-repo.gpg.key \
        | gpg --dearmor -o /etc/apt/keyrings/nodesource.gpg
    chmod a+r /etc/apt/keyrings/nodesource.gpg
    printf 'deb [signed-by=/etc/apt/keyrings/nodesource.gpg] https://deb.nodesource.com/node_%s.x nodistro main\n' \
        "$NODE_MAJOR" > /etc/apt/sources.list.d/nodesource.list
    apt-get update -qq
    apt-get install -y -qq --no-install-recommends nodejs
fi

# pnpm from the npm registry — the publisher's own package, installed now so
# that nothing is fetched the first time somebody runs it. Corepack would
# otherwise download pnpm on first use, which is exactly the 40 seconds this
# image exists to remove.
command -v pnpm >/dev/null 2>&1 || npm install -g pnpm >/dev/null 2>&1 \
    || die "installing pnpm failed"

step "Go"
# The official tarball into /usr/local/go, which is what go.dev tells you to
# do. There is no Go apt repository.
if [ -z "$GO_VERSION" ]; then
    GO_VERSION="$(curl -fsSL --retry 3 'https://go.dev/VERSION?m=text' | head -1)"
    [ -n "$GO_VERSION" ] || die "could not ask go.dev what the current Go is"
fi
case "$(dpkg --print-architecture)" in
    amd64) go_arch=amd64 ;;
    arm64) go_arch=arm64 ;;
    *)     die "no Go build is published for $(dpkg --print-architecture)" ;;
esac
if [ "$(/usr/local/go/bin/go version 2>/dev/null | awk '{print $3}')" != "$GO_VERSION" ]; then
    asset="$GO_VERSION.linux-$go_arch.tar.gz"
    tgz="/tmp/$asset"
    curl -fsSL --retry 3 -o "$tgz" "https://dl.google.com/go/$asset" \
        || die "could not fetch $GO_VERSION for linux-$go_arch"

    # Checked, and a failure here stops the bake. Everything else on this
    # image arrives through apt and is checked against a repository key; this
    # tarball is the one thing that is not, so it is the one thing that has to
    # be checked by hand. `dl.google.com/go/<asset>.sha256` is the bare hash —
    # go.dev/dl serves an HTML page for the same path, which is how a careless
    # version of this check would compare a hash against a `<!DOCTYPE html>`.
    want="$(curl -fsSL --retry 3 "https://dl.google.com/go/$asset.sha256")"
    got="$(sha256sum "$tgz" | cut -d' ' -f1)"
    case "$want" in
        [0-9a-f]*) : ;;
        *) die "the published checksum for $asset is not a hash: $(printf '%.30s' "$want")" ;;
    esac
    [ "$got" = "$want" ] || die "$asset did not match its published checksum"
    printf '  %s checksum verified\n' "$asset"

    rm -rf /usr/local/go
    tar -C /usr/local -xzf "$tgz"
    rm -f "$tgz"
fi

# ── putting Go where the worker will look ────────────────────────────
#
# The worker does not use sshd's PATH. It asks the account's login shell and
# then adds the places package managers put things — /opt/homebrew/bin,
# /usr/local/bin, ~/.local/bin, ~/.cargo/bin (see crates/ft-worker/src/path.rs).
# **/usr/local/go/bin is not on that list**, so a Go installed the way go.dev
# says is invisible to every readiness check and every session.
#
# Both halves, because they fix it for different readers: profile.d for a
# person who ssh's in, and symlinks into /usr/local/bin for the worker, which
# finds those whatever the account's shell is configured to do.
# shellcheck disable=SC2016 # $PATH must stay literal: the shell reading it expands it
printf 'export PATH="$PATH:/usr/local/go/bin"\n' > /etc/profile.d/firetower-path.sh
chmod 0644 /etc/profile.d/firetower-path.sh
for bin in go gofmt; do
    ln -sf "/usr/local/go/bin/$bin" "/usr/local/bin/$bin"
done

step "the GitHub CLI"
# GitHub's own apt repository, as cli.github.com documents.
if ! command -v gh >/dev/null 2>&1; then
    install -m 0755 -d /etc/apt/keyrings
    curl -fsSL --retry 3 https://cli.github.com/packages/githubcli-archive-keyring.gpg \
        -o /etc/apt/keyrings/githubcli-archive-keyring.gpg
    chmod a+r /etc/apt/keyrings/githubcli-archive-keyring.gpg
    printf 'deb [arch=%s signed-by=/etc/apt/keyrings/githubcli-archive-keyring.gpg] https://cli.github.com/packages stable main\n' \
        "$(dpkg --print-architecture)" > /etc/apt/sources.list.d/github-cli.list
    apt-get update -qq
    apt-get install -y -qq --no-install-recommends gh
fi

# ── the account agents run as ────────────────────────────────────────
#
# Passwordless sudo, which host-execution.md says Firetower never uses. It
# still does not: the exception is for the *agent*, which has to install a
# library, kill something that ran away, and prune a target/ directory to get
# its disk back. On a machine somebody owns, that person has the password. On
# a machine we rent them, nobody is watching, so the account has it instead.
#
# One file in /etc/sudoers.d, named so it is obvious, 0440, and checked by
# visudo before it counts — an unparseable drop-in locks sudo for everyone.
step "the $ACCOUNT account"
if ! id -u "$ACCOUNT" >/dev/null 2>&1; then
    adduser --disabled-password --gecos "Firetower" "$ACCOUNT"
fi
usermod -aG docker "$ACCOUNT"

SUDOERS=/etc/sudoers.d/90-firetower
printf '# The agent installs packages, kills processes and frees disk space.\n# Firetower itself never calls sudo — see docs/host-execution.md.\n%s ALL=(ALL) NOPASSWD:ALL\n' \
    "$ACCOUNT" > "$SUDOERS"
chmod 0440 "$SUDOERS"
visudo -cf "$SUDOERS" >/dev/null || { rm -f "$SUDOERS"; die "the sudoers drop-in did not parse"; }

HOME_DIR="$(getent passwd "$ACCOUNT" | cut -d: -f6)"
install -d -m 0700 -o "$ACCOUNT" -g "$ACCOUNT" "$HOME_DIR/.ssh"

# ── the agents, pre-fetched ──────────────────────────────────────────
#
# This is the whole reason for baking an image: a cold install is ~44s and
# only ~2s of it is the worker. The agents are fetched by the worker's own
# code — `agents add` — rather than by this script reimplementing publisher
# URLs that would then rot in two places.
#
# The worker binary is then *deleted*. It is version-coupled to the control
# plane, so baking one pins a version that breaks on the next upgrade;
# `worker.sh --version` puts the right one back in about two seconds. What
# stays is ~/.firetower/worker/agents, which is not coupled to anything.
step "pre-fetching agents: $AGENTS"
curl -fsSL --retry 3 "$WORKER_SH" -o /tmp/worker.sh
chmod +x /tmp/worker.sh
sudo -u "$ACCOUNT" -H sh /tmp/worker.sh --skip-packages

WORKER="$HOME_DIR/.firetower/worker/bin/firetower-worker"
[ -x "$WORKER" ] || die "the worker did not install, so the agents cannot be fetched"
for agent in $AGENTS; do
    sudo -u "$ACCOUNT" -H "$WORKER" agents add "$agent" \
        || die "fetching $agent failed"
done
sudo -u "$ACCOUNT" -H "$WORKER" agents

step "removing the worker binary, keeping the agents"
rm -rf "$HOME_DIR/.firetower/worker/bin"
rm -f /tmp/worker.sh
[ -d "$HOME_DIR/.firetower/worker/agents" ] || die "the agents directory is not there"

# ── where an injected key lands ──────────────────────────────────────
#
# Provisioning creates a server with two public keys already on it, and both
# ways of doing that — Hetzner's own `ssh_keys` resources and cloud-init's
# `ssh_authorized_keys` in user_data — write to cloud-init's *default user*,
# which is root. The control plane connects as the account the agents run as,
# and that account is the one with the pre-fetched agents in its home.
#
# **This cannot be fixed from inside the image.** Hetzner's metadata service
# serves vendor-data on every boot containing
#
#     system_info:
#       default_user:
#         name: root
#
# and vendor-data outranks everything in /etc/cloud/cloud.cfg.d. A drop-in
# there is simply ignored, whether it is named 90- or 99- — which is how this
# was found: the machine booted, sshd came up with fresh host keys, root held
# the injected key and $ACCOUNT held nothing, so nothing could log in.
#
# So the keys are moved after cloud-init has placed them, by a unit of our own
# that runs on every boot and is ordered before sshd accepts a connection.
# That works for both injection mechanisms and asks nothing of the provisioner.
#
# Root keeps its copy. On a single-tenant machine the customer's own key
# reaching root is not a risk they do not already have through $ACCOUNT's
# passwordless sudo, and removing it would mean a bug in this unit leaves a
# machine nobody can reach.
step "the unit that moves an injected key to $ACCOUNT"
cat > /usr/local/sbin/firetower-authorize <<AUTH
#!/bin/sh
# Put the keys the provider injected onto the account agents run as.
# Written by deploy/hetzner/bake.sh. See docs/hetzner-snapshot.md.
set -eu
ACCOUNT=$ACCOUNT
AUTH
cat >> /usr/local/sbin/firetower-authorize <<'AUTH'
SRC=/root/.ssh/authorized_keys
[ -s "$SRC" ] || exit 0

home="$(getent passwd "$ACCOUNT" | cut -d: -f6)"
[ -n "$home" ] || exit 0

install -d -m 0700 -o "$ACCOUNT" -g "$ACCOUNT" "$home/.ssh"
dst="$home/.ssh/authorized_keys"
[ -e "$dst" ] || : > "$dst"

# Appended, and only what is not already there: safe to run on every boot, and
# it never removes a key somebody added by hand.
added=0
while IFS= read -r key; do
    case "$key" in '' | \#*) continue ;; esac
    if ! grep -qxF "$key" "$dst" 2>/dev/null; then
        printf '%s
' "$key" >> "$dst"
        added=$((added + 1))
    fi
done < "$SRC"

chown "$ACCOUNT:$ACCOUNT" "$dst"
chmod 600 "$dst"
printf 'firetower-authorize: %s key(s) added for %s
' "$added" "$ACCOUNT"
AUTH
chmod 0755 /usr/local/sbin/firetower-authorize

cat > /etc/systemd/system/firetower-authorize.service <<'UNIT'
[Unit]
Description=Authorize the injected ssh keys for the Firetower account
Documentation=https://github.com/firetower-cloud/firetower/blob/main/docs/hetzner-snapshot.md
# cc_ssh runs inside cloud-init.service, so the keys exist once it has
# finished. That is the only ordering here.
#
# **Not ordered before sshd**, however much we would like "ssh answered" to
# mean the right account can get in. ssh.socket is pulled in by sockets.target,
# which is Before=basic.target, and cloud-init.service is After=basic.target —
# so Before=ssh.socket together with After=cloud-init.service is an ordering
# cycle. systemd breaks a cycle by dropping an edge of its choosing, and the
# edge it picked on one shape was ssh.socket itself: the machine booted with no
# sshd at all, while an identical image on another shape was fine. A
# non-deterministic machine nobody can reach is far worse than a one-second
# window, and the control plane retries the connection anyway.
After=cloud-init.service

[Service]
Type=oneshot
RemainAfterExit=yes
ExecStart=/usr/local/sbin/firetower-authorize

[Install]
WantedBy=multi-user.target
UNIT
systemctl enable firetower-authorize.service >/dev/null 2>&1

# A drop-in here would be ignored; it is not written, so nothing suggests
# otherwise. Any left by an earlier build of this script is removed.
rm -f /etc/cloud/cloud.cfg.d/90-firetower.cfg /etc/cloud/cloud.cfg.d/99-firetower.cfg

# ── swap, on first boot ──────────────────────────────────────────────
#
# Made at boot rather than baked: this image is built on the smallest shape
# and restored onto the largest, so a swapfile written now would be the build
# machine's 4 GB wherever it landed.
step "the first-boot swap unit"
cat > /usr/local/sbin/firetower-swap <<SWAP
#!/bin/sh
# Swap on the root NVMe: RAM-sized, but never more than CAP_MB.
#
# Insurance against a build spike becoming an OOM, not somewhere to run from
# — see swappiness. Capped because swap costs RAM-sized *disk* and disk is the
# binding constraint on these machines: uncapped, a 32 GB shape spent 32 GB of
# its disk on swap it would never fill. 8 GiB absorbs the same spike.
#
# On the small shapes the cap does nothing and RAM is the smaller number: a
# cx23 with 4 GB of RAM gets 4 GiB of swap, not 8.
set -eu
CAP_MB=$SWAP_CAP_MB
SWAP
cat >> /usr/local/sbin/firetower-swap <<'SWAP'
SWAP=/swapfile
[ -e "$SWAP" ] && exit 0
kb=$(awk '/^MemTotal:/{print $2}' /proc/meminfo)
mb=$(( (kb + 1023) / 1024 ))
[ "$mb" -le "$CAP_MB" ] || mb="$CAP_MB"
[ "$mb" -ge 256 ] || mb=256

make_it() {
    rm -f "$SWAP"
    # fallocate leaves unwritten extents, which swapon refuses on ext4 with
    # "it appears to have holes". Tried first because it is instant when the
    # filesystem allows it; dd is the fallback that always works.
    if [ "$1" = fallocate ]; then
        fallocate -l "${mb}M" "$SWAP" 2>/dev/null || return 1
    else
        dd if=/dev/zero of="$SWAP" bs=1M count="$mb" status=none
    fi
    chmod 600 "$SWAP"
    mkswap "$SWAP" >/dev/null 2>&1 || return 1
    swapon "$SWAP" 2>/dev/null || return 1
}

if make_it fallocate; then
    printf 'firetower-swap: %s MiB by fallocate\n' "$mb"
else
    swapoff "$SWAP" 2>/dev/null || true
    make_it dd || { printf 'firetower-swap: could not make %s\n' "$SWAP" >&2; exit 1; }
    printf 'firetower-swap: %s MiB by dd\n' "$mb"
fi
grep -q "^$SWAP " /etc/fstab || printf '%s none swap sw 0 0\n' "$SWAP" >> /etc/fstab
SWAP
chmod 0755 /usr/local/sbin/firetower-swap

cat > /etc/systemd/system/firetower-swap.service <<'UNIT'
[Unit]
Description=Swap sized to this machine's RAM
Documentation=https://github.com/firetower-cloud/firetower/blob/main/docs/hetzner-snapshot.md
ConditionPathExists=!/swapfile
After=local-fs.target

[Service]
Type=oneshot
RemainAfterExit=yes
ExecStart=/usr/local/sbin/firetower-swap

[Install]
WantedBy=multi-user.target
UNIT

# Not ordered before sshd, so making 32 GiB of swap on the biggest shape does
# not sit in front of the thing we measure as create-to-ssh-ready.
systemctl enable firetower-swap.service >/dev/null 2>&1
printf 'vm.swappiness = 10\n' > /etc/sysctl.d/90-firetower-swap.conf

# ── what the machine now has ─────────────────────────────────────────
# ── what is on this image, as data ───────────────────────────────────
#
# The create screen has to tell a customer what the machine comes with, the
# way DigitalOcean and Google Cloud name an image and list its contents. The
# line it used before this existed — "Node, Rust, Python, Docker" — was
# written before the image was, and was partly untrue.
#
# **So the image says what it contains, rather than a screen claiming it.**
# Every version below is read out of the installed tool by asking it, as the
# account agents run as, through a login shell — which is as close as this can
# get to what a session will actually see. Nothing here is a literal somebody
# has to remember to update.
#
# The table is the single source of truth: it is what gets probed, and a tool
# that answers nothing fails the bake. The failure mode it cannot catch is
# installing something and not adding it here, so adding a tool above means
# adding a line here, and the bake is the thing that proves the line is true.

tools_table() {
    # display name | command | how to ask it its version
    cat <<'TABLE'
Git|git|git --version
tmux|tmux|tmux -V
curl|curl|curl --version
tar|tar|tar --version
Bash|bash|bash --version
Python|python3|python3 --version
OpenSSH server|sshd|/usr/sbin/sshd -V
Docker|docker|docker --version
Docker Compose|docker compose|docker compose version
Node.js|node|node --version
npm|npm|npm --version
pnpm|pnpm|pnpm --version
Go|go|go version
GitHub CLI|gh|gh --version
TABLE
}

# Run a command as the agent account would see it: login shell, its own PATH,
# and its own home as the working directory.
#
# `cd` first, and it matters: sudo leaves the caller's working directory
# alone, so this would run from /root, which $ACCOUNT cannot stat. Most tools
# do not care. Go refuses to start at all — "cannot determine current
# directory: stat .: permission denied" — which failed a bake until the `cd`
# was here.
as_account() {
    sudo -u "$ACCOUNT" -H bash -lc "cd && $1" 2>&1
}

# The first version-shaped token. Handles every format in the table above:
# "git version 2.43.0", "Docker version 29.10.1, build c48360f",
# "go version go1.27.4 linux/amd64", "v26.14.0", "OpenSSH_9.6p1 Ubuntu-...".
version_in() {
    printf '%s' "$1" | grep -oE '[0-9]+\.[0-9]+(\.[0-9]+)*(p[0-9]+)?' | head -1
}

json_string() {
    printf '%s' "$1" | sed -e 's/\\/\\\\/g' -e 's/"/\\"/g'
}

step "the manifest of what is on this image"

# shellcheck disable=SC1091 # /etc/os-release is the machine's, not ours
. /etc/os-release

# Probed into a file first, not piped into the JSON.
#
# `tools_table | while read` would put the loop in a subshell, where `die`
# exits the subshell and the bake carries on to write a manifest with a tool
# silently missing from it. The whole point of this block is that it fails
# loudly, so the loop has to run in this shell.
TOOLS_PROBED=/tmp/firetower-tools.probed
: > "$TOOLS_PROBED"
tools_table > /tmp/firetower-tools.table

while IFS='|' read -r display command_name version_cmd; do
    [ -n "$display" ] || continue
    raw="$(as_account "$version_cmd" | head -1)"
    version="$(version_in "$raw")"
    [ -n "$version" ] \
        || die "$display answered no version to '$version_cmd' as $ACCOUNT: $raw"
    printf '%s|%s|%s\n' "$display" "$command_name" "$version" >> "$TOOLS_PROBED"
    # Both, so a version parsed out of the wrong part of a line is visible in
    # the build log rather than only in the manifest.
    printf '  %-16s %-12s (%s)\n' "$display" "$version" "$raw"
done < /tmp/firetower-tools.table

expected="$(grep -c '|' /tmp/firetower-tools.table)"
probed="$(wc -l < "$TOOLS_PROBED" | tr -d ' ')"
[ "$expected" = "$probed" ] \
    || die "the table has $expected tools and only $probed answered"

{
    printf '{\n'
    printf '  "schema": 1,\n'
    printf '  "built_at": "%s",\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)"
    printf '  "base_image": "%s",\n' "$(json_string "${FT_BASE_IMAGE:-ubuntu-24.04}")"
    printf '  "account": "%s",\n' "$(json_string "$ACCOUNT")"
    printf '  "os": {\n'
    printf '    "name": "%s",\n'    "$(json_string "$PRETTY_NAME")"
    printf '    "id": "%s",\n'      "$(json_string "$ID")"
    printf '    "version": "%s",\n' "$(json_string "$VERSION_ID")"
    printf '    "kernel": "%s",\n'  "$(json_string "$(uname -r)")"
    printf '    "arch": "%s"\n'     "$(json_string "$(uname -m)")"
    printf '  },\n'

    printf '  "tools": [\n'
    sep=''
    while IFS='|' read -r display command_name version; do
        printf '%s    {"name": "%s", "command": "%s", "version": "%s"}' \
            "$sep" "$(json_string "$display")" \
            "$(json_string "$command_name")" "$(json_string "$version")"
        sep=',
'
    done < "$TOOLS_PROBED"
    printf '\n  ],\n'

    printf '  "agents": [\n'
    sep=''
    for dir in "$HOME_DIR/.firetower/worker/agents"/*/; do
        [ -d "$dir" ] || continue
        kind="$(basename "$dir")"
        # The version is the directory name the worker chose, and the worker
        # names it from what the binary itself reported — so this is the
        # binary's own answer, one step removed.
        version="$(find "$dir" -mindepth 1 -maxdepth 1 -type d ! -name '.*' -printf '%f\n' 2>/dev/null | sort -V | tail -1)"
        [ -n "$version" ] || continue
        # `id`, not `name`: this is the worker's own directory name for the
        # agent kind — a stable identifier, not a label. The control plane
        # maps it through `Agent` for a display name, so the two cannot
        # disagree the way two hand-written lists would.
        printf '%s    {"id": "%s", "version": "%s"}' \
            "$sep" "$(json_string "$kind")" "$(json_string "$version")"
        sep=',
'
    done
    printf '\n  ],\n'

    printf '  "swap": {"sized_to": "RAM", "cap_mib": %s, "swappiness": 10},\n' "$SWAP_CAP_MB"
    printf '  "sudo": {"account": "%s", "passwordless": true},\n' "$(json_string "$ACCOUNT")"
    printf '  "worker_baked": false\n'
    printf '}\n'
} > "$MANIFEST"
chmod 0644 "$MANIFEST"
rm -f "$TOOLS_PROBED" /tmp/firetower-tools.table

# Valid JSON, checked here rather than by whoever consumes it. python3 is on
# every Ubuntu cloud image; jq is not, and is not worth adding for this.
python3 - "$MANIFEST" <<'CHECK' || die "$MANIFEST is not what it should be"
import json, sys
m = json.load(open(sys.argv[1]))
assert m["schema"] == 1, m["schema"]
assert m["os"]["name"] and m["os"]["version"], m["os"]
assert m["tools"], "no tools in the manifest"
for t in m["tools"]:
    assert t["name"] and t["version"], t
assert m["agents"], "no agents in the manifest"
print("manifest ok: %d tools, %d agents, %s"
      % (len(m["tools"]), len(m["agents"]), m["os"]["name"]))
CHECK

# ── the contract, and the units ──────────────────────────────────────

step "the contract, checked"
missing=
for tool in git tmux sh curl tar sshd; do
    command -v "$tool" >/dev/null 2>&1 || missing="$missing $tool"
done
[ -z "$missing" ] || die "the contract is not met, missing:$missing"

for unit in firetower-authorize firetower-swap; do
    systemctl is-enabled "$unit.service" >/dev/null 2>&1 \
        || die "$unit.service is not enabled, so it will not run on a restored machine"
    printf '  unit    %s enabled\n' "$unit.service"
done
systemd-analyze verify /etc/systemd/system/firetower-authorize.service 2>&1 | grep -v "^$" | head -3 || true

printf '  sudo    %s\n' "$(sudo -n -u "$ACCOUNT" true 2>&1 && echo "passwordless for $ACCOUNT")"
if as_account 'docker ps >/dev/null 2>&1'; then
    printf '  docker  usable by %s without sudo\n' "$ACCOUNT"
else
    die "docker is not usable by $ACCOUNT without sudo"
fi
printf '  disk    %s\n' "$(df -h / | awk 'NR==2 {print $3" used, "$4" free of "$2}')"

step "baked"
