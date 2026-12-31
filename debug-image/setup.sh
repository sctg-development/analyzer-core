#!/bin/sh
# Installs the product, then the debugging tools, in the disk image. Run by raspberry-image.sh inside the image, which is not started.
#
# The result is inert: no SSH, no tunnel, no password, no key. Only the archive written by `debug-card prepare` opens it.
set -eu
cd /run/payload
sh ./setup-product.sh
# Gives UNITS, PROGRAM_UNIT and LOG: what the kit has to know about the product.
. ./debug-kit/product.conf

apt-get update
# linux-perf follows the kernel of Raspberry Pi OS. tio talks to a serial port.
apt-get install -y --no-install-recommends ca-certificates gdbserver i2c-tools linux-perf openssh-server openssh-sftp-server strace sudo \
    systemd-coredump tcpdump tio

files=debug-kit/files
install -d -m 0755 /usr/local/lib/debug-card
install -m 0755 "$files"/*.sh debug-kit/apply-config.sh /usr/local/lib/debug-card/
install -m 0644 "$files/sshd_config" /usr/local/lib/debug-card/
install -m 0755 debug-kit/cloudflared /usr/local/bin/cloudflared
install -m 0755 "$files/gdbserver" "$files/debug-attach" /usr/local/bin/
echo "$PROGRAM_UNIT" > /usr/local/lib/debug-card/program-unit
install -m 0644 "$files"/*.service "$files"/*.timer /etc/systemd/system/
# gdb and perf look there by themselves.
install -d /usr/lib/debug
cp -R symbols/.build-id /usr/lib/debug/

# The only user who can enter, by SSH only: "*" is a password that nobody can type. It becomes root without one, because it has none.
useradd --create-home --shell /bin/bash debug
usermod -p '*' debug
echo 'debug ALL=(ALL) NOPASSWD: ALL' > /etc/sudoers.d/debug-card
chmod 0440 /etc/sudoers.d/debug-card
visudo -c -q

# The normal SSH server would listen to the network of the customer, with other rules. sshswitch starts it when a file named "ssh" is on the
# FAT partition, and userconfig asks for a new user on the screen: neither may open this card.
for unit in ssh.service ssh.socket sshswitch.service userconfig.service; do
    ln -sf /dev/null "/etc/systemd/system/$unit"
done
# cloud-init would make users and keys from other files of the FAT partition.
install -d /etc/cloud
touch /etc/cloud/cloud-init.disabled

# Without the settings of the customer, a program with the default ones would drive his relays and outputs: each unit waits for the import,
# and does not start when it failed.
for unit in $UNITS; do
    install -d "/etc/systemd/system/$unit.d"
    printf '[Unit]\nRequires=debug-card-import.service\nAfter=debug-card-import.service\n' > "/etc/systemd/system/$unit.d/debug-card.conf"
done
# ANALYZER_DEBUG_CARD: the program then writes DEBUG on its screens.
printf '[Service]\nEnvironment=ANALYZER_DEBUG_CARD=1\nEnvironment="RUST_LOG=%s"\nLimitCORE=infinity\n' "$LOG" \
    >> "/etc/systemd/system/$PROGRAM_UNIT.d/debug-card.conf"

# Crashes and logs are why this card exists: kept on the card, but never until it is full. 90: after the files of Raspberry Pi OS, which keep
# the log in memory only.
install -d /etc/systemd/coredump.conf.d /etc/systemd/journald.conf.d
printf '[Coredump]\nStorage=external\nProcessSizeMax=2G\nExternalSizeMax=2G\nMaxUse=2G\nKeepFree=500M\n' > /etc/systemd/coredump.conf.d/90-debug-card.conf
printf '[Journal]\nStorage=persistent\nSystemMaxUse=500M\n' > /etc/systemd/journald.conf.d/90-debug-card.conf

echo debug-card > /etc/hostname
sed -i 's/^127\.0\.1\.1.*/127.0.1.1\tdebug-card/' /etc/hosts
printf '\n*** DEBUG CARD ***\nNot for normal use. Put the original card back after the intervention.\n\n' | tee /etc/issue > /etc/motd
# First line: format of the settings, read by the tool before it writes a secret here.
printf 'format=1\nDebug image, inert until `debug-card prepare` adds its settings.\n' > /boot/firmware/debug-card-image.txt

systemctl enable debug-card-import.service debug-card-ssh.service debug-card-tunnel.service debug-card-expire.timer
apt-get clean
rm -rf /var/lib/apt/lists/*
