//! The program itself, as the technician starts it.
//!
//! The other files test the library. What is only visible here: the options and their mistakes, the text
//! that a person reads, and the exit code that a script would read.
//!
//! Nothing here can write on a disk. The two refusals of `write` stop before it opens anything, and no
//! test may ever give a device that exists with the option that allows to erase it.

mod common;

use std::process::{Command, Output};

/// Runs `debug-card` with these arguments, and waits for its end.
///
/// The real program that was just compiled, not a copy installed on this computer.
fn debug_card(arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_debug-card"))
        .args(arguments)
        .output()
        .unwrap()
}

/// The complete command of the manual. Only this test sees what a person sees.
#[test]
fn prepares_without_showing_a_secret() {
    let folder = tempfile::tempdir().unwrap();
    let request = common::request(folder.path());
    // As a text: the paths of Windows have other signs between the folders.
    let path = |name: &str| folder.path().join(name).display().to_string();
    // The files that `common::request` has written.
    let (image, config, key, token) = (
        path("debug.img.xz"),
        path("client.toml"),
        path("key.pub"),
        path("token.txt"),
    );
    // Everything except the network, which changes below.
    let base = [
        "prepare",
        "--image",
        &image,
        "--config",
        &config,
        "--ssh-key",
        &key,
        "--tunnel",
        &token,
        "--expires",
        "14d",
        "--output",
    ];
    let with = |output: &str, more: &[&str]| {
        let mut arguments = base.to_vec();
        arguments.push(output);
        arguments.extend(more);
        debug_card(&arguments)
    };
    // The two ways to enter, hence the two commands to copy.
    let answer = with(&path("card.img"), &["--network", "dhcp", "--lan"]);
    let text = String::from_utf8(answer.stdout).unwrap();
    // With the message of the program: an exit code alone would explain nothing.
    assert!(
        answer.status.success(),
        "{}",
        String::from_utf8_lossy(&answer.stderr)
    );
    // What the technician has to check or to copy.
    for expected in [
        "client.toml: passwords.menu",
        "SHA256:",
        "The card closes on",
        "ProxyCommand",
        "On site",
    ] {
        assert!(text.contains(expected), "{expected}: {text}");
    }
    // The two secrets of the request.
    assert!(!text.contains("4711") && !text.contains(&common::token()));
    // DHCP: no file at all, and not an empty one.
    assert!(common::read_fat(&request.output, "debug-card/network.nmconnection").is_none());

    // Options that would be ignored, or that are missing.
    for more in [
        // A name server without a fixed address.
        &["--network", "dhcp", "--dns", "192.0.2.1"][..],
        // Neither router nor name server.
        &["--network", "static", "--address", "192.0.2.10/24"],
        // No name server: the tunnel would never find its address.
        &[
            "--network",
            "static",
            "--address",
            "192.0.2.10/24",
            "--gateway",
            "192.0.2.1",
        ],
    ] {
        let answer = with(&path("other.img"), more);
        assert!(!answer.status.success(), "{more:?}");
        // A sentence of the program, not the trace of a crash.
        assert!(
            String::from_utf8(answer.stderr)
                .unwrap()
                .starts_with("debug-card: ")
        );
    }
}

/// Without the option, the question is not even asked.
///
/// The confirmation itself is tested in `parts.rs`, with answers that need no keyboard.
#[test]
fn a_card_is_never_erased_by_default() {
    // This file does not exist: the option is looked at first.
    let answer = debug_card(&["write", "--image", "a.img", "--device", "/dev/null"]);
    assert!(!answer.status.success());
    assert!(
        String::from_utf8(answer.stderr)
            .unwrap()
            .contains("--erase-device")
    );
    // Not a disk: refused on every system, before anything is opened for writing.
    let folder = tempfile::tempdir().unwrap();
    let image = folder.path().join("a.img");
    std::fs::write(&image, b"x").unwrap();
    // A real image this time, and the option: only the device is wrong.
    let answer = debug_card(&[
        "write",
        "--image",
        &image.display().to_string(),
        "--device",
        "/dev/null",
        "--erase-device",
    ]);
    assert!(!answer.status.success());
}
