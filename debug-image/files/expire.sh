#!/bin/sh
# Closes the card at the end of the intervention.
#
#   expire.sh check       answers 0 while the card may be open. Used by the units of SSH and of the tunnel before they start.
#   expire.sh apply       run every five minutes: closes everything once the date has passed.
#
# A Raspberry Pi without a battery starts with the date of its last stop, until a time server answers. The date is therefore only a help against
# a forgotten card; deleting the tunnel is what really ends an intervention.
set -eu
settings=/etc/debug-card
# No settings, or settings that are not a number: closed.
expires=$(cat "$settings/expires" 2>/dev/null || echo 0)
open() { [ "$(date +%s)" -lt "$expires" ]; }

case "${1:?check or apply}" in
    check) open ;;
    apply)
        if open || [ ! -d "$settings" ] || [ -e "$settings/closed" ]; then exit 0; fi
        # A session lives in a unit of its own: stopping the server would leave it open.
        systemctl stop debug-card-tunnel.service debug-card-ssh.service || true
        loginctl terminate-user debug || true
        # The program goes on: an instrument must not stop measuring because a date has passed.
        for name in tunnel-token ssh_host_ed25519_key authorized_keys; do
            [ ! -e "$settings/$name" ] || shred -u "$settings/$name"
        done
        touch "$settings/closed"
        echo "the intervention is over: SSH and the tunnel are closed, their keys erased"
        ;;
    *) echo "unknown action: $1" >&2; exit 2 ;;
esac
