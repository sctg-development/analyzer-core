// Copyright (c) 2025 Ronan LE MEILLAT, SCTG Development
// This file is part of the analyzer-core project and is licensed under the
// SCTG Development Non-Commercial License v1.0 (see LICENSE.md for details).

//! The drivers against virtual I2C devices: the production code runs unchanged and a wrong
//! register or bit would show up exactly as on the board.
//!
//! Hardware failures (unplugged cable, chip that never answers, out-of-range channel) are
//! tested as much as the nominal paths: the application relies on getting an error back,
//! never a plausible-looking wrong value.

use analyzer_hal::ads1115::{self, Ads1115, Ads1115FrontEnd, Pga};
use analyzer_hal::lcd::{self, COLS, fit_line, to_hd44780};
use analyzer_hal::mcp4728::{self, decode_multi_write, multi_write_bytes};
use analyzer_hal::testing::{FakeAds1115, NoDelay, PinVoltage, virtual_lcd, virtual_outputs};
use analyzer_hal::{
    AnalogFrontEnd, AnalogOutputs, ChannelKeypad, Divider, HalError, Key, Keypad, LoopControl,
    NoKeypad, NoLoopControl, NoRelays, RelayBank, TextDisplay,
};
use embedded_hal::i2c::{ErrorKind, ErrorType, I2c, Operation};
use std::sync::{Arc, Mutex};

fn adc(pin_volts: impl FnMut(u8) -> f64 + Send + 'static) -> Ads1115<FakeAds1115, NoDelay> {
    let source: PinVoltage = Box::new(pin_volts);
    Ads1115::new(
        FakeAds1115::new(ads1115::DEFAULT_ADDRESS, source),
        NoDelay,
        ads1115::DEFAULT_ADDRESS,
        Pga::Fs4_096,
    )
}

// ---------------------------------------------------------------------------- ADS1115

#[test]
fn adc_converts_each_input_with_the_selected_gain() {
    let mut a = adc(|input| 0.5 * (input as f64 + 1.0)); // 0.5, 1.0, 1.5, 2.0 V
    for input in 0..4u8 {
        let v = a.read_pin_volts(input).unwrap();
        let expected = 0.5 * (input as f64 + 1.0);
        assert!(
            (v - expected).abs() < 2.0 * 4.096 / 32768.0,
            "AIN{input}: {v}"
        );
    }
    assert_eq!(
        a.read_raw(0).unwrap(),
        4000,
        "0.5 V at +/-4.096 V full scale = 8000 LSB/V"
    );
}

#[test]
fn adc_saturates_at_full_scale_and_reports_negative_voltages() {
    let mut a = adc(|_| 10.0);
    assert_eq!(a.read_raw(0).unwrap(), i16::MAX);
    let mut a = adc(|_| -10.0);
    assert_eq!(a.read_raw(0).unwrap(), i16::MIN);
    let mut a = adc(|_| -1.0);
    assert!((a.read_pin_volts(0).unwrap() + 1.0).abs() < 1e-3);
}

#[test]
fn adc_rejects_an_input_that_does_not_exist() {
    let mut a = adc(|_| 1.0);
    assert!(matches!(a.read_raw(4), Err(HalError::Param(_))));
    assert!(matches!(a.read_pin_volts(200), Err(HalError::Param(_))));
}

#[test]
fn adc_reports_a_bus_failure_as_an_error() {
    let source: PinVoltage = Box::new(|_| 1.0);
    let dev = FakeAds1115::new(ads1115::DEFAULT_ADDRESS, source);
    let fail = dev.fail.clone();
    let mut a = Ads1115::new(dev, NoDelay, ads1115::DEFAULT_ADDRESS, Pga::Fs4_096);
    assert!(a.read_raw(0).is_ok());
    *fail.lock().unwrap() = true;
    assert!(
        matches!(a.read_raw(0), Err(HalError::I2c(_))),
        "cable unplugged"
    );
    *fail.lock().unwrap() = false;
    assert!(
        a.read_raw(0).is_ok(),
        "the driver recovers when the bus does"
    );

    // A chip at another address does not acknowledge.
    let source: PinVoltage = Box::new(|_| 1.0);
    let mut wrong = Ads1115::new(FakeAds1115::new(0x49, source), NoDelay, 0x48, Pga::Fs4_096);
    assert!(matches!(wrong.read_raw(0), Err(HalError::I2c(_))));
}

/// ADS1115 whose conversion never completes (OS bit stays 0).
struct NeverDone;

impl ErrorType for NeverDone {
    type Error = ErrorKind;
}

impl I2c for NeverDone {
    fn transaction(&mut self, _: u8, operations: &mut [Operation<'_>]) -> Result<(), ErrorKind> {
        for op in operations {
            if let Operation::Read(buf) = op {
                buf.fill(0);
            }
        }
        Ok(())
    }
}

#[test]
fn adc_times_out_when_the_conversion_never_completes() {
    let mut a = Ads1115::new(NeverDone, NoDelay, 0x48, Pga::Fs4_096);
    assert!(matches!(a.read_raw(0), Err(HalError::Timeout(_))));
}

#[test]
fn front_end_compensates_the_divider_and_averages() {
    // 3.0 V at the pin behind a 3.2 divider is 9.6 V at the source.
    let source = Arc::new(Mutex::new(0u32));
    let counter = source.clone();
    let noisy = move |_input: u8| {
        let mut n = counter.lock().unwrap();
        *n += 1;
        if (*n).is_multiple_of(2) { 3.01 } else { 2.99 } // +/-10 mV noise around 3.0 V
    };
    let mut fe = Ads1115FrontEnd::new(adc(noisy), Divider { ratio: 3.2 }, 8, vec![0, 1]);
    let v = fe.read_volts(1).unwrap();
    assert!((v - 9.6).abs() < 0.01, "averaged front-end voltage {v}");
    assert_eq!(*source.lock().unwrap(), 8, "oversampling of 8 conversions");
}

#[test]
fn front_end_maps_channels_to_inputs_and_refuses_unwired_ones() {
    // Channel 1 -> AIN2, channel 2 -> AIN0.
    let mut fe = Ads1115FrontEnd::new(
        adc(|input| input as f64 * 0.5),
        Divider { ratio: 2.0 },
        0, // oversampling is clamped to at least 1
        vec![2, 0],
    );
    assert!((fe.read_volts(1).unwrap() - 2.0).abs() < 0.01);
    assert!(fe.read_volts(2).unwrap().abs() < 0.01);
    for bad in [0u8, 3, 255] {
        assert!(
            matches!(fe.read_volts(bad), Err(HalError::Param(_))),
            "channel {bad}"
        );
    }
}

#[test]
fn config_register_helpers_round_trip() {
    for input in 0..4u8 {
        assert_eq!(
            ads1115::input_from_config(ads1115::mux_single_ended(input)),
            Some(input)
        );
    }
    for pga in [Pga::Fs6_144, Pga::Fs4_096, Pga::Fs2_048, Pga::Fs1_024] {
        assert_eq!(Pga::from_bits(pga.bits()), pga);
        assert!(pga.full_scale() > 0.0);
    }
}

// -------------------------------------------------------------------------------- LCD

#[test]
fn display_shows_four_padded_lines() {
    let (mut d, screen) = virtual_lcd(lcd::DEFAULT_ADDRESS);
    d.init().unwrap();
    assert_eq!(screen.init_count(), 1);
    d.show(&[
        "MCM1:   47.80 ppm".to_string(),
        "short".to_string(),
        String::new(),
        "x".repeat(40), // longer than the screen: truncated
    ])
    .unwrap();
    let lines = screen.lines();
    assert_eq!(lines[0], "MCM1:   47.80 ppm   ");
    assert_eq!(lines[1], "short               ");
    assert_eq!(lines[2], " ".repeat(COLS));
    assert_eq!(lines[3], "x".repeat(COLS));
    assert!(screen.text().contains("short"));
}

#[test]
fn display_rewrites_only_what_changed_and_recovers_after_a_reinit() {
    let (mut d, screen) = virtual_lcd(lcd::DEFAULT_ADDRESS);
    d.init().unwrap();
    let mut lines = [
        "line 0".to_string(),
        "line 1".to_string(),
        "line 2".to_string(),
        "line 3".to_string(),
    ];
    d.show(&lines).unwrap();
    lines[2] = "changed".to_string();
    d.show(&lines).unwrap();
    assert_eq!(screen.lines()[2].trim_end(), "changed");
    assert_eq!(screen.lines()[1].trim_end(), "line 1");
    d.show(&lines).unwrap(); // identical content: nothing to do, still fine

    // A re-initialisation (after an electrical glitch) clears the screen and the next show
    // must redraw everything.
    d.init().unwrap();
    assert_eq!(screen.init_count(), 2);
    d.show(&lines).unwrap();
    assert_eq!(screen.lines()[0].trim_end(), "line 0");
}

#[test]
fn display_backlight_and_low_level_commands() {
    let (mut d, screen) = virtual_lcd(lcd::DEFAULT_ADDRESS);
    d.init().unwrap();
    d.set_backlight(false).unwrap();
    assert!(!screen.backlight());
    d.set_backlight(true).unwrap();
    assert!(screen.backlight());
    d.set_cursor(3, 1).unwrap();
    d.write_str("Hi").unwrap();
    assert_eq!(&screen.lines()[1][3..5], "Hi");
    d.command(lcd::CMD_CLEAR).unwrap();
}

#[test]
fn display_character_mapping_and_line_fitting() {
    assert_eq!(to_hd44780('A'), b'A');
    assert_ne!(to_hd44780('é'), b'?'); // accented letters have a glyph in the ROM table
    assert_eq!(to_hd44780('€'), b'?', "no glyph: replaced");
    assert_eq!(fit_line("abc").chars().count(), COLS);
    assert_eq!(fit_line(&"z".repeat(50)).chars().count(), COLS);
}

/// An I2C bus that fails after `ok` successful transactions.
struct Flaky<T> {
    inner: T,
    ok: usize,
}

impl<T: I2c> ErrorType for Flaky<T> {
    type Error = ErrorKind;
}

impl<T: I2c> I2c for Flaky<T> {
    fn transaction(&mut self, a: u8, ops: &mut [Operation<'_>]) -> Result<(), ErrorKind> {
        if self.ok == 0 {
            return Err(ErrorKind::Bus);
        }
        self.ok -= 1;
        self.inner.transaction(a, ops).map_err(|_| ErrorKind::Bus)
    }
}

#[test]
fn display_reports_bus_errors() {
    let (dev, _screen) = analyzer_hal::testing::FakeHd44780::new(lcd::DEFAULT_ADDRESS);
    let mut d =
        lcd::Hd44780Pcf8574::new(Flaky { inner: dev, ok: 0 }, NoDelay, lcd::DEFAULT_ADDRESS);
    assert!(matches!(d.init(), Err(HalError::I2c(_))));
    assert!(d.show(&Default::default()).is_err());
    assert!(d.set_backlight(true).is_err());

    // Fails in the middle of a refresh.
    let (dev, _screen) = analyzer_hal::testing::FakeHd44780::new(lcd::DEFAULT_ADDRESS);
    let mut d = lcd::Hd44780Pcf8574::new(
        Flaky {
            inner: dev,
            ok: 200,
        },
        NoDelay,
        lcd::DEFAULT_ADDRESS,
    );
    d.init().unwrap();
    let long = std::array::from_fn(|i| format!("row {i} with some text"));
    assert!(d.show(&long).is_err());
}

// ------------------------------------------------------------------------------ MCP4728

#[test]
fn dac_codes_reach_the_right_channel_and_are_clamped() {
    let (mut out, probe) = virtual_outputs();
    out.set_code(1, 1500).unwrap();
    out.set_code(2, 4095).unwrap();
    assert_eq!((probe.code(0), probe.code(1)), (1500, 4095));
    out.set_code(1, 60_000).unwrap(); // above 12 bits: clamped, never wrapped
    assert_eq!(probe.code(0), 4095);
    assert_eq!(probe.writes(), 3);
    for bad in [0u8, 3, 9] {
        assert!(
            matches!(out.set_code(bad, 1), Err(HalError::Param(_))),
            "output {bad}"
        );
    }
    assert_eq!(probe.writes(), 3, "refused writes never reach the chip");
}

#[test]
fn current_loop_control_lines() {
    let (mut out, probe) = virtual_outputs();
    assert!(!probe.enabled());
    out.enable(true).unwrap();
    assert!(probe.enabled());
    out.enable(false).unwrap();
    assert!(!probe.enabled());
    assert_eq!(out.loop_fault(), Some(false));
    probe.set_loop_fault(true);
    assert_eq!(
        out.loop_fault(),
        Some(true),
        "open loop reported by the driver chip"
    );

    let mut none = NoLoopControl;
    none.set_enabled(true).unwrap();
    assert_eq!(none.fault(), None);
}

#[test]
fn multi_write_encoding_round_trips_and_rejects_foreign_commands() {
    for channel in 0..4u8 {
        for code in [0u16, 1, 2048, 4095] {
            let bytes = multi_write_bytes(channel, code);
            let (c, k, internal_vref, gain2, powered) = decode_multi_write(&bytes).unwrap();
            assert_eq!((c, k), (channel, code));
            assert!(internal_vref && gain2 && powered);
        }
    }
    assert!(decode_multi_write(&[0x40, 0]).is_none(), "too short");
    assert!(
        decode_multi_write(&[0xA0, 0, 0]).is_none(),
        "not a multi-write command"
    );
    let mut dac = mcp4728::Mcp4728::new(
        Flaky {
            inner: analyzer_hal::testing::FakeHd44780::new(0).0,
            ok: 0,
        },
        NoDelay,
        0x60,
    );
    assert!(dac.write_channel(0, 1).is_err(), "bus failure");
    assert!(matches!(dac.write_channel(4, 1), Err(HalError::Param(_))));
}

// ---------------------------------------------------------------- traits and small types

#[test]
fn keys_map_from_characters() {
    let cases = [
        ('0', Key::Digit(0)),
        ('9', Key::Digit(9)),
        ('.', Key::Dot),
        (',', Key::Dot),
        ('\r', Key::Enter),
        ('\n', Key::Enter),
        ('\u{8}', Key::Clear),
        ('\u{7f}', Key::Clear),
        ('*', Key::Escape),
        ('\u{1b}', Key::Escape),
        ('+', Key::Up),
        ('u', Key::Up),
        ('-', Key::Down),
        ('D', Key::Down),
    ];
    for (c, key) in cases {
        assert_eq!(Key::from_char(c), Some(key), "{c:?}");
    }
    assert_eq!(Key::from_char('x'), None);
}

#[test]
fn divider_converts_in_both_directions() {
    let d = Divider { ratio: 3.2 };
    assert!((d.to_front_end_volts(d.to_pin_volts(9.0)) - 9.0).abs() < 1e-12);
    assert!(
        (d.to_pin_volts(10.0) - 3.125).abs() < 1e-12,
        "10 V lands at 3.125 V on the pin"
    );
}

#[test]
fn keypads_and_relays() {
    let (tx, mut pad) = ChannelKeypad::new();
    assert_eq!(pad.poll(5), None, "timeout without a key");
    tx.send(Key::Enter).unwrap();
    assert_eq!(pad.poll(100), Some(Key::Enter));
    let start = std::time::Instant::now();
    assert_eq!(NoKeypad.poll(30), None);
    assert!(
        start.elapsed() >= std::time::Duration::from_millis(25),
        "keeps the refresh period"
    );
    assert!(NoRelays.set_relay(1, true).is_ok());
}

// ------------------------------------------------------------------------------- bus

#[test]
fn register_helpers_round_trip_on_any_bus() {
    use analyzer_hal::bus::{read_register, write_register};
    let source: PinVoltage = Box::new(|_| 0.0);
    let mut dev = FakeAds1115::new(0x48, source);
    // The config register stores what is written (OS = 0: no conversion started); reading it
    // always reports "conversion done" (OS = 1).
    write_register(&mut dev, 0x48, ads1115::REG_CONFIG, &[0x12, 0x34]).unwrap();
    assert_eq!(
        read_register(&mut dev, 0x48, ads1115::REG_CONFIG, 2).unwrap(),
        [0x92, 0x34]
    );
    assert_eq!(
        read_register(&mut dev, 0x48, ads1115::REG_CONFIG, 0).unwrap(),
        Vec::<u8>::new()
    );
}

#[test]
fn register_helpers_report_missing_devices_and_bus_failures() {
    use analyzer_hal::bus::{device_present, read_register, write_register};
    let source: PinVoltage = Box::new(|_| 0.0);
    let dev = FakeAds1115::new(0x48, source);
    let fail = dev.fail.clone();
    let mut dev = dev;
    assert!(device_present(&mut dev, 0x48));
    assert!(
        !device_present(&mut dev, 0x49),
        "no acknowledge at another address"
    );
    assert!(matches!(
        read_register(&mut dev, 0x49, 0, 2),
        Err(HalError::I2c(_))
    ));
    assert!(matches!(
        write_register(&mut dev, 0x49, 0, &[1]),
        Err(HalError::I2c(_))
    ));
    *fail.lock().unwrap() = true;
    assert!(!device_present(&mut dev, 0x48), "a failing bus looks empty");
    assert!(read_register(&mut dev, 0x48, 0, 2).is_err());
}
