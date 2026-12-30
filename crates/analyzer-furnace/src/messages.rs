//! What the front panel of the range tells about the furnace, in its three languages.
//!
//! Read only, like the rest of the panel: the orders are given in the menus or on the protected
//! site of the product.

use analyzer_panel::{Condition, Detail, Lang, Message, Text};

use crate::client::Snapshot;
use crate::protocol::{Request, Status};
use crate::texts::{View, Word};

/// Code of all these messages.
const CODE: &str = "FURNACE";

/// Things to do or to know now. Empty when the furnace works or rests without anything to report.
///
/// The texts are the ones of the page of the furnace, see [`View`]: the operator must recognize them.
///
/// A fault or a lost link gives "out of specification", not a failure: the analyzer still measures
/// its gas correctly, but nobody can tell whether this gas was converted.
pub fn messages(snapshot: &Snapshot) -> Vec<Message> {
    let Some(notice) = View::new(snapshot).notice else {
        return Vec::new();
    };
    // Why the furnace stays cold interests its page only: here it would stay for days.
    if !notice.alarm && notice.time_left.is_none() {
        return Vec::new();
    }
    let title = Word::Furnace.phrase().text;
    // Built the same way in the three languages.
    let sentence = |lang: Lang| {
        let mut text = format!("{}: {}", title.get(lang), notice.title.text.get(lang));
        if let Some(advice) = &notice.advice {
            text = format!("{text}. {}", advice.text.get(lang));
        }
        if let Some(left) = &notice.time_left {
            let label = Word::TimeLeft.phrase().text;
            text = format!("{text}. {} {left}", label.get(lang));
        }
        text.into()
    };
    vec![Message {
        // About no channel: the furnace belongs to the whole installation.
        channel: None,
        condition: if notice.alarm {
            Condition::OutOfSpecification
        } else {
            // Waiting for a person is not a trouble of the instrument.
            Condition::Normal
        },
        code: CODE.into(),
        text: Text {
            en: sentence(Lang::En),
            fr: sentence(Lang::Fr),
            zh: sentence(Lang::Zh),
        },
    }]
}

/// Values to add to the details of a channel, none without a link.
pub fn details(snapshot: &Snapshot) -> Vec<Detail> {
    let Some(status) = &snapshot.status else {
        return Vec::new();
    };
    // The words of the page, after its title: here they stand among the values of a gas.
    let degrees = |word: Word, value: f64| {
        let (title, name) = (Word::Furnace.phrase().text, word.phrase().text);
        let label = |lang| format!("{}: {}", title.get(lang), name.get(lang)).into();
        let label = Text {
            en: label(Lang::En),
            fr: label(Lang::Fr),
            zh: label(Lang::Zh),
        };
        // Whole degrees: the furnace itself is not better than that.
        Detail::new(label, format!("{value:.0}"), "°C")
    };
    // Where it is, then where it goes. An unknown value gives no line: the probe may be unplugged,
    // and the set-point of the moment does not exist at rest.
    [
        (Word::Probe, status.body_c),
        (Word::GoingTo, status.setpoint_c),
    ]
    .into_iter()
    .filter_map(|(word, value)| Some(degrees(word, value?)))
    .collect()
}

/// Minutes and seconds, as on the panel of the furnace: `4:05`.
pub fn clock(seconds: u16) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

impl Status {
    /// The operator must go to the furnace: a request waits there.
    pub fn waits_for_a_person(&self) -> bool {
        self.request == Request::Waiting
    }
}
