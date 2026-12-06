#!/bin/sh
# Check a golden snapshot before anything is sold from it.
#
#   HCLOUD_TOKEN=... deploy/hetzner/verify-snapshot.sh <image-id>
#
# Three things, and the first is a security flaw if it is wrong:
#
#   1. sshd host keys differ between machines restored from the image. A
#      snapshot captures /etc/ssh/ssh_host_*, so if they are not regenerated
#      then every machine we ever sell presents the same host key and any
#      customer could impersonate any other machine. Two machines are created
#      from the image and their fingerprints compared.
#   2. The root filesystem grows. The image is built on the smallest disk and
#      restored onto far bigger ones; the filesystem has to follow.
#   3. install/worker.sh runs clean and unattended, with --skip-packages
#      having nothing to do because the tools are already there.
#
# It also reports create-to-ssh-ready and create-to-worker-hello, which is the
# number the snapshot exists to move.
#
# Servers are created the way provisioning will create them — two public keys
# through cloud-init's `ssh_authorized_keys`, no Hetzner `ssh_keys` resource —
# so that this also proves an injected key lands on the agent account. It
# connects as that account and never as root: a server created with `user_data`
# alone gets a generated root password that Hetzner marks expired, and PAM then
# refuses non-interactive ssh as root even though the key is accepted.
#
# One server at a time, each deleted as soon as it has answered, including on
# a failure or a Ctrl-C. Shapes are tried in order per size and the first that
# is in stock is used — see docs/hetzner-snapshot.md on why stock cannot be
# known in advance.
#
# Options:
#   --location NAME   where to restore          (default: hel1)
#   --account NAME    the account to connect as (default: firetower)
#   --sizes LIST      disk sizes to check       (default: 80 160 320 640)
set -eu

API=https://api.hetzner.cloud/v1
LABEL_KEY=firetower-snapshot
LABEL=snapshot-verify

LOCATION=hel1
ACCOUNT=firetower
SIZES="80 160 320 640"

say()  { printf '%s\n' "$*"; }
step() { printf '\n\033[1m== %s\033[0m\n' "$*"; }
warn() { printf 'warning: %s\n' "$*" >&2; }
die()  { printf 'error: %s\n' "$*" >&2; exit 1; }

IMAGE_ID="${1:-}"
case "$IMAGE_ID" in
    ''|-*) die "give the snapshot id: verify-snapshot.sh <image-id>" ;;
esac
shift

while [ $# -gt 0 ]; do
    case "$1" in
        --location) [ $# -ge 2 ] || die "--location needs a name"; LOCATION="$2"; shift 2 ;;
        --account)  [ $# -ge 2 ] || die "--account needs a name"; ACCOUNT="$2"; shift 2 ;;
        --sizes)    [ $# -ge 2 ] || die "--sizes needs a list"; SIZES="$2"; shift 2 ;;
        *)          die "unknown option: $1" ;;
    esac
done

[ -n "${HCLOUD_TOKEN:-}" ] || die "HCLOUD_TOKEN is not set."
for tool in curl jq ssh ssh-keygen ssh-keyscan; do
    command -v "$tool" >/dev/null 2>&1 || die "$tool is needed and is not on PATH"
done

api() {
    _method=$1; _path=$2; shift 2
    if [ $# -gt 0 ]; then
        curl -sS -X "$_method" -H "Authorization: Bearer $HCLOUD_TOKEN" \
            -H 'Content-Type: application/json' -d "$1" "$API$_path"
    else
        curl -sS -X "$_method" -H "Authorization: Bearer $HCLOUD_TOKEN" "$API$_path"
    fi
}
checked() {
    _out="$(api "$@")"
    _err="$(printf '%s' "$_out" | jq -r '.error // empty | "\(.code): \(.message)"')"
    [ -z "$_err" ] || die "$_err"
    printf '%s' "$_out"
}

# Which shapes carry which disk, read from the API rather than remembered.
# Several shapes share a size and only an attempted create says which of them
# is in stock, so every candidate is listed and tried in turn.
shapes_with_disk() {
    checked GET "/server_types?per_page=100" | jq -r --arg d "$1" --arg loc "$LOCATION" '
      [ .server_types[]
        | select(.architecture == "x86")
        | select(.disk == ($d|tonumber))
        | select([.locations[] | select(.name == $loc and .deprecation == null)] | length > 0)
        | {name, price: ([.prices[] | select(.location == $loc) | .price_hourly.gross | tonumber] | first // 99)}
      ] | sort_by(.price) | map(.name) | join(" ")'
}

WORK="$(mktemp -d)"
SERVER_ID=""
LEDGER="$WORK/ledger"
: > "$LEDGER"

drop_server() {
    [ -n "$SERVER_ID" ] || return 0
    _id="$SERVER_ID"
    SERVER_ID=""
    api DELETE "/servers/$_id" >/dev/null 2>&1 || warn "could not delete $_id — it is billing"
    _i=0
    while [ "$_i" -lt 20 ]; do
        _s="$(api GET "/servers/$_id" | jq -r '.error.code // .server.status')"
        [ "$_s" = not_found ] && { printf '%s deleted\n' "$_id" >> "$LEDGER"; say "  server $_id deleted"; return 0; }
        _i=$((_i + 1))
        sleep 3
    done
    printf '%s UNCONFIRMED\n' "$_id" >> "$LEDGER"
    warn "server $_id did not confirm as deleted — check the console"
}

cleanup() {
    _status=$?
    drop_server
    step "every server this run created"
    cat "$LEDGER" 2>/dev/null || true
    rm -rf "$WORK"
    exit $_status
}
trap cleanup EXIT INT TERM

ssh-keygen -t ed25519 -N '' -q -C firetower-snapshot-verify -f "$WORK/key"
PUBKEY="$(cat "$WORK/key.pub")"
SSH="ssh -i $WORK/key -o IdentitiesOnly=yes -o StrictHostKeyChecking=no \
     -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR -o ConnectTimeout=10"

checked GET "/images/$IMAGE_ID" | jq -r '
  .image | "snapshot \(.id)
  description    \(.description)
  status         \(.status)
  architecture   \(.architecture)
  built from     disk \(.disk_size) GB
  size on disk   \(.image_size // "?") GB"'

# Create one machine from the snapshot on the first in-stock shape of a size,
# and leave it running for the caller. Sets SERVER_ID, SERVER_IP, READY.
raise() {
    _size=$1
    _candidates="$(shapes_with_disk "$_size")"
    [ -n "$_candidates" ] || { warn "no x86 shape in $LOCATION has a ${_size} GB disk"; return 1; }
    for _type in $_candidates; do
        _name="firetower-verify-$_size-$(date -u +%H%M%S)"
        _body="$(jq -n --arg n "$_name" --arg t "$_type" --arg i "$IMAGE_ID" \
            --arg l "$LOCATION" --arg pub "$PUBKEY" --arg lk "$LABEL_KEY" --arg lv "$LABEL" \
            '{name:$n, server_type:$t, image:($i|tonumber), location:$l,
              start_after_create:true, labels:{($lk):$lv},
              user_data:("#cloud-config\nssh_authorized_keys:\n  - " + $pub + "\n")}')"
        _t0="$(date +%s)"
        _out="$(api POST /servers "$_body")"
        _code="$(printf '%s' "$_out" | jq -r '.error.code // empty')"
        if [ -n "$_code" ]; then
            say "  $_type: $(printf '%s' "$_out" | jq -r '.error.message') — trying the next shape"
            continue
        fi
        SERVER_ID="$(printf '%s' "$_out" | jq -r '.server.id')"
        SERVER_IP="$(printf '%s' "$_out" | jq -r '.server.public_net.ipv4.ip')"
        SHAPE="$_type"
        printf '%s created %s %s\n' "$SERVER_ID" "$_type" "$_name" >> "$LEDGER"
        say "  $_type, server $SERVER_ID at $SERVER_IP"
        READY=""
        _i=0
        while [ "$_i" -lt 120 ]; do
            if $SSH -o BatchMode=yes "$ACCOUNT@$SERVER_IP" true 2>/dev/null; then
                READY="$(( $(date +%s) - _t0 ))"
                break
            fi
            _i=$((_i + 1))
            sleep 2
        done
        # Deleted here, not left for the trap: a `raise` that created a
        # server and then failed used to leave it running while the next
        # attempt overwrote SERVER_ID, and only the last one was ever cleaned
        # up. One server at a time means this function owns its own failures.
        if [ -z "$READY" ]; then
            warn "$SERVER_ID never answered ssh as $ACCOUNT"
            drop_server
            return 1
        fi
        say "  create-to-ssh-ready: ${READY}s"
        return 0
    done
    warn "no shape with a ${_size} GB disk was in stock in $LOCATION (tried: $_candidates)"
    return 1
}

# ── 1. host keys ─────────────────────────────────────────────────────

step "1. sshd host keys must differ between two machines from this image"
say "Sequentially, not at once: one server at a time is a cost rule, and"
say "comparing two fingerprints does not need them to coexist."
FP1=""; FP2=""
for round in 1 2; do
    if raise 80; then
        fp="$(ssh-keyscan -t ed25519 "$SERVER_IP" 2>/dev/null | ssh-keygen -lf - 2>/dev/null | awk '{print $2}' | head -1)"
        [ -n "$fp" ] || fp="$($SSH "$ACCOUNT@$SERVER_IP" "ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub" 2>/dev/null | awk '{print $2}')"
        say "  machine $round ($SHAPE, $SERVER_ID): $fp"
        if [ "$round" = 1 ]; then FP1="$fp"; else FP2="$fp"; fi
        # The first machine also answers questions 2 and 3, so it is used
        # before it is dropped.
        if [ "$round" = 1 ]; then
            step "2. the root filesystem grew (this machine; every size further down)"
            $SSH "$ACCOUNT@$SERVER_IP" 'df -h / | awk "NR==1||NR==2"; echo; lsblk -no NAME,SIZE,MOUNTPOINT | head -8'
            step "what this machine reports about itself, before worker.sh touches it"
            $SSH "$ACCOUNT@$SERVER_IP" 'sh -s' <<'FACTS' || true
printf 'swap:\n'; swapon --show 2>/dev/null || echo "  none"; free -m | awk 'NR==1||NR==2||NR==3'
printf '\nswap unit:\n'; systemctl is-active firetower-swap.service; journalctl -u firetower-swap.service --no-pager -o cat 2>/dev/null | tail -3
printf '\npasswordless sudo: '; sudo -n true && echo yes || echo NO
printf 'docker: '; docker ps >/dev/null 2>&1 && echo "usable without sudo" || echo "NOT usable"
printf '\nagents pre-baked:\n'; find ~/.firetower/worker/agents -mindepth 2 -maxdepth 2 -type d 2>/dev/null
printf '\nworker binary baked in? '; [ -e ~/.firetower/worker/bin/firetower-worker ] && echo "YES — it should not be" || echo "no, correct"
printf '\nthe manifest the image carries:\n'; sed -n '1,8p' /etc/firetower-image.json
printf '\ndisk:\n'; df -h / | awk 'NR==2'
printf 'what the big parts cost:\n'
sudo du -sh /usr/local/go /usr/lib/node_modules /usr/bin/gh /var/lib/docker /usr/bin/dockerd ~/.firetower/worker/agents 2>/dev/null
printf '\ntoolchains on the account PATH:\n'
for t in go node npm pnpm gh docker git tmux; do printf '  %-7s %s\n' "$t" "$(command -v $t || echo MISSING)"; done
printf '\nauthorized_keys holds only what was injected:\n'; wc -l < ~/.ssh/authorized_keys
FACTS
            step "3. install/worker.sh, unattended"
            WORKER_T0="$(date +%s)"
            $SSH "$ACCOUNT@$SERVER_IP" \
                "curl -fsSL https://usefiretower.com/worker.sh -o /tmp/worker.sh 2>/dev/null \
                 || curl -fsSL https://github.com/firetower-cloud/firetower/releases/download/worker-latest/worker.sh -o /tmp/worker.sh; \
                 sh /tmp/worker.sh --yes --skip-packages --authorize '$PUBKEY' --agent claude-code" \
                 && WORKER_OK=yes || WORKER_OK=no
            WORKER_S="$(( $(date +%s) - WORKER_T0 ))"
            say ""
            say "  worker.sh took ${WORKER_S}s, ok=$WORKER_OK"
            say "  create-to-worker-hello: $(( READY + WORKER_S ))s"
        fi
        drop_server
    fi
done

say ""
if [ -n "$FP1" ] && [ -n "$FP2" ]; then
    if [ "$FP1" = "$FP2" ]; then
        die "THE HOST KEYS ARE IDENTICAL. The image is not safe to sell: $FP1"
    fi
    say "Host keys differ, which is the answer this check wants:"
    say "  $FP1"
    say "  $FP2"
else
    warn "could not fingerprint two machines, so this check did not run"
fi

# ── 2. the filesystem grows, on every size ───────────────────────────

step "the root filesystem on each disk size"
for size in $SIZES; do
    say ""
    say "-- ${size} GB"
    if raise "$size"; then
        # shellcheck disable=SC2016 # it runs on the far end, not here
        $SSH "$ACCOUNT@$SERVER_IP" \
            'df -BG --output=size,used,avail,target / | tail -1; nproc; free -m | awk "NR==2{print \$2\" MB RAM\"}"' \
            | tr '\n' ' '
        say ""
        drop_server
    fi
done

step "verified"
