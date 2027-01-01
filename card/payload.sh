#!/bin/sh
# Adds to the payload of raspberry-image.sh what every card in production has. Runs on the computer that makes the image.
#
#   sh payload.sh <payload> <boot-screen> <picture.png> [access]
#
# <payload>      folder already made for the product, with its setup.sh and check.sh
# <boot-screen>  the program of this repository, built for the processor of the card
# <picture.png>  picture of the product for the external screen
# [access]       folder with authorized_keys, root.hash, analysis.hash and date, see docs/card.md. Without it, nobody can enter the card.
#
# Never for a debug image: there the messages of Linux must be seen, and the debug kit has its own way to enter.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
payload=${1:?folder of the payload}
program=${2:?program boot-screen}
picture=${3:?picture of the product}
access=${4:-}

mkdir "$payload/card"
cp "$here"/setup-*.sh "$here/check.sh" "$payload/card/"
cp -R "$here/files" "$payload/card/"
cp "$program" "$payload/card/boot-screen"
cp "$picture" "$payload/card/picture.png"
if [ -n "$access" ]; then
    mkdir "$payload/card/access"
    for name in authorized_keys root.hash analysis.hash date; do
        # An empty file is a secret that GitHub did not give, which it does not say.
        [ -s "$access/$name" ] || { echo "the access of the card is not complete: $name" >&2; exit 1; }
        cp "$access/$name" "$payload/card/access/"
    done
fi
# The scripts of the product stay as they are, and run first.
mv "$payload/setup.sh" "$payload/setup-product.sh"
mv "$payload/check.sh" "$payload/check-product.sh"
printf '#!/bin/sh\nset -eu\ncd /run/payload\nsh ./setup-product.sh\nsh ./card/setup-screen.sh\nsh ./card/setup-access.sh\n' > "$payload/setup.sh"
printf '#!/bin/sh\nset -eu\ncd /run/payload\nsh ./check-product.sh\nsh ./card/check.sh\n' > "$payload/check.sh"
