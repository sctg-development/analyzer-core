# An intervention with a debug card

For the technician. The customer changes a card, and nothing more.

> **The debug card measures for real.** Its relays, 4-20 mA outputs and alarms act on the site exactly like those of the
> original card. While `gdb` holds the program, or when it is stopped, they keep their last state: no alarm can appear.

## 1. Before

1. Ask the **customer** in writing for: the change of the card, the remote access and its dates, and a copy of the
   configuration. The person in charge of safety must know that the alarms of this analyser cannot be trusted meanwhile.
2. Ask their **IT department** whether the card may call out. No port has to be opened towards the card.

   | Destination | Port | Protocol |
   |---|---|---|
   | `region1.v2.argotunnel.com`, `region2.v2.argotunnel.com` | **7844** | UDP (`quic`) and TCP (`http2`), outgoing |
   | the name servers and the time servers of the site or of the Internet | 53, 123 | UDP, outgoing |

   Port 7844 is often closed in a factory, and 443 does not replace it. The addresses are in the
   [documentation of Cloudflare](https://developers.cloudflare.com/cloudflare-one/networks/connectors/cloudflare-tunnel/configure-tunnels/tunnel-with-firewall/)
   (read on 31 December 2026). Without this port, use `--lan` and go there.
3. Ask for the address: DHCP, or a fixed address with its prefix, router and name server.
4. Get the configuration and the data of the original card, and **its logs**: if the fault comes from this card, it disappears
   with the debug card, and the logs are the only trace. The manual of the product says which files. Never put them in a
   repository, a ticket or an online tool.

## 2. Tunnel

One tunnel for one intervention, never used again.

1. In the Cloudflare dashboard, create a tunnel. Do not run the command that it shows: copy the long word that starts with
   `eyJ` into a file, alone.
2. Add a published application: a name, service *SSH*, `localhost:22`.
3. **Before the card leaves**, protect this name with a self-hosted application of Cloudflare Access that accepts only you.
   Without it, the whole Internet can reach the SSH server of the card.

## 3. Prepare

```sh
cargo install --git https://github.com/sctg-development/analyzer-core debug-card
debug-card prepare --image PRODUCT-debug.img.xz --config client.toml --data client-data \
    --ssh-key ~/.ssh/id_ed25519.pub --tunnel token.txt --network dhcp --expires 14d --output card.img
```

With a fixed address: `--network static --address 192.0.2.10/24 --gateway 192.0.2.1 --dns 192.0.2.53`.

**Read the list of the replaced secrets.** A secret with an unusual name may be missing: look at the configuration
yourself. A field that is no secret can be kept with `--keep-field`. The commands to connect are shown at the end; the file
`card.img.known_hosts` goes with them.

Write `card.img` on a **new card** with Raspberry Pi Imager (*Use custom*, no customization), or with:

```sh
sudo debug-card write --image card.img --device /dev/disk4 --erase-device    # macOS and Linux only
```

Then erase `card.img` and `token.txt`. Start the card once in the workshop and connect to it before you send it.

## 4. On site

The customer switches the instrument off, keeps the original card in a safe place, and puts the debug card. The screens say
DEBUG. The first start is longer.

| Work | Command on the card |
|---|---|
| State and log of the program | `systemctl status UNIT`, `journalctl -u UNIT -f` |
| Crashes | `coredumpctl list`, then `coredumpctl dump -o core` and copy it with `scp` |
| Calls to the system | `sudo strace -f -p PID` |
| Time spent | `sudo perf top -p PID` |
| Network, I2C, serial port | `sudo tcpdump`, `sudo i2cdetect -y 1`, `sudo tio DEVICE` |
| Running program in gdb | from your computer, in `gdb`: `target extended-remote \| ssh ... sudo debug-attach` |

* **gdb stops the program**, hence the measurement and the alarms. Agree with the operator each time, by telephone.
* `i2cdetect`, or a tool on the serial port, disturbs the program that uses the same bus: stop it first, with the same agreement.
* On your computer, `gdb` needs the archive of symbols of **this version**, from the same release:
  `set debug-file-directory FOLDER`. It also explains a crash of the normal image.
* A conversion furnace, where there is one, still needs **a person in front of its panel** to accept a start.

## 5. End

1. Copy what you need. It may hold data of the customer: same rules as for the configuration.
2. The customer puts the original card back. Check with them that the instrument measures.
3. **Delete the tunnel** and its Access application in the Cloudflare dashboard, on the same day. This is what closes the card:
   the date given to `--expires` is only there in case of an oversight.
4. Get the debug card back and erase it. **Lost card: delete the tunnel at once**, then tell the customer.
