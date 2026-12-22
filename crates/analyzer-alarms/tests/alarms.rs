//! Tests through the public API.
//!
//! A gas alarm has two ways to fail: staying silent, and crying so often that it is switched off.
//! The tests follow a concentration step by step and check both.

use analyzer_alarms::{HighAlarms, Thresholds, relay_energised};

/// Cleared at 47.5 and 76.
const T: Thresholds = Thresholds {
    high: 50.0,
    high_high: 80.0,
    hysteresis_pct: 5.0,
};

/// The state is carried from one step to the next, as in an analyzer: the same value can give an
/// alarm or not, depending on what came before.
///
/// Applies the values in order; each one comes with the expected `(high, high_high)`.
fn follow(thresholds: &Thresholds, steps: &[(f64, (bool, bool))]) {
    let mut a = HighAlarms::default();
    for (i, &(value, expected)) in steps.iter().enumerate() {
        a.update(value, thresholds);
        assert_eq!((a.high, a.high_high), expected, "step {i}: {value}");
    }
}

/// The life of a leak: slow rise, hovering around the threshold, sudden release, ventilation.
///
/// The falling thresholds (47.5 and 76) are crossed in both directions: a relay that chatters wears
/// out, and people end up ignoring an alarm that comes and goes.
#[test]
fn alarms_rise_at_the_threshold_and_fall_below_the_hysteresis() {
    follow(
        &T,
        &[
            (49.0, (false, false)),
            (51.0, (true, false)),
            // Between 47.5 and 50: the relay must not chatter.
            (48.0, (true, false)),
            (47.0, (false, false)),
            (48.0, (false, false)),
            // A leak can jump over both thresholds between two measurements.
            (90.0, (true, true)),
            (77.0, (true, true)),
            (70.0, (true, false)),
            (90.0, (true, true)),
            // And disappear as fast, once the area is ventilated.
            (10.0, (false, false)),
        ],
    );
}

/// The value exactly on a threshold. The first software of the family ignored a value equal to the
/// high-high threshold: no alarm at all, although the high threshold was exceeded.
#[test]
fn value_equal_to_a_threshold() {
    follow(
        &T,
        &[
            (50.0, (false, false)),
            (80.0, (true, false)),
            (80.1, (true, true)),
        ],
    );
}

/// The measurement is lost during an alarm: the alarm stays. Lost without an alarm: no alarm is
/// invented, the fault is reported by the product.
#[test]
fn unusable_value_changes_nothing() {
    follow(
        &T,
        &[
            (f64::NAN, (false, false)),
            (90.0, (true, true)),
            (f64::NAN, (true, true)),
        ],
    );
    follow(&T, &[(f64::INFINITY, (true, true))]);
}

/// The settings are checked by the product, but a file edited by hand or an old version may still
/// hold wrong ones.
///
/// Setting errors: they must not silence the first level nor cause a panic.
#[test]
fn high_high_never_comes_alone() {
    let inverted = Thresholds {
        high: 80.0,
        high_high: 50.0,
        ..T
    };
    follow(&inverted, &[(60.0, (true, true)), (40.0, (false, false))]);
    // Without hysteresis, the alarm follows the threshold.
    let none = Thresholds {
        hysteresis_pct: 0.0,
        ..T
    };
    follow(&none, &[(50.1, (true, false)), (49.9, (false, false))]);
}

/// A released relay means "alarm or analyzer stopped" when it is wired fail-safe.
#[test]
fn fail_safe_relay_is_released_by_the_alarm() {
    assert!(relay_energised(false, true));
    assert!(!relay_energised(true, true));
    assert!(relay_energised(true, false));
    assert!(!relay_energised(false, false));
}

/// The names may be stored in the settings files of the products: they must not change.
#[cfg(feature = "serde")]
#[test]
fn stored_names_are_stable() {
    let text = serde_json::to_string(&(T, HighAlarms::default())).unwrap();
    assert_eq!(
        text,
        r#"[{"high":50.0,"high_high":80.0,"hysteresis_pct":5.0},{"high":false,"high_high":false}]"#
    );
}
