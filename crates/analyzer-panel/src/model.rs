//! State of an instrument, as shown by every display of the range.

use std::borrow::Cow;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;

/// Version of the JSON format. It increases when a page written for the previous one would show
/// something wrong; a new optional field does not change it.
pub const SCHEMA: u32 = 1;

/// Languages of the range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Lang {
    /// English, also used when a translation is missing.
    #[default]
    En,
    /// French.
    Fr,
    /// Simplified Chinese.
    Zh,
}

/// A text in the languages of the range.
///
/// The three languages travel together: each reader of the web page chooses their own, while the
/// instrument has a single one.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct Text {
    /// English.
    pub en: Cow<'static, str>,
    /// French.
    pub fr: Cow<'static, str>,
    /// Simplified Chinese.
    pub zh: Cow<'static, str>,
}

impl Text {
    /// Text written in the program.
    pub const fn new(en: &'static str, fr: &'static str, zh: &'static str) -> Self {
        Self {
            en: Cow::Borrowed(en),
            fr: Cow::Borrowed(fr),
            zh: Cow::Borrowed(zh),
        }
    }

    /// Text that is the same in every language, such as a name or the message of a driver.
    pub fn same(text: impl Into<String>) -> Self {
        let text: Cow<'static, str> = Cow::Owned(text.into());
        Self {
            en: text.clone(),
            fr: text.clone(),
            zh: text,
        }
    }

    /// Text in one language, or in English when it is not translated.
    pub fn get(&self, lang: Lang) -> &str {
        let text = match lang {
            Lang::En => &self.en,
            Lang::Fr => &self.fr,
            Lang::Zh => &self.zh,
        };
        if text.is_empty() { &self.en } else { text }
    }
}

/// What the instrument is. Shown on every screen, so that nobody reads the wrong analyzer.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct Identity {
    /// Commercial name of the model.
    pub model: String,
    /// Measurement principle: the only thing that differs between the models for an operator.
    pub principle: Text,
    /// Serial number, empty when unknown.
    pub serial: String,
    /// Name given by the customer, such as the tag of the installation. Empty when unknown.
    pub site: String,
    /// Version of the program.
    pub version: String,
}

/// Condition of the instrument, in the categories of the NAMUR recommendation NE 107.
///
/// Process operators know these four categories and their letters. The variants are ordered by
/// priority: with several problems, the instrument shows the highest one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Condition {
    /// Nothing to report.
    #[default]
    Normal,
    /// `M`: the value is right, but something will soon be missing, such as paper.
    MaintenanceRequired,
    /// `S`: the instrument works outside its limits: the value is doubtful.
    OutOfSpecification,
    /// `C`: the value is not the one of the process for a while, such as during a calibration.
    FunctionCheck,
    /// `F`: there is no valid value.
    Failure,
}

impl Condition {
    /// Letter of NE 107, `None` when there is nothing to report.
    pub const fn letter(self) -> Option<char> {
        match self {
            Self::Normal => None,
            Self::MaintenanceRequired => Some('M'),
            Self::OutOfSpecification => Some('S'),
            Self::FunctionCheck => Some('C'),
            Self::Failure => Some('F'),
        }
    }
}

/// Gas alarm. Same two levels as the crate `analyzer-alarms`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AlarmLevel {
    /// No alarm.
    #[default]
    None,
    /// First level: a warning.
    High,
    /// Second level: usually an evacuation.
    HighHigh,
}

/// A secondary information of a channel, specific to the product: remaining paper, resonance
/// frequency...
///
/// The value is a text: the product knows how many digits are meaningful.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Detail {
    /// Name of the quantity.
    pub label: Text,
    /// Formatted value.
    pub value: String,
    /// Unit, empty when there is none.
    pub unit: Cow<'static, str>,
}

impl Detail {
    /// Creates a detail.
    pub fn new(label: Text, value: impl Into<String>, unit: impl Into<Cow<'static, str>>) -> Self {
        Self {
            label,
            value: value.into(),
            unit: unit.into(),
        }
    }
}

/// One measured gas, or one sampling point.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Channel {
    /// Number of the channel, from 1. Also the key of its trend.
    pub id: u8,
    /// Gas measured, such as `H2S`. The digits are lowered by the page.
    pub gas: String,
    /// Unit of the value and of the thresholds.
    pub unit: String,
    /// Concentration. `None` when there is none, which is always shown as such.
    pub value: Option<f64>,
    /// The real concentration is higher than `value`, which is the limit of the instrument.
    pub over_range: bool,
    /// What the channel is doing: measuring, stopped, advancing the paper...
    pub activity: Text,
    /// Condition of this channel.
    pub condition: Condition,
    /// Gas alarm of this channel.
    pub alarm: AlarmLevel,
    /// Threshold of the first level.
    pub high: Option<f64>,
    /// Threshold of the second level.
    pub high_high: Option<f64>,
    /// Upper end of the scale. Without it, the page draws no scale.
    pub full_scale: Option<f64>,
    /// Secondary information, the most useful first.
    pub details: Vec<Detail>,
}

impl Channel {
    /// Channel without any value yet.
    pub fn new(id: u8, gas: impl Into<String>, unit: impl Into<String>) -> Self {
        Self {
            id,
            gas: gas.into(),
            unit: unit.into(),
            value: None,
            over_range: false,
            activity: Text::default(),
            condition: Condition::Normal,
            alarm: AlarmLevel::None,
            high: None,
            high_high: None,
            full_scale: None,
            details: Vec::new(),
        }
    }
}

/// Something that the operator must know or do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Message {
    /// Channel concerned, `None` for the whole instrument.
    pub channel: Option<u8>,
    /// Consequence for the instrument. `Normal` for a gas alarm or a plain information.
    pub condition: Condition,
    /// Short code of the product, as written in its manual and its registers. May be empty.
    pub code: String,
    /// What happens, and if possible what to do.
    pub text: Text,
}

/// State of an instrument at one instant.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Panel {
    /// See [`SCHEMA`].
    pub schema: u32,
    /// Instant, in UNIX seconds, on the clock of the instrument.
    pub time: u64,
    /// What the instrument is.
    pub identity: Identity,
    /// Worst condition of the channels and of the messages.
    pub condition: Condition,
    /// Highest alarm of the channels.
    pub alarm: AlarmLevel,
    /// Channels, in the order of the display.
    pub channels: Vec<Channel>,
    /// Messages, the most serious first.
    pub messages: Vec<Message>,
}

impl Panel {
    /// Gathers the state of an instrument.
    ///
    /// The rules common to the range are applied here, so that no product can forget them:
    ///
    /// * a channel in failure loses its value, but keeps its alarm: a fault is no proof that the
    ///   gas is gone;
    /// * a message about a channel also applies to its condition;
    /// * a value that is not a number is no value;
    /// * the summary is the worst case of the parts.
    pub fn new(identity: Identity, mut channels: Vec<Channel>, mut messages: Vec<Message>) -> Self {
        for channel in &mut channels {
            for message in messages.iter().filter(|m| m.channel == Some(channel.id)) {
                channel.condition = channel.condition.max(message.condition);
            }
            channel.value = channel
                .value
                .filter(|v| v.is_finite() && channel.condition != Condition::Failure);
            // Without a value, "more than" would mean nothing.
            channel.over_range &= channel.value.is_some();
        }
        // Stable: two messages of the same condition stay in the order of the product.
        messages.sort_by_key(|m| std::cmp::Reverse(m.condition));
        let conditions = channels
            .iter()
            .map(|c| c.condition)
            .chain(messages.iter().map(|m| m.condition));
        Self {
            schema: SCHEMA,
            // A clock before 1970 is a dead battery: the measurement does not depend on it.
            time: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_secs()),
            condition: conditions.max().unwrap_or_default(),
            alarm: channels.iter().map(|c| c.alarm).max().unwrap_or_default(),
            identity,
            channels,
            messages,
        }
    }

    /// JSON sent to the web page.
    pub fn to_json(&self) -> String {
        // Only texts, booleans and finite or absent numbers: nothing here can fail.
        serde_json::to_string(self).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(channel: Option<u8>, condition: Condition) -> Message {
        Message {
            channel,
            condition,
            code: String::new(),
            text: Text::same("test"),
        }
    }

    /// The most important rule: a fault hides the last value, but not the alarm.
    #[test]
    fn a_failure_hides_the_value_and_keeps_the_alarm() {
        let mut faulty = Channel::new(1, "H2S", "ppm");
        faulty.value = Some(80.0);
        faulty.over_range = true;
        faulty.alarm = AlarmLevel::HighHigh;
        let mut healthy = Channel::new(2, "H2S", "ppm");
        healthy.value = Some(3.0);
        // The failure is only given by a message: it must reach the channel all the same.
        let panel = Panel::new(
            Identity::default(),
            vec![faulty, healthy],
            vec![message(Some(1), Condition::Failure)],
        );
        assert_eq!(panel.channels[0].value, None);
        assert!(!panel.channels[0].over_range);
        assert_eq!(panel.alarm, AlarmLevel::HighHigh);
        assert_eq!(panel.condition, Condition::Failure);
        // The other channel still measures.
        assert_eq!(panel.channels[1].value, Some(3.0));
        assert_eq!(panel.channels[1].condition, Condition::Normal);
    }

    #[test]
    fn messages_are_sorted_by_priority() {
        let panel = Panel::new(
            Identity::default(),
            vec![],
            vec![
                message(None, Condition::MaintenanceRequired),
                message(None, Condition::Failure),
                message(None, Condition::OutOfSpecification),
                message(None, Condition::FunctionCheck),
            ],
        );
        let letters: String = panel
            .messages
            .iter()
            .filter_map(|m| m.condition.letter())
            .collect();
        assert_eq!(letters, "FCSM");
        assert_eq!(Condition::Normal.letter(), None);
    }

    /// `NaN` has no JSON form, and must not become a zero.
    #[test]
    fn json_has_no_value_instead_of_nan() {
        let mut channel = Channel::new(1, "CO2", "ppm");
        channel.value = Some(f64::NAN);
        let json = Panel::new(Identity::default(), vec![channel], vec![]).to_json();
        assert!(json.contains(r#""value":null"#), "{json}");
        // Names read by the web page.
        assert!(
            json.contains(r#""condition":"normal","alarm":"none""#),
            "{json}"
        );
    }

    #[test]
    fn a_missing_translation_is_given_in_english() {
        let text = Text::new("Stopped", "Arrêté", "");
        assert_eq!(text.get(Lang::Fr), "Arrêté");
        assert_eq!(text.get(Lang::Zh), "Stopped");
        assert_eq!(text.get(Lang::En), "Stopped");
    }
}
