//! Alarm logic shared by the SCTG gas analyzers: when a concentration raises an alarm, and what
//! the relay that reports it must do.
//!
//! The crate is pure logic: it neither drives a relay nor logs a transition, and it does not know
//! the names of the alarms of a product.
//!
//! * [`HighAlarms`]: high and high-high alarms on a measured value, with hysteresis;
//! * [`relay_energised`]: electrical state of a relay, including fail-safe wiring.
//!
//! # Hysteresis
//!
//! An alarm is raised above its threshold and cleared below the threshold lowered by the
//! hysteresis. Between the two it keeps its state: a concentration that hovers around the
//! threshold does not make the relay chatter.
//!
//! ```text
//! value      ___/‾‾‾\___/‾‾\____        threshold ---------
//! alarm      ___|‾‾‾‾‾‾‾‾‾‾‾‾‾|__        cleared at threshold x (1 - hysteresis / 100)
//! ```
//!
//! # Example
//!
//! ```
//! use analyzer_alarms::{HighAlarms, Thresholds, relay_energised};
//!
//! let thresholds = Thresholds { high: 50.0, high_high: 80.0, hysteresis_pct: 5.0 };
//! let mut alarms = HighAlarms::default();
//! alarms.update(51.0, &thresholds);
//! assert!(alarms.high && !alarms.high_high);
//! alarms.update(48.0, &thresholds); // above 47.5: kept
//! assert!(alarms.high);
//! // Fail-safe relay: released by the alarm, as it would be by a power loss.
//! assert!(!relay_energised(alarms.high, true));
//! ```

#![warn(missing_docs)]

/// Settings of the two alarms of a measured value.
///
/// Expected: `0 < high <= high_high` and `0 <= hysteresis_pct < 100`. Checking them belongs to the
/// configuration of the product, which can tell the operator. Other values cause no panic, and
/// [`HighAlarms::update`] never reports a high-high alarm without the high one.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Thresholds {
    /// Threshold of the high alarm, in the unit of the value.
    pub high: f64,
    /// Threshold of the high-high alarm.
    pub high_high: f64,
    /// Hysteresis of both alarms, in percent of their threshold.
    pub hysteresis_pct: f64,
}

/// State of the two alarms of a measured value (`true` = active).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct HighAlarms {
    /// High alarm: usually a warning, or the start of a ventilation.
    pub high: bool,
    /// High-high alarm: usually an evacuation or the stop of a process.
    pub high_high: bool,
}

/// New state of one alarm.
fn level(active: bool, value: f64, threshold: f64, hysteresis_pct: f64) -> bool {
    if active {
        // A NaN is neither above nor below: named here so that it keeps an active alarm.
        value.is_nan() || value >= threshold * (1.0 - hysteresis_pct / 100.0)
    } else {
        value > threshold
    }
}

impl HighAlarms {
    /// Updates both alarms from a new value.
    ///
    /// A NaN changes nothing: an unusable measurement is not a proof that the gas is gone. The
    /// product must report it by its own fault alarm.
    pub fn update(&mut self, value: f64, thresholds: &Thresholds) {
        let t = thresholds;
        self.high_high = level(self.high_high, value, t.high_high, t.hysteresis_pct);
        // The high-high alarm always comes with the high one, even with inverted thresholds: the
        // people who follow the first level must never miss the second.
        self.high = level(self.high, value, t.high, t.hysteresis_pct) || self.high_high;
    }
}

/// Electrical state (`true` = energised) of the relay that reports an alarm.
///
/// * `fail_safe == false`: the relay is energised by the alarm.
/// * `fail_safe == true`: the relay is energised while there is *no* alarm. An alarm, a power loss
///   and a stopped program all release it, so the installation sees a fault of the analyzer
///   itself. Recommended for safety functions.
pub const fn relay_energised(alarm: bool, fail_safe: bool) -> bool {
    alarm != fail_safe
}
