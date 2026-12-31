#!/bin/sh
# Imports the settings of one intervention, written by `debug-card prepare` on the FAT partition, then erases them from there.
#
#   import.sh [archive]            (default: /boot/firmware/debug-card.tar)
#
# Two steps. The first one gives the access; the second one the configuration of the customer. When the second fails, the technician can still
# enter and see why, while the program stays stopped: with the default configuration, it would drive the outputs of the site with wrong values.
#
# A power cut at any moment only means that the step is done again.
set -eu
archive=${1:-/boot/firmware/debug-card.tar}
to=/etc/debug-card
network=/etc/NetworkManager/system-connections/debug-card.nmconnection
# Before any file: none of them may be readable by another user, even for an instant.
umask 077

# One value of the settings. Read as a text, never run as a script: the FAT partition can be changed by anybody who holds the card.
value() { sed -n "s/^$1=\([a-z0-9]*\)\$/\1/p" "$from/settings" | head -n 1; }

if [ -e "$archive" ]; then
    # /run is in memory: this copy of the secrets disappears by itself.
    from=$(mktemp -d /run/debug-card.XXXXXX)
    trap 'rm -rf "$from"' EXIT
    tar -xf "$archive" --no-same-owner -C "$from"
    [ "$(value format)" = 1 ] || { echo "settings of another version: make the card again" >&2; exit 1; }
    expires=$(value expires)
    [ "$expires" -gt 0 ] || { echo "no date of end" >&2; exit 1; }

    rm -rf "$to.new"
    mkdir "$to.new"
    echo "$expires" > "$to.new/expires"
    for name in ssh_host_ed25519_key ssh_host_ed25519_key.pub authorized_keys; do
        cp "$from/$name" "$to.new/$name"
    done
    [ ! -e "$from/tunnel-token" ] || cp "$from/tunnel-token" "$to.new/tunnel-token"
    # Only this computer, which is where the tunnel arrives, unless the technician works on site.
    if [ "$(value lan)" = yes ]; then address=0.0.0.0; else address=127.0.0.1; fi
    echo "ListenAddress $address" > "$to.new/listen.conf"
    mkdir "$to.new/client"
    cp "$from/config" "$to.new/client/config"
    [ ! -d "$from/data" ] || cp -R "$from/data" "$to.new/client/data"
    # sshd reads the list of the keys as the user who enters. It holds nothing secret.
    chmod 755 "$to.new"
    chmod 644 "$to.new/authorized_keys"

    if [ -e "$from/network.nmconnection" ]; then
        # NetworkManager refuses a file that somebody else can read.
        install -m 0600 "$from/network.nmconnection" "$network"
    else
        rm -f "$network"
    fi
    rm -rf "$to"
    mv "$to.new" "$to"
    # On the card before the originals disappear.
    sync

    # Overwritten first. A card may keep former blocks: this protects from a curious person, not from a laboratory. The tunnel must be deleted
    # at the end of the intervention for this reason too.
    shred -u "$archive"
    sync
    echo "access imported"
fi

if [ -d "$to/client" ]; then
    # Written by the product, the only one that knows its files.
    /usr/local/lib/debug-card/apply-config.sh "$to/client/config" "$to/client/data"
    sync
    rm -rf "$to/client"
    echo "configuration imported"
fi
