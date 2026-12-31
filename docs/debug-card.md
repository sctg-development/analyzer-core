# Debug card

An instrument fails on a site and works in the workshop. The technician then sends **another SD card**, prepared for this
site: same program, with the configuration of the customer and the tools to look inside. The customer changes the card,
and nothing else: they never debug. Putting the original card back ends the intervention.

The steps for the technician are in [debug-intervention.md](debug-intervention.md). This page is for who maintains the
tool or adds a product.

## Two parts

| Part | Where it runs | Role |
|---|---|---|
| `debug-image/` | CI of each product | makes the *debug image* from the normal one, and checks it |
| `crates/debug-card` | computer of the technician: macOS, Windows, Linux | adds the settings of one intervention |

The debug image is **inert**: no SSH, no tunnel, no password, no key. It can therefore be published. The program that it
holds is byte for byte the one of the normal image; only its symbols are added, in files beside it.

`debug-card prepare` writes one file on the first partition, in FAT. The Linux partition is in ext4, which neither macOS
nor Windows can write: the card imports the file itself at its first start, then erases it.

## Format of `debug-card.tar`

The first line of `debug-card-image.txt`, on the same partition, says which format the image understands. Change the
number on both sides when a file changes its meaning.

An archive and not a folder: the folders that the library `fatfs` 0.3 writes are refused by `fsck.vfat`. The check of the image, which runs
`fsck.vfat` on a prepared card, found it.

| File | Content |
|---|---|
| `settings` | `format`, `created`, `expires` (seconds since 1970), `lan` (`yes` or `no`) |
| `authorized_keys` | SSH public key of the technician |
| `ssh_host_ed25519_key`, `.pub` | identity of this card, made by the tool |
| `tunnel-token` | token of the Cloudflare tunnel. Absent without tunnel |
| `network.nmconnection` | fixed address, for NetworkManager. Absent with DHCP |
| `config` | configuration of the customer, without its secrets |
| `data/` | data of the instrument (`.json`, `.toml`, `.yaml`), such as calibration tables |

## Start of a card

1. `debug-card-import.service` copies the access to `/etc/debug-card`, then overwrites and erases the archive in FAT.
2. It calls `apply-config.sh` of the product, which installs the configuration. **If this fails, the program of the
   instrument does not start**, also after a restart: with its default configuration it would drive the relays and the
   outputs of the site with wrong values. SSH still opens, to see why.
3. `debug-card-ssh.service` and `debug-card-tunnel.service` start, if the date of end has not passed.
4. `debug-card-expire.timer` compares the date every five minutes. Afterwards it stops both, ends the sessions and erases
   the keys. The program goes on: an instrument does not stop measuring because a date has passed.

## Protections, and their limits

| Protection | Limit |
|---|---|
| SSH by key only, one user, own server; the one of the system is masked | this user is root through `sudo`: the work needs it |
| SSH listens to this computer only, unless `--lan` | with `--lan`, the whole network of the site can try |
| SSH forwards only to the card itself | the technician is root: this prevents an accident, not a decision |
| `gdbserver` through the SSH session, never on a port | the real program is still at `/usr/bin/gdbserver` |
| Secrets of the customer replaced before they reach the card | the rule knows names and usual forms, not everything: read the list |
| Date of end | the clock of a Raspberry Pi without battery or network can be wrong |
| Archive overwritten, then erased | a card may keep former blocks |

A lost card holds its tunnel token. **Only deleting the tunnel closes it for sure**, with Cloudflare Access in front of it
in the meantime.

## Adding a product

In its repository, a folder with two files:

* `product.conf`: `PROGRAM_UNIT` (unit of the program), `UNITS` (all the units that must wait for the settings, the first
  one included), `LOG` (value of `RUST_LOG`);
* `apply-config.sh <config> <data>`: installs the configuration and the data (the second folder may not exist). It gives new
  secrets in place of `@REMOVED-BY-DEBUG-CARD@`, checks the result with the program itself, and stops with an error
  otherwise. A power cut may run it again.

The program writes DEBUG on its screens when the variable `ANALYZER_DEBUG_CARD` exists.

In its CI, with this repository checked out at a **fixed commit** in `kit/`:

```sh
# The programs are built with CARGO_PROFILE_RELEASE_DEBUG=limited and CARGO_PROFILE_RELEASE_STRIP=none.
sh kit/debug-image/split-symbols.sh build/program-symbols.tar.xz target/release/program
# Payload of the normal image first, then:
sh kit/debug-image/payload.sh build/payload deploy/debug build/program-symbols.tar.xz
sudo sh deploy/raspberry-image.sh build build/payload build/program-debug.img.xz
sudo sh deploy/raspberry-image.sh check build/payload build/program-debug.img.xz
# The same image after the work of a technician.
sh kit/debug-image/prepare-test.sh build/payload build/program-debug.img.xz config/example.toml build/test/card.img.xz
sudo sh deploy/raspberry-image.sh check build/payload build/test/card.img.xz
```

`check` runs twice: on the published file, which must be inert, then on the same file after a real `debug-card prepare` with
keys made for the test. The second run imports the settings, enters by SSH, then closes the card.

## What was never tried

No card was started on a real Raspberry Pi, and no real tunnel was opened. The checks run with an emulator of the processor,
without the kernel of the card, nor `systemd`; `sudo` cannot work there, so only its rule is read. `debug-card write` was tested in memory, never on a real card.
