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
#   FT_ACCOUNT   the account Firetower connects as         (default: firetower)
#   FT_AGENTS    agents to pre-fetch, space separated      (default: claude-code codex)
#   FT_WORKER_SH where to get the installer, for the agent fetch only
set -eu

ACCOUNT="${FT_ACCOUNT:-firetower}"
AGENTS="${FT_AGENTS:-claude-code codex}"
WORKER_SH="${FT_WORKER_SH:-https://github.com/firetower-cloud/firetower/releases/download/worker-latest/worker.sh}"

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
cat > /usr/local/sbin/firetower-swap <<'SWAP'
#!/bin/sh
# Swap sized to this machine's RAM, on the root NVMe. Insurance against a
# build spike becoming an OOM, not somewhere to run from — see swappiness.
set -eu
SWAP=/swapfile
[ -e "$SWAP" ] && exit 0
kb=$(awk '/^MemTotal:/{print $2}' /proc/meminfo)
mb=$(( (kb + 1023) / 1024 ))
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
step "the contract, checked"
missing=
for tool in git tmux sh curl tar sshd; do
    command -v "$tool" >/dev/null 2>&1 || missing="$missing $tool"
done
[ -z "$missing" ] || die "the contract is not met, missing:$missing"
for tool in git tmux curl tar docker; do
    printf '  %-7s %s\n' "$tool" "$($tool --version 2>&1 | head -1)"
done
printf '  %-7s %s\n' sshd "$(sshd -V 2>&1 | head -1 || sshd -v 2>&1 | head -1)"
for unit in firetower-authorize firetower-swap; do
    systemctl is-enabled "$unit.service" >/dev/null 2>&1 \
        || die "$unit.service is not enabled, so it will not run on a restored machine"
    printf '  %-7s %s\n' unit "$unit.service enabled"
done
systemd-analyze verify /etc/systemd/system/firetower-authorize.service 2>&1 | grep -v "^$" | head -3 || true
printf '  agents  %s\n' "$(find "$HOME_DIR/.firetower/worker/agents" -mindepth 2 -maxdepth 2 -type d -printf '%P ' 2>/dev/null)"
printf '  sudo    %s\n' "$(sudo -n -u "$ACCOUNT" true 2>&1 && echo "passwordless for $ACCOUNT")"

step "baked"
