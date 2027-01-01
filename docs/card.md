# Card in production

What every production image has, whatever the product: a clean external screen, and an access for the manufacturer only.
The debug image has neither of them: it shows the messages of Linux, and has its [own access](debug-card.md).

## External screen

A monitor connected to the instrument (HDMI or VGA), at a trade show for example, shows the picture of the product: no
message of Linux, no login. The display of the instrument itself is not concerned.

| Moment | What is seen | Why |
|---|---|---|
| Power on | nothing, or the information screen of a Raspberry Pi 5 | it comes from the memory of the computer, not from the card |
| Kernel | black | `quiet`, no logo, no cursor, messages sent to the third console |
| Display ready | the picture | `boot-screen`, started by a rule of udev |

* The rule reacts to the **display**, not to the start: the kernel makes `/dev/fb0` only when a monitor is connected, perhaps
  hours later.
* The full screen logo of the Raspberry Pi kernel was refused. When the card has no console left, it
  [stops the start](https://github.com/raspberrypi/rpi-splash-screen-support/issues/5), and our serial port belongs to
  Modbus. A fault of `boot-screen` only leaves the screen black.
* The messages are hidden, not lost: `journalctl -b`. With a keyboard, Alt + F2 gives a login.

The picture belongs to the product: PNG, RGB without transparency, about 1200 x 900. Its first pixel gives the colour
around it.

## Access

| User | SSH | Keyboard connected to the card |
|---|---|---|
| `root` | with a key of the list, never with a password | password |
| `analysis`, user of the program | no | password |

The server is Dropbear. Each card makes its own host key at the first connection. The normal SSH server, the question of the
first start, and the files `ssh` and `user-data` of the FAT partition are disabled: any computer could write them.

### Passwords

They are as precious as the key of a certificate authority: known by the owner only, and never given, whatever the reason.

* Each one is a **UUID of version 7**: 74 random bits, and its date of creation. The image holds its fingerprint in SHA-512, which
  whoever has a card can read; 74 random bits cannot be found from it. A password chosen by a person could.
* The same passwords are on all the cards of a period. Change them when a doubt exists: the cards already delivered keep the
  old ones, so **never erase an old password**.
* `card-access.txt`, on the FAT partition, says which passwords a card has: `root 2026-01-01`. In ten years, compare it with the date
  inside each UUID. The date opens nothing.
* The card takes every keyboard for a British one. On a French keyboard: digits without Shift, hyphen on the key to the right of 0, and the letter
  `a` on the key Q. The other letters of a UUID, b to f, are in their place.

To install them, the owner runs this on their own computer. Nobody else, and no program of the CI, sees a password:

```sh
sh card/access-secrets.sh .env NAME_OF_ROOT_VARIABLE NAME_OF_ANALYSIS_VARIABLE keys.pub owner/product...
```

GitHub then holds two fingerprints, a date and the public keys. Whoever holds a card **physically** can still change its content with
another computer: no password prevents this.

## Adding a product

1. Its installer creates the user `analysis`, without password, and its service uses it.
2. In its CI, after the payload of the image, with this repository at a **fixed commit** in `kit/`:

   ```sh
   sh kit/card/access-folder.sh build/access release      # or: test, for a pull request
   sh kit/card/payload.sh build/payload build/boot-screen deploy/screen.png build/access
   ```

3. `check` of the image then verifies the screen settings and the passwords, and enters by SSH with a key made for the test.

## What was never tried

No monitor was looked at: the check of the image draws on a display made of files, and no card was started on a real Raspberry Pi. To look at first: the time of black
before the picture, a monitor connected after the start, and the first start, which also extends the disk.
