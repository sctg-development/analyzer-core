//! HD44780 20x4 character display driven through a PCF8574 I2C I/O expander
//! (the common "I2C LCD backpack").
//!
//! # PCF8574 pin mapping (standard backpack)
//!
//! ```text
//! PCF8574 bit:  P7  P6  P5  P4  P3         P2  P1  P0
//! HD44780 pin:  D7  D6  D5  D4  backlight  E   RW  RS
//! ```
//!
//! Writing one byte to the expander sets all eight lines at once. Only the upper data lines
//! D4..D7 are wired, so the controller is used in **4-bit mode**: every 8-bit instruction or
//! character is sent as two nibbles (high nibble first). A nibble is latched by the HD44780 on
//! the **falling edge of E**, which is why each nibble is written twice: once with E = 1, then
//! with E = 0 (the E pulse must last ≥ 450 ns; one I2C byte at 100-400 kHz already lasts
//! 20-90 µs, so the timing is met by construction). RW is kept at 0 (write only, the busy flag
//! is never read): fixed delays are used instead (37 µs for most instructions, 1.52 ms for
//! *clear* and *home*).
//!
//! Some backpacks (PCF8574A) answer at 0x3F instead of 0x27; a few clones use a different bit
//! mapping and would need a different constant set.
//!
//! # DDRAM layout of a 20x4 module
//!
//! A 20x4 module is electrically a 2-line controller of 40 characters per line, folded:
//!
//! ```text
//! row 0: 0x00..0x13    row 1: 0x40..0x53
//! row 2: 0x14..0x27    row 3: 0x54..0x67
//! ```
//!
//! hence [`ROW_OFFSETS`].

use embedded_hal::delay::DelayNs;
use embedded_hal::i2c::I2c;

use crate::{HalError, HalResult, TextDisplay};

/// Default address of a PCF8574 backpack (A0..A2 open).
pub const DEFAULT_ADDRESS: u8 = 0x27;
/// Number of columns.
pub const COLS: usize = 20;
/// Number of rows.
pub const ROWS: usize = 4;

/// Expander bit P0: register select (0 = instruction, 1 = data).
pub const BIT_RS: u8 = 0x01;
/// Expander bit P1: read/write (always 0 = write).
pub const BIT_RW: u8 = 0x02;
/// Expander bit P2: enable strobe (data latched on the falling edge).
pub const BIT_EN: u8 = 0x04;
/// Expander bit P3: backlight transistor.
pub const BIT_BL: u8 = 0x08;

/// Clear display, cursor home (1.52 ms).
pub const CMD_CLEAR: u8 = 0x01;
/// Cursor home (1.52 ms).
pub const CMD_HOME: u8 = 0x02;
/// Entry mode set: increment address, no display shift.
pub const CMD_ENTRY_MODE: u8 = 0x06;
/// Display control: display ON, cursor OFF, blink OFF.
pub const CMD_DISPLAY_ON: u8 = 0x0C;
/// Function set: 4-bit interface (DL = 0), 2 logical lines (N = 1), 5x8 font.
pub const CMD_FUNCTION_4BIT_2LINE: u8 = 0x28;
/// Set DDRAM address (OR with the 7-bit address).
pub const CMD_SET_DDRAM: u8 = 0x80;

/// DDRAM address of the first character of each row of a 20x4 module.
pub const ROW_OFFSETS: [u8; ROWS] = [0x00, 0x40, 0x14, 0x54];

/// Maps a Unicode character to the HD44780 character ROM (code page A00, Japanese ROM).
///
/// ASCII 0x20..0x7D is identical; a few useful symbols exist in the upper half (degree sign,
/// micro); accented letters are folded to their base letter; anything else becomes `?`.
pub fn to_hd44780(c: char) -> u8 {
    match c {
        ' '..='}' => c as u8,
        '°' => 0xDF,
        'µ' => 0xE4,
        'é' | 'è' | 'ê' | 'ë' => b'e',
        'É' | 'È' | 'Ê' => b'E',
        'à' | 'â' | 'ä' => b'a',
        'À' | 'Â' => b'A',
        'ô' | 'ö' => b'o',
        'ù' | 'û' | 'ü' => b'u',
        'î' | 'ï' => b'i',
        'ç' => b'c',
        'Ç' => b'C',
        '³' => b'3',
        _ => b'?',
    }
}

/// Pads or truncates a line to exactly 20 characters.
pub fn fit_line(s: &str) -> String {
    let mut out: String = s.chars().take(COLS).collect();
    while out.chars().count() < COLS {
        out.push(' ');
    }
    out
}

/// HD44780 driver over a PCF8574 expander.
pub struct Hd44780Pcf8574<I2C, D> {
    i2c: I2C,
    delay: D,
    address: u8,
    /// Backlight state, OR-ed into every expander write.
    backlight: bool,
    /// Content currently on screen, so that only modified rows are rewritten. Rewriting a full
    /// row costs 2 x 21 nibbles x 2 I2C bytes ≈ 84 bytes ≈ 2 ms at 400 kHz.
    shadow: [Option<String>; ROWS],
}

impl<I2C: I2c, D: DelayNs> Hd44780Pcf8574<I2C, D> {
    /// Creates the driver; call [`TextDisplay::init`] before use.
    pub fn new(i2c: I2C, delay: D, address: u8) -> Self {
        Self {
            i2c,
            delay,
            address,
            backlight: true,
            shadow: Default::default(),
        }
    }

    /// Sets the 8 expander outputs (backlight bit added automatically).
    fn expander_write(&mut self, data: u8) -> HalResult<()> {
        let bl = if self.backlight { BIT_BL } else { 0 };
        self.i2c
            .write(self.address, &[data | bl])
            .map_err(|e| HalError::I2c(format!("{e:?}")))
    }

    /// Sends one 4-bit nibble: present data with E high, then drop E (falling edge latches).
    fn write_nibble(&mut self, nibble: u8, rs: bool) -> HalResult<()> {
        let data = (nibble << 4) | if rs { BIT_RS } else { 0 };
        self.expander_write(data | BIT_EN)?;
        self.delay.delay_us(1); // E pulse width >= 450 ns
        self.expander_write(data)?;
        self.delay.delay_us(50); // > 37 µs execution time of most instructions
        Ok(())
    }

    /// Sends an 8-bit value as two nibbles, high nibble first.
    fn write_byte(&mut self, byte: u8, rs: bool) -> HalResult<()> {
        self.write_nibble(byte >> 4, rs)?;
        self.write_nibble(byte & 0x0F, rs)
    }

    /// Sends an instruction (RS = 0) and waits for its execution time.
    pub fn command(&mut self, cmd: u8) -> HalResult<()> {
        self.write_byte(cmd, false)?;
        if cmd == CMD_CLEAR || cmd == CMD_HOME {
            // These two are slow (1.52 ms typical).
            self.delay.delay_ms(2);
        }
        Ok(())
    }

    /// Moves the cursor (clamped to the 20x4 area).
    pub fn set_cursor(&mut self, col: usize, row: usize) -> HalResult<()> {
        let addr = ROW_OFFSETS[row.min(ROWS - 1)] + col.min(COLS - 1) as u8;
        self.command(CMD_SET_DDRAM | addr)
    }

    /// Writes characters (RS = 1) at the current cursor position.
    pub fn write_str(&mut self, s: &str) -> HalResult<()> {
        for c in s.chars() {
            self.write_byte(to_hd44780(c), true)?;
        }
        Ok(())
    }
}

impl<I2C: I2c + Send, D: DelayNs + Send> TextDisplay for Hd44780Pcf8574<I2C, D> {
    /// Initialisation "by instruction" (HD44780 datasheet, figure 24, 4-bit interface).
    ///
    /// The controller may be in any state (8-bit after power-up, or half-way through a 4-bit
    /// byte after a glitch). Sending the nibble 0x3 three times forces 8-bit mode whatever the
    /// state, then 0x2 switches to 4-bit mode; from there full bytes can be sent. This makes
    /// the sequence safe to repeat periodically as a recovery measure.
    fn init(&mut self) -> HalResult<()> {
        self.shadow = Default::default();
        // Wait > 40 ms after VCC rises to 2.7 V.
        self.delay.delay_ms(50);
        self.expander_write(0)?;
        // 0x3 (> 4.1 ms), 0x3 (> 100 µs), 0x3: three "function set 8-bit".
        for wait_us in [4500, 4500, 150] {
            self.write_nibble(0x03, false)?;
            self.delay.delay_us(wait_us);
        }
        // 0x2: function set with DL = 0 => 4-bit interface from now on.
        self.write_nibble(0x02, false)?;
        self.command(CMD_FUNCTION_4BIT_2LINE)?;
        self.command(CMD_DISPLAY_ON)?;
        self.command(CMD_CLEAR)?;
        self.command(CMD_ENTRY_MODE)?;
        Ok(())
    }

    fn show(&mut self, lines: &[String; 4]) -> HalResult<()> {
        for (row, line) in lines.iter().enumerate() {
            let fitted = fit_line(line);
            // Skip unchanged rows: less I2C traffic and no flicker.
            if self.shadow[row].as_deref() == Some(fitted.as_str()) {
                continue;
            }
            self.set_cursor(0, row)?;
            self.write_str(&fitted)?;
            self.shadow[row] = Some(fitted);
        }
        Ok(())
    }

    fn set_backlight(&mut self, on: bool) -> HalResult<()> {
        self.backlight = on;
        // Any write refreshes the backlight bit; E stays low so nothing is latched.
        self.expander_write(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn charset_and_fit() {
        assert_eq!(to_hd44780('A'), b'A');
        assert_eq!(to_hd44780('é'), b'e');
        assert_eq!(to_hd44780('°'), 0xDF);
        assert_eq!(fit_line("abc").len(), 20);
        assert_eq!(fit_line(&"x".repeat(30)).len(), 20);
    }
}
