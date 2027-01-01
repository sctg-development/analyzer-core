//! The drawing in memory, as a display would receive it. No display is needed.
//!
//! The fault to fear is a picture that is slanted, in wrong colours or cut: each display arranges its memory in its own way, and ours are
//! not all here to try. The positions below were worked out by hand, not copied from an answer of the program.

use std::fs;
use std::path::Path;

use boot_screen::{Picture, Screen};

/// Night colour around the picture.
const DARK: [u8; 3] = [11, 12, 17];
/// Three different values: two colours exchanged are then seen.
const RED: [u8; 3] = [205, 21, 23];

/// A display, described in one line.
fn screen(width: usize, height: usize, bits: usize, stride: usize) -> Screen {
    Screen {
        width,
        height,
        bits,
        stride,
    }
}

/// A dark frame, one pixel wide, around red: the first pixel gives the colour of the rest of the screen.
fn framed(width: usize, height: usize) -> Picture {
    let edge = |x: usize, y: usize| x == 0 || y == 0 || x == width - 1 || y == height - 1;
    let pixels = (0..height)
        .flat_map(|y| (0..width).flat_map(move |x| if edge(x, y) { DARK } else { RED }))
        .collect();
    Picture {
        width,
        height,
        pixels,
    }
}

/// Writes a picture of two pixels, in the given kind of colours.
fn write(path: &Path, colour: png::ColorType, pixels: &[u8]) {
    let mut encoder = png::Encoder::new(fs::File::create(path).unwrap(), 2, 1);
    // Eight bits for each colour is what the library does by itself.
    encoder.set_color(colour);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(pixels)
        .unwrap();
}

/// The usual case: a square picture on a wide screen.
#[test]
fn picture_is_centred_and_not_deformed() {
    // A stride longer than the line, as real displays have: a mistake there gives a slanted picture.
    let screen = screen(200, 100, 32, 832);
    let memory = screen.compose(&framed(400, 400));
    // Blue, green, red, then the opacity: the order of the memory, not the one of the file.
    let red = |x: usize, y: usize| memory[y * 832 + x * 4..][..4] == [23, 21, 205, 255];
    // A longer answer would be refused by the kernel, a shorter one would leave the end of the screen as it was.
    assert_eq!(memory.len(), 83_200);
    // The height decides: 60 pixels, hence 60 in width too, from 70 to 130 and from 20 to 80.
    assert!(red(100, 50) && red(72, 50) && red(127, 50) && red(100, 22) && red(100, 77));
    assert!(!red(68, 50) && !red(131, 50) && !red(100, 18) && !red(100, 81));
    assert_eq!(memory[..4], [17, 12, 11, 255]);
    // Beyond the visible line nothing is written.
    assert_eq!(memory[800..832], [0; 32]);
}

/// A picture smaller than its place, and the other limit: both are rare, and would show as an overflow or an empty screen.
#[test]
fn small_picture_grows_and_wide_one_is_limited_by_the_width() {
    // The VGA of the old computers: three bytes, and no room at the end of the lines.
    let screen = screen(100, 100, 24, 300);
    let memory = screen.compose(&framed(30, 3));
    // Without the fourth byte of the previous test.
    let red = |x: usize, y: usize| memory[y * 300 + x * 3..][..3] == [23, 21, 205];
    // 60 wide, 6 high: lines 47 to 52, of which the two in the middle are red.
    assert!(red(50, 49) && red(50, 50) && !red(50, 47) && !red(50, 52) && !red(50, 46));
}

/// The display of a Raspberry Pi often has 16 bits. A wrong order gives a green or blue logo.
#[test]
fn sixteen_bits_keep_the_order_of_the_colours() {
    // As small as possible: only the first pixel is read.
    let screen = screen(10, 10, 16, 20);
    let plain = Picture {
        width: 1,
        height: 1,
        pixels: vec![255, 0, 0],
    };
    // Red alone is the five highest bits, in the second byte.
    assert_eq!(screen.compose(&plain)[..2], [0x00, 0xF8]);
}

/// The files of `/sys/class/graphics/fb0`, as the kernel writes them.
#[test]
fn display_is_described_by_the_kernel() {
    let folder = tempfile::tempdir().unwrap();
    let set = |name: &str, text: &str| fs::write(folder.path().join(name), text).unwrap();
    // No monitor: the folder does not exist. The program must end, not wait.
    assert!(Screen::ask(folder.path()).is_err(), "no display");
    // A common monitor, seen by a Raspberry Pi.
    set("virtual_size", "1920,1080\n");
    set("bits_per_pixel", "16\n");
    set("stride", "3840\n");
    assert_eq!(
        Screen::ask(folder.path()).unwrap(),
        screen(1920, 1080, 16, 3840)
    );
    // A display that we would fill with noise, lines shorter than their pixels, then a text that is not a size.
    for (name, text) in [
        ("bits_per_pixel", "8"),
        ("bits_per_pixel", "32"),
        ("virtual_size", "large"),
    ] {
        set(name, text);
        assert!(Screen::ask(folder.path()).is_err(), "{name} = {text}");
    }
}

/// What an editor of pictures may save by mistake.
#[test]
fn only_opaque_pictures_are_read() {
    let folder = tempfile::tempdir().unwrap();
    // First the kind that the products must provide.
    let path = folder.path().join("picture.png");
    write(&path, png::ColorType::Rgb, &[1, 2, 3, 4, 5, 6]);
    assert_eq!(
        Picture::read(&path).unwrap(),
        Picture {
            width: 2,
            height: 1,
            pixels: vec![1, 2, 3, 4, 5, 6]
        }
    );
    // Black and fully transparent: the screen would show one or the other, by chance.
    write(&path, png::ColorType::Rgba, &[0; 8]);
    assert!(Picture::read(&path).is_err());
    // A file cut by a full disk, for example.
    fs::write(&path, "not a picture").unwrap();
    assert!(Picture::read(&path).is_err());
}
