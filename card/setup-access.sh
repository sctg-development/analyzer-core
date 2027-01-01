#!/bin/sh
# Who can enter a card in production: the manufacturer, and nobody else. Run as root inside the image.
#
# * root, by SSH with one of the keys of the list;
# * root and analysis, with their password, on a keyboard connected to the card. `analysis` is the user of the program.
#
# The image receives only the fingerprints (hash) of the passwords. They are the same on all the cards of a period: whoever holds a card can
# read its fingerprints, and must not be able to find the passwords from them. This is why they are long random numbers, see docs/card.md.
set -eu
access=/run/payload/card/access

# Other ways to open the card: a file named "ssh" or a list of users on the FAT partition, that any computer can write.
for unit in ssh.service ssh.socket sshswitch.service regenerate_ssh_host_keys.service; do
    ln -sf /dev/null "/etc/systemd/system/$unit"
done
install -d /etc/cloud
touch /etc/cloud/cloud-init.disabled
[ -d "$access" ] || { echo "no access given: this card is closed"; exit 0; }

id analysis > /dev/null || { echo "the product did not create the user analysis" >&2; exit 1; }
# One line of another type would be ignored in silence by whoever reads the list later.
if grep -vE '^(#.*|[[:space:]]*|ssh-ed25519 [A-Za-z0-9+/=]+( .*)?)$' "$access/authorized_keys"; then
    echo "only keys ssh-ed25519 are accepted, without options" >&2
    exit 1
fi
grep -q '^ssh-ed25519 ' "$access/authorized_keys" || { echo "no key in the list" >&2; exit 1; }

apt-get update
apt-get install -y --no-install-recommends dropbear-bin
install -d -m 0755 /etc/dropbear
install -m 0644 /run/payload/card/files/dropbear.service /etc/systemd/system/dropbear.service
systemctl enable dropbear.service
install -d -m 0700 /root/.ssh
install -m 0600 "$access/authorized_keys" /root/.ssh/authorized_keys

for user in root analysis; do
    hash=$(cat "$access/$user.hash")
    # SHA-512: also understood by the computers PC104, whose system has nothing newer.
    case "$hash" in '$6$'*'$'*) ;; *) echo "the fingerprint of $user is not in SHA-512" >&2; exit 1 ;; esac
    usermod -p "$hash" "$user"
done

# In ten years, somebody has this card and a list of passwords. The date says which one, and opens nothing. On the FAT partition, which any
# computer can read, and above the login.
date=$(cat "$access/date")
printf 'Passwords of this card: %s\n' "$date" > /boot/firmware/card-access.txt
printf 'Passwords of %s\n\n' "$date" >> /etc/issue
apt-get clean
rm -rf /var/lib/apt/lists/*
