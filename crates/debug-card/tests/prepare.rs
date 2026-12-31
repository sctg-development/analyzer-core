//! The whole preparation, on a small image.
//!
//! The image has the same structure as a real one: a table of partitions, a FAT partition with its
//! marker, then something else. It is only smaller, so that the tests take seconds.
//!
//! What is read back goes through the FAT library again, never through the code under test. What the card
//! does with these files is another test: `debug-image/check.sh`, run inside the real image by the
//! products.
//!
//! No file of this repository is a key. They are all made during the test, in a folder that disappears.

mod common;

use common::{disk, now, request, token};
use debug_card::image::FORMAT;
use debug_card::prepare::{Request, prepare};
use debug_card::redact::REMOVED;

/// A change that makes a good request wrong.
type Mistake<'a> = Box<dyn Fn(&mut Request) + 'a>;

/// Text of a file of the settings.
///
/// Stops with the name of the file when it is missing: this is what a failed test must say first.
fn setting(image: &std::path::Path, name: &str) -> String {
    // The name of the missing file is the message.
    String::from_utf8(common::setting(image, name).expect(name)).unwrap()
}

/// Everything at once: configuration, data, tunnel and fixed address.
///
/// One long test instead of ten short ones: each of them would copy an image again, and what matters is that
/// all these files are right on the same card.
#[test]
fn a_complete_card() {
    let folder = tempfile::tempdir().unwrap();
    let mut request = request(folder.path());
    // As copied from an instrument, with a folder inside.
    let data = folder.path().join("data");
    std::fs::create_dir_all(data.join("tables")).unwrap();
    // The last digit of a calibration must survive.
    std::fs::write(
        data.join("tables/ch1_A.json"),
        r#"{"slope": 0.12345678901234567, "unit": "ppm"}"#,
    )
    .unwrap();
    // A secret in the data too: they are cleaned like the configuration.
    std::fs::write(
        data.join("settings.json"),
        r#"{"api_key": "word", "language": "fr"}"#,
    )
    .unwrap();
    // Nobody can say what a log holds: it stays out, and the report says so.
    std::fs::write(data.join("events.log"), "unknown content").unwrap();
    request.data = Some(data);

    let report = prepare(&request, now()).unwrap();
    // The name of the file, then the field, and never the value.
    assert_eq!(
        report.replaced,
        ["client.toml: passwords.menu", "settings.json: api_key"]
    );
    assert_eq!(report.skipped, ["events.log"]);
    let card = &request.output;
    // Compared as a whole: the script of the card reads exactly these lines.
    assert_eq!(
        setting(card, "settings"),
        "format=1\ncreated=1798761600\nexpires=1799971200\nlan=no\n"
    );
    // Without its end of line, which cloudflared would take as a part of it.
    assert_eq!(setting(card, "tunnel-token"), token());
    assert!(setting(card, "authorized_keys").starts_with("ssh-ed25519 "));
    // The form that NetworkManager expects, router included.
    assert!(
        setting(card, "network.nmconnection")
            .contains("address1=192.0.2.10/24,192.0.2.1\ndns=192.0.2.53;\n")
    );
    let config = setting(card, "config");
    // The mark is there, the rest too, the secret not.
    assert!(
        config.contains(REMOVED) && config.contains("channels = 1") && !config.contains("4711")
    );
    // Read as a number, not compared as a text: its writing may change.
    let table: f64 =
        serde_json::from_str::<serde_json::Value>(&setting(card, "data/tables/ch1_A.json"))
            .unwrap()["slope"]
            .as_f64()
            .unwrap();
    assert_eq!(table, 0.12345678901234567);

    // The technician recognizes exactly this card.
    let known = std::fs::read_to_string(&report.known_hosts).unwrap();
    assert_eq!(
        known.trim(),
        format!(
            "debug-card {}",
            setting(card, "ssh_host_ed25519_key.pub").trim()
        )
    );
    // The two halves belong together, and to what was announced.
    let private = ssh_key::PrivateKey::from_openssh(setting(card, "ssh_host_ed25519_key")).unwrap();
    assert_eq!(
        private.fingerprint(Default::default()).to_string(),
        report.fingerprint
    );

    // The rest of the disk is the one of the release.
    let (made, origin) = (std::fs::read(card).unwrap(), disk(Some(FORMAT)));
    // The Linux partition, which this tool cannot read, and the table.
    // One byte changed there could stop the card at its start.
    assert_eq!(made.len(), origin.len());
    assert_eq!(made[made.len() - 5000..], origin[origin.len() - 5000..]);
    assert_eq!(made[..512], origin[..512]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // It holds the key of the tunnel: only for its owner.
        assert_eq!(
            std::fs::metadata(card).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}

/// Two cards never share an identity: a lost one must not open the other.
///
/// Also with the same files and at the same second, as when a first card was badly written.
#[test]
fn each_card_is_different() {
    let folder = tempfile::tempdir().unwrap();
    let mut request = request(folder.path());
    let first = prepare(&request, now()).unwrap();
    // The same request, for a second card.
    request.output = folder.path().join("other.img");
    assert_ne!(
        first.fingerprint,
        prepare(&request, now()).unwrap().fingerprint
    );
}

/// Each mistake is told before anything is created, and by its real cause.
///
/// A technician prepares a card a few times a year, often in a hurry: the message replaces the manual.
/// Two files must be absent afterwards, the image and the identity beside it, because a half-made image
/// looks like a good one.
#[test]
fn refusals_leave_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let good = request(folder.path());
    // Gives the path, which is what a request holds.
    let write = |name: &str, content: &[u8]| {
        let path = folder.path().join(name);
        std::fs::write(&path, content).unwrap();
        path
    };
    // What the message must say, and the mistake.
    let cases: Vec<(&str, Mistake)> = vec![
        ("nobody could enter", Box::new(|r| r.tunnel = None)),
        // A normal image, the most probable mistake. Then one of a future release.
        (
            "take the file with \"debug\"",
            Box::new(|r| r.image = write("normal.img", &disk(None))),
        ),
        (
            "another version",
            Box::new(|r| r.image = write("future.img", &disk(Some("format=9")))),
        ),
        // Two files that are no disk at all.
        (
            "not the disk image",
            Box::new(|r| r.image = write("photo.img", &[7; 4000])),
        ),
        (
            "not the disk image",
            Box::new(|r| r.image = write("empty.img", b"")),
        ),
        // The three mistakes with a key.
        (
            "PRIVATE key",
            Box::new(|r| r.ssh_key = write("id", b"-----BEGIN OPENSSH PRIVATE KEY-----")),
        ),
        (
            "exactly one",
            Box::new(|r| r.ssh_key = write("two.pub", b"ssh-ed25519 a\nssh-ed25519 b\n")),
        ),
        (
            "not an SSH public key",
            Box::new(|r| r.ssh_key = write("bad.pub", b"command=\"x\" ssh-ed25519 a")),
        ),
        // The command shown by Cloudflare, copied as a whole.
        (
            "not a tunnel token",
            Box::new(|r| {
                r.tunnel = Some(write(
                    "command.txt",
                    format!("cloudflared {}", token()).as_bytes(),
                ))
            }),
        ),
        // The configuration: format, encoding, size, syntax, and a field that does not exist.
        (
            "must be a .toml",
            Box::new(|r| r.config = write("client.ini", b"")),
        ),
        (
            "not a text file",
            Box::new(|r| r.config = write("binary.toml", &[0xFF, 0xFE])),
        ),
        (
            "too large",
            Box::new(|r| r.config = write("large.toml", &vec![b'\n'; (10 << 20) + 1])),
        ),
        (
            "near line 2",
            Box::new(|r| r.config = write("broken.toml", b"a = 1\nmenu = 4711 4711\n")),
        ),
        (
            "does not exist",
            Box::new(|r| r.keep_fields = vec!["passwords.other".into()]),
        ),
        // Names with a typing error.
        ("reading", Box::new(|r| r.config = "missing.toml".into())),
        ("opening", Box::new(|r| r.image = "missing.img".into())),
    ];
    for (expected, change) in cases {
        // A new copy: the mistakes must not add up.
        let mut request = good.clone();
        change(&mut request);
        let error = prepare(&request, now()).unwrap_err().to_string();
        assert!(error.contains(expected), "{expected}: {error}");
        // No secret in a message, even when it is the part that is wrong.
        assert!(
            !error.contains("4711") && !error.contains("Throwaway0"),
            "{error}"
        );
        // Neither the image nor the file beside it.
        assert!(!request.output.exists(), "{expected}");
        assert!(
            !folder.path().join("card.img.known_hosts").exists(),
            "{expected}"
        );
    }
}

/// Neither an existing file nor an image that is already prepared is used again.
///
/// The first case would destroy a file of the technician. The second would mix two interventions: the key
/// or the tunnel of the former one could stay on the card.
#[test]
fn nothing_is_replaced() {
    let folder = tempfile::tempdir().unwrap();
    let mut request = request(folder.path());
    prepare(&request, now()).unwrap();
    // The whole content: a date alone would not prove anything.
    let before = std::fs::read(&request.output).unwrap();
    assert!(
        prepare(&request, now())
            .unwrap_err()
            .to_string()
            .contains("creating")
    );
    assert_eq!(std::fs::read(&request.output).unwrap(), before);
    // The prepared image as a source: it holds the keys of another intervention.
    request.image = request.output.clone();
    request.output = folder.path().join("second.img");
    assert!(
        prepare(&request, now())
            .unwrap_err()
            .to_string()
            .contains("already has settings")
    );
    assert!(!request.output.exists());
}
