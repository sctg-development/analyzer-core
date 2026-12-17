//! Virtual I2C devices for tests: no hardware needed.
//!
//! The devices implement the `embedded-hal` 1.0 [`I2c`] trait and behave like the real chips
//! at register level, so the production drivers run unchanged against them: a driver bug (a
//! wrong register, a wrong bit) shows up exactly as it would on the board.
//!
//! * [`FakeHd44780`] + [`LcdScreen`]: HD44780 behind a PCF8574 backpack; the screen content
//!   is readable by the test;
//! * [`FakeAds1115`]: ADS1115 whose input voltages come from a closure;
//! * [`FakeMcp4728`] + [`DacProbe`]: MCP4728 and the XTR111 control lines;
//! * [`NoDelay`]: a delay that returns immediately.

use std::sync::{Arc, Mutex};

use embedded_hal::delay::DelayNs;
use embedded_hal::i2c::{ErrorKind, ErrorType, I2c, NoAcknowledgeSource, Operation};

use crate::HalResult;
use crate::ads1115::{Pga, REG_CONFIG, REG_CONVERSION, input_from_config};
use crate::lcd::{BIT_BL, BIT_EN, BIT_RS, COLS, ROW_OFFSETS};

/// Zero delay (simulation: the virtual devices respond instantly).
#[derive(Clone, Copy, Default)]
pub struct NoDelay;

impl DelayNs for NoDelay {
    fn delay_ns(&mut self, _ns: u32) {}
}

/// Internal state of the virtual HD44780.
#[derive(Debug)]
struct LcdState {
    /// Interface width: false = 8-bit (power-up state), true = 4-bit.
    four_bit: bool,
    /// High nibble received, waiting for the low nibble (4-bit mode).
    pending_high: Option<u8>,
    /// Last byte written to the PCF8574 (to detect the falling edge of E).
    last: u8,
    /// Display data RAM (128 bytes cover both logical lines 0x00..0x27 and 0x40..0x67).
    ddram: [u8; 128],
    /// Address counter.
    addr: u8,
    backlight: bool,
    /// Number of switches to 4-bit mode (i.e. completed initialisations).
    init_count: u32,
}

/// Content of the virtual HD44780 display, readable by tests.
#[derive(Clone)]
pub struct LcdScreen(Arc<Mutex<LcdState>>);

impl LcdScreen {
    /// The 4 rows as text (DDRAM read back through [`ROW_OFFSETS`], ROM codes mapped back).
    pub fn lines(&self) -> [String; 4] {
        let st = self.0.lock().unwrap();
        std::array::from_fn(|row| {
            let off = ROW_OFFSETS[row] as usize;
            st.ddram[off..off + COLS]
                .iter()
                .map(|&b| match b {
                    0xDF => '°',
                    0xE4 => 'µ',
                    0x20..=0x7D => b as char,
                    _ => '?',
                })
                .collect()
        })
    }
    /// The 4 rows joined with newlines (handy in assertion messages).
    pub fn text(&self) -> String {
        self.lines().join("\n")
    }
    /// Backlight bit of the last expander write.
    pub fn backlight(&self) -> bool {
        self.0.lock().unwrap().backlight
    }
    /// Number of 4-bit initialisation sequences received.
    pub fn init_count(&self) -> u32 {
        self.0.lock().unwrap().init_count
    }
}

/// Virtual PCF8574 expander + HD44780 controller.
///
/// Every byte written over I2C sets the 8 expander outputs. The decoder watches the E bit:
/// on each falling edge (E 1 -> 0) the nibble on D4..D7 is latched together with RS, exactly
/// like the real controller. Nibbles are assembled into instructions / characters according
/// to the current interface width, so the init sequence of the driver is really exercised.
pub struct FakeHd44780 {
    address: u8,
    state: Arc<Mutex<LcdState>>,
}

impl FakeHd44780 {
    /// Creates the device and a handle to read its screen.
    pub fn new(address: u8) -> (Self, LcdScreen) {
        let state = Arc::new(Mutex::new(LcdState {
            four_bit: false,
            pending_high: None,
            last: 0,
            ddram: [b' '; 128],
            addr: 0,
            backlight: false,
            init_count: 0,
        }));
        (
            Self {
                address,
                state: state.clone(),
            },
            LcdScreen(state),
        )
    }
}

impl LcdState {
    /// Executes a complete 8-bit transfer: data (RS = 1) or instruction (RS = 0).
    fn execute(&mut self, byte: u8, rs: bool) {
        if rs {
            // Write data at the address counter, then auto-increment (entry mode 0x06).
            self.ddram[self.addr as usize & 0x7F] = byte;
            self.addr = (self.addr + 1) & 0x7F;
        } else if byte & 0x80 != 0 {
            // Set DDRAM address.
            self.addr = byte & 0x7F;
        } else if byte & 0x40 != 0 {
            // Set CGRAM address: custom characters are not used.
        } else if byte & 0x20 != 0 {
            // Function set: DL = 1 => back to the 8-bit interface (resynchronisation).
            if byte & 0x10 != 0 {
                self.four_bit = false;
                self.pending_high = None;
            }
        } else if byte == 0x01 {
            // Clear display.
            self.ddram = [b' '; 128];
            self.addr = 0;
        } else if byte & 0xFE == 0x02 {
            // Return home.
            self.addr = 0;
        }
        // Entry mode set and display control do not affect the content: ignored.
    }

    /// Handles one nibble latched on a falling edge of E.
    fn latch(&mut self, data: u8) {
        let nibble = data >> 4;
        let rs = data & BIT_RS != 0;
        if !self.four_bit {
            // 8-bit interface: only D7..D4 are wired, the low bits read as 0. Only a
            // "function set, DL = 0" (0x2x) matters here: it switches to 4-bit mode; the
            // 0x3x writes of the init sequence keep 8-bit mode.
            let byte = nibble << 4;
            if byte & 0xF0 == 0x20 {
                self.four_bit = true;
                self.pending_high = None;
                self.init_count += 1;
            }
            return;
        }
        // 4-bit interface: high nibble first, then low nibble.
        match self.pending_high.take() {
            None => self.pending_high = Some(nibble),
            Some(hi) => {
                self.execute((hi << 4) | nibble, rs);
            }
        }
    }

    /// One byte written to the PCF8574 outputs.
    fn write(&mut self, b: u8) {
        self.backlight = b & BIT_BL != 0;
        if self.last & BIT_EN != 0 && b & BIT_EN == 0 {
            let data = self.last;
            self.latch(data);
        }
        self.last = b;
    }
}

impl ErrorType for FakeHd44780 {
    type Error = ErrorKind;
}

impl I2c for FakeHd44780 {
    fn transaction(
        &mut self,
        address: u8,
        operations: &mut [Operation<'_>],
    ) -> Result<(), Self::Error> {
        if address != self.address {
            return Err(ErrorKind::NoAcknowledge(NoAcknowledgeSource::Address));
        }
        let mut st = self.state.lock().unwrap();
        for op in operations {
            if let Operation::Write(bytes) = op {
                for &b in bytes.iter() {
                    st.write(b);
                }
            }
        }
        Ok(())
    }
}

/// Builds a display driver on a virtual HD44780; returns the driver and a handle on the screen.
pub fn virtual_lcd(address: u8) -> (crate::lcd::Hd44780Pcf8574<FakeHd44780, NoDelay>, LcdScreen) {
    let (dev, screen) = FakeHd44780::new(address);
    (
        crate::lcd::Hd44780Pcf8574::new(dev, NoDelay, address),
        screen,
    )
}

// ------------------------------------------------------------------------------- ADS1115

/// Source of the voltage present on ADS1115 input `input` (0..=3), at the **pin**.
pub type PinVoltage = Box<dyn FnMut(u8) -> f64 + Send>;

/// Virtual ADS1115 (default config behaviour):
///
/// * a write `[0x01, MSB, LSB]` stores the config; if OS (bit 15) is set, a conversion is
///   performed immediately (the virtual device is infinitely fast);
/// * reading the config register always reports OS = 1 ("conversion done");
/// * reading the conversion register returns the last result, saturated at the PGA full
///   scale like the real chip.
pub struct FakeAds1115 {
    address: u8,
    source: PinVoltage,
    /// Register pointer (0 = conversion, 1 = config).
    pointer: u8,
    config: u16,
    conversion: i16,
    /// When set, every transaction fails with a bus error (cable unplugged).
    pub fail: Arc<Mutex<bool>>,
}

impl FakeAds1115 {
    /// `source(input)` returns the pin voltage of AINx.
    pub fn new(address: u8, source: PinVoltage) -> Self {
        Self {
            address,
            source,
            pointer: 0,
            config: 0,
            conversion: 0,
            fail: Arc::new(Mutex::new(false)),
        }
    }

    fn convert(&mut self) {
        let Some(input) = input_from_config(self.config) else {
            self.conversion = 0;
            return;
        };
        let fs = Pga::from_bits(self.config).full_scale();
        let pin = (self.source)(input);
        // The ADS1115 saturates at the PGA full scale (codes -32768..32767).
        let code = (pin / fs * 32768.0).round().clamp(-32768.0, 32767.0);
        self.conversion = code as i16;
    }
}

impl ErrorType for FakeAds1115 {
    type Error = ErrorKind;
}

impl I2c for FakeAds1115 {
    fn transaction(
        &mut self,
        address: u8,
        operations: &mut [Operation<'_>],
    ) -> Result<(), Self::Error> {
        if *self.fail.lock().unwrap() {
            return Err(ErrorKind::Bus);
        }
        // A real device that is not at this address would not acknowledge.
        if address != self.address {
            return Err(ErrorKind::NoAcknowledge(NoAcknowledgeSource::Address));
        }
        for op in operations {
            match op {
                Operation::Write(bytes) => {
                    let Some((&reg, rest)) = bytes.split_first() else {
                        continue;
                    };
                    self.pointer = reg;
                    if reg == REG_CONFIG && rest.len() == 2 {
                        self.config = u16::from_be_bytes([rest[0], rest[1]]);
                        if self.config & 0x8000 != 0 {
                            self.convert();
                        }
                    }
                }
                Operation::Read(buf) => {
                    let value = match self.pointer {
                        REG_CONVERSION => self.conversion as u16,
                        REG_CONFIG => self.config | 0x8000, // conversion done
                        _ => 0,
                    };
                    let bytes = value.to_be_bytes();
                    for (i, b) in buf.iter_mut().enumerate() {
                        *b = bytes.get(i).copied().unwrap_or(0);
                    }
                }
            }
        }
        Ok(())
    }
}

// --------------------------------------------------------------------------------- MCP4728

/// Shared state of the simulated MCP4728 and of the XTR111 control lines.
#[derive(Debug, Default)]
struct DacState {
    /// Last code written on each DAC channel (A..D).
    codes: [u16; 4],
    /// Number of valid Multi-Write commands received.
    writes: u64,
    /// XTR111 output enabled (OD low).
    enabled: bool,
    /// Simulated XTR111 error flag (open loop).
    loop_fault: bool,
}

/// Test handle on the simulated analog outputs.
#[derive(Clone, Default)]
pub struct DacProbe(Arc<Mutex<DacState>>);

impl DacProbe {
    /// Last code of DAC channel `ch` (0 = A, 1 = B).
    pub fn code(&self, ch: usize) -> u16 {
        self.0.lock().unwrap().codes[ch]
    }
    pub fn enabled(&self) -> bool {
        self.0.lock().unwrap().enabled
    }
    pub fn writes(&self) -> u64 {
        self.0.lock().unwrap().writes
    }
    /// Simulates an open current loop (XTR111 EF active).
    pub fn set_loop_fault(&self, on: bool) {
        self.0.lock().unwrap().loop_fault = on;
    }
}

/// Virtual MCP4728 answering the Multi-Write command at the given address.
pub struct FakeMcp4728 {
    address: u8,
    state: DacProbe,
}

impl ErrorType for FakeMcp4728 {
    type Error = ErrorKind;
}

impl I2c for FakeMcp4728 {
    fn transaction(
        &mut self,
        address: u8,
        operations: &mut [Operation<'_>],
    ) -> Result<(), Self::Error> {
        if address != self.address {
            return Err(ErrorKind::NoAcknowledge(NoAcknowledgeSource::Address));
        }
        for op in operations {
            if let Operation::Write(bytes) = op {
                // Several channels may be written in one transaction (3 bytes each).
                for chunk in bytes.chunks(3) {
                    if let Some((ch, code, _vref, _gain, _powered)) =
                        crate::mcp4728::decode_multi_write(chunk)
                    {
                        let mut st = self.state.0.lock().unwrap();
                        st.codes[ch as usize] = code;
                        st.writes += 1;
                    }
                }
            }
        }
        Ok(())
    }
}

/// XTR111 OD / EF lines of the simulated board.
pub struct SimLoopControl(DacProbe);

impl crate::LoopControl for SimLoopControl {
    fn set_enabled(&mut self, on: bool) -> HalResult<()> {
        self.0.0.lock().unwrap().enabled = on;
        Ok(())
    }
    fn fault(&mut self) -> Option<bool> {
        Some(self.0.0.lock().unwrap().loop_fault)
    }
}

/// Virtual MCP4728 + XTR111 control lines: builds the output driver and a probe to observe it.
pub fn virtual_outputs() -> (crate::mcp4728::DacOutputs<FakeMcp4728, NoDelay>, DacProbe) {
    use crate::mcp4728::{DEFAULT_ADDRESS, DacOutputs, Mcp4728};
    let probe = DacProbe::default();
    let dev = FakeMcp4728 {
        address: DEFAULT_ADDRESS,
        state: probe.clone(),
    };
    let outputs = DacOutputs::new(
        Mcp4728::new(dev, NoDelay, DEFAULT_ADDRESS),
        Box::new(SimLoopControl(probe.clone())),
    );
    (outputs, probe)
}
