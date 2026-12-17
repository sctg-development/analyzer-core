//! Hardware abstraction layer shared by the SCTG gas analyzers.
//!
//! Applications only know the small traits defined here (analog input, analog outputs,
//! relays, text display, keypad); the drivers are written against the `embedded-hal` 1.0
//! traits, so the same code runs on a Raspberry Pi (over `/dev/i2c-N`), on any other Linux
//! board, and against the virtual devices of [`testing`] on a development PC.
//!
//! * [`ads1115`]: 16-bit I2C ADC with divider compensation and oversampling;
//! * [`mcp4728`]: quad 12-bit I2C DAC driving 4-20 mA / 0-10 V outputs;
//! * [`bus`]: register-level helpers (read / write a register, probe an address) on any I2C bus;
//! * [`linux`] (feature `linux-i2c`, Linux only): the `/dev/i2c-N` character device;
//! * [`lcd`]: HD44780 20x4 character display behind a PCF8574 I2C backpack;
//! * [`testing`] (feature `testing`): virtual I2C devices, to test drivers and applications
//!   without hardware.

pub mod ads1115;
pub mod bus;
pub mod lcd;
#[cfg(all(feature = "linux-i2c", target_os = "linux"))]
pub mod linux;
pub mod mcp4728;
#[cfg(any(test, feature = "testing"))]
pub mod testing;

use thiserror::Error;

/// Errors reported by hardware drivers.
///
/// Errors are deliberately coarse: the supervisor only needs to know that an access failed
/// (it then raises the MES alarm and retries); the text is logged for the technician.
#[derive(Debug, Error)]
pub enum HalError {
    /// Bus-level failure (NACK, arbitration loss, missing device, permission denied...).
    #[error("I2C bus error: {0}")]
    I2c(String),
    /// GPIO access failure (pin busy, `/dev/gpiomem` permission...).
    #[error("GPIO error: {0}")]
    Gpio(String),
    /// A device did not answer in time (e.g. ADS1115 conversion never completed).
    #[error("timeout: {0}")]
    Timeout(&'static str),
    /// Invalid argument (channel not wired, input number out of range...).
    #[error("invalid parameter: {0}")]
    Param(String),
    /// Operating-system I/O error (terminal, device node...).
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// Result type used by all HAL traits.
pub type HalResult<T> = Result<T, HalError>;

/// Analog input front end: one voltage per channel.
///
/// Returns the voltage at the **signal source** (e.g. the 0-10 V output of a conditioning
/// amplifier): any resistor divider placed in front of the ADC has already been compensated.
pub trait AnalogFrontEnd: Send {
    /// `channel`: measurement channel, numbered from 1.
    fn read_volts(&mut self, channel: u8) -> HalResult<f64>;
}

/// Alarm relay outputs, indexed 1..=n.
pub trait RelayBank: Send {
    /// Energises (`on = true`) or releases relay `index`.
    ///
    /// The *electrical* state is given here; fail-safe (normally energised) logic is resolved
    /// by the caller.
    fn set_relay(&mut self, index: u8, on: bool) -> HalResult<()>;
}

/// Analog outputs of the analyzer board (AO1 = 4-20 mA, AO2 = 0-10 V).
///
/// The interface works with raw DAC codes (0..4095, 1 mV per code): scaling and
/// calibration are done by the application, so that the maintenance screen can trim the
/// codes directly.
pub trait AnalogOutputs: Send {
    /// Writes the DAC code of output `index` (1..=2).
    fn set_code(&mut self, index: u8, code: u16) -> HalResult<()>;
    /// Enables / disables the current loop driver (XTR111 OD pin). Outputs without an
    /// enable input ignore it.
    fn enable(&mut self, _on: bool) -> HalResult<()> {
        Ok(())
    }
    /// State of the current loop error flag (XTR111 EF: open loop or load too high).
    /// `None` when the hardware does not report it.
    fn loop_fault(&mut self) -> Option<bool> {
        None
    }
}

/// Control lines of the 4-20 mA driver (XTR111 OD / EF), separate from the DAC so that
/// the DAC driver stays a pure I2C driver.
pub trait LoopControl: Send {
    /// `true` = output enabled (OD driven low).
    fn set_enabled(&mut self, on: bool) -> HalResult<()>;
    /// `Some(true)` = error flag active (EF low).
    fn fault(&mut self) -> Option<bool>;
}

/// No control lines wired: always enabled, never reports a fault.
pub struct NoLoopControl;

impl LoopControl for NoLoopControl {
    fn set_enabled(&mut self, _on: bool) -> HalResult<()> {
        Ok(())
    }
    fn fault(&mut self) -> Option<bool> {
        None
    }
}

/// 20 columns x 4 rows alphanumeric display.
pub trait TextDisplay: Send {
    /// (Re)initialises the display controller. Called at start-up, after an error and
    /// periodically to recover from electrical glitches.
    fn init(&mut self) -> HalResult<()>;
    /// Shows 4 lines; each line is padded / truncated to 20 characters.
    fn show(&mut self, lines: &[String; 4]) -> HalResult<()>;
    /// Switches the backlight on or off.
    fn set_backlight(&mut self, on: bool) -> HalResult<()>;
}

/// Keys of the simplified keypad (numeric pad of the analyzer front panel).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    /// Digit 0..=9.
    Digit(u8),
    /// Decimal point.
    Dot,
    /// Validation.
    Enter,
    /// Clear / backspace ("Clr").
    Clear,
    /// Escape / back (the `*` key of the original keypad).
    Escape,
    /// Up arrow (previous item / increment).
    Up,
    /// Down arrow (next item / decrement).
    Down,
}

impl Key {
    /// Character -> key mapping, as used by the original console keyboard handler and by the
    /// terminal keypad of the demonstration mode.
    pub fn from_char(c: char) -> Option<Key> {
        Some(match c {
            '0'..='9' => Key::Digit(c as u8 - b'0'),
            '.' | ',' => Key::Dot,
            '\r' | '\n' => Key::Enter,
            // Backspace (BS) or DEL depending on the terminal.
            '\u{8}' | '\u{7f}' => Key::Clear,
            // `*` on the original keypad, ESC on a PC keyboard.
            '*' | '\u{1b}' => Key::Escape,
            '+' | 'u' | 'U' => Key::Up,
            '-' | 'd' | 'D' => Key::Down,
            _ => return None,
        })
    }
}

/// Source of key presses.
pub trait Keypad: Send {
    /// Waits at most `timeout_ms` milliseconds (real time) for a key.
    ///
    /// Returns `None` on timeout; the UI loop uses this timeout as its refresh period.
    fn poll(&mut self, timeout_ms: u64) -> Option<Key>;
}

/// Resistor divider between a 0-10 V signal and the ADC input.
///
/// ```text
///  amplifier 0-10 V ──R1──┬── ADS1115 AINx
///                         R2
///  ground ────────────────┴── ADS1115 GND
/// ```
///
/// `ratio = (R1 + R2) / R2`. With R1 = 22 kΩ and R2 = 10 kΩ the ratio is 3.2, so 10 V becomes
/// 3.125 V: below the 3.3 V supply of the ADS1115 (absolute maximum VDD + 0.3 V on any input)
/// and below the ±4.096 V full scale of the programmable gain amplifier.
#[derive(Debug, Clone, Copy)]
pub struct Divider {
    /// Ratio (R1 + R2) / R2, e.g. 22 kΩ / 10 kΩ => 3.2.
    pub ratio: f64,
}

impl Divider {
    /// ADC pin voltage -> amplifier output voltage.
    pub fn to_front_end_volts(&self, pin_volts: f64) -> f64 {
        pin_volts * self.ratio
    }

    /// Amplifier output voltage -> ADC pin voltage.
    pub fn to_pin_volts(&self, front_end_volts: f64) -> f64 {
        front_end_volts / self.ratio
    }
}

/// Relay bank with nothing wired (all commands accepted and ignored).
pub struct NoRelays;

impl RelayBank for NoRelays {
    fn set_relay(&mut self, _index: u8, _on: bool) -> HalResult<()> {
        Ok(())
    }
}

/// Keypad fed through an in-process channel.
///
/// Used by an input-device reader thread (evdev on the Pi) (which blocks on the input device and forwards
/// keys) and by test scripts that inject key presses.
pub struct ChannelKeypad {
    rx: std::sync::mpsc::Receiver<Key>,
}

impl ChannelKeypad {
    /// Creates the keypad and the sender used to push keys into it.
    pub fn new() -> (std::sync::mpsc::Sender<Key>, Self) {
        let (tx, rx) = std::sync::mpsc::channel();
        (tx, Self { rx })
    }
}

impl Keypad for ChannelKeypad {
    fn poll(&mut self, timeout_ms: u64) -> Option<Key> {
        self.rx
            .recv_timeout(std::time::Duration::from_millis(timeout_ms))
            .ok()
    }
}

/// Keypad that never produces a key (instrument operated without keyboard).
pub struct NoKeypad;

impl Keypad for NoKeypad {
    fn poll(&mut self, timeout_ms: u64) -> Option<Key> {
        // Sleep for the whole timeout so the UI loop keeps its refresh rate.
        std::thread::sleep(std::time::Duration::from_millis(timeout_ms));
        None
    }
}
