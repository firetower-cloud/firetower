#!/bin/sh
# Install a Firetower worker on this machine.
#
#   curl -fsSL https://usefiretower.com/worker.sh | sh
#
# Puts one binary in ~/.firetower/worker/bin, and nothing anywhere else. No
# sudo for that; sudo only for the packages the machine is missing, and only
# after saying which and asking. Nothing on the machine is changed that this
# script did not name first.
#
# What a worker needs: git, tmux, a POSIX shell, curl and tar — and an sshd,
# because that is how Firetower reaches it. Agents are fetched by the worker
# itself, as standalone binaries; nothing else has to be installed for them.
#
# Options, all optional:
#   --authorize KEY   add Firetower's public key to ~/.ssh/authorized_keys
#   --version X.Y.Z   this release rather than general access
#   --from FILE       a worker tarball to install instead of downloading;
#                     `-` reads it from stdin (the control plane uses this)
#   --agent NAME      also fetch an agent: claude-code or codex
#   --yes             install missing packages without asking
#   --skip-packages   never install packages: report them and carry on with
#                     the worker (the control plane uses this — it does not
#                     run sudo on your machine). Stops, naming the command
#                     that fixes it, if curl or tar is missing: those two are
#                     what this script itself downloads and unpacks with.
#
# The same script runs over ssh when you press "Install the worker" in
# Firetower, so what happens there is exactly what happens here.
set -eu

# Over ssh this runs with the daemon's own PATH, which has nothing the account
# installed on it — not Homebrew, not /usr/local. Look where package managers
# put things, so a `brew` that is there is found, and a `tmux` just installed
# is found by the check that follows.
PATH="$PATH:/opt/homebrew/bin:/opt/homebrew/sbin:/usr/local/bin:/usr/local/sbin:$HOME/.local/bin"
export PATH

# Releases are tagged `firetower-v<version>`. `worker-latest` is a rolling
# release of its own, because GitHub's own "latest" is whichever package
# released last and may hold no worker at all.
#
# **It holds the general-access worker**, and a promotion is the only thing
# that moves it. So an unpinned run of this script installs general access —
# which is what the install documentation's one-liner has to mean, because a
# worker newer than its control plane is refused and the control plane running
# general access is the common case. It was the newest build until #459, which
# was the same thing only while there was one channel.
RELEASES="${FIRETOWER_RELEASES:-https://github.com/firetower-cloud/firetower/releases}"
ROOT="${FIRETOWER_WORKER_ROOT:-$HOME/.firetower/worker}"
BIN="$ROOT/bin"

VERSION=""
FROM=""
AUTHORIZE=""
AGENT=""
YES=0
SKIP_PACKAGES=0

say()  { printf '%s\n' "$*"; }
warn() { printf 'warning: %s\n' "$*" >&2; }
die()  { printf 'error: %s\n' "$*" >&2; exit 1; }

while [ $# -gt 0 ]; do
    case "$1" in
        --authorize) [ $# -ge 2 ] || die "--authorize needs a key"; AUTHORIZE="$2"; shift 2 ;;
        --version)   [ $# -ge 2 ] || die "--version needs a version"; VERSION="${2#v}"; shift 2 ;;
        --from)      [ $# -ge 2 ] || die "--from needs a file, or -"; FROM="$2"; shift 2 ;;
        --agent)     [ $# -ge 2 ] || die "--agent needs a name"; AGENT="$2"; shift 2 ;;
        --yes|-y)    YES=1; shift ;;
        --skip-packages) SKIP_PACKAGES=1; shift ;;
        -h|--help)   sed -n '2,27p' "$0" 2>/dev/null || say "see https://usefiretower.com/docs"; exit 0 ;;
        *)           die "unknown option: $1" ;;
    esac
done

# ── what this machine is ─────────────────────────────────────────────

case "$(uname -s)" in
    Darwin) OS=darwin ;;
    Linux)  OS=linux ;;
    MINGW*|MSYS*|CYGWIN*) die "Windows is not a worker platform. Install into WSL2, which is Linux from here on." ;;
    *) die "no worker is published for $(uname -s)" ;;
esac
case "$(uname -m)" in
    arm64|aarch64) ARCH=arm64 ;;
    x86_64|amd64)  ARCH=x86_64 ;;
    *) die "no worker is published for $OS on $(uname -m)" ;;
esac
ASSET="firetower-worker-$OS-$ARCH.tar.gz"

if [ "$(id -u)" -eq 0 ] && [ -n "${SUDO_USER:-}" ] && [ "$SUDO_USER" != "root" ]; then
    die "do not run this with sudo: the worker installs into the account's own home, and Firetower connects as that account. Run it as $SUDO_USER."
fi

# ── the package manager, and what is missing ─────────────────────────

PM=""
for candidate in brew apt-get dnf yum pacman apk zypper; do
    if command -v "$candidate" >/dev/null 2>&1; then PM="$candidate"; break; fi
done

# What goes in front of the package manager. Root already has the privilege
# sudo would ask for, and a freshly created cloud VM is root with no sudo
# installed at all, so naming one there is what killed the install. Anybody
# who is not root gets `sudo`, exactly as before. The trailing space is part
# of the value: empty leaves `apt-get`, set leaves `sudo apt-get`.
SUDO="sudo "
if [ "$(id -u)" -eq 0 ]; then SUDO=""; fi

# How to install packages with whatever this machine has. Printed before it is
# run, and never run without a yes.
install_line() {
    case "$PM" in
        brew)    say "brew install $*" ;;
        apt-get) say "${SUDO}apt-get update && ${SUDO}apt-get install -y $*" ;;
        dnf)     say "${SUDO}dnf install -y $*" ;;
        yum)     say "${SUDO}yum install -y $*" ;;
        pacman)  say "${SUDO}pacman -S --noconfirm $*" ;;
        apk)     say "${SUDO}apk add $*" ;;
        zypper)  say "${SUDO}zypper install -y $*" ;;
        # Nothing to offer, and saying nothing at all is what printed the
        # sshd warning as a bare " && systemctl enable --now ssh". A status
        # the caller can test is the whole point: an empty `case` returns 0,
        # so the `|| say` beside each call never fired.
        *)       return 1 ;;
    esac
}

MISSING=""
for tool in git tmux curl tar; do
    command -v "$tool" >/dev/null 2>&1 || MISSING="$MISSING $tool"
done
MISSING="${MISSING# }"

# What this script itself cannot do without: fetching and unpacking. git and
# tmux are the worker's business and can arrive later; these two cannot.
NEEDED_HERE=""
if [ -z "$FROM" ]; then
    command -v curl >/dev/null 2>&1 || NEEDED_HERE="$NEEDED_HERE curl"
fi
command -v tar >/dev/null 2>&1 || NEEDED_HERE="$NEEDED_HERE tar"

# The one "yes" this script ever asks for. Read from the terminal rather than
# stdin, because stdin is this script when it arrives through curl.
ask() {
    if [ "$YES" -eq 1 ]; then return 0; fi
    # `-r /dev/tty` is true over ssh too; only opening it says whether there
    # is a terminal on the other end.
    if ( exec < /dev/tty ) 2>/dev/null; then
        printf '%s [y/N] ' "$1"
        read -r answer < /dev/tty || answer=""
        case "$answer" in y|Y|yes|YES) return 0 ;; esac
        return 1
    fi
    say "(no terminal to ask on)"
    return 1
}

if [ -n "$MISSING" ] && [ "$SKIP_PACKAGES" -eq 1 ]; then
    say "This machine is missing: $MISSING"
    if [ -n "$NEEDED_HERE" ]; then
        # A refusal, not an install: --skip-packages means never, and the
        # caller that passes it is the control plane, which does not run sudo
        # on your machine. So the refusal has to be enough to fix the machine
        # in one go — every tool it is short of and the command for them, in
        # the `die` itself, because a command that failed over ssh gives the
        # control plane only its stderr, and whoever installs just the one
        # tool named here is asked for git and tmux on the next run.
        # shellcheck disable=SC2086 # one argument per package is the point
        line="$(install_line $MISSING)" || line=""
        if [ -n "$line" ]; then
            fix="$(printf 'Install what this machine is missing, then run this again:\n  %s' "$line")"
        else
            fix="Install $MISSING and run this again."
        fi
        die "cannot install the worker without${NEEDED_HERE}, and --skip-packages installs nothing. $fix"
    fi
    say "Not installing packages; the worker will report them."
elif [ -n "$MISSING" ]; then
    say "This machine is missing: $MISSING"
    if [ "$OS" = darwin ] && [ -z "$PM" ]; then
        say "Homebrew is not installed, and that is how tmux gets onto a Mac."
        say "Install it from https://brew.sh, then run this again — or install"
        say "$MISSING another way and run this again."
        die "missing: $MISSING"
    fi
    if [ -z "$PM" ]; then
        die "no package manager was found. Install $MISSING and run this again."
    fi
    # shellcheck disable=SC2086 # one argument per package is the point
    line="$(install_line $MISSING)"
    say "To install: $line"
    if ask "Run it now?"; then
        sh -c "$line" || die "installing $MISSING failed. Install it by hand and run this again."
    else
        die "install $MISSING and run this again, or pass --yes to let this script do it."
    fi
    for tool in $MISSING; do
        command -v "$tool" >/dev/null 2>&1 || die "$tool is still not on PATH after installing it"
    done
fi

# ── the worker itself ────────────────────────────────────────────────

TMP="$(mktemp -d 2>/dev/null || mktemp -d -t firetower)"
trap 'rm -rf "$TMP"' EXIT INT TERM

if [ "$FROM" = "-" ]; then
    cat > "$TMP/$ASSET"
    [ -s "$TMP/$ASSET" ] || die "nothing arrived on stdin"
elif [ -n "$FROM" ]; then
    [ -f "$FROM" ] || die "no such file: $FROM"
    cp "$FROM" "$TMP/$ASSET"
else
    if [ -n "$VERSION" ]; then
        base="$RELEASES/download/firetower-v$VERSION"
        which="$VERSION"
        release="firetower-v$VERSION"
    else
        base="$RELEASES/download/worker-latest"
        which="general access"
        release="worker-latest"
    fi
    # `${ARCH}`, braced, because the ellipsis is multibyte and follows the
    # variable with nothing in between. A shell whose locale it does not
    # recognise — bash 3.2 on a Mac handed `LC_CTYPE=C.UTF-8`, which is what a
    # Linux control plane forwards over ssh — reads the first byte of the
    # ellipsis as part of the name, and `set -u` then kills the install with
    # `ARCH?: unbound variable`. Found while testing the rolling release.
    say "Fetching firetower-worker ($which) for $OS ${ARCH}…"

    # **Two failures with two different answers**, told apart so that the
    # person reading one is not asked to work out which it was:
    #
    #   the release has no worker for this shape — nothing about the machine
    #   is wrong and nothing done on it will help;
    #
    #   the machine could not get to the release.
    #
    # This message is what the control plane shows when somebody presses
    # "Install the worker": `install.rs` runs this script over ssh and the
    # `die` below is the whole of what the product can say about it. It used
    # to be one line asking *is there a release for this version, and is this
    # machine online?* — a question, put to the one person who cannot answer
    # it. firetower-v0.94.0 to v0.95.2 were cut with no worker assets at all
    # (see `release.yml`'s `worker-release`), so for four days every install
    # on every platform ended in that question.
    #
    # **`rc` decides, and `code` only describes.** `%{http_code}` is `000` for
    # every scheme that has no status line, so a `file://` fetch that worked
    # perfectly reports `000` — and a first version of this read the code
    # alone and called that unreachable, which reddened five subtests of
    # `promote-shape.test.mjs`. Its harness serves the rolling release over
    # `file://`, which is the one place the whole published chain is run. So:
    # did curl manage the transfer, and only then, what did the server say
    # about it.
    #
    # `-f` is what makes `rc` answer the first question on its own: without
    # it curl exits 0 on a 404, having written the error page into the file.
    # With it, a 404 is a non-zero exit and `-w` still reports the code.
    rc=0
    code="$(curl -fsSL --retry 3 -o "$TMP/$ASSET" -w '%{http_code}' "$base/$ASSET" 2>"$TMP/curl.err")" || rc=$?
    if [ "$rc" -ne 0 ]; then
        rm -f "$TMP/$ASSET"
        if [ "$code" = 404 ]; then
            die "$release published no $ASSET. Nothing on this machine needs fixing. Pass --version with a release that has one."
        fi
        said="$(tr '\n' ' ' < "$TMP/curl.err" 2>/dev/null | sed 's/  */ /g; s/^ *//; s/ *$//')"
        [ -n "$said" ] || said="curl exited $rc"
        die "could not download $ASSET from $base ($said). Check that this machine can reach it."
    fi
    if curl -fsSL --retry 3 -o "$TMP/SHA256SUMS" "$base/SHA256SUMS" 2>/dev/null; then
        expected="$(grep " $ASSET\$" "$TMP/SHA256SUMS" | cut -d' ' -f1 || true)"
        if command -v sha256sum >/dev/null 2>&1; then
            actual="$(sha256sum "$TMP/$ASSET" | cut -d' ' -f1)"
        else
            actual="$(shasum -a 256 "$TMP/$ASSET" | cut -d' ' -f1)"
        fi
        [ -n "$expected" ] || die "$ASSET is not listed in the release's SHA256SUMS"
        [ "$actual" = "$expected" ] || die "$ASSET did not match its published checksum"
    else
        warn "the release has no SHA256SUMS; installing without verifying"
    fi
fi

tar -xzf "$TMP/$ASSET" -C "$TMP" || die "$ASSET is not a tarball this tar can read"
[ -f "$TMP/firetower-worker" ] || die "the tarball had no firetower-worker in it"

# Into place through a temporary name, so a copy that stops half way leaves
# nothing that looks like a worker.
mkdir -p "$BIN"
mv "$TMP/firetower-worker" "$BIN/.incoming"
chmod 755 "$BIN/.incoming"
mv "$BIN/.incoming" "$BIN/firetower-worker"

installed="$("$BIN/firetower-worker" --version 2>/dev/null || true)"
[ -n "$installed" ] || die "$BIN/firetower-worker does not run on this machine"
say "Installed $installed to $BIN"

# ── the key, and the agent ───────────────────────────────────────────

if [ -n "$AUTHORIZE" ]; then
    mkdir -p "$HOME/.ssh"
    chmod 700 "$HOME/.ssh"
    touch "$HOME/.ssh/authorized_keys"
    chmod 600 "$HOME/.ssh/authorized_keys"
    if grep -qF -- "$AUTHORIZE" "$HOME/.ssh/authorized_keys"; then
        say "Firetower's key is already in ~/.ssh/authorized_keys"
    else
        printf '%s\n' "$AUTHORIZE" >> "$HOME/.ssh/authorized_keys"
        say "Authorised Firetower's key for $(id -un)"
    fi
fi

if [ -n "$AGENT" ]; then
    say "Fetching ${AGENT}…"
    "$BIN/firetower-worker" agents add "$AGENT" || die "fetching $AGENT failed"
fi

# ── can Firetower get in? ────────────────────────────────────────────

sshd_running() {
    if [ "$OS" = darwin ]; then
        launchctl print system/com.openssh.sshd >/dev/null 2>&1
    else
        { command -v systemctl >/dev/null 2>&1 && { systemctl is-active --quiet ssh || systemctl is-active --quiet sshd; }; } \
            || pgrep -x sshd >/dev/null 2>&1
    fi
}

if ! sshd_running; then
    if [ "$OS" = darwin ]; then
        warn "Remote Login is off, so Firetower cannot reach this Mac. Turn it on in"
        warn "System Settings → General → Sharing → Remote Login, or: sudo systemsetup -setremotelogin on"
    else
        warn "no sshd is running, so Firetower cannot reach this machine."
        warn "$(install_line openssh-server 2>/dev/null || say 'install openssh-server') && ${SUDO}systemctl enable --now ssh"
    fi
fi

# ── the verdict ──────────────────────────────────────────────────────

say ""
if [ -n "$AGENT" ]; then
    "$BIN/firetower-worker" doctor --agent "$AGENT" || true
else
    "$BIN/firetower-worker" doctor || true
fi
say ""
say "Add this machine in Firetower: Compute → Add a machine → $(id -un)@$(hostname 2>/dev/null || say this-machine)"
