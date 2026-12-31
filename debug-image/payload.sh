#!/bin/sh
# Prepares the payload of raspberry-image.sh for a debug image. Runs on the computer that makes the image, not in the image.
#
#   sh payload.sh <payload> <product> <symbols.tar.xz>
#
# <payload>   folder already made for the normal image: archive of the program, setup.sh and check.sh of the product.
# <product>   folder of the product with product.conf and apply-config.sh, see docs/debug-card.md.
# <symbols>   archive made by split-symbols.sh for exactly these programs.
#
# The debug image starts from the normal one instead of being another system: a fault must not disappear because the tools changed something
# else. The scripts of the product are therefore kept, renamed, and called by the ones of this folder.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
payload=${1:?folder of the payload}
product=${2:?folder of the product}
symbols=${3:?archive of the symbols}

# Fixed by hand, never "latest": two images of one release must be the same. Both lines come from
# https://github.com/cloudflare/cloudflared/releases (the sum is shown beside the file).
CLOUDFLARED=https://github.com/cloudflare/cloudflared/releases/download/2026.12.2/cloudflared-linux-arm64
CLOUDFLARED_SHA256=4dcab96c353485a9b7f3919c2762f2875560553469460c821a696b6f16e2d947

mv "$payload/setup.sh" "$payload/setup-product.sh"
mv "$payload/check.sh" "$payload/check-product.sh"
cp "$here/setup.sh" "$here/check.sh" "$payload/"
mkdir "$payload/debug-kit" "$payload/symbols"
cp -R "$here/files" "$payload/debug-kit/"
cp "$product/product.conf" "$product/apply-config.sh" "$payload/debug-kit/"
tar -xJf "$symbols" -C "$payload/symbols" --strip-components=1

curl -fsSL --retry 3 -o "$payload/debug-kit/cloudflared" "$CLOUDFLARED"
echo "$CLOUDFLARED_SHA256  $payload/debug-kit/cloudflared" | sha256sum -c --quiet
