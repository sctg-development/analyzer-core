#!/bin/sh
# Writes the access of the cards in a folder, for payload.sh. Run by the CI of a product.
#
#   sh access-folder.sh <folder> <release or test>
#
# release   takes CARD_ROOT_HASH, CARD_ANALYSIS_HASH, CARD_ACCESS_DATE and CARD_SSH_KEYS, set by access-secrets.sh. Stops when one is missing:
#           a card that nobody can open would only be found on the day when it must be repaired.
# test      makes an access that nobody knows, so that the image of a pull request is checked in the same way. It is never published.
set -eu
folder=${1:?folder}
kind=${2:?release or test}
mkdir -p "$folder"
case "$kind" in
    release)
        # The names of the missing ones only. ":-": GitHub gives an empty text for a secret that does not exist.
        for name in CARD_ROOT_HASH CARD_ANALYSIS_HASH CARD_ACCESS_DATE CARD_SSH_KEYS; do
            eval "[ -n \"\${$name:-}\" ]" || { echo "$name is not set: see docs/card.md of analyzer-core" >&2; exit 1; }
        done
        ;;
    test)
        unknown() { head -c 30 /dev/urandom | base64 | openssl passwd -6 -stdin; }
        CARD_ROOT_HASH=$(unknown) CARD_ANALYSIS_HASH=$(unknown)
        CARD_ACCESS_DATE="test, known by nobody"
        # The private half is erased with this folder.
        work=$(mktemp -d)
        ssh-keygen -q -t ed25519 -N '' -C test -f "$work/key"
        CARD_SSH_KEYS=$(cat "$work/key.pub")
        rm -r "$work"
        ;;
    *) echo "unknown kind: $kind" >&2; exit 2 ;;
esac
printf '%s\n' "$CARD_ROOT_HASH" > "$folder/root.hash"
printf '%s\n' "$CARD_ANALYSIS_HASH" > "$folder/analysis.hash"
printf '%s\n' "$CARD_ACCESS_DATE" > "$folder/date"
printf '%s\n' "$CARD_SSH_KEYS" > "$folder/authorized_keys"
