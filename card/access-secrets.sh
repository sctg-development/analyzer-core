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

# Before the passwords too: the openssl of macOS cannot do it, and its message would come after the authorization of 1Password.
case "$(printf 'test\n' | openssl passwd -6 -stdin 2> /dev/null)" in
    '$6$'*) ;;
    *) echo "$(command -v openssl): this openssl cannot make SHA-512 fingerprints, install openssl 1.1.1 or later" >&2; exit 1 ;;
esac

# One reading: with 1Password, the file is a pipe, and each reading may ask for an authorization.
content=$(cat "$env")
[ -n "$content" ] || { echo "$env: nothing was read. Unlock 1Password, accept its request, then start again" >&2; exit 1; }
# Only these two lines are used. The file is not run as a script: it holds other secrets, which this program has no reason to know.
# Accepted around the value: spaces, quotes, a comment after it, an end of line of Windows. Status 3: no line has this name.
value() {
    printf '%s\n' "$content" | awk -v name="$1" '
        { sub(/\r$/, ""); sub(/^[ \t]*(export[ \t]+)?/, "") }
        index($0, name) == 1 && substr($0, length(name) + 1) ~ /^[ \t]*=/ {
            text = substr($0, length(name) + 1); sub(/^[ \t]*=[ \t]*/, "", text)
            quote = substr(text, 1, 1)
            if (quote == "\"" || quote == "\047") { text = substr(text, 2); end = index(text, quote); if (end) text = substr(text, 1, end - 1) }
            else sub(/[ \t]+#.*$/, "", text)
            gsub(/^[ \t]+|[ \t]+$/, "", text)
            found = 1; print text; exit }
        END { if (!found) exit 3 }'
}
# Says what is wrong in the form, never the value: the number of characters and the version are enough to find a wrong line.
# Capital letters are accepted and kept: the password is what is typed on the keyboard, exactly as it is stored.
valid() {
    printf '%s' "$2" | grep -qE '^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-7[0-9a-fA-F]{3}-[89abAB][0-9a-fA-F]{3}-[0-9a-fA-F]{12}$' && return
    if [ -z "$2" ]; then reason="the line exists, but its value is empty"
    elif printf '%s' "$2" | grep -qE '^[0-9a-fA-F]{8}(-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}$'; then
        reason="a UUID of version $(printf '%s' "$2" | cut -c 15), version 7 is needed: its date finds an old password again"
    else reason="not a UUID, ${#2} characters instead of 36"; fi
    echo "$1: $reason" >&2
    exit 1
}
absent() { echo "$1: no line of $env has this name" >&2; exit 1; }
root_password=$(value "$root") || absent "$root"
analysis_password=$(value "$analysis") || absent "$analysis"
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
dates="root $(created "$root_password"), analysis $(created "$analysis_password")"

for repository in "$@"; do
    printf '%s' "$root_hash" | gh secret set CARD_ROOT_HASH -R "$repository"
    printf '%s' "$analysis_hash" | gh secret set CARD_ANALYSIS_HASH -R "$repository"
    gh variable set CARD_ACCESS_DATE -R "$repository" --body "$dates"
    gh variable set CARD_SSH_KEYS -R "$repository" < "$keys"
    echo "$repository: $dates"
done
