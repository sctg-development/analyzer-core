#!/bin/sh
# Prepares a card like a technician, to check afterwards that the image accepts it. Runs on the computer that made the image.
#
#   sh prepare-test.sh <payload> <debug image.img.xz> <configuration> <card.img.xz>
#
# Then: raspberry-image.sh check <payload> <card.img.xz>. The keys and the token are made here and open nothing. The card must never be
# published: it is only an artifact of the test.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
payload=${1:?folder of the payload}
image=${2:?debug image}
config=${3:?configuration of the product}
card=${4:?card to create}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# check.sh enters the card with the private half.
mkdir -p "$payload/test" "$(dirname "$card")"
ssh-keygen -q -t ed25519 -N '' -C test -f "$payload/test/key"
# The shape of a token. In two pieces: a complete one would alert the tools that look for lost secrets.
printf 'eyJ%s\n' "$(head -c 90 /dev/urandom | base64 -w0 | tr -d '+/=')" > "$work/token"
# A file that no product knows: it only has to arrive.
mkdir -p "$work/data"
echo '{"note": "test of the debug card"}' > "$work/data/debug-card-test.json"
cargo run --release --locked --quiet --manifest-path "$here/../Cargo.toml" -p debug-card -- prepare --image "$image" --config "$config" \
    --data "$work/data" --ssh-key "$payload/test/key.pub" --tunnel "$work/token" --network dhcp --expires 1d --output "$work/card.img"
# Fast rather than small: this file is read once.
xz -0 -T0 -c "$work/card.img" > "$card"
