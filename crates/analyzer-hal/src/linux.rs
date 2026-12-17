//! The Linux I2C character device (`/dev/i2c-N`) as an `embedded_hal::i2c::I2c`.
//!
//! On a Raspberry Pi enable the bus with `dtparam=i2c_arm=on` and give the service user access
//! to the device (group `i2c`). The returned [`I2cdev`] plugs into every driver of this crate
//! and into the helpers of [`crate::bus`].

use std::path::Path;

pub use linux_embedded_hal::{Delay, I2cdev};

use crate::{HalError, HalResult};

/// Opens an I2C character device, e.g. `/dev/i2c-1`.
///
/// Fails with [`HalError::I2c`] (naming the path) when the device does not exist or the
/// process is not allowed to open it.
pub fn open_i2c(path: impl AsRef<Path>) -> HalResult<I2cdev> {
    let path = path.as_ref();
    I2cdev::new(path).map_err(|e| HalError::I2c(format!("cannot open {}: {e}", path.display())))
}
