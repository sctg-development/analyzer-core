//! One picture in the middle of a screen, written straight into the memory of the display (`/dev/fb0`).
//!
//! An instrument may be shown with an external screen (HDMI or VGA) at a trade show. Nobody must then see the messages of
//! Linux. The logo of the Raspberry Pi kernel was refused: with no console left, which is our case because the serial port
//! belongs to Modbus, it can stop the start. This program cannot: when it fails, the screen stays black and the instrument works.
//!
//! The picture belongs to the product, never to this crate. The colour of its first pixel fills the rest of the screen.

use std::path::Path;
use std::{fs, io};

/// Part of the screen, in per cent of each side, that the picture may fill. Old monitors hide their edges.
const SHARE: usize = 60;

/// A picture without transparency, three bytes (red, green, blue) for each pixel, line by line.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    /// Number of pixels in a line.
    pub width: usize,
    /// Number of lines.
    pub height: usize,
    /// `width * height * 3` bytes.
    pub pixels: Vec<u8>,
}

/// How the memory of the display is arranged. It changes with the monitor: it is asked at each start, never assumed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Screen {
    /// Number of pixels in a line.
    pub width: usize,
    /// Number of lines.
    pub height: usize,
    /// Bits of one pixel: 16, 24 or 32.
    pub bits: usize,
    /// Bytes from one line to the next. Often more than the pixels need.
    pub stride: usize,
}

/// A file or a display that exists, but that this program cannot use. The text goes to the journal of the card.
fn invalid(text: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, text.into())
}

impl Picture {
    /// Reads a PNG file, 8 bits for each colour. Transparency is refused: what is behind it would depend on the screen.
    pub fn read(path: &Path) -> io::Result<Self> {
        let mut decoder = png::Decoder::new(io::BufReader::new(fs::File::open(path)?));
        // A picture with a palette becomes an ordinary one.
        decoder.set_transformations(png::Transformations::EXPAND);
        let mut reader = decoder.read_info().map_err(|e| invalid(e.to_string()))?;
        // Asked before the memory is taken: the file could announce any size.
        let size = reader
            .output_buffer_size()
            .ok_or_else(|| invalid("the picture is too large"))?;
        let mut pixels = vec![0; size];
        let info = reader
            .next_frame(&mut pixels)
            .map_err(|e| invalid(e.to_string()))?;
        // Found when the image of the card is checked, and not in front of a visitor.
        if info.color_type != png::ColorType::Rgb || info.bit_depth != png::BitDepth::Eight {
            return Err(invalid(
                "the picture must be in RGB, 8 bits, without transparency",
            ));
        }
        // The library asks for room enough for the widest case.
        pixels.truncate(info.buffer_size());
        Ok(Self {
            width: info.width as usize,
            height: info.height as usize,
            pixels,
        })
    }

    /// Mean colour of a rectangle, never empty. The mean keeps thin strokes of a text readable when the picture gets smaller.
    fn mean(&self, x: std::ops::Range<usize>, y: std::ops::Range<usize>) -> [u8; 3] {
        // usize: a picture much larger than the screen puts thousands of pixels in one.
        let mut sum = [0usize; 3];
        for line in y.clone() {
            for pixel in self.pixels
                [(line * self.width + x.start) * 3..(line * self.width + x.end) * 3]
                .as_chunks::<3>()
                .0
                .iter()
            {
                (0..3).for_each(|i| sum[i] += pixel[i] as usize);
            }
        }
        sum.map(|total| (total / (x.len() * y.len())) as u8)
    }
}

impl Screen {
    /// Asks the kernel about a display. `folder` is `/sys/class/graphics/fb0`, or a copy of it in a test.
    pub fn ask(folder: &Path) -> io::Result<Self> {
        let text = |name: &str| fs::read_to_string(folder.join(name)).map(|t| t.trim().to_owned());
        let number = |t: &str| {
            t.trim()
                .parse::<usize>()
                .map_err(|e| invalid(format!("{t:?}: {e}")))
        };
        // Each file holds one value and an end of line.
        let size = text("virtual_size")?;
        let (width, height) = size
            .split_once(',')
            .ok_or_else(|| invalid(format!("size {size:?}")))?;
        let screen = Self {
            width: number(width)?,
            height: number(height)?,
            bits: number(&text("bits_per_pixel")?)?,
            stride: number(&text("stride")?)?,
        };
        // Eight bits would need a table of colours. None of our computers starts in such a mode.
        if ![16, 24, 32].contains(&screen.bits)
            || screen.stride < screen.width * screen.bits / 8
            || screen.height == 0
            || screen.width == 0
        {
            return Err(invalid(format!("display not supported: {screen:?}")));
        }
        Ok(screen)
    }

    /// One pixel in the order of the memory. All our displays are "little endian": blue comes first.
    ///
    /// The size of the answer is always `bits / 8`, so that it fits in its place.
    fn bytes(&self, [red, green, blue]: [u8; 3]) -> Vec<u8> {
        if self.bits == 16 {
            // 5, 6 and 5 bits: the eye sees green best.
            let word = (red as u16 >> 3) << 11 | (green as u16 >> 2) << 5 | blue as u16 >> 3;
            return word.to_le_bytes().to_vec();
        }
        let mut pixel = vec![blue, green, red];
        // The fourth byte is ignored by most displays and is the opacity for the others.
        pixel.resize(self.bits / 8, 255);
        pixel
    }

    /// The whole memory of the display with the picture in its middle, as large as [`SHARE`] allows, never deformed.
    pub fn compose(&self, picture: &Picture) -> Vec<u8> {
        // Both limits are tried, and the smaller picture wins.
        let (wide, high) = (self.width * SHARE / 100, self.height * SHARE / 100);
        let (wide, high) = if wide * picture.height <= high * picture.width {
            (wide, wide * picture.height / picture.width)
        } else {
            (high * picture.width / picture.height, high)
        };
        // What is left is shared between the two sides.
        let (left, top) = ((self.width - wide) / 2, (self.height - high) / 2);
        let empty = self.bytes(picture.mean(0..1, 0..1));
        // All in memory first, then written in one go: the picture appears complete, not line after line.
        let mut memory = vec![0; self.stride * self.height];
        for (y, line) in memory.chunks_exact_mut(self.stride).enumerate() {
            for (x, pixel) in line
                .chunks_exact_mut(self.bits / 8)
                .take(self.width)
                .enumerate()
            {
                let inside = (left..left + wide).contains(&x) && (top..top + high).contains(&y);
                // By far the most frequent case: nothing to calculate.
                if !inside {
                    pixel.copy_from_slice(&empty);
                    continue;
                }
                // The part of the picture that falls on this pixel: at least one of its own pixels, also when the picture grows.
                let part = |at: usize, to: usize, from: usize| {
                    let start = at * from / to;
                    start..((at + 1) * from / to).max(start + 1)
                };
                let colour = picture.mean(
                    part(x - left, wide, picture.width),
                    part(y - top, high, picture.height),
                );
                pixel.copy_from_slice(&self.bytes(colour));
            }
        }
        memory
    }
}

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

/// Everything in order: reads the picture, silences the console, then writes the picture on the display.
///
/// `display`: folder where the kernel describes the display, then its memory. They are given so that a test can use files.
/// Any error ends here: a screen without picture is not a reason to disturb the instrument.
pub fn show(picture: &Path, console: &str, display: (&Path, &Path)) -> io::Result<()> {
    let picture = Picture::read(picture)?;
    // The kernel removes and makes this folder again when its driver changes, during the first seconds.
    let screen = Screen::ask(display.0)?;
    // Before the drawing: the change of mode may clear the screen. A picture with some text over it is better than nothing.
    if let Err(error) = silence(console) {
        eprintln!("boot-screen: {console}: {error}");
    }
    fs::write(display.1, screen.compose(&picture))
}
