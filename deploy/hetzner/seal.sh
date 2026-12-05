#!/bin/sh
# Make a baked machine safe to snapshot, then stop it.
#
# Everything here exists because a snapshot copies the whole disk, including
# the three things that must never be the same on two machines we sold:
#
#   1. the sshd host keys — without this, every machine we ever sell presents
#      the same host key, and any customer could impersonate any other
#      machine to any other customer's control plane;
#   2. the build key in authorized_keys — leaving it means whoever ran the
#      build can ssh into every machine sold from the image, for ever;
#   3. the machine id — systemd's identity, used by journald and by anything
#      that keys on it.
#
# This is the last thing that can reach the machine over ssh: it removes the
# key it arrived on. Nothing after it can be interactive, so it powers off
# itself rather than leaving that to the caller.
set -eu

step() { printf '\n== %s\n' "$*"; }

[ "$(id -u)" -eq 0 ] || { printf 'error: seal.sh runs as root\n' >&2; exit 1; }

step "sshd host keys"
# Removed, not regenerated: cloud-init's ssh module and the ssh package's own
# ssh-keygen unit both make a fresh set when none is there, and which of them
# gets there first does not matter. `build-snapshot.sh` proves it worked by
# fingerprinting two machines restored from the finished snapshot.
rm -f /etc/ssh/ssh_host_*
ls /etc/ssh/ssh_host_* >/dev/null 2>&1 && { printf 'error: host keys are still here\n' >&2; exit 1; }
printf '  /etc/ssh/ssh_host_* removed\n'

step "machine id"
: > /etc/machine-id
rm -f /var/lib/dbus/machine-id

step "logs, caches and history"
cloud-init clean --logs --seed >/dev/null 2>&1 || cloud-init clean --logs >/dev/null 2>&1 || true
apt-get clean
rm -rf /var/lib/apt/lists/*
journalctl --rotate >/dev/null 2>&1 || true
journalctl --vacuum-time=1s >/dev/null 2>&1 || true
find /var/log -type f -exec truncate -s 0 {} + 2>/dev/null || true
rm -f /var/log/wtmp /var/log/btmp /var/log/lastlog
rm -rf /tmp/* /var/tmp/* 2>/dev/null || true

# Random seeds are per machine, like the host keys.
rm -f /var/lib/systemd/random-seed

step "shell history"
for home in /root /home/*; do
    [ -d "$home" ] || continue
    rm -f "$home/.bash_history" "$home/.sh_history" "$home/.viminfo"
done

step "the key this arrived on"
# After this line there is no way back in, which is why the poweroff is here.
for home in /root /home/*; do
    [ -d "$home/.ssh" ] || continue
    rm -f "$home/.ssh/authorized_keys" "$home/.ssh/authorized_keys2"
done
printf '  authorized_keys removed from every home\n'

step "sealed; powering off"
sync
# Detached, so sshd can still write the exit status before it goes.
(sleep 2; systemctl poweroff --no-block || poweroff -f) >/dev/null 2>&1 &
exit 0
