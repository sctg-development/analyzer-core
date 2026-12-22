//! Analog output logic shared by the SCTG gas analyzers: from a measured value to a DAC code.
//!
//! The crate computes codes; it does not write them. The driver of the DAC (for instance
//! `analyzer_hal::mcp4728`) and the choice of the measured quantity stay in the application.
//!
//! * [`OutputSpec`]: what the electronics can do, fixed by the board;
//! * [`Scaling`]: what the operator chooses, and the calibration of this very output.
//!
//! # From the value to the code
//!
//! 1. The value is converted linearly to a physical value (mA or V) between the two ends of the
//!    scale: 4..20 mA or 0..10 V.
//! 2. The physical value is clamped to the measurement range. For a current loop it is the NAMUR
//!    NE43 one, 3.8..20.5 mA: a concentration out of the scale must never be taken for a fault
//!    (below 3.6 mA or above 21 mA) by the receiver.
//! 3. The code is interpolated between the two **calibrated** codes, trimmed with a multimeter.
//!    This absorbs the tolerances of the resistors and of the DAC reference.
//!
//! # Fault policy
//!
//! | Source | Output |
//! |---|---|
//! | value available, no fault | scaled value |
//! | fault, or no value yet, or value not finite | [`FaultAction`] |
//!
//! # Example
//!
//! ```
//! use analyzer_outputs::{OutputSpec, Scaling};
//!
//! // Board whose nominal codes are 764 at 4 mA and 3820 at 20 mA.
//! const AO1: OutputSpec = OutputSpec::current_4_20(764, 3820);
//! let mut scaling = Scaling::factory(&AO1);
//! scaling.high_value = 50.0; // 20 mA = 50 ppm
//!
//! assert_eq!(AO1.target_code(&scaling, Some(25.0), false, None), 2292); // 12 mA
//! assert_eq!(AO1.target_code(&scaling, Some(25.0), true, None), 688); // fault: 3.6 mA
//! ```

#![warn(missing_docs)]

/// Largest code of a 12-bit DAC, the usual resolution of the output boards.
pub const MAX_CODE_12_BITS: u16 = 4095;

/// Electrical characteristics of an output, fixed by the design of the board.
///
/// Build it with [`OutputSpec::current_4_20`] or [`OutputSpec::voltage_0_10`]. The fields are
/// public for the boards that differ, such as a DAC that cannot reach the NE43 fault levels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OutputSpec {
    /// Physical unit, for the display.
    pub unit: &'static str,
    /// Physical value of the low end of the scale (4 mA / 0 V).
    pub low_end: f64,
    /// Physical value of the high end of the scale (20 mA / 10 V).
    pub high_end: f64,
    /// Lowest and highest physical values a *measurement* may produce.
    pub measurement_range: (f64, f64),
    /// Physical value of [`FaultAction::Low`].
    pub fault_low: f64,
    /// Physical value of [`FaultAction::High`].
    pub fault_high: f64,
    /// Nominal code of the low end, before calibration.
    pub low_code: u16,
    /// Nominal code of the high end, before calibration.
    pub high_code: u16,
    /// Largest code accepted by the DAC.
    pub max_code: u16,
}

/// What an output does when its source is in fault.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "lowercase"))]
pub enum FaultAction {
    /// Keep the last value. The receiver cannot see the fault: to be used only when another
    /// signal (relay, Modbus) reports it.
    Hold,
    /// 3.6 mA (NE43 low fault) / 0 V. Default: a broken loop gives the same indication.
    #[default]
    Low,
    /// 21 mA (NE43 high fault) / 10 V.
    High,
}

impl FaultAction {
    /// Every action, in the order of a selection menu.
    pub const ALL: [FaultAction; 3] = [FaultAction::Hold, FaultAction::Low, FaultAction::High];
}

/// Settings of one output: the scale chosen by the operator and the calibration.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Scaling {
    /// Measured value represented by the low end (4 mA / 0 V).
    pub low_value: f64,
    /// Measured value represented by the high end (20 mA / 10 V). May be below `low_value`, for a
    /// signal that decreases when the measurement increases.
    pub high_value: f64,
    /// Behaviour when the source is in fault.
    pub fault: FaultAction,
    /// Code that really produces the low end on this output.
    pub cal_low_code: u16,
    /// Code that really produces the high end on this output.
    pub cal_high_code: u16,
}

impl Scaling {
    /// Factory settings: scale 0..100, low fault level, nominal codes of the board.
    pub fn factory(spec: &OutputSpec) -> Self {
        Self {
            low_value: 0.0,
            high_value: 100.0,
            fault: FaultAction::default(),
            cal_low_code: spec.low_code,
            cal_high_code: spec.high_code,
        }
    }
}

/// Straight line through `(x0, y0)` and `(x1, y1)`, also used outside of the two points.
fn line(x: f64, (x0, y0): (f64, f64), (x1, y1): (f64, f64)) -> f64 {
    y0 + (x - x0) * (y1 - y0) / (x1 - x0)
}

impl OutputSpec {
    /// 4-20 mA loop with the NAMUR NE43 levels, on a 12-bit DAC.
    ///
    /// `low_code` and `high_code` are the nominal codes of 4 mA and 20 mA.
    pub const fn current_4_20(low_code: u16, high_code: u16) -> Self {
        Self {
            unit: "mA",
            low_end: 4.0,
            high_end: 20.0,
            measurement_range: (3.8, 20.5),
            fault_low: 3.6,
            fault_high: 21.0,
            low_code,
            high_code,
            max_code: MAX_CODE_12_BITS,
        }
    }

    /// 0-10 V output on a 12-bit DAC.
    ///
    /// NE43 does not apply to a voltage: its fault levels are the ends of the scale, so the
    /// receiver cannot tell a low fault from a measured zero.
    /// `low_code` and `high_code` are the nominal codes of 0 V and 10 V.
    pub const fn voltage_0_10(low_code: u16, high_code: u16) -> Self {
        Self {
            unit: "V",
            low_end: 0.0,
            high_end: 10.0,
            measurement_range: (0.0, 10.0),
            fault_low: 0.0,
            fault_high: 10.0,
            low_code,
            high_code,
            max_code: MAX_CODE_12_BITS,
        }
    }

    /// Physical value of a fault action, `None` for [`FaultAction::Hold`].
    pub fn fault_value(&self, action: FaultAction) -> Option<f64> {
        match action {
            FaultAction::Hold => None,
            FaultAction::Low => Some(self.fault_low),
            FaultAction::High => Some(self.fault_high),
        }
    }

    /// Physical value (mA or V) of a measured `value`, clamped to the measurement range.
    ///
    /// An empty scale (`low_value == high_value`) gives the low end: it is a setting error that
    /// must not divide by zero.
    pub fn physical_for(&self, scaling: &Scaling, value: f64) -> f64 {
        let (low, high) = (scaling.low_value, scaling.high_value);
        let physical = if (high - low).abs() < f64::EPSILON {
            self.low_end
        } else {
            line(value, (low, self.low_end), (high, self.high_end))
        };
        let (min, max) = self.measurement_range;
        physical.clamp(min, max)
    }

    /// Code of a physical value, from the calibrated codes of the two ends.
    ///
    /// The line is extended outside of the scale for the NE43 levels, and stops at the limits of
    /// the DAC.
    pub fn code_for(&self, scaling: &Scaling, physical: f64) -> u16 {
        let code = line(
            physical,
            (self.low_end, f64::from(scaling.cal_low_code)),
            (self.high_end, f64::from(scaling.cal_high_code)),
        );
        code.round().clamp(0.0, f64::from(self.max_code)) as u16
    }

    /// Code to write on the output.
    ///
    /// * `value`: latest measured value, `None` before the first one;
    /// * `fault`: the source is in fault, its value must not be used;
    /// * `last`: code currently written, kept by [`FaultAction::Hold`]. With nothing to hold, the
    ///   output goes to the low end.
    ///
    /// A value that is not finite is a fault: converted as is, a NaN would become code 0, which a
    /// receiver may read as a measured zero.
    pub fn target_code(
        &self,
        scaling: &Scaling,
        value: Option<f64>,
        fault: bool,
        last: Option<u16>,
    ) -> u16 {
        match value.filter(|v| v.is_finite() && !fault) {
            Some(v) => self.code_for(scaling, self.physical_for(scaling, v)),
            None => match self.fault_value(scaling.fault) {
                Some(physical) => self.code_for(scaling, physical),
                None => last.unwrap_or_else(|| self.code_for(scaling, self.low_end)),
            },
        }
    }
}
