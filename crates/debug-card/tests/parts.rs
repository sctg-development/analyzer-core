//! The parts that need no image: configurations, address, duration, disks.
//!
//! Most of these tests are lists of mistakes. A debug card is prepared far from the place where it is used,
//! by somebody who will not be there: what is accepted here by error is only discovered on site.
//!
//! | Part | Danger of a mistake |
//! |---|---|
//! | configuration | a secret of the customer travels with the card |
//! | address | the card cannot be reached |
//! | duration | the card stays open |
//! | disk | another disk is erased |
//!
//! The addresses are the ones reserved for documentation (192.0.2.0/24 and 198.51.100.0/24).

use std::io::Cursor;
use std::net::Ipv4Addr;

use debug_card::disk::{Disk, confirm, write};
use debug_card::network::StaticAddress;
use debug_card::redact::{Format, REMOVED, redact};
use debug_card::{access, expiry};

/// YAML has the most ways to write a value: short forms, tags, keys that are no text.
///
/// "4711" is in every secret, and nowhere else.
#[test]
fn yaml_with_every_kind_of_secret() {
    let text = "\
# old password: 4711
visualization:
  port: 8080
  session_secret: abc4711
  rs256_public_key: shown
  output: !special {token: abc4711}
access:
  token_issuer: https://localhost
  users:
    - {user: administrator, pass: abc4711, permissions: ['read:api']}
remote:
  url: redis://user:abc4711(at)192.0.2.1/0
  password: null
  pins: [1, 2]
passwords: {menu: 4711, enabled: true, none: ''}
1: number
"
    // In two pieces: a complete address would alert the tools that look for lost passwords.
    .replace("(at)", "@");
    // Also the comment of the first line, which is not a field.
    let clean = redact(&text, Format::Yaml, &[]).unwrap();
    assert!(!clean.text.contains("4711"), "{}", clean.text);
    // In the order of the file. The tagged value and the numeric code are there too.
    assert_eq!(
        clean.fields,
        [
            "visualization.session_secret",
            "visualization.output.token",
            "access.users[0].pass",
            "remote.url",
            "passwords.menu"
        ]
    );
    // The rest is unchanged, for the program that reads it.
    let tree: serde_yaml_ng::Value = serde_yaml_ng::from_str(&clean.text).unwrap();
    // A number stays a number, and a public key stays readable.
    assert_eq!(tree["visualization"]["port"], 8080);
    assert_eq!(tree["visualization"]["rs256_public_key"], "shown");
    assert_eq!(tree["access"]["users"][0]["pass"], REMOVED);
    // "Nothing" is not a secret: a program often takes it as "off".
    assert!(tree["remote"]["password"].is_null());
    assert_eq!(tree["passwords"]["none"], "");
}

/// `key` is also a name for a key of a keypad.
///
/// Such a field must be named by the technician, one by one: there is no option to keep everything.
#[test]
fn a_field_can_be_kept() {
    // A date: only TOML has this type.
    let text = "key = \"up\"\n[remote]\ntoken = \"word\"\nsince = 2026-01-02\n";
    let clean = redact(text, Format::Toml, &["key".into()]).unwrap();
    assert_eq!(clean.fields, ["remote.token"]);
    assert!(clean.text.contains("key = \"up\"") && clean.text.contains("2026-01-02"));
    // A field that is no secret: the technician thinks of another one.
    assert!(redact(text, Format::Toml, &["remote.since".into()]).is_err());
}

/// The message of each library quotes the line, hence the secret.
#[test]
fn errors_give_a_line_and_no_content() {
    for (text, format) in [
        // Three mistakes on the second line, one for each format.
        ("a = 1\npassword = 47 11", Format::Toml),
        ("a: 1\npassword: [4711", Format::Yaml),
        ("{\n\"password\": 4711 4711}", Format::Json),
    ] {
        let error = redact(text, format, &[]).unwrap_err().to_string();
        assert!(
            // "47" and not "4711": in TOML the two halves are apart.
            error.contains("near line") && !error.contains("47"),
            "{error}"
        );
    }
    // Files copied from Windows often have capital letters.
    assert_eq!(Format::of("a/b.YML".as_ref()), Some(Format::Yaml));
    assert_eq!(Format::of("events.log".as_ref()), None);
}

/// The checks do not know the site: a free address or a good router is a question for its IT department.
/// Everything that can be refused at the desk instead of being found on site.
#[test]
fn addresses() {
    let gateway = Ipv4Addr::new(192, 0, 2, 1);
    let dns = [gateway];
    assert!(StaticAddress::new("192.0.2.10/24", gateway, &dns).is_ok());
    for (address, gateway, dns) in [
        // No prefix, or one that cannot hold a card and a router.
        ("192.0.2.10", gateway, &dns[..]),
        ("192.0.2.10/33", gateway, &dns),
        ("192.0.2.10/31", gateway, &dns),
        ("192.0.2.10/0", gateway, &dns),
        ("name/24", gateway, &dns),
        // The network, its broadcast, the router itself, a router elsewhere, no name server.
        ("192.0.2.0/24", gateway, &dns),
        ("192.0.2.255/24", gateway, &dns),
        ("192.0.2.1/24", gateway, &dns),
        ("192.0.2.10/24", Ipv4Addr::new(198, 51, 100, 1), &dns),
        ("192.0.2.10/24", gateway, &[]),
    ] {
        assert!(
            StaticAddress::new(address, gateway, dns).is_err(),
            "{address}"
        );
    }
}

/// A wrong number must never give a card that stays open.
///
/// Two numbers are too large on purpose: one for the type of the number, one for the multiplication by the
/// hours. The second would silently give a short time if it was not checked.
#[test]
fn durations() {
    assert_eq!(expiry::duration("14d").unwrap().as_secs(), 14 * 86400);
    assert_eq!(expiry::duration("1h").unwrap().as_secs(), 3600);
    // No unit, nothing, too long, negative, not whole, in words, and two numbers that do not fit.
    for text in [
        "",
        "14",
        "0d",
        "91d",
        "-1d",
        "1.5d",
        "2 weeks",
        "99999999999999999999d",
        "9999999999999999999d",
    ] {
        assert!(expiry::duration(text).is_err(), "{text}");
    }
    // In universal time, whatever the computer.
    assert_eq!(expiry::readable(1_798_761_600), "2027-01-01 00:00 UTC");
    assert_eq!(expiry::readable(u64::MAX), "unknown date");
    // A computer whose clock is before 1970.
    assert_eq!(
        expiry::seconds(std::time::UNIX_EPOCH - std::time::Duration::from_secs(5)),
        0
    );
}

/// An option before a key can run a command, or open more than this card.
#[test]
fn a_key_is_written_again_without_its_options() {
    let public = access::HostIdentity::generate().unwrap().public;
    // The comment of the file is not a key.
    assert_eq!(
        access::authorized_key(&format!("# mine\n{public}\n")).unwrap(),
        format!("{public}\n")
    );
    assert!(access::authorized_key(&format!("command=\"sh\" {public}")).is_err());
}

/// Answer of diskutil with the useful fields.
fn diskutil(fields: &str) -> Vec<u8> {
    format!("<?xml version=\"1.0\"?><plist version=\"1.0\"><dict>{fields}</dict></plist>")
        .into_bytes()
}

/// The names of the fields are those of `diskutil info -plist` on macOS 15.
///
/// The names of the disks change at each start of the computer: `disk4` is a card today and may be a
/// backup tomorrow. Only what the system says about it can decide.
#[test]
fn disks_of_macos() {
    // A usual Mac: the system is on disk3, a virtual disk made from a partition of disk0.
    let root = diskutil(
        "<key>ParentWholeDisk</key><string>disk3</string><key>APFSPhysicalStores</key><array><dict>\
         <key>APFSPhysicalStore</key><string>disk0s2</string></dict></array>",
    );
    // Only what changes the decision.
    let disk = |name: &str, whole: bool, internal: bool, removable: bool| {
        let fields = format!(
            "<key>DeviceIdentifier</key><string>{name}</string><key>TotalSize</key><integer>32000000000</integer>\
             <key>WholeDisk</key><{whole}/><key>Internal</key><{internal}/><key>RemovableMedia</key><{removable}/>"
        );
        Disk::from_diskutil(&diskutil(&fields), &root).unwrap()
    };
    // A USB reader, and the built-in one.
    disk("disk4", true, false, true).check(1).unwrap();
    disk("disk4", true, true, true).check(1).unwrap();
    // Not taken for disk3.
    assert!(!disk("disk30", true, false, true).system);
    for (bad, why) in [
        // An external system disk must be refused too.
        (disk("disk0", true, false, false), "running system"),
        (disk("disk3", true, false, false), "running system"),
        (disk("disk4s1", false, false, true), "part of a disk"),
        (disk("disk5", true, true, false), "inside the computer"),
    ] {
        assert!(
            bad.check(1).unwrap_err().to_string().contains(why),
            "{bad:?}"
        );
    }
    // Smaller than the image.
    assert!(
        disk("disk4", true, false, true)
            .check(64_000_000_000)
            .is_err()
    );
    // An answer that is not understood is never taken for a yes.
    assert!(Disk::from_diskutil(b"no", &root).is_err());
    assert!(Disk::from_diskutil(&diskutil(""), &root).is_err());
}

/// The names of the fields are those of `lsblk --json`.
///
/// Here a disk also shows what is mounted on it, directly or through its partitions. It is the only way to
/// know that it holds the system.
#[test]
fn disks_of_linux() {
    // The mounts are on a partition, as on a real card.
    let disk = |name: &str, kind: &str, size: u64, removable: bool, mounts: &str| {
        Disk::from_lsblk(
            format!(
                "{{\"blockdevices\":[{{\"name\":\"{name}\",\"type\":\"{kind}\",\"size\":{size},\"rm\":{removable},\"hotplug\":{removable},\
                 \"mountpoints\":[null],\"children\":[{{\"name\":\"x\",\"mountpoints\":[{mounts}]}}]}}]}}"
            )
            .as_bytes(),
        )
        .unwrap()
    };
    let card = disk("sdb", "disk", 32_000_000_000, true, "null");
    card.check(1).unwrap();
    // A card with an open folder is not refused as "system", but must be unmounted.
    assert!(!card.mounted);
    assert!(disk("sdb", "disk", 32_000_000_000, true, "\"/media/card\"").mounted);
    for (bad, why) in [
        // A system that runs from an external disk.
        (
            disk("sda", "disk", 32_000_000_000, true, "null,\"/\""),
            "running system",
        ),
        // Only its boot partition is there.
        (
            disk("sda", "disk", 32_000_000_000, true, "\"/boot/efi\""),
            "running system",
        ),
        (
            disk("sdb1", "part", 32_000_000_000, true, "null"),
            "part of a disk",
        ),
        // The disk inside a portable computer.
        (
            disk("nvme0n1", "disk", 32_000_000_000, false, "null"),
            "inside the computer",
        ),
        // A backup disk.
        (
            disk("sdc", "disk", 2_000_000_000_000, true, "null"),
            "too large",
        ),
        // A reader without a card.
        (disk("sdc", "disk", 0, true, "null"), "smaller"),
    ] {
        assert!(
            bad.check(1).unwrap_err().to_string().contains(why),
            "{bad:?}"
        );
    }
    // Unknown answers again.
    assert!(Disk::from_lsblk(b"{}").is_err());
    assert!(Disk::from_lsblk(b"no").is_err());
}

/// The last protection before the loss of a disk.
///
/// The exact words are needed, with the name of the disk: a person who has the wrong one in mind types the
/// wrong one.
#[test]
fn only_the_typed_name_confirms() {
    // Already accepted by `check`.
    let disk = Disk {
        name: "disk4".into(),
        size: 32_000_000_000,
        whole: true,
        external: true,
        system: false,
        mounted: false,
    };
    let ask = |answer: &str| {
        let mut messages = Vec::new();
        let result = confirm(&disk, &mut answer.as_bytes(), &mut messages);
        // The person must see what is about to be lost.
        assert!(
            String::from_utf8(messages)
                .unwrap()
                .contains("disk4 (32 GB) will be lost")
        );
        result
    };
    ask("ERASE disk4\n").unwrap();
    // No answer, the reflex, small letters, and another disk.
    for answer in ["", "yes\n", "erase disk4\n", "ERASE disk2\n"] {
        assert!(ask(answer).is_err(), "{answer}");
    }
}

/// A card that loses one bit, as the false ones that announce more than their real size.
struct WornCard(Cursor<Vec<u8>>);

impl std::io::Read for WornCard {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        // The number of bytes is right: only a comparison sees the fault.
        let n = self.0.read(buffer)?;
        if let Some(byte) = buffer[..n].last_mut() {
            *byte ^= 1;
        }
        Ok(n)
    }
}
impl std::io::Write for WornCard {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        // Everything is accepted, as by the real ones.
        self.0.write(buffer)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
impl std::io::Seek for WornCard {
    fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
        self.0.seek(to)
    }
}

/// The end of the image and the reading are the two parts that a card treats differently from a file.
#[test]
fn a_card_is_written_in_whole_sectors_and_read_again() {
    // Larger than one copy, and not a whole number of sectors.
    let image: Vec<u8> = (0..(4 << 20) + 5000).map(|i| (i % 251) as u8).collect();
    // Not zeros: what is written must be visible.
    let mut card = Cursor::new(vec![9u8; 6 << 20]);
    write(&mut Cursor::new(&image), &mut card).unwrap();
    let card = card.into_inner();
    assert_eq!(card[..image.len()], image);
    let end = image.len().next_multiple_of(4096);
    // The rest of the last sector is clean, and what follows is untouched.
    assert!(card[image.len()..end].iter().all(|b| *b == 0));
    assert_eq!(card[end], 9);

    // Same image, on a card that lies.
    let error = write(
        &mut Cursor::new(&image),
        &mut WornCard(Cursor::new(vec![0; 6 << 20])),
    )
    .unwrap_err();
    assert!(error.to_string().contains("use another one"));
}
