//! Tests through the public API, with the codes of two typical 12-bit designs.
//!
//! The expected codes are computed by hand from the transfer of the board, not with the functions
//! under test.
//!
//! An error here is a wrong concentration in the control room, or a fault that nobody sees. The
//! tests therefore insist on the limits between a measurement and a fault.

use analyzer_outputs::{FaultAction, OutputSpec, Scaling};

/// 191 codes per mA: the whole NE43 range is reachable.
const LOOP: OutputSpec = OutputSpec::current_4_20(764, 3820);
/// 400 codes per volt.
const VOLT: OutputSpec = OutputSpec::voltage_0_10(0, 4000);
/// DAC that covers 3.83..20.26 mA only: its fault levels are the nearest it can produce.
const NARROW: OutputSpec = OutputSpec {
    measurement_range: (4.0, 20.0),
    fault_low: 3.83,
    fault_high: 20.26,
    ..OutputSpec::current_4_20(42, 4030)
};

/// Factory settings with another fault action.
fn with_fault(spec: &OutputSpec, fault: FaultAction) -> Scaling {
    Scaling {
        fault,
        ..Scaling::factory(spec)
    }
}

/// The two ends are what the technician checks with a multimeter after an installation.
///
/// The specifications are built here at run time: evaluated only as constants, the constructors
/// would be missing from the coverage report.
#[test]
fn scale_ends_give_the_nominal_codes() {
    for spec in [
        OutputSpec::current_4_20(764, 3820),
        OutputSpec::voltage_0_10(0, 4000),
        NARROW,
    ] {
        let s = Scaling::factory(&spec);
        assert_eq!(spec.target_code(&s, Some(0.0), false, None), spec.low_code);
        assert_eq!(
            spec.target_code(&s, Some(100.0), false, None),
            spec.high_code
        );
    }
    assert_eq!((LOOP.unit, VOLT.unit), ("mA", "V"));
}

/// A concentration above the scale is real and must be shown as such: a receiver that sees more
/// than 21 mA would report a broken analyzer instead of a gas alarm.
///
/// Out of the scale, the signal stays between the NE43 fault zones.
#[test]
fn measurement_never_enters_the_fault_zones() {
    let s = Scaling::factory(&LOOP);
    assert!((LOOP.physical_for(&s, 50.0) - 12.0).abs() < 1e-9);
    assert_eq!(LOOP.physical_for(&s, -1e9), 3.8);
    assert_eq!(LOOP.physical_for(&s, 1e9), 20.5);
    assert_eq!(VOLT.physical_for(&Scaling::factory(&VOLT), -5.0), 0.0);
}

/// The narrow DAC has no NE43 margin, but a fault must still differ from a zero or a full scale.
#[test]
fn narrow_dac_keeps_faults_distinct() {
    let low = with_fault(&NARROW, FaultAction::Low);
    assert_eq!(NARROW.target_code(&low, Some(-5.0), false, None), 42);
    assert_eq!(NARROW.target_code(&low, Some(500.0), false, None), 4030);
    assert_eq!(NARROW.target_code(&low, None, false, None), 0);
    let high = with_fault(&NARROW, FaultAction::High);
    // The extrapolated code exceeds 12 bits by a fraction: it stops at the DAC limit.
    assert_eq!(NARROW.target_code(&high, None, false, None), 4095);
}

/// Two codes measured on a real output differ from the nominal ones by a few counts. An output
/// that ignored them would be wrong by about 0.05 mA, hence 0.3 % of the scale, unnoticed by the
/// other tests.
///
/// The trimmed codes replace the nominal ones, also for the fault levels.
#[test]
fn calibration_codes_are_used() {
    let s = Scaling {
        cal_low_code: 770,
        cal_high_code: 3810,
        ..Scaling::factory(&LOOP)
    };
    assert_eq!(LOOP.code_for(&s, 4.0), 770);
    assert_eq!(LOOP.code_for(&s, 12.0), 2290);
    assert_eq!(LOOP.code_for(&s, 20.0), 3810);
    // 770 - 0.4 mA x 190 codes per mA.
    assert_eq!(LOOP.target_code(&s, None, true, None), 694);
}

/// Levels of the NE43 recommendation: 3.6 mA = 688 and 21 mA = 4011 with 191 codes per mA.
#[test]
fn each_fault_action_gives_its_level() {
    for (action, expected) in FaultAction::ALL.into_iter().zip([2000, 688, 4011]) {
        let s = with_fault(&LOOP, action);
        // A value is present: the fault must win.
        assert_eq!(LOOP.target_code(&s, Some(50.0), true, Some(2000)), expected);
    }
    let hold = with_fault(&LOOP, FaultAction::Hold);
    assert_eq!(
        LOOP.target_code(&hold, None, false, None),
        764,
        "nothing to hold"
    );
}

/// A division by zero upstream must be reported as a fault, not as 0 mA or as a full scale.
#[test]
fn value_not_finite_is_a_fault() {
    let s = Scaling::factory(&LOOP);
    for v in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(LOOP.target_code(&s, Some(v), false, Some(2000)), 688);
    }
}

/// A reversed scale is used by some receivers, so that a cut cable reads as the maximum. An empty
/// one is a typing error of the operator: the output must stay defined.
#[test]
fn reversed_and_empty_scales() {
    let reversed = Scaling {
        low_value: 100.0,
        high_value: 0.0,
        ..Scaling::factory(&VOLT)
    };
    assert_eq!(VOLT.target_code(&reversed, Some(25.0), false, None), 3000);
    let empty = Scaling {
        low_value: 5.0,
        high_value: 5.0,
        ..Scaling::factory(&VOLT)
    };
    assert_eq!(VOLT.target_code(&empty, Some(5.0), false, None), 0);
}

/// The names are stored in the settings files of the products: they must not change.
#[cfg(feature = "serde")]
#[test]
fn stored_names_are_stable() {
    let s = with_fault(&LOOP, FaultAction::Hold);
    let text = serde_json::to_string(&s).unwrap();
    assert_eq!(
        text,
        r#"{"low_value":0.0,"high_value":100.0,"fault":"hold","cal_low_code":764,"cal_high_code":3820}"#
    );
    assert_eq!(serde_json::from_str::<Scaling>(&text).unwrap(), s);
}
