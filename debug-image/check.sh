#!/bin/sh
# Checks a debug image. Run by raspberry-image.sh inside a copy of it, on a computer that has none of the devices.
#
# Two uses: on the image of the release, which must be inert; then on the same one after `debug-card prepare`, with keys made for the test
# (payload/test/key is the private one). No tunnel is opened: this would need a real account.
set -eu
cd /run/payload
# The product first: a debug image is also a normal one.
sh ./check-product.sh
. ./debug-kit/product.conf

fail() { echo "FAILED: $1" >&2; exit 1; }

# Read by the systemd of the image: an unknown word would otherwise be ignored in silence.
systemd-analyze verify --recursive-errors=no /etc/systemd/system/debug-card-*.service /etc/systemd/system/debug-card-expire.timer
systemctl is-enabled debug-card-import.service debug-card-ssh.service debug-card-tunnel.service debug-card-expire.timer
# Other ways to open the card.
for unit in ssh.service ssh.socket sshswitch.service userconfig.service; do
    [ "$(systemctl is-enabled "$unit" 2>/dev/null || true)" = masked ] || fail "$unit is not masked"
done
# Otherwise the default configuration would drive the outputs of the site.
for unit in $UNITS; do
    grep -q '^Requires=debug-card-import.service$' "/etc/systemd/system/$unit.d/debug-card.conf" || fail "$unit does not wait for the settings"
done
for tool in cloudflared i2cdetect perf strace tcpdump tio coredumpctl; do
    command -v "$tool" > /dev/null || fail "$tool is missing"
done
# Started, not only found: they are programs for another processor.
cloudflared --version
/usr/bin/gdbserver --version | head -n 1
[ "$(command -v gdbserver)" = /usr/local/bin/gdbserver ] || fail "the real gdbserver is found first"
if gdbserver 127.0.0.1:2345 /bin/true 2> /dev/null; then fail "gdbserver opened a port"; fi
# Read by the tool of the technician, and by whoever finds the card.
[ "$(head -n 1 /boot/firmware/debug-card-image.txt)" = format=1 ] || fail "the image has no marker"
grep -q DEBUG /etc/issue || fail "the screen does not say DEBUG"
# The symbols are the ones of the installed programs.
found=0
for symbols in /usr/lib/debug/.build-id/*/*.debug; do
    [ -s "$symbols" ] && found=$((found + 1))
done
[ "$found" -gt 0 ] || fail "no debug symbols"

if [ ! -e /boot/firmware/debug-card.tar ]; then
    # The image of the release.
    [ ! -e /etc/debug-card ] || fail "the image is not inert"
    if /usr/local/lib/debug-card/expire.sh check; then fail "a card without settings must be closed"; fi
    echo "ok: the debug image is inert"
    exit 0
fi

# A prepared card. The FAT partition is read only here: the import works on a copy.
cp /boot/firmware/debug-card.tar /tmp/debug-card.tar
/usr/local/lib/debug-card/import.sh /tmp/debug-card.tar
[ ! -e /tmp/debug-card.tar ] || fail "the settings are still on the FAT partition"
[ ! -e /etc/debug-card/client ] || fail "the configuration was not applied"
# The two secrets of the card.
for name in tunnel-token ssh_host_ed25519_key; do
    [ "$(stat -c '%a %U' "/etc/debug-card/$name")" = "600 root" ] || fail "$name can be read"
done
/usr/local/lib/debug-card/expire.sh check || fail "the card is already closed"

# The real server and a real connection. Another port: this one may be taken by the computer that runs the check.
install -d -m 0755 /run/sshd
/usr/sbin/sshd -t -f /usr/local/lib/debug-card/sshd_config
# Also after a failure: a server left behind would keep the disk busy.
trap "pkill -f 'sshd.* -p 2222' || true" EXIT
/usr/sbin/sshd -f /usr/local/lib/debug-card/sshd_config -p 2222 -E /tmp/sshd.log
install -m 0600 test/key /tmp/key
echo "[127.0.0.1]:2222 $(cut -d ' ' -f 1,2 /etc/debug-card/ssh_host_ed25519_key.pub)" > /tmp/known
connect() { ssh -p 2222 -i /tmp/key -o BatchMode=yes -o UserKnownHostsFile=/tmp/known "$@"; }
# With a key that only exists for this test.
[ "$(connect debug@127.0.0.1 id -un)" = debug ] || { cat /tmp/sshd.log; fail "the technician cannot enter"; }
# The technician must become root. Only the rule and the rights of the file are read: the emulator of the processor starts sudo without its
# privileges, so that the real command cannot work here.
sudo -l -U debug | grep -q 'NOPASSWD: ALL' || fail "the technician cannot become root"
[ -u /usr/bin/sudo ] || fail "sudo has lost its rights"
if connect -o PubkeyAuthentication=no debug@127.0.0.1 true; then fail "entered without a key"; fi
if connect root@127.0.0.1 true; then fail "root can enter"; fi
# The test card was prepared without --lan.
grep -q '^ListenAddress 127.0.0.1$' /etc/debug-card/listen.conf || fail "SSH listens to the network"
pkill -f 'sshd.* -p 2222' || true

# The end of the intervention.
echo 1 > /etc/debug-card/expires
/usr/local/lib/debug-card/expire.sh apply
if /usr/local/lib/debug-card/expire.sh check; then fail "still open after the end"; fi
# Closed, and nothing left to open it again.
for name in tunnel-token ssh_host_ed25519_key authorized_keys; do
    [ ! -e "/etc/debug-card/$name" ] || fail "$name is still there after the end"
done
echo "ok: the prepared card opens, then closes"
