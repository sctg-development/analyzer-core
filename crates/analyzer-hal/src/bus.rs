//! Register-level helpers on any `embedded_hal::i2c::I2c` bus.
//!
//! Most I2C chips are accessed as "register number, then data". These helpers do that in one
//! place so that applications (and bus adapters such as the Linux character device) do not
//! repeat it, and map bus errors to [`HalError`].

use embedded_hal::i2c::I2c;

use crate::{HalError, HalResult};

/// Reads `len` bytes starting at `register` of the device at `address`.
///
/// A repeated-start transaction (write the register number, then read) is used, which is what
/// register-based chips expect. Returns [`HalError::I2c`] on a bus error or when the device
/// does not acknowledge.
pub fn read_register<I: I2c>(
    i2c: &mut I,
    address: u8,
    register: u8,
    len: usize,
) -> HalResult<Vec<u8>> {
    let mut buf = vec![0u8; len];
    i2c.write_read(address, &[register], &mut buf)
        .map_err(|e| HalError::I2c(format!("read 0x{address:02x} reg 0x{register:02x}: {e:?}")))?;
    Ok(buf)
}

/// Writes `data` starting at `register` of the device at `address` (register number first,
/// in the same transaction).
pub fn write_register<I: I2c>(
    i2c: &mut I,
    address: u8,
    register: u8,
    data: &[u8],
) -> HalResult<()> {
    let mut frame = Vec::with_capacity(data.len() + 1);
    frame.push(register);
    frame.extend_from_slice(data);
    i2c.write(address, &frame)
        .map_err(|e| HalError::I2c(format!("write 0x{address:02x} reg 0x{register:02x}: {e:?}")))
}

/// `true` when a device acknowledges its address.
///
/// The probe reads one byte, which every chip supports; a zero-length write ("SMBus quick")
/// is rejected by some bus adapters. A device that is busy and does not acknowledge looks
/// absent: call it at start-up, not as a health check in a control loop.
pub fn device_present<I: I2c>(i2c: &mut I, address: u8) -> bool {
    let mut byte = [0u8; 1];
    i2c.read(address, &mut byte).is_ok()
}
