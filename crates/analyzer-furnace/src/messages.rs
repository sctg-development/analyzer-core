//! What the front panel of the range tells about the furnace, in its three languages.
//!
//! Read only, like the rest of the panel: the orders are given in the menus or on the protected
//! site of the product.

use analyzer_panel::{Condition, Detail, Message, Text};

use crate::client::{Link, Snapshot};
use crate::protocol::{Request, Status};

/// Code of all these messages.
const CODE: &str = "FURNACE";

/// Things to do or to know now. Empty when the furnace works or rests without anything to report.
///
/// A fault or a lost link gives "out of specification", not a failure: the analyzer still measures
/// its gas correctly, but nobody can tell whether this gas was converted.
pub fn messages(snapshot: &Snapshot) -> Vec<Message> {
    // `Panel::new` sorts them: here they are in the order of the reasoning.
    let mut messages = Vec::new();
    // About no channel: the furnace belongs to the whole installation.
    let mut add = |condition, text| {
        messages.push(Message {
            // Shown once, even with several channels.
            channel: None,
            condition,
            code: CODE.into(),
            text,
        });
    };
    // The link first: without it, nothing below exists.
    match snapshot.link {
        // Some seconds at the start: not worth a message that would vanish at once.
        Link::Connecting | Link::Connected => {}
        Link::Lost => add(
            Condition::OutOfSpecification,
            Text::new(
                "Furnace: no answer. Look at its own panel, then at its supply and its cable",
                "Four : pas de réponse. Regardez son propre panneau, puis son alimentation et son câble",
                "转化炉：无应答。请先查看其自身面板，再检查电源和电缆",
            ),
        ),
        // Nobody can repair this at the furnace: a program must be updated.
        Link::Unsupported => add(
            Condition::OutOfSpecification,
            Text::new(
                "Furnace: its program is not known to this analyzer, update one of them",
                "Four : son programme est inconnu de cet analyseur, mettez l’un des deux à jour",
                "转化炉：本分析仪不识别其程序，请更新其中之一",
            ),
        ),
    }
    // One message is enough when nothing is known.
    let Some(status) = &snapshot.status else {
        return messages;
    };
    // Before the request: a fault cancels it.
    if let Some(fault) = status.fault {
        // The words of the furnace itself, so that the operator finds them again on its panel.
        let words = format!("{} / {}", fault.title(), fault.advice());
        add(
            Condition::OutOfSpecification,
            Text {
                en: format!("Furnace stopped: {words}. Clear the fault at its panel").into(),
                fr: format!("Four arrêté : {words}. Effacez le défaut sur son panneau").into(),
                zh: format!("转化炉已停止：{words}。请在其面板上清除故障").into(),
            },
        );
    }
    // Both numbers come from the furnace: its panel shows the same ones to the person.
    if status.request == Request::Waiting {
        let (minutes, left) = (status.accept_minutes, clock(status.seconds_left));
        add(
            // Waiting for a person is not a trouble of the instrument.
            Condition::Normal,
            Text {
                en: format!(
                    "You have {minutes} minutes to accept the start on the furnace panel ({left} left)"
                )
                .into(),
                fr: format!(
                    "Vous avez {minutes} minutes pour accepter le démarrage sur le panneau du four (reste {left})"
                )
                .into(),
                zh: format!("请在 {minutes} 分钟内在转化炉面板上确认启动（剩余 {left}）").into(),
            },
        );
    }
    messages
}

/// Values to add to the details of a channel, none without a link.
pub fn details(snapshot: &Snapshot) -> Vec<Detail> {
    let Some(status) = &snapshot.status else {
        return Vec::new();
    };
    // Whole degrees: the furnace itself is not better than that.
    let degrees = |label, value: f64| Detail::new(label, format!("{value:.0}"), "°C");
    // In this order on the page: where it is, then where it goes.
    [
        // The body carries the probe of the regulation, the gas tube may have none.
        status
            .body_c
            // The probe of the body may be unplugged, the set-point does not exist at rest.
            .map(|value| degrees(Text::new("Furnace", "Four", "转化炉"), value)),
        status.setpoint_c.map(|value| {
            degrees(
                Text::new("Furnace set-point", "Consigne du four", "转化炉设定值"),
                value,
            )
        }),
    ]
    .into_iter()
    // An unknown value gives no line, rather than a dash without explanation.
    .flatten()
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
