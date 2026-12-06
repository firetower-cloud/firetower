#!/bin/sh
# Build the golden snapshot Firetower Cloud machines are created from.
#
#   HCLOUD_TOKEN=... deploy/hetzner/build-snapshot.sh
#
# The snapshot is not the deliverable; this script is. The agent binaries it
# bakes go stale — Claude Code is told not to update itself — and packages
# drift, so the image has to be rebuilt rather than kept. See
# docs/hetzner-snapshot.md for how often and what to check afterwards.
#
# What it does: creates one server on the cheapest shape, runs bake.sh on it,
# runs seal.sh, snapshots the stopped disk, and deletes the server. One server
# at a time, and the server is deleted on every exit path including a failure
# or a Ctrl-C — a forgotten build server bills until somebody notices.
#
# Needs: curl, jq, ssh, ssh-keygen. The ssh key it uses is generated per run
# into a temporary directory, injected through cloud-init rather than created
# as a Hetzner resource, and removed from the image by seal.sh.
#
# Options:
#   --server-type NAME   shape to build on          (default: cx23)
#   --location NAME      where                      (default: hel1)
#   --image NAME         base image                 (default: ubuntu-24.04)
#   --account NAME       the account agents run as  (default: firetower)
#   --agent NAME         pre-fetch this agent; repeatable
#                        (default: claude-code and codex)
#   --manifest-out PATH  where to write the manifest of what the image holds
#                        (default: ./image-<snapshot-id>.json)
#   --retire-old         delete older snapshots this script made
#   --keep               leave the server running, do not snapshot (debugging)
#   --clean              delete leftovers from a previous run, then stop
set -eu

API=https://api.hetzner.cloud/v1
LABEL_KEY=firetower-snapshot
LABEL=snapshot-build

SERVER_TYPE=cx23
LOCATION=hel1
IMAGE=ubuntu-24.04
ACCOUNT=firetower
AGENTS=""
RETIRE_OLD=0
KEEP=0
CLEAN_ONLY=0
MANIFEST_OUT=""

HERE="$(unset CDPATH; cd -- "$(dirname -- "$0")" && pwd)"

say()  { printf '%s\n' "$*"; }
step() { printf '\n\033[1m== %s\033[0m\n' "$*"; }
warn() { printf 'warning: %s\n' "$*" >&2; }
die()  { printf 'error: %s\n' "$*" >&2; exit 1; }

while [ $# -gt 0 ]; do
    case "$1" in
        --server-type) [ $# -ge 2 ] || die "--server-type needs a name"; SERVER_TYPE="$2"; shift 2 ;;
        --location)    [ $# -ge 2 ] || die "--location needs a name"; LOCATION="$2"; shift 2 ;;
        --image)       [ $# -ge 2 ] || die "--image needs a name"; IMAGE="$2"; shift 2 ;;
        --account)     [ $# -ge 2 ] || die "--account needs a name"; ACCOUNT="$2"; shift 2 ;;
        --agent)       [ $# -ge 2 ] || die "--agent needs a name"; AGENTS="$AGENTS $2"; shift 2 ;;
        --manifest-out) [ $# -ge 2 ] || die "--manifest-out needs a path"; MANIFEST_OUT="$2"; shift 2 ;;
        --retire-old)  RETIRE_OLD=1; shift ;;
        --keep)        KEEP=1; shift ;;
        --clean)       CLEAN_ONLY=1; shift ;;
        -h|--help)     sed -n '2,34p' "$0"; exit 0 ;;
        *)             die "unknown option: $1" ;;
    esac
done
AGENTS="${AGENTS# }"
[ -n "$AGENTS" ] || AGENTS="claude-code codex"

# ── the token ────────────────────────────────────────────────────────
#
# From the environment and nowhere else. In production the Hetzner token is a
# GCP Secret Manager secret — created empty by Terraform, its version added by
# a human, injected into Cloud Run as an environment variable — exactly as
# stripe_secret_key is. This script reads the same variable so there is one
# way to hold the credential rather than two.
#
# It is passed to curl as an argument, so on a machine with other people on it
# the token is briefly visible in the process table. That is acceptable for an
# operator script run on a laptop and is not how the control plane will call
# this API.
[ -n "${HCLOUD_TOKEN:-}" ] || die "HCLOUD_TOKEN is not set. Export the Hetzner Cloud token (read-write) and run this again."

for tool in curl jq ssh ssh-keygen; do
    command -v "$tool" >/dev/null 2>&1 || die "$tool is needed and is not on PATH"
done
[ -f "$HERE/bake.sh" ] || die "bake.sh is not beside this script"
[ -f "$HERE/seal.sh" ] || die "seal.sh is not beside this script"

api() {
    _method=$1; _path=$2; shift 2
    if [ $# -gt 0 ]; then
        curl -sS -X "$_method" \
            -H "Authorization: Bearer $HCLOUD_TOKEN" \
            -H 'Content-Type: application/json' \
            -d "$1" "$API$_path"
    else
        curl -sS -X "$_method" -H "Authorization: Bearer $HCLOUD_TOKEN" "$API$_path"
    fi
}

# Every call checked. The Hetzner API answers 200 with an `error` object for
# things like a shape being out of stock, so a silent failure here looks like
# a successful build of nothing.
checked() {
    _out="$(api "$@")"
    _err="$(printf '%s' "$_out" | jq -r '.error // empty | "\(.code): \(.message)"')"
    [ -z "$_err" ] || die "$_err"
    printf '%s' "$_out"
}

# ── leftovers from a previous run ────────────────────────────────────
#
# What makes this script idempotent: it converges on one snapshot and no
# servers, whatever the last run left behind. A build that died half way is
# fixed by running it again, not by tidying up by hand first.
remove_leftovers() {
    _ids="$(checked GET "/servers?label_selector=$LABEL_KEY=$LABEL" | jq -r '.servers[].id')"
    if [ -n "$_ids" ]; then
        for _id in $_ids; do
            say "  deleting leftover build server $_id"
            checked DELETE "/servers/$_id" >/dev/null
        done
    else
        say "  no build server from a previous run"
    fi
    # A hard kill does not run this script's trap — see --clean in the runbook.
    _keys="$(checked GET "/ssh_keys?label_selector=$LABEL_KEY=$LABEL" | jq -r '.ssh_keys[].id')"
    for _id in $_keys; do
        say "  deleting leftover build key $_id"
        checked DELETE "/ssh_keys/$_id" >/dev/null
    done
}

step "leftovers"
remove_leftovers
if [ "$CLEAN_ONLY" -eq 1 ]; then
    say ""
    say "Cleaned. Nothing else was created."
    exit 0
fi

# ── the key for this run ─────────────────────────────────────────────

WORK="$(mktemp -d)"
SERVER_ID=""
SERVER_IP=""
KEY_ID=""

cleanup() {
    _status=$?
    if [ -n "$SERVER_ID" ] && [ "$KEEP" -eq 0 ]; then
        printf '\n== deleting the build server %s\n' "$SERVER_ID"
        api DELETE "/servers/$SERVER_ID" >/dev/null 2>&1 || \
            warn "could not delete server $SERVER_ID — DELETE it by hand, it is billing"
        _gone=no
        _i=0
        while [ "$_i" -lt 20 ]; do
            _s="$(api GET "/servers/$SERVER_ID" | jq -r '.error.code // .server.status')"
            [ "$_s" = not_found ] && { _gone=yes; break; }
            _i=$((_i + 1))
            sleep 3
        done
        if [ "$_gone" = yes ]; then
            printf 'Server %s is gone.\n' "$SERVER_ID"
        else
            warn "server $SERVER_ID did not confirm as deleted — check the console, it may be billing"
        fi
    elif [ -n "$SERVER_ID" ]; then
        printf '\nThe build server is still running, as --keep asked: %s at %s\n' "$SERVER_ID" "$SERVER_IP"
        printf 'It is billing. Delete it with: %s --clean\n' "$0"
    fi
    if [ -n "$KEY_ID" ]; then
        if api DELETE "/ssh_keys/$KEY_ID" >/dev/null 2>&1; then
            printf 'Build key %s is gone.\n' "$KEY_ID"
        else
            warn "could not delete ssh key $KEY_ID — delete it by hand"
        fi
    fi
    rm -rf "$WORK"
    exit $_status
}
trap cleanup EXIT INT TERM

ssh-keygen -t ed25519 -N '' -q -C "firetower-snapshot-build" -f "$WORK/key"
PUBKEY="$(cat "$WORK/key.pub")"

# Registered as a Hetzner resource rather than injected through cloud-init,
# which is the one thing on this account that is created and is not a server.
#
# It has to be, and the reason is worth knowing: a server created *without*
# `ssh_keys` gets a generated root password that Hetzner marks **expired**, and
# PAM then refuses every non-interactive ssh command — key authentication
# succeeds and the session is still rejected with "password change required but
# no TTY available". Passing `ssh_keys` makes Hetzner set no root password at
# all. Deleted in the trap; it costs nothing and holds no secret, only the
# public half.
step "registering the build key"
KEY_ID="$(checked POST /ssh_keys "$(jq -n \
    --arg name "firetower-snapshot-build-$(date -u +%Y%m%d-%H%M%S)-$$" \
    --arg pub "$PUBKEY" --arg lk "$LABEL_KEY" --arg lv "$LABEL" \
    '{name:$name, public_key:$pub, labels:{($lk):$lv}}')" \
    | jq -r '.ssh_key.id')"
say "  key $KEY_ID"
SSH="ssh -i $WORK/key -o IdentitiesOnly=yes -o StrictHostKeyChecking=no \
     -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR -o ConnectTimeout=10"

# ── create the build server ──────────────────────────────────────────

STAMP="$(date -u +%Y%m%d-%H%M%S)"
NAME="firetower-snapshot-build-$STAMP"

step "creating $NAME ($SERVER_TYPE in $LOCATION, from $IMAGE)"
# Built on the cheapest shape, which also has the smallest disk — a Hetzner
# snapshot restores only onto a disk at least as large as the one it came
# from, so building small is what keeps every shape reachable.
BODY="$(jq -n \
    --arg name "$NAME" --arg type "$SERVER_TYPE" --arg image "$IMAGE" \
    --arg loc "$LOCATION" --argjson key "$KEY_ID" \
    --arg lk "$LABEL_KEY" --arg lv "$LABEL" \
    '{name:$name, server_type:$type, image:$image, location:$loc,
      start_after_create:true,
      ssh_keys:[$key],
      labels:{($lk):$lv},
      public_net:{enable_ipv4:true, enable_ipv6:true}}')"

CREATED_AT="$(date +%s)"
OUT="$(checked POST /servers "$BODY")"
SERVER_ID="$(printf '%s' "$OUT" | jq -r '.server.id')"
SERVER_IP="$(printf '%s' "$OUT" | jq -r '.server.public_net.ipv4.ip')"
say "  server $SERVER_ID at $SERVER_IP"

step "waiting for ssh"
READY=""
i=0
while [ "$i" -lt 100 ]; do
    if $SSH -o BatchMode=yes "root@$SERVER_IP" true 2>/dev/null; then
        READY="$(( $(date +%s) - CREATED_AT ))"
        break
    fi
    i=$((i + 1))
    sleep 3
done
[ -n "$READY" ] || die "the build server never answered ssh"
say "  ssh answered ${READY}s after create (stock image, for comparison)"

# ── bake, then seal ──────────────────────────────────────────────────

step "baking"
# Piped rather than copied: scp is one more thing to go wrong, and the script
# is small. bake.sh gets no token — it has no business with Hetzner's API.
$SSH "root@$SERVER_IP" \
    "FT_ACCOUNT='$ACCOUNT' FT_AGENTS='$AGENTS' FT_BASE_IMAGE='$IMAGE' sh -s" \
    < "$HERE/bake.sh" \
    || die "the bake failed; re-run, or use --keep to look at the machine"

step "what the baked machine costs on disk"
# Disk is the binding constraint on these machines, so the figures are worth
# having from the image rather than guessed at.
$SSH "root@$SERVER_IP" "sh -s" <<'DISK' || true
df -h / | awk 'NR==1||NR==2'
printf '\nthe image, by part:\n'
du -sh /var/lib/docker /usr/bin/docker* /home/*/.firetower/worker/agents 2>/dev/null
printf '\neach agent:\n'
du -sh /home/*/.firetower/worker/agents/* 2>/dev/null
printf '\nmemory on the build shape:\n'
free -m | awk 'NR==1||NR==2'
DISK

# ── the manifest, off the machine ────────────────────────────────────
#
# Fetched rather than reconstructed here: bake.sh generated it by asking the
# installed tools, and anything this script worked out for itself would be a
# second opinion that could disagree.
step "the manifest"
MANIFEST_JSON="$WORK/manifest.json"
$SSH "root@$SERVER_IP" "cat /etc/firetower-image.json" > "$MANIFEST_JSON" \
    || die "the image has no /etc/firetower-image.json; the bake did not finish"
jq -e '.schema == 1 and (.tools | length) > 0' "$MANIFEST_JSON" >/dev/null \
    || die "the manifest the image carries is not the shape this script expects"
jq -r '"  \(.os.name), \(.tools | length) tools, \(.agents | length) agents"' "$MANIFEST_JSON"

if [ "$KEEP" -eq 1 ]; then
    step "--keep: not sealing, not snapshotting"
    say "ssh in with: ssh -i $WORK/key root@$SERVER_IP"
    say "(the key dies with this script's temporary directory, so copy it now)"
    exit 0
fi

step "sealing"
# seal.sh removes the key this connection is using and then powers off, so a
# dropped connection here is the expected ending rather than a failure.
$SSH "root@$SERVER_IP" "sh -s" < "$HERE/seal.sh" || \
    die "the seal failed; the image is NOT safe to snapshot"

step "waiting for the machine to stop"
i=0
STOPPED=""
while [ "$i" -lt 60 ]; do
    s="$(checked GET "/servers/$SERVER_ID" | jq -r '.server.status')"
    [ "$s" = off ] && { STOPPED=yes; break; }
    i=$((i + 1))
    sleep 3
done
[ -n "$STOPPED" ] || die "the build server did not power off, so the disk may be inconsistent"
say "  stopped"

# ── the snapshot ─────────────────────────────────────────────────────

step "snapshotting"
DESC="firetower-cloud $STAMP ($IMAGE, $SERVER_TYPE, agents:$(printf '%s' "$AGENTS" | tr ' ' ','))"
OUT="$(checked POST "/servers/$SERVER_ID/actions/create_image" "$(jq -n \
    --arg d "$DESC" --arg lk "$LABEL_KEY" --arg lv "$LABEL" \
    --arg acct "$ACCOUNT" --arg base "$IMAGE" \
    '{description:$d, type:"snapshot",
      labels:{($lk):$lv, "firetower-account":$acct, "firetower-base":$base}}')")"
IMAGE_ID="$(printf '%s' "$OUT" | jq -r '.image.id')"
ACTION_ID="$(printf '%s' "$OUT" | jq -r '.action.id')"
say "  image $IMAGE_ID, action $ACTION_ID"

i=0
while [ "$i" -lt 200 ]; do
    s="$(checked GET "/images/$IMAGE_ID" | jq -r '.image.status')"
    [ "$s" = available ] && break
    [ "$s" = unavailable ] && die "the snapshot failed to build"
    i=$((i + 1))
    sleep 3
done
[ "$s" = available ] || die "the snapshot did not become available"

IMAGE_JSON="$(checked GET "/images/$IMAGE_ID")"
printf '%s' "$IMAGE_JSON" | jq -r '
  .image | "  size on disk   \(.image_size // "?") GB
  built from     disk \(.disk_size) GB
  architecture   \(.architecture)
  description    \(.description)"'

# ── the manifest, emitted beside the snapshot ────────────────────────
#
# Two copies, and they are not the same document. The one baked into the image
# describes the image's contents and cannot name its own snapshot, because the
# snapshot does not exist until after the disk is sealed. This one adds the
# identity: which snapshot, how big, what it will restore onto. Whoever puts a
# shape in the catalogue wants this one.
#
# No location field: a snapshot is not tied to one — it restores anywhere in
# the project — so there is nothing here to put in it.
[ -n "$MANIFEST_OUT" ] || MANIFEST_OUT="image-$IMAGE_ID.json"
jq --argjson img "$(printf '%s' "$IMAGE_JSON" | jq '.image')" '
    . + {
      snapshot: {
        id: $img.id,
        description: $img.description,
        architecture: $img.architecture,
        image_size_gb: $img.image_size,
        restores_onto_disk_gb_min: $img.disk_size,
        created: $img.created,
        os_flavor: $img.os_flavor,
        os_version: $img.os_version,
        built_on_server: $img.created_from.name
      }
    }' "$MANIFEST_JSON" > "$MANIFEST_OUT"
say ""
say "Manifest: $MANIFEST_OUT"
cat "$MANIFEST_OUT"

if [ "$RETIRE_OLD" -eq 1 ]; then
    step "retiring older snapshots"
    for old in $(checked GET "/images?type=snapshot&label_selector=$LABEL_KEY=$LABEL" \
                 | jq -r --arg keep "$IMAGE_ID" '.images[] | select((.id|tostring) != $keep) | .id'); do
        say "  deleting snapshot $old"
        checked DELETE "/images/$old" >/dev/null
    done
fi

step "done"
say "Snapshot id: $IMAGE_ID"
say ""
say "Check it before anything is sold from it:"
say "  HCLOUD_TOKEN=... $HERE/verify-snapshot.sh $IMAGE_ID"
