//! `boot-screen <picture.png> [console [folder memory]]`: shows the picture on the external screen, then ends. The picture stays.
//!
//! console: virtual console that is silenced, `/dev/tty1` by default. Without this, the kernel could write over the picture. The
//! other consoles still work: Alt + F2 on a keyboard gives one.
//!
//! folder, memory: description and memory of the display, `/sys/class/graphics/fb0` and `/dev/fb0` by default. The check of an image gives
//! files instead: the computer that runs it may have a display of its own.
//!
//! Started by `boot-screen.service` each time that a display appears, so also when a monitor is connected after the start.

use std::env;
use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    // Four words at most: a library for the command line would be larger than the program.
    let words: Vec<String> = env::args().skip(1).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let (console, folder, memory) = ("/dev/tty1", "/sys/class/graphics/fb0", "/dev/fb0");
    let (picture, console, folder, memory) = match words[..] {
        [picture] => (picture, console, folder, memory),
        [picture, console] => (picture, console, folder, memory),
        [picture, console, folder, memory] => (picture, console, folder, memory),
        _ => {
            eprintln!("usage: boot-screen <picture.png> [console [folder memory]]");
            return ExitCode::from(2);
        }
    };
    // The status is for the journal only. Nothing waits for this program.
    match boot_screen::show(
        Path::new(picture),
        console,
        (Path::new(folder), Path::new(memory)),
    ) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("boot-screen: {error}");
            ExitCode::FAILURE
        }
    }
}
