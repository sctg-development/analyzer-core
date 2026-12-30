//! The furnace as every analyzer of the range shows it: same words, same order, same units.
//!
//! An operator who knows one analyzer must know them all, and must find on the panel of the furnace
//! the words read on the analyzer. So the English words are the ones of that panel (`START ASKED`,
//! `SET-POINT`, `NOW GOING TO`...), and what to show is decided here, in [`View`]. A product only
//! draws it: a character display cuts it into lines, a web page gives it colours.
//!
//! Every [`Word`] fits a line of 20 characters, the smallest display of the range.

use analyzer_panel::Text;
use serde::Serialize;

use crate::client::{CommandResult, Link, Snapshot, SubmitError};
use crate::messages::clock;
use crate::protocol::{Fault, Program, Request, StartBlocker, Status};

/// Text with a name that does not change.
///
/// A product with more languages than this crate translates it by this name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Phrase {
    /// Name of the text. Empty for the words of a fault, which are never translated: the operator
    /// must find them again on the panel of the furnace.
    pub key: &'static str,
    /// The text in the three languages of the range.
    #[serde(flatten)]
    pub text: Text,
}

/// Writes the enumeration, its names and its texts from a single table: a word cannot be forgotten
/// in one of them.
macro_rules! words {
    ($($(#[$doc:meta])* $name:ident $key:literal: $en:literal, $fr:literal, $zh:literal;)*) => {
        /// Short text of the furnace, at most 20 characters in English and in French.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Word { $($(#[$doc])* $name,)* }

        impl Word {
            /// All of them, for the products that translate them into more languages.
            pub const ALL: &'static [Word] = &[$(Word::$name,)*];

            /// Name and text.
            pub fn phrase(self) -> Phrase {
                match self {
                    $(Word::$name => Phrase { key: $key, text: Text::new($en, $fr, $zh) },)*
                }
            }
        }
    };
}

words! {
    /// Title of the page and of the messages.
    Furnace "furnace": "FURNACE", "FOUR", "转化炉";

    // States. The panel of the furnace has the same ones, except those of the link.
    /// At rest.
    Ready "ready": "READY", "PRÊT", "就绪";
    /// The only program that an analyzer can ask for.
    Heating "heating": "HEATING", "CHAUFFE", "加热中";
    /// Started at the furnace only.
    Drying "drying": "DRYING", "SÉCHAGE", "干燥中";
    /// Started at the furnace only.
    Calibration "calibration": "CALIBRATION", "ÉTALONNAGE", "校准中";
    /// Program of a newer furnace: at least not taken for a rest.
    Running "running": "RUNNING", "EN MARCHE", "运行中";
    /// A person must accept the start.
    StartAsked "start_asked": "START ASKED", "DÉMARRAGE DEMANDÉ", "已请求启动";
    /// Stopped by a fault.
    Fault "fault": "FAULT", "DÉFAUT", "故障";
    /// First seconds of the program.
    Connecting "connecting": "CONNECTING", "CONNEXION", "正在连接";
    /// Lost link.
    NoAnswer "no_answer": "NO ANSWER", "PAS DE RÉPONSE", "无应答";
    /// Another table of registers: nothing can be read safely.
    UnknownVersion "unknown_version": "UNKNOWN VERSION", "VERSION INCONNUE", "版本未知";

    // Values, in the order of the page.
    /// Temperature of the body.
    Probe "probe": "PROBE", "SONDE", "探头";
    /// Power in the coil.
    Power "power": "POWER", "PUISSANCE", "功率";
    /// Chosen temperature.
    SetPoint "set_point": "SET-POINT", "CONSIGNE", "设定值";
    /// Set-point of the moment, which climbs slowly to the chosen one.
    GoingTo "going_to": "NOW GOING TO", "EN ROUTE VERS", "当前目标";
    /// Temperature of the gas tube.
    Tube "tube": "TUBE", "TUBE", "气管";
    /// Time left to accept a start.
    TimeLeft "time_left": "TIME LEFT", "RESTE", "剩余时间";

    // Menu.
    /// "Ask": the operator must not believe that this entry heats anything.
    AskStart "ask_start": "Ask furnace start", "Démarrage du four ?", "请求启动转化炉";
    /// Changes the chosen temperature.
    ChangeSetPoint "change_set_point": "Furnace set-point", "Consigne du four", "转化炉设定值";
    /// Stops the heating, or takes back the start that waits.
    Stop "stop": "Furnace stop", "Arrêt du four", "停止转化炉";
    /// Said before a start is asked.
    AcceptThere "accept_there": "ACCEPT AT FURNACE", "À ACCEPTER AU FOUR", "需在转化炉上确认";

    // Refusals found before anything is sent.
    /// No link, so no order.
    NoLink "no_link": "NO LINK", "PAS DE LIAISON", "未连接";
    /// The order before is still on the bus.
    WaitMoment "wait_moment": "WAIT A MOMENT", "PATIENTEZ", "请稍候";
    /// Above the limit of the furnace.
    OutOfRange "out_of_range": "OUT OF RANGE", "HORS LIMITES", "超出范围";
    /// More heat needs a new start, accepted by a person.
    OnlyLower "only_lower": "HEATING: ONLY LOWER", "CHAUFFE : BAISSER", "加热中：只能降低";
    /// Words of the menu of the furnace, where somebody must change it.
    RemoteStartNo "remote_start_no": "REMOTE START IS NO", "REMOTE START = NO", "REMOTE START 为 NO";
    /// Nothing in an analyzer can clear a fault, on purpose.
    GoToFurnace "go_to_furnace": "FAULT: GO TO FURNACE", "DÉFAUT: VOIR LE FOUR", "故障：请到转化炉处理";
    /// Started from here or with its own keys: the same to the operator.
    AlreadyRunning "already_running": "ALREADY RUNNING", "DÉJÀ EN MARCHE", "已在运行";
    /// A second request would confuse the person who reads the panel.
    AlreadyAsked "already_asked": "START ALREADY ASKED", "DÉJÀ DEMANDÉ", "已请求启动，请等待";

    // Orders that failed after they were sent.
    /// The furnace says "busy".
    RefusedNow "refused_now": "REFUSED: NOT NOW", "REFUSÉ: PAS MAINT.", "被拒绝：当前不可";
    /// The furnace has other limits.
    RefusedValue "refused_value": "REFUSED: VALUE", "REFUSÉ: VALEUR", "被拒绝：数值";
    /// Two programs that do not understand each other.
    Refused "refused": "REFUSED", "REFUSÉ", "被拒绝";
    /// Perhaps obeyed all the same: only the state tells.
    OrderNoAnswer "order_no_answer": "ORDER: NO ANSWER", "ORDRE SANS RÉPONSE", "指令无应答";

    // Ends of a request that explain why the furnace stays cold.
    /// BACK was pressed at the furnace.
    StartRefused "start_refused": "START REFUSED THERE", "REFUSÉ SUR PLACE", "启动已在现场被拒绝";
    /// Nobody came.
    TooLate "too_late": "NOT ACCEPTED IN TIME", "PAS ACCEPTÉ À TEMPS", "未及时确认";
    /// Taken back, or a fault meanwhile.
    StartCancelled "start_cancelled": "START CANCELLED", "DEMANDE ANNULÉE", "启动请求已取消";
}

/// What to look at when the furnace does not answer: the panel tells whether it has its supply.
fn see_link() -> Phrase {
    Phrase {
        key: "see_link",
        text: Text::new(
            "SEE ITS PANEL, SUPPLY AND CABLE",
            "VOIR SON PANNEAU, ALIMENTATION, CÂBLE",
            "请查看其面板、电源和电缆",
        ),
    }
}

/// What to do about two programs of different ages.
fn update_one() -> Phrase {
    Phrase {
        key: "update_one",
        text: Text::new(
            "UPDATE ONE OF THEM",
            "MISE À JOUR À FAIRE",
            "请更新其中之一",
        ),
    }
}

/// Names of the texts that are longer than a [`Word`], for a product that translates them.
///
/// `accept_start` contains the number of minutes.
pub const LONG_KEYS: [&str; 3] = ["accept_start", "see_link", "update_one"];

/// The sentence of a start that waits. The number of minutes is the one of the furnace.
pub fn accept_start(minutes: u16) -> Phrase {
    Phrase {
        key: "accept_start",
        text: Text {
            en: format!(
                "You have {minutes} minutes to accept the start of the furnace on its panel"
            )
            .into(),
            fr: format!(
                "Vous avez {minutes} minutes pour accepter le démarrage du four à son panneau"
            )
            .into(),
            zh: format!("请在 {minutes} 分钟内在转化炉面板上确认启动").into(),
        },
    }
}

/// Reason why an order is not sent.
pub fn refusal(error: SubmitError) -> Word {
    match error {
        SubmitError::NotConnected => Word::NoLink,
        SubmitError::CommandPending => Word::WaitMoment,
        SubmitError::OutOfRange => Word::OutOfRange,
        SubmitError::OnlyLower => Word::OnlyLower,
        // Known before the order: the menu can show it at once.
        SubmitError::Blocked(StartBlocker::NotAllowed) => Word::RemoteStartNo,
        SubmitError::Blocked(StartBlocker::Fault) => Word::GoToFurnace,
        SubmitError::Blocked(StartBlocker::Running) => Word::AlreadyRunning,
        SubmitError::Blocked(StartBlocker::Waiting) => Word::AlreadyAsked,
    }
}

/// Failure of an order that was sent, `None` when the state itself tells the rest.
pub fn failure(result: CommandResult) -> Option<Word> {
    match result {
        CommandResult::Pending | CommandResult::Done => None,
        CommandResult::RefusedBusy => Some(Word::RefusedNow),
        CommandResult::RefusedValue => Some(Word::RefusedValue),
        CommandResult::RefusedOther => Some(Word::Refused),
        CommandResult::NoAnswer => Some(Word::OrderNoAnswer),
    }
}

/// One value of the page.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Value {
    /// Name.
    pub label: Phrase,
    /// Whole number, as on the panel of the furnace. `---` when it is unknown: never a zero, which
    /// would look like a cold furnace.
    pub value: String,
    /// `°C` or `W`. Empty for a time.
    pub unit: &'static str,
}

/// The one thing that the operator must know now.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Notice {
    /// Something is wrong, unlike a start that simply waits.
    pub alarm: bool,
    /// What happens.
    pub title: Phrase,
    /// What to do, `None` when nothing can be done here.
    pub advice: Option<Phrase>,
    /// Minutes and seconds left to accept a start, `None` when none waits.
    pub time_left: Option<Value>,
}

/// Entry of the menu of the furnace.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Entry {
    /// Name.
    pub label: Phrase,
    /// Why it would be refused now, `None` when it can be tried.
    pub blocked: Option<Phrase>,
    /// To read before the order leaves, `None` when it is obeyed at once.
    pub note: Option<Phrase>,
}

/// The menu. Its order is the one of the fields, on every analyzer.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Entries {
    /// Asks for a start, with the present set-point.
    pub start: Entry,
    /// Changes the set-point.
    pub set_point: Entry,
    /// Stops. Never blocked by a state: stopping is never the dangerous choice.
    pub stop: Entry,
}

/// Everything that a page about the furnace shows, already in order.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct View {
    /// Name of the page.
    pub title: Phrase,
    /// What the furnace does.
    pub state: Phrase,
    /// `PROBE`, `POWER`, `SET-POINT`, `NOW GOING TO`, `TUBE`. The last two are absent when they do
    /// not exist, and all of them without a link: an old temperature looks like a new one.
    pub values: Vec<Value>,
    /// Message of the page.
    pub notice: Option<Notice>,
    /// The menu.
    pub menu: Entries,
    /// Failure of the last order.
    pub failure: Option<Phrase>,
}

impl View {
    /// Page for this state.
    pub fn new(state: &Snapshot) -> Self {
        let phrase = |word: Word| word.phrase();
        // The same reason for the three entries: without a link nothing can be sent.
        let no_link = state.status.is_none().then(|| phrase(Word::NoLink));
        let entry = |word: Word, blocked: Option<Phrase>| Entry {
            label: phrase(word),
            blocked,
            // Only a start needs somebody else.
            note: (word == Word::AskStart).then(|| phrase(Word::AcceptThere)),
        };
        Self {
            title: phrase(Word::Furnace),
            state: phrase(state_word(state)),
            values: state
                .status
                .as_ref()
                .map(|status| values(state, status))
                .unwrap_or_default(),
            notice: notice(state),
            menu: Entries {
                start: entry(
                    Word::AskStart,
                    no_link.clone().or_else(|| {
                        state
                            .start_blocker
                            .map(|blocker| phrase(refusal(SubmitError::Blocked(blocker))))
                    }),
                ),
                set_point: entry(Word::ChangeSetPoint, no_link.clone()),
                stop: entry(Word::Stop, no_link),
            },
            failure: state
                .last_command
                .and_then(|report| failure(report.result))
                .map(phrase),
        }
    }
}

/// What the furnace does, in one word.
fn state_word(state: &Snapshot) -> Word {
    let Some(status) = &state.status else {
        return match state.link {
            Link::Unsupported => Word::UnknownVersion,
            Link::Lost => Word::NoAnswer,
            // `Connected` without a measurement lasts less than a second.
            Link::Connecting | Link::Connected => Word::Connecting,
        };
    };
    // A fault stops everything: more important than the program it stopped.
    if status.fault.is_some() {
        return Word::Fault;
    }
    // The furnace is still at rest, but its panel says this word.
    if status.request == Request::Waiting {
        return Word::StartAsked;
    }
    match status.program {
        Program::Rest => Word::Ready,
        Program::Heating => Word::Heating,
        Program::Drying => Word::Drying,
        Program::Calibration => Word::Calibration,
        Program::Unknown => Word::Running,
    }
}

/// Values in the order of the page.
fn values(state: &Snapshot, status: &Status) -> Vec<Value> {
    // Whole numbers: the furnace itself is not better than that.
    let line = |word: Word, value: Option<f64>, unit| Value {
        label: word.phrase(),
        value: value.map_or("---".into(), |value| format!("{value:.0}")),
        unit,
    };
    let mut values = vec![
        line(Word::Probe, status.body_c, "°C"),
        // Unknown without the mains, which is not zero.
        line(Word::Power, status.power_w, "W"),
        // Read just after the first measurements.
        line(
            Word::SetPoint,
            state.settings.map(|settings| f64::from(settings.target_c)),
            "°C",
        ),
    ];
    // Without both set-points, a furnace that climbs for hours looks blocked.
    if let Some(moving) = status.setpoint_c {
        values.push(line(Word::GoingTo, Some(moving), "°C"));
    }
    // Most furnaces have no second probe.
    if let Some(tube) = status.tube_c {
        values.push(line(Word::Tube, Some(tube), "°C"));
    }
    values
}

/// The message of the page, the most important one only.
fn notice(state: &Snapshot) -> Option<Notice> {
    let alarm = |title: Phrase, advice: Phrase| Notice {
        alarm: true,
        title,
        advice: Some(advice),
        time_left: None,
    };
    let Some(status) = &state.status else {
        return match state.link {
            Link::Unsupported => Some(alarm(Word::UnknownVersion.phrase(), update_one())),
            Link::Lost => Some(alarm(Word::NoAnswer.phrase(), see_link())),
            Link::Connecting | Link::Connected => None,
        };
    };
    if let Some(fault) = status.fault {
        return Some(alarm(fault_line(fault, false), fault_line(fault, true)));
    }
    if status.request == Request::Waiting {
        return Some(Notice {
            alarm: false,
            title: accept_start(status.accept_minutes),
            advice: None,
            time_left: Some(Value {
                label: Word::TimeLeft.phrase(),
                value: clock(status.seconds_left),
                unit: "",
            }),
        });
    }
    // While it runs, its state tells everything.
    if status.program != Program::Rest {
        return None;
    }
    let word = match (status.start_blocker(), status.request) {
        // Told before the operator tries: only the keys of the furnace change it.
        (Some(StartBlocker::NotAllowed), _) => Word::RemoteStartNo,
        // The person at the furnace may be somebody else: the answer must come back here.
        (_, Request::Refused) => Word::StartRefused,
        (_, Request::TooLate) => Word::TooLate,
        (_, Request::Cancelled) => Word::StartCancelled,
        _ => return None,
    };
    Some(Notice {
        alarm: false,
        title: word.phrase(),
        advice: None,
        time_left: None,
    })
}

/// One of the two lines of a fault, the same in every language.
fn fault_line(fault: Fault, advice: bool) -> Phrase {
    Phrase {
        key: "",
        text: Text::same(if advice {
            fault.advice()
        } else {
            fault.title()
        }),
    }
}

/// Text for a character display: capitals, without accent nor degree sign.
///
/// These displays only have the letters of English. A letter without equivalent is kept.
pub fn plain(text: &str) -> String {
    text.to_uppercase()
        .chars()
        .filter(|c| *c != '°')
        .map(|c| match c {
            'À' | 'Â' => 'A',
            'É' | 'È' | 'Ê' => 'E',
            'Î' => 'I',
            'Ô' => 'O',
            'Ù' | 'Û' => 'U',
            'Ç' => 'C',
            '’' => '\'',
            other => other,
        })
        .collect()
}

/// Cuts a text between words, into lines of at most `width` characters.
///
/// A word longer than a line stays whole: the words of this module never are.
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(line) if line.chars().count() + 1 + word.chars().count() <= width => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(word.into()),
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::{Client, Command};
    use crate::simulation::SimFurnace;

    /// Width of the smallest display of the range.
    const WIDTH: usize = 20;

    /// A word that does not fit would be cut on one product only, and be noticed there too late.
    #[test]
    fn words_fit_the_smallest_display() {
        for word in Word::ALL {
            let Phrase { key, text } = word.phrase();
            for shown in [&text.en, &text.fr] {
                let shown = plain(shown);
                assert!(shown.chars().count() <= WIDTH, "{key}: {shown}");
                // A letter that this display does not have would be a hole in the word.
                assert!(shown.is_ascii(), "{key}: {shown}");
            }
            assert!(!text.zh.is_empty(), "{key}");
        }
    }

    /// Two texts with one name would have one translation.
    #[test]
    fn names_are_unique() {
        let mut keys: Vec<_> = Word::ALL.iter().map(|word| word.phrase().key).collect();
        keys.extend(LONG_KEYS);
        let count = keys.len();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), count);
    }

    /// The sentence of a start and the advice of a lost link are wrapped on the small display.
    #[test]
    fn sentences_fit_in_lines() {
        for minutes in [2, 30] {
            let text = accept_start(minutes).text;
            for shown in [&text.en, &text.fr] {
                let lines = wrap(&plain(shown), WIDTH);
                assert!(lines.iter().all(|line| line.len() <= WIDTH), "{lines:?}");
                // The time left is written at the end of the fourth line, with a space.
                assert!(lines.len() == 4 && lines[3].len() <= WIDTH - 6, "{lines:?}");
            }
        }
        for text in [see_link().text, update_one().text] {
            assert!(wrap(&plain(&text.en), WIDTH).len() <= 2);
            assert!(wrap(&plain(&text.fr), WIDTH).len() <= 2);
        }
    }

    /// State after some seconds of dialogue.
    fn talk(client: &mut Client, sim: &SimFurnace, now: &mut u64, seconds: u64) -> View {
        for _ in 0..seconds {
            // Several messages can be due together.
            while let Some(frame) = client.next(*now, None) {
                client.answered(*now, sim.answer(&frame).as_deref());
            }
            sim.advance(1.0);
            *now += 1000;
        }
        View::new(&client.snapshot())
    }

    /// The story of a start, as every analyzer tells it.
    #[test]
    fn the_view_follows_the_furnace() {
        let sim = SimFurnace::new(1, 0.0);
        let (mut client, mut now) = (Client::new(1), 0);
        let view = View::new(&client.snapshot());
        assert_eq!(view.state, Word::Connecting.phrase());
        assert!(view.values.is_empty() && view.notice.is_none());

        // Nobody has allowed a remote start yet.
        sim.set_permission(false, 7);
        let view = talk(&mut client, &sim, &mut now, 3);
        assert_eq!(view.state, Word::Ready.phrase());
        assert_eq!(view.notice.unwrap().title, Word::RemoteStartNo.phrase());
        assert_eq!(view.menu.start.blocked, Some(Word::RemoteStartNo.phrase()));
        assert_eq!(view.menu.stop.blocked, None);

        sim.set_permission(true, 7);
        talk(&mut client, &sim, &mut now, 2);
        client
            .submit(Command::Start { target_c: 400 }, now)
            .unwrap();
        let view = talk(&mut client, &sim, &mut now, 3);
        assert_eq!(view.state, Word::StartAsked.phrase());
        let notice = view.notice.unwrap();
        assert_eq!(notice.title, accept_start(7));
        assert!(!notice.alarm && notice.time_left.is_some());

        sim.accept();
        let view = talk(&mut client, &sim, &mut now, 5);
        assert_eq!(view.state, Word::Heating.phrase());
        let labels: Vec<_> = view.values.iter().map(|value| value.label.key).collect();
        assert_eq!(labels[..4], ["probe", "power", "set_point", "going_to"]);
        assert_eq!(
            (view.values[2].value.as_str(), view.values[2].unit),
            ("400", "°C")
        );

        // The words of the panel of the furnace, in every language.
        sim.set_fault(11);
        let view = talk(&mut client, &sim, &mut now, 2);
        assert_eq!(view.state, Word::Fault.phrase());
        let notice = view.notice.unwrap();
        assert_eq!(
            (&*notice.title.text.fr, notice.alarm),
            ("RELAY WELDED", true)
        );

        // No old value after a lost link.
        sim.set_unplugged(true);
        let view = talk(&mut client, &sim, &mut now, 8);
        assert_eq!(view.state, Word::NoAnswer.phrase());
        assert!(view.values.is_empty());
        assert_eq!(view.menu.stop.blocked, Some(Word::NoLink.phrase()));
    }
}
