//! MCP4728 quad 12-bit DAC (I2C) driving the analog outputs of the analyzer board.
//!
//! Datasheet facts used here (Microchip DS22187E):
//!
//! * supply 2.7..5.5 V; on the HAT the DAC is powered from 5 V and sits on the 5 V side of
//!   the BSS138 I2C level shifter (its SDA/SCL thresholds are 0.7 VDD, too high for 3.3 V);
//! * I2C address `0b1100_A2A1A0`, factory A2..A0 = 000 => **0x60**;
//! * internal reference 2.048 V with gain x2 => full scale 4.096 V, **1 mV per LSB**;
//! * `LDAC` is tied low on the HAT: the output is updated at the acknowledge of the last
//!   data byte of each write;
//! * at power-up the outputs take the EEPROM values (factory: 0 V), i.e. 0 mA on the
//!   current loop — which reads as a fault (< 3.6 mA) until the application writes.
//!
//! Command used: **Multi-Write** (volatile registers only, the EEPROM is never written, so
//! there is no wear and no 50 ms EEPROM busy time):
//!
//! ```text
//! byte 0: 0 1 0 0 0 DAC1 DAC0 UDAC      channel select, UDAC = 0 (update now)
//! byte 1: VREF PD1 PD0 Gx D11 D10 D9 D8   VREF = 1 internal, PD = 00 normal, Gx = 1 (x2)
//! byte 2: D7 .. D0
//! ```

use embedded_hal::delay::DelayNs;
use embedded_hal::i2c::I2c;

use crate::{AnalogOutputs, HalError, HalResult, LoopControl};

/// Factory I2C address.
pub const DEFAULT_ADDRESS: u8 = 0x60;

/// Multi-Write command prefix (bits 7..3 = 01000).
pub const CMD_MULTI_WRITE: u8 = 0x40;

/// Builds the 3 bytes of a Multi-Write for `channel` (0 = A .. 3 = D) with the internal
/// reference, normal power mode and gain x2.
pub fn multi_write_bytes(channel: u8, code: u16) -> [u8; 3] {
    let code = code.min(4095);
    let byte0 = CMD_MULTI_WRITE | ((channel & 0b11) << 1); // UDAC = 0
    let byte1 =
        0b1000_0000 /* VREF internal */ | 0b0001_0000 /* Gx = 2 */ | ((code >> 8) as u8 & 0x0F);
    [byte0, byte1, (code & 0xFF) as u8]
}

/// Decodes a Multi-Write (used by the simulated device): `(channel, code, vref_internal, gain2, powered)`.
pub fn decode_multi_write(bytes: &[u8]) -> Option<(u8, u16, bool, bool, bool)> {
    if bytes.len() < 3 || bytes[0] & 0xF8 != CMD_MULTI_WRITE {
        return None;
    }
    let channel = (bytes[0] >> 1) & 0b11;
    let code = (((bytes[1] & 0x0F) as u16) << 8) | bytes[2] as u16;
    Some((
        channel,
        code,
        bytes[1] & 0x80 != 0,
        bytes[1] & 0x10 != 0,
        bytes[1] & 0x60 == 0,
    ))
}

/// Raw DAC driver.
pub struct Mcp4728<I2C, D> {
    i2c: I2C,
    _delay: D,
    address: u8,
}

impl<I2C: I2c, D: DelayNs> Mcp4728<I2C, D> {
    pub fn new(i2c: I2C, delay: D, address: u8) -> Self {
        Self {
            i2c,
            _delay: delay,
            address,
        }
    }

    /// Writes `code` (0..4095, 1 mV per code) on `channel` (0 = A .. 3 = D).
    pub fn write_channel(&mut self, channel: u8, code: u16) -> HalResult<()> {
        if channel > 3 {
            return Err(HalError::Param(format!("MCP4728 channel {channel}")));
        }
        self.i2c
            .write(self.address, &multi_write_bytes(channel, code))
            .map_err(|e| HalError::I2c(format!("MCP4728: {e:?}")))
    }
}

/// The HAT analog outputs: AO1 = DAC channel A (XTR111 4-20 mA), AO2 = channel B (OPA196
/// 0-10 V), plus the XTR111 control lines.
pub struct DacOutputs<I2C, D> {
    dac: Mcp4728<I2C, D>,
    control: Box<dyn LoopControl>,
}

impl<I2C: I2c, D: DelayNs> DacOutputs<I2C, D> {
    pub fn new(dac: Mcp4728<I2C, D>, control: Box<dyn LoopControl>) -> Self {
        Self { dac, control }
    }
}

impl<I2C: I2c + Send, D: DelayNs + Send> AnalogOutputs for DacOutputs<I2C, D> {
    fn set_code(&mut self, index: u8, code: u16) -> HalResult<()> {
        match index {
            1 => self.dac.write_channel(0, code),
            2 => self.dac.write_channel(1, code),
            _ => Err(HalError::Param(format!("analog output {index}"))),
        }
    }

    fn enable(&mut self, on: bool) -> HalResult<()> {
        self.control.set_enabled(on)
    }

    fn loop_fault(&mut self) -> Option<bool> {
        self.control.fault()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multi_write_layout() {
        // Channel B, code 0xABC: 0100 0 01 0 | 1 00 1 1010 | 1011 1100
        assert_eq!(
            multi_write_bytes(1, 0xABC),
            [0b0100_0010, 0b1001_1010, 0xBC]
        );
        assert_eq!(
            decode_multi_write(&multi_write_bytes(3, 4000)),
            Some((3, 4000, true, true, true))
        );
        assert_eq!(multi_write_bytes(0, 9999)[1] & 0x0F, 0x0F); // clamped to 4095
        assert_eq!(decode_multi_write(&[0x58, 0, 0]), None); // Single Write: not handled
    }
}
