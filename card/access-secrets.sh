#!/bin/sh
# Gives GitHub what opens the cards in production: fingerprints of the passwords, and public keys. For the OWNER, on their own computer, each time that the passwords change.
#
#   sh access-secrets.sh <.env> <variable for root> <variable for analysis> <public keys> <owner/repository>...
#
# The passwords never leave this computer, and never appear: neither on the screen, nor in a file, nor in the list of the programs. GitHub
# receives two fingerprints (secrets CARD_ROOT_HASH and CARD_ANALYSIS_HASH), a date (variable CARD_ACCESS_DATE) and the public keys that open
# the SSH of root (variable CARD_SSH_KEYS). <public keys> is a file with one key ssh-ed25519 on each line.
#
# A password is a UUID of version 7: 74 random bits, and its date of creation, by which the old ones are found again. The same variable may
# be given twice. Needs gh, connected to the right account, and openssl 1.1.1 or later.
set -eu
[ $# -ge 5 ] || { sed -n '4p' "$0" >&2; exit 2; }
env=$1 root=$2 analysis=$3 keys=$4
shift 4
# Before the passwords are read: a private key given by mistake must not leave either.
if grep -vqE '^(#.*|ssh-ed25519 [A-Za-z0-9+/=]+( .*)?)?$' "$keys" || ! grep -q '^ssh-ed25519 ' "$keys"; then
    echo "$keys: only public keys ssh-ed25519 are accepted, one on each line" >&2
    exit 1
fi

# One reading: with 1Password, the file is a pipe, and each reading may ask for an authorization.
content=$(cat "$env")
# Only these two lines are used. The file is not run as a script: it holds other secrets, which this program has no reason to know.
value() {
    printf '%s\n' "$content" | awk -v name="$1" '
        { sub(/^export +/, "") }
        index($0, name "=") == 1 { text = substr($0, length(name) + 2); gsub(/^["\047]|["\047][ \t]*$/, "", text); print text; exit }'
}
# Answers no without showing what was wrong, except its name.
valid() {
    printf '%s' "$2" | grep -qE '^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$' ||
        { echo "$1: not found, or not a UUID of version 7 in small letters" >&2; exit 1; }
}
root_password=$(value "$root") analysis_password=$(value "$analysis")
valid "$root" "$root_password"
valid "$analysis" "$analysis_password"

# The first 48 bits are the milliseconds since 1970. They are a date, not a part of the secret: the 74 random bits are behind them.
created() {
    seconds=$((0x$(printf '%s' "$1" | cut -c 1-8,10-13) / 1000))
    # BSD (macOS), then GNU.
    date -u -r "$seconds" +%Y-%m-%d 2> /dev/null || date -u -d "@$seconds" +%Y-%m-%d
}
# By the standard input: a command line can be read by every program of the computer.
fingerprint() { printf '%s\n' "$1" | openssl passwd -6 -stdin; }
root_hash=$(fingerprint "$root_password") analysis_hash=$(fingerprint "$analysis_password")
case "$root_hash$analysis_hash" in '$6$'*'$6$'*) ;; *) echo "this openssl cannot make SHA-512 fingerprints" >&2; exit 1 ;; esac
dates="root $(created "$root_password"), analysis $(created "$analysis_password")"

for repository in "$@"; do
    printf '%s' "$root_hash" | gh secret set CARD_ROOT_HASH -R "$repository"
    printf '%s' "$analysis_hash" | gh secret set CARD_ANALYSIS_HASH -R "$repository"
    gh variable set CARD_ACCESS_DATE -R "$repository" --body "$dates"
    gh variable set CARD_SSH_KEYS -R "$repository" < "$keys"
    echo "$repository: $dates"
done
