#!/bin/sh
# External screen of a card in production: the picture of the product, and no message of Linux. Run as root inside the image.
#
# The messages are only hidden. `journalctl` and `dmesg` still give all of them, and the debug image shows them.
set -eu
card=/run/payload/card
boot=/boot/firmware

install -m 0755 "$card/boot-screen" /usr/local/bin/boot-screen
install -d -m 0755 /usr/local/share/boot-screen
install -m 0644 "$card/picture.png" /usr/local/share/boot-screen/picture.png
install -m 0644 "$card/files/boot-screen.service" /etc/systemd/system/
install -m 0644 "$card/files/80-boot-screen.rules" /etc/udev/rules.d/

# What the kernel and the first scripts write goes to the third console, which Alt + F3 shows. One console must stay: without any, the kernel
# was seen to stop (https://github.com/raspberrypi/rpi-splash-screen-support/issues/5).
# loglevel=3: only what stops the computer is still written on the screen.
# The file is a single line, and the start needs all of it.
sed -i -E -e 's/(^| )console=tty1( |$)/\1console=tty3\2/' \
    -e '1s/$/ quiet loglevel=3 logo.nologo vt.global_cursor_default=0 systemd.show_status=false rd.systemd.show_status=false/' "$boot/cmdline.txt"
# The square of colours of the Raspberry Pi. In the section [all], so for every model.
printf '\n[all]\ndisable_splash=1\n' >> "$boot/config.txt"

# No question and no login on the first screen. userconfig would ask for a new user at the first start, and systemd opens a login on a
# console as soon as somebody looks at it. The consoles 2 to 6 keep theirs.
for unit in userconfig.service getty@tty1.service autovt@tty1.service; do
    ln -sf /dev/null "/etc/systemd/system/$unit"
done
