#!/bin/sh
# Checks the screen and the access of a card in production. Run by raspberry-image.sh inside a copy of the finished image.
#
# The emulator has no screen: what is seen on a monitor must be looked at on a real card.
set -eu
cd /run/payload/card
fail() { echo "FAILED: $1" >&2; exit 1; }
masked() { [ "$(systemctl is-enabled "$1" 2>/dev/null || true)" = masked ] || fail "$1 is not masked"; }

systemd-analyze verify --recursive-errors=no /etc/systemd/system/boot-screen.service
udevadm verify /etc/udev/rules.d/80-boot-screen.rules
line=$(cat /boot/firmware/cmdline.txt)
[ "$(wc -l < /boot/firmware/cmdline.txt)" -le 1 ] || fail "cmdline.txt has several lines: the kernel reads only the first"
for word in quiet loglevel=3 console=tty3 vt.global_cursor_default=0 systemd.show_status=false rootwait; do
    case " $line " in *" $word "*) ;; *) fail "missing in cmdline.txt: $word" ;; esac
done
case " $line " in *" console=tty1 "*) fail "the kernel writes on the first screen" ;; esac
grep -qx 'disable_splash=1' /boot/firmware/config.txt || fail "the first picture is the one of the Raspberry Pi"
for unit in userconfig.service getty@tty1.service autovt@tty1.service ssh.service ssh.socket sshswitch.service; do masked "$unit"; done
# The program of the image and the picture of the product, on a display made of files. Never on the real one: the computer that runs this check
# may have a display, and it is not ours.
mkdir /tmp/display
echo 1920,1080 > /tmp/display/virtual_size
echo 16 > /tmp/display/bits_per_pixel
echo 3840 > /tmp/display/stride
boot-screen /usr/local/share/boot-screen/picture.png /tmp/no-console /tmp/display /tmp/memory
[ "$(stat -c %s /tmp/memory)" = $((3840 * 1080)) ] || fail "the picture does not fill the display"
# A single colour would be a screen without picture. od writes the same line only once: one colour gives three lines.
[ "$(od -An -tx2 /tmp/memory | wc -l)" -gt 100 ] || fail "the picture is empty"

if [ ! -d access ]; then
    [ ! -e /root/.ssh/authorized_keys ] || fail "a key without access given"
    echo "ok: silent screen, closed card"
    exit 0
fi

systemd-analyze verify --recursive-errors=no /etc/systemd/system/dropbear.service
systemctl is-enabled dropbear.service
# A mistake with the signs $ of a fingerprint would only be seen on the day when somebody has to log in.
for user in root analysis; do
    [ "$(getent shadow "$user" | cut -d : -f 2)" = "$(cat "access/$user.hash")" ] || fail "$user has another password"
done
# The list is the one that was given, and only root can change it.
cmp access/authorized_keys /root/.ssh/authorized_keys
[ "$(stat -c '%a %U' /root/.ssh/authorized_keys)" = "600 root" ] || fail "the list of keys can be changed"
# Each card makes its own.
[ -z "$(ls -A /etc/dropbear)" ] || fail "the image holds a key of the server"

# A real connection, with the options of the unit, on another port: this one may be taken by the computer that runs the check. The key only
# exists for this test, in a copy of the image that is thrown away.
ssh-keygen -q -t ed25519 -N '' -f /tmp/card-key
cat /tmp/card-key.pub >> /root/.ssh/authorized_keys
options=$(sed -n 's/^ExecStart=\/usr\/sbin\/dropbear \(.*\) -p 22$/\1/p' /etc/systemd/system/dropbear.service)
[ -n "$options" ] || fail "the options of the server were not found"
# Split into words on purpose.
# shellcheck disable=SC2086
/usr/sbin/dropbear $options -p 127.0.0.1:2223 2> /tmp/dropbear.log &
trap "pkill -f 'dropbear.*2223' || true" EXIT
sleep 3
connect() { ssh -p 2223 -o BatchMode=yes -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null "$@"; }
[ "$(connect -i /tmp/card-key root@127.0.0.1 id -un)" = root ] || { cat /tmp/dropbear.log; fail "root cannot enter with a key"; }
# The list belongs to root only.
if connect -i /tmp/card-key analysis@127.0.0.1 true 2> /dev/null; then fail "analysis can enter by SSH"; fi
# The server says itself what it accepts: a test with a password would only show that this one is wrong.
offered=$(connect -v -o PubkeyAuthentication=no root@127.0.0.1 true 2>&1 || true)
echo "$offered" | grep -q 'Authentications that can continue: publickey.\{0,1\}$' || { echo "$offered"; fail "SSH accepts more than keys"; }
echo "ok: silent screen, SSH by key for root only"
