//! Texas Instruments ADS1115 driver (16-bit delta-sigma ADC, I2C), single-shot mode.
//!
//! The ADS1115 replaces the ISA acquisition board of the PC104 (12-bit, each sample was the
//! average of 32 readings). Here each sample is the average of `oversampling` conversions at
//! 860 samples per second.
//!
//! # Wiring
//!
//! * Supply the ADS1115 from **3.3 V**: its SDA/SCL lines are then directly compatible with
//!   the Raspberry Pi (no level shifter) and the analog inputs accept 0 .. 3.3 V.
//! * Analog inputs must never exceed VDD + 0.3 V (absolute maximum rating). The 0-10 V
//!   amplifier output is therefore brought below 3.3 V by a resistor divider (22 kΩ / 10 kΩ,
//!   ratio 3.2 => 10 V gives 3.125 V). If the amplifier can swing above ~10.5 V, add a
//!   clamping diode to the 3.3 V rail (with the divider acting as series resistor) or a buffer.
//! * PGA set to ±4.096 V: one LSB is 4.096 / 32768 = 125 µV at the pin, i.e. 0.4 mV at the
//!   amplifier output (≈ 14.6 usable bits over 0-10 V instead of 12 bits originally).
//! * ADDR tied to GND => I2C address 0x48 (0x49 VDD, 0x4A SDA, 0x4B SCL).
//!
//! # Registers used
//!
//! | Pointer | Register | Width |
//! |---|---|---|
//! | `0x00` | Conversion (signed two's complement result) | 16 bits |
//! | `0x01` | Config | 16 bits |
//!
//! Config register bit fields (MSB first):
//!
//! ```text
//! 15     OS        write 1: start a single conversion / read 1: device idle (done)
//! 14..12 MUX       100..111 = AIN0..AIN3 versus GND (single-ended)
//! 11..9  PGA       000 ±6.144 V, 001 ±4.096 V, 010 ±2.048 V, 011 ±1.024 V ...
//! 8      MODE      1 = single-shot / power-down
//! 7..5   DR        111 = 860 SPS (fastest)
//! 4      COMP_MODE comparator mode (unused)
//! 3      COMP_POL  comparator polarity (unused)
//! 2      COMP_LAT  comparator latch (unused)
//! 1..0   COMP_QUE  11 = comparator disabled, ALERT/RDY pin high-impedance
//! ```
//!
//! # Single-shot sequence
//!
//! 1. write the config word with `OS = 1` (selects input, gain, rate and starts conversion);
//! 2. wait one conversion time (1 / 860 SPS ≈ 1.16 ms, plus internal oscillator tolerance);
//! 3. poll the config register until `OS` reads back as 1 (conversion complete);
//! 4. read the conversion register.
//!
//! Every register transfer is big-endian: pointer byte, then MSB, then LSB.

use embedded_hal::delay::DelayNs;
use embedded_hal::i2c::I2c;

use crate::{AnalogFrontEnd, Divider, HalError, HalResult};

/// Default 7-bit I2C address (ADDR pin tied to GND).
pub const DEFAULT_ADDRESS: u8 = 0x48;

/// Pointer value of the conversion result register.
pub const REG_CONVERSION: u8 = 0x00;
/// Pointer value of the configuration register.
pub const REG_CONFIG: u8 = 0x01;

/// Programmable gain amplifier setting (full-scale range).
///
/// Serialised in the TOML configuration as the full-scale voltage string ("4.096"...).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Pga {
    /// ±6.144 V (note: inputs are still limited to VDD + 0.3 V).
    #[cfg_attr(feature = "serde", serde(rename = "6.144"))]
    Fs6_144,
    /// ±4.096 V — recommended with the 3.2 divider.
    #[cfg_attr(feature = "serde", serde(rename = "4.096"))]
    Fs4_096,
    /// ±2.048 V (device power-on default).
    #[cfg_attr(feature = "serde", serde(rename = "2.048"))]
    Fs2_048,
    /// ±1.024 V.
    #[cfg_attr(feature = "serde", serde(rename = "1.024"))]
    Fs1_024,
}

impl Pga {
    /// PGA field already shifted to its position (bits 11..9) in the config register.
    pub fn bits(self) -> u16 {
        (match self {
            Pga::Fs6_144 => 0b000,
            Pga::Fs4_096 => 0b001,
            Pga::Fs2_048 => 0b010,
            Pga::Fs1_024 => 0b011,
        }) << 9
    }

    /// Full-scale voltage: a raw code of +32767 corresponds to (almost) this voltage.
    pub fn full_scale(self) -> f64 {
        match self {
            Pga::Fs6_144 => 6.144,
            Pga::Fs4_096 => 4.096,
            Pga::Fs2_048 => 2.048,
            Pga::Fs1_024 => 1.024,
        }
    }

    /// Decodes the PGA field from a config register value.
    ///
    /// Codes 100..111 (±0.512 V and ±0.256 V) are not used by this instrument and are mapped
    /// to the smallest supported range.
    pub fn from_bits(config: u16) -> Pga {
        match (config >> 9) & 0b111 {
            0b000 => Pga::Fs6_144,
            0b001 => Pga::Fs4_096,
            0b010 => Pga::Fs2_048,
            _ => Pga::Fs1_024,
        }
    }
}

/// Bit 15: start a single conversion (write) / conversion done (read).
const OS_START: u16 = 1 << 15;
/// Bit 8: single-shot mode (the device powers down between conversions).
const MODE_SINGLE: u16 = 1 << 8;
/// Bits 7..5 = 111: 860 samples per second.
const DR_860SPS: u16 = 0b111 << 5;
/// Bits 1..0 = 11: comparator disabled.
const COMP_DISABLE: u16 = 0b11;

/// MUX field (bits 14..12) selecting single-ended input AIN`input` versus GND.
pub fn mux_single_ended(input: u8) -> u16 {
    (0b100 | (input as u16 & 0b11)) << 12
}

/// Decodes the single-ended input number from a config register value.
///
/// Returns `None` for the differential MUX settings (000..011), which this driver never uses.
pub fn input_from_config(config: u16) -> Option<u8> {
    let mux = (config >> 12) & 0b111;
    if mux & 0b100 != 0 {
        Some((mux & 0b11) as u8)
    } else {
        None
    }
}

/// Low-level ADS1115 driver, generic over any `embedded-hal` I2C bus and delay provider.
pub struct Ads1115<I2C, D> {
    i2c: I2C,
    delay: D,
    address: u8,
    pga: Pga,
}

impl<I2C: I2c, D: DelayNs> Ads1115<I2C, D> {
    /// Creates the driver. No bus traffic happens until the first conversion.
    pub fn new(i2c: I2C, delay: D, address: u8, pga: Pga) -> Self {
        Self {
            i2c,
            delay,
            address,
            pga,
        }
    }

    /// Writes a 16-bit register: `[pointer, MSB, LSB]`.
    fn write_reg(&mut self, reg: u8, value: u16) -> HalResult<()> {
        let [hi, lo] = value.to_be_bytes();
        self.i2c
            .write(self.address, &[reg, hi, lo])
            .map_err(|e| HalError::I2c(format!("{e:?}")))
    }

    /// Reads a 16-bit register: write the pointer byte, then read MSB and LSB
    /// (repeated-start transaction).
    fn read_reg(&mut self, reg: u8) -> HalResult<u16> {
        let mut buf = [0u8; 2];
        self.i2c
            .write_read(self.address, &[reg], &mut buf)
            .map_err(|e| HalError::I2c(format!("{e:?}")))?;
        Ok(u16::from_be_bytes(buf))
    }

    /// Performs one conversion on input AIN`input` (0..=3) and returns the signed raw code.
    pub fn read_raw(&mut self, input: u8) -> HalResult<i16> {
        if input > 3 {
            return Err(HalError::Param(format!("ADS1115 input {input}")));
        }
        // Step 1: select input / gain / rate and start the conversion in one write.
        let config = OS_START
            | mux_single_ended(input)
            | self.pga.bits()
            | MODE_SINGLE
            | DR_860SPS
            | COMP_DISABLE;
        self.write_reg(REG_CONFIG, config)?;
        // Step 2: 860 SPS => about 1.16 ms per conversion; the internal oscillator may be up
        // to ~10 % slow, hence 1.2 ms before the first poll.
        self.delay.delay_us(1200);
        // Step 3: poll the OS bit; 20 extra polls of 200 µs give a generous 4 ms margin.
        let mut tries = 0;
        while self.read_reg(REG_CONFIG)? & OS_START == 0 {
            tries += 1;
            if tries > 20 {
                return Err(HalError::Timeout("ADS1115 conversion"));
            }
            self.delay.delay_us(200);
        }
        // Step 4: the result is a 16-bit two's complement value.
        Ok(self.read_reg(REG_CONVERSION)? as i16)
    }

    /// Voltage at pin AIN`input`: raw code x full scale / 32768.
    pub fn read_pin_volts(&mut self, input: u8) -> HalResult<f64> {
        let raw = self.read_raw(input)?;
        Ok(raw as f64 * self.pga.full_scale() / 32768.0)
    }
}

/// Analog input front end implemented with an ADS1115.
///
/// Adds the channel -> AINx mapping, oversampling (noise reduction) and the divider
/// compensation on top of [`Ads1115`].
pub struct Ads1115FrontEnd<I2C, D> {
    adc: Ads1115<I2C, D>,
    divider: Divider,
    /// Number of conversions averaged per sample (at least 1).
    oversampling: u32,
    /// `inputs[channel - 1]` = AINx input used by the channel.
    inputs: Vec<u8>,
}

impl<I2C: I2c, D: DelayNs> Ads1115FrontEnd<I2C, D> {
    /// Builds the front end. An `oversampling` of 0 is treated as 1.
    ///
    /// Timing budget: each conversion costs ~1.6 ms including I2C traffic at 400 kHz, so the
    /// default of 4 adds ~6.5 ms to the 10 ms scan period of the measurement loop.
    pub fn new(adc: Ads1115<I2C, D>, divider: Divider, oversampling: u32, inputs: Vec<u8>) -> Self {
        Self {
            adc,
            divider,
            oversampling: oversampling.max(1),
            inputs,
        }
    }
}

impl<I2C: I2c + Send, D: DelayNs + Send> AnalogFrontEnd for Ads1115FrontEnd<I2C, D> {
    fn read_volts(&mut self, channel: u8) -> HalResult<f64> {
        // `wrapping_sub` turns channel 0 into an out-of-range index => clean error.
        let input = *self
            .inputs
            .get((channel as usize).wrapping_sub(1))
            .ok_or_else(|| HalError::Param(format!("channel {channel} is not wired")))?;
        let mut sum = 0.0;
        for _ in 0..self.oversampling {
            sum += self.adc.read_pin_volts(input)?;
        }
        Ok(self
            .divider
            .to_front_end_volts(sum / self.oversampling as f64))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_word_matches_datasheet() {
        // OS=1, MUX=100 (AIN0), PGA=001, MODE=1, DR=111, COMP_QUE=11
        let c = OS_START
            | mux_single_ended(0)
            | Pga::Fs4_096.bits()
            | MODE_SINGLE
            | DR_860SPS
            | COMP_DISABLE;
        // OS | MUX | PGA | MODE | DR | COMP_MODE | COMP_POL | COMP_LAT | COMP_QUE
        #[allow(clippy::unusual_byte_groupings)]
        let expected = 0b1_100_001_1_111_0_0_0_11;
        assert_eq!(c, expected);
        assert_eq!(input_from_config(c), Some(0));
        assert_eq!(input_from_config(mux_single_ended(3)), Some(3));
        assert_eq!(Pga::from_bits(c), Pga::Fs4_096);
    }
}
