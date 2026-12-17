// Copyright (c) 2025 Ronan LE MEILLAT, SCTG Development
// This file is part of the analyzer-core project and is licensed under the
// SCTG Development Non-Commercial License v1.0 (see LICENSE.md for details).

//! The Linux I2C device wrapper. Only built on Linux with the `linux-i2c` feature; a real bus
//! is not available on CI runners, so these tests cover the failure paths.
#![cfg(all(feature = "linux-i2c", target_os = "linux"))]

use analyzer_hal::HalError;
use analyzer_hal::bus::{device_present, read_register};
use analyzer_hal::linux::open_i2c;

#[test]
fn opening_a_device_that_does_not_exist_names_the_path() {
    match open_i2c("/dev/no-such-i2c-device") {
        Ok(_) => panic!("must fail"),
        Err(HalError::I2c(msg)) => assert!(msg.contains("/dev/no-such-i2c-device"), "{msg}"),
        Err(other) => panic!("unexpected {other:?}"),
    }
}

#[test]
fn a_regular_file_is_not_an_i2c_bus() {
    // Opening succeeds (it is a file) but I2C transactions are refused by the kernel.
    let file = std::env::temp_dir().join("analyzer-hal-not-an-i2c-bus");
    std::fs::write(&file, b"x").unwrap();
    if let Ok(mut bus) = open_i2c(&file) {
        assert!(!device_present(&mut bus, 0x48));
        assert!(read_register(&mut bus, 0x48, 0, 2).is_err());
    }
    let _ = std::fs::remove_file(file);
}
