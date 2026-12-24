//! The panel on a 20x4 character display.
//!
//! For the products that have no menu of their own. One page per channel, then one page per
//! message, all with the same places:
//!
//! ```text
//! 1 H2S     47.80 ppm      channel, gas, value and unit
//! HIGH ALARM               gas alarm, empty when there is none
//! Measuring                what the channel is doing
//! F FAILURE   14:32:05     condition (NE 107), and the time given by the caller
//! ```
//!
//! These displays only have Latin letters without accents: accents are removed, and Chinese is
//! replaced by English.

use crate::{AlarmLevel, Channel, Condition, Lang, Panel, Text};

/// Characters per line.
/// The number of lines, four, is in the type of the results.
pub const COLUMNS: usize = 20;

/// Number of pages of a panel, at least one.
pub fn pages(panel: &Panel) -> usize {
    (panel.channels.len() + panel.messages.len()).max(1)
}

/// Text of one page. Each line has at most [`COLUMNS`] characters, all of them in ASCII.
///
/// # Arguments
///
/// * `page` - any number: it wraps around, so a caller can simply count
/// * `clock` - local time, at most 8 characters. The crate does not know the time zone.
pub fn page(panel: &Panel, page: usize, lang: Lang, clock: &str) -> [String; 4] {
    // The display has no Chinese character at all.
    let lang = if lang == Lang::Zh { Lang::En } else { lang };
    let page = page % pages(panel);
    // On every page: whoever passes by must see a failure, whatever the page of the moment.
    let foot = row(&condition(panel.condition, lang), clock);
    // Channels first: the value is what people come for.
    if let Some(channel) = panel.channels.get(page) {
        return [
            measurement(channel),
            clean(alarm(channel.alarm).get(lang)),
            clean(channel.activity.get(lang)),
            foot,
        ];
    }
    if let Some(message) = panel.messages.get(page - panel.channels.len()) {
        // Number of the channel first, as on the pages of the channels.
        let channel = message.channel.map_or(String::new(), |c| format!("{c} "));
        let [first, second] = wrap(message.text.get(lang));
        return [
            clean(&format!("{channel}{}", message.code)),
            first,
            second,
            foot,
        ];
    }
    // Neither channel nor message: the program has just started.
    [
        clean(&panel.identity.model),
        clean(panel.identity.principle.get(lang)),
        String::new(),
        foot,
    ]
}

/// First line of a channel.
fn measurement(channel: &Channel) -> String {
    // Three different cases, which must never look alike.
    let value = match channel.value {
        // The limit alone would look like a measurement.
        Some(value) if channel.over_range => format!(">{}", format_value(value)),
        Some(value) => format_value(value),
        // Dashes, as on most instruments. Zero would be a lie.
        None => "----".into(),
    };
    row(
        &format!("{} {}", channel.id, channel.gas),
        &format!("{value} {}", channel.unit),
    )
}

/// Concentration with about four significant digits, as on the web page.
pub fn format_value(value: f64) -> String {
    let digits = match value.abs() {
        size if size >= 1000.0 => 0,
        size if size >= 100.0 => 1,
        _ => 2,
    };
    let text = format!("{value:.digits$}");
    // A tiny negative noise would be shown as "-0.00".
    if text.trim_start_matches(['-', '0', '.']).is_empty() {
        text.trim_start_matches('-').into()
    } else {
        text
    }
}

/// Name of an alarm, empty when there is none.
fn alarm(level: AlarmLevel) -> Text {
    match level {
        // An empty line is easier to notice when it fills than a word that changes.
        AlarmLevel::None => Text::default(),
        AlarmLevel::High => Text::new("HIGH ALARM", "ALARME HAUTE", ""),
        AlarmLevel::HighHigh => Text::new("HIGH-HIGH ALARM", "ALARME TRES HAUTE", ""),
    }
}

/// Condition with its letter, at most 11 characters to leave room for the time.
fn condition(condition: Condition, lang: Lang) -> String {
    let name = match condition {
        // Abbreviated: the letter is the real information, and the time needs 8 columns.
        Condition::Normal => Text::new("NORMAL", "NORMAL", ""),
        Condition::MaintenanceRequired => Text::new("MAINTAIN", "ENTRETIEN", ""),
        Condition::OutOfSpecification => Text::new("OFF LIMIT", "HORS LIM.", ""),
        Condition::FunctionCheck => Text::new("CHECK", "CONTROLE", ""),
        Condition::Failure => Text::new("FAILURE", "DEFAUT", ""),
    };
    match condition.letter() {
        Some(letter) => format!("{letter} {}", name.get(lang)),
        None => name.get(lang).into(),
    }
}

/// Left and right texts on one line. The right one is never cut: it holds the value.
fn row(left: &str, right: &str) -> String {
    let right = clean(right);
    // `right` is ASCII and already cut, so this cannot be negative.
    let room = COLUMNS - right.len();
    // At least one space between both, when the right one leaves any room.
    let left: String = clean(left).chars().take(room.saturating_sub(1)).collect();
    format!("{left:<room$}{right}")
}

/// Cuts a text into two lines, between two words when possible. The rest is lost: the web page
/// has the whole text.
fn wrap(text: &str) -> [String; 2] {
    let text = ascii(text);
    if text.len() <= COLUMNS {
        return [text, String::new()];
    }
    // One more character: a space just after the last column is a good place too.
    let cut = text[..=COLUMNS]
        .rfind(' ')
        .filter(|&c| c > 0)
        .unwrap_or(COLUMNS);
    [clean(&text[..cut]), clean(text[cut..].trim_start())]
}

/// Text that fits on a line of the display.
fn clean(text: &str) -> String {
    let mut text = ascii(text);
    // Only ASCII from here on: a byte is a character.
    text.truncate(COLUMNS);
    text
}

/// Replaces the characters that the display does not have.
fn ascii(text: &str) -> String {
    text.chars()
        .flat_map(|c| {
            let replacement: &[char] = match c {
                // The common part of ASCII and of the character table of the display.
                ' '..='~' => return vec![c],
                'à' | 'â' => &['a'],
                'ç' => &['c'],
                'é' | 'è' | 'ê' | 'ë' => &['e'],
                'î' | 'ï' => &['i'],
                'ô' => &['o'],
                'ù' | 'û' | 'ü' => &['u'],
                'É' | 'È' | 'Ê' => &['E'],
                'À' => &['A'],
                'œ' => &['o', 'e'],
                '’' => &['\''],
                // Both signs, micro and Greek letter: `µg/m³` is a usual unit.
                'µ' | 'μ' => &['u'],
                '₂' | '²' => &['2'],
                '³' => &['3'],
                '₃' => &['3'],
                '₄' => &['4'],
                '\u{a0}' | '\u{202f}' => &[' '],
                // Visible, so that a missing case is noticed.
                _ => &['?'],
            };
            replacement.to_vec()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Identity, Message};

    /// A channel with everything too long on purpose.
    /// The French texts are longer than the English ones.
    fn sample() -> Panel {
        let mut channel = Channel::new(1, "H₂S", "ppm");
        channel.value = Some(47.8);
        // The longest words in both languages.
        channel.alarm = AlarmLevel::HighHigh;
        channel.activity = Text::new("Measuring", "Mesure en cours très régulière", "测量");
        let message = Message {
            channel: Some(1),
            condition: Condition::MaintenanceRequired,
            code: "PAP".into(),
            text: Text::new(
                "Paper almost finished: replace the roll",
                "Fin du papier",
                "",
            ),
        };
        Panel::new(Identity::default(), vec![channel], vec![message])
    }

    #[test]
    fn a_channel_then_a_message() {
        let panel = sample();
        // One channel and one message.
        assert_eq!(pages(&panel), 2);
        assert_eq!(
            page(&panel, 0, Lang::Fr, "14:32:05"),
            [
                "1 H2S      47.80 ppm",
                "ALARME TRES HAUTE",
                "Mesure en cours tres",
                "M ENTRETIEN 14:32:05",
            ]
        );
        // Page 3 is again the message, and Chinese falls back to English.
        assert_eq!(
            page(&panel, 3, Lang::Zh, "14:32:05"),
            [
                "1 PAP",
                "Paper almost",
                "finished: replace th",
                "M MAINTAIN  14:32:05",
            ]
        );
    }

    /// Whatever the product gives, nothing exceeds the display nor leaves ASCII.
    #[test]
    fn every_line_fits() {
        let mut panel = sample();
        let channel = &mut panel.channels[0];
        // Impossible in practice, but a wrong calibration can give anything.
        channel.value = Some(-123_456_789.0);
        channel.over_range = true;
        // An unreasonable unit, longer than the display.
        channel.unit = "µg/m³ à 20 °C, sec, 101325 Pa".into();
        // No space where to cut, and accents that take several bytes.
        panel.messages[0].text = Text::same("Sansaucuneespacedutoutmêmeaprèsvingtcaractères");
        // Chinese too: it must not reach the display.
        for lang in [Lang::En, Lang::Fr, Lang::Zh] {
            for number in 0..pages(&panel) {
                for line in page(&panel, number, lang, "14:32:05 and more") {
                    assert!(line.is_ascii() && line.len() <= COLUMNS, "{line:?}");
                }
            }
        }
    }

    #[test]
    fn no_value_and_no_channel() {
        let mut panel = sample();
        // Same width as a value: the unit does not move.
        panel.channels[0].value = None;
        assert_eq!(page(&panel, 0, Lang::En, "")[0], "1 H2S       ---- ppm");
        // Between the start of the program and its first measurement.
        let empty = Panel::new(
            Identity {
                model: "Demo".into(),
                ..Identity::default()
            },
            vec![],
            vec![],
        );
        assert_eq!(page(&empty, 7, Lang::En, "")[0], "Demo");
    }

    #[test]
    fn values_keep_their_meaningful_digits() {
        // The second one is the noise around zero, which must not get a sign.
        let shown = [0.0, -0.001, 9.876, 123.45, 4500.4, -12.3].map(format_value);
        assert_eq!(shown, ["0.00", "0.00", "9.88", "123.5", "4500", "-12.30"]);
    }
}
