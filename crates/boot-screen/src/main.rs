//! `boot-screen <picture.png> [console]`: shows the picture on the external screen, then ends. The picture stays.
//!
//! console: virtual console that is silenced, `/dev/tty1` by default. Without this, the kernel could write over the picture. The
//! other consoles still work: Alt + F2 on a keyboard gives one.
//!
//! Started by `boot-screen.service` each time that a display appears, so also when a monitor is connected after the start.

use std::path::Path;
use std::process::ExitCode;
use std::{env, fs, io};

use boot_screen::{Picture, Screen};

/// Tells the kernel that this console shows graphics: it then draws no text in it, not even the cursor.
#[cfg(target_os = "linux")]
fn silence(console: &str) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    // Values of `linux/kd.h`, which libc does not have.
    const KDSETMODE: libc::c_ulong = 0x4B3A;
    const KD_GRAPHICS: libc::c_ulong = 1;
    let file = fs::OpenOptions::new().write(true).open(console)?;
    // SAFETY: the file is open during the call, and this order takes a number, not a pointer.
    let answer = unsafe { libc::ioctl(file.as_raw_fd(), KDSETMODE as _, KD_GRAPHICS) };
    if answer == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// The other systems only build and test the drawing.
#[cfg(not(target_os = "linux"))]
fn silence(_: &str) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Everything in order. Any error ends here: a screen without picture is not a reason to disturb the instrument.
fn show(picture: &str, console: &str) -> io::Result<()> {
    let picture = Picture::read(Path::new(picture))?;
    // The kernel removes and makes this folder again when its driver changes, during the first seconds.
    let screen = Screen::ask(Path::new("/sys/class/graphics/fb0"))?;
    // Before the drawing: the change of mode may clear the screen. A picture with some text over it is better than nothing.
    if let Err(error) = silence(console) {
        eprintln!("boot-screen: {console}: {error}");
    }
    fs::write("/dev/fb0", screen.compose(&picture))
}

fn main() -> ExitCode {
    // Two words at most: a library for the command line would be larger than the program.
    let words: Vec<String> = env::args().skip(1).collect();
    let (picture, console) = match words.as_slice() {
        [picture] => (picture.as_str(), "/dev/tty1"),
        [picture, console] => (picture.as_str(), console.as_str()),
        _ => {
            eprintln!("usage: boot-screen <picture.png> [console]");
            return ExitCode::from(2);
        }
    };
    // The status is for the journal only. Nothing waits for this program.
    match show(picture, console) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("boot-screen: {error}");
            ExitCode::FAILURE
        }
    }
}
