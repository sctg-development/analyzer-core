//! State machine of the master: what to send next, and what to believe.
//!
//! No thread, no port and no clock here: the caller gives the time in milliseconds, sends what
//! [`Client::next`] returns and gives back what it heard to [`Client::answered`]. Hours of
//! furnace and every loss of message are thus tested in a few microseconds.
//!
//! ```text
//! submit() ─► pending command ─┐
//!                              ├─► next() ─► bytes ─► furnace ─► answered() ─► snapshot()
//! timers (status, settings) ───┘
//! ```

use log::{info, warn};

use crate::protocol::{
    Answer, Date, MAX_TARGET, Program, Query, Refusal, Request, Settings, StartBlocker, Status,
    VERSION,
};

/// Period of the measurements (ms). Also what tells the furnace that somebody still watches it:
/// it stops a heating started from the bus after 60 s of silence.
const POLL_MS: u64 = 1_000;
/// Pause after a message without answer (ms). The furnace may be deaf for 1.2 s after its log was
/// erased; the retries last longer than that.
const RETRY_MS: u64 = 500;
/// Period of the settings (ms), which change rarely, at the panel of the furnace.
const SETTINGS_MS: u64 = 10_000;
/// Time without any measurement after which the link is lost (ms). A few lost messages are normal
/// beside a motor; a value older than this must no longer be shown.
const LOST_MS: u64 = 5_000;
/// Life of a command that gets no answer (ms). After it, the operator has seen the failure and has
/// perhaps left: a set-point or a start must not leave later by surprise.
const COMMAND_LIFE_MS: u64 = 5_000;
/// Life of a stop (ms). Longer, since stopping is never the dangerous choice, but not endless:
/// after 60 s of silence the furnace has stopped by itself, and somebody may start it again with
/// its keys.
const STOP_LIFE_MS: u64 = 60_000;
/// Number of times that the clock is sent after a connection. The log of the furnace can live
/// without a right date.
const CLOCK_TRIES: u8 = 3;

/// State of the link with the furnace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum Link {
    /// Just started, nothing heard yet.
    Connecting,
    /// Recent measurements.
    Connected,
    /// No answer for some seconds: cable, address, speed, or furnace switched off.
    Lost,
    /// The furnace has another version of the table of registers: its values would be read wrong,
    /// so nothing is shown and nothing is sent.
    Unsupported,
}

/// Order of an operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case", tag = "kind"))]
pub enum Command {
    /// Set the furnace, and ask the person in front of it for the start.
    Start {
        /// Set-point (°C).
        target_c: u16,
    },
    /// Change the set-point. While it heats, only downwards.
    SetTarget {
        /// Set-point (°C).
        target_c: u16,
    },
    /// Stop the heating, or take back the request that waits.
    Stop,
}

/// What became of a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum CommandResult {
    /// Not answered yet.
    Pending,
    /// Accepted by the furnace. For a start: the request is on its panel, **nothing heats yet**.
    Done,
    /// Refused: not now.
    RefusedBusy,
    /// Refused: value out of its limits.
    RefusedValue,
    /// Refused for another reason: the furnace and this program do not understand each other.
    RefusedOther,
    /// No answer. The furnace may have obeyed all the same: only its state tells.
    NoAnswer,
}

/// Last command and its result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct CommandReport {
    /// Number of the command, returned by [`Client::submit`].
    pub id: u32,
    /// What was asked.
    pub command: Command,
    /// What became of it.
    pub result: CommandResult,
}

/// Command refused here, before anything is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum SubmitError {
    /// No link with the furnace, or a furnace of another version.
    NotConnected,
    /// The command before is not finished.
    CommandPending,
    /// Set-point above [`MAX_TARGET`].
    OutOfRange,
    /// While it heats, the set-point only goes down.
    OnlyLower,
    /// A start is not possible now.
    Blocked(StartBlocker),
}

impl std::fmt::Display for SubmitError {
    /// English text for a log or an API; the screens translate the variants themselves.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NotConnected => "no link with the furnace",
            Self::CommandPending => "the previous command is not finished",
            Self::OutOfRange => "set-point out of range",
            Self::OnlyLower => "the furnace heats: its set-point can only go down",
            Self::Blocked(StartBlocker::NotAllowed) => {
                "remote start is not allowed in the menu of the furnace"
            }
            Self::Blocked(StartBlocker::Fault) => {
                "a fault must be cleared at the panel of the furnace"
            }
            Self::Blocked(StartBlocker::Running) => "the furnace already runs",
            Self::Blocked(StartBlocker::Waiting) => {
                "a start already waits at the panel of the furnace"
            }
        })
    }
}

impl std::error::Error for SubmitError {}

/// Everything that a screen shows, at one instant.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Snapshot {
    /// Judge of everything else: without [`Link::Connected`] there is no value.
    pub link: Link,
    /// Measurements, `None` without a link.
    pub status: Option<Status>,
    /// Settings, `None` without a link and just after a connection.
    pub settings: Option<Settings>,
    /// Why a start cannot be asked, `None` if it can or without a link.
    pub start_blocker: Option<StartBlocker>,
    /// Last command of this program, kept until the next one.
    pub last_command: Option<CommandReport>,
}

/// Reason of the message that waits for its answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Purpose {
    Status,
    Settings,
    Clock,
    /// Settings read again just before a start, for the command of this number.
    Prepare(u32),
    /// The command of this number.
    Command(u32),
}

/// Command not finished yet.
#[derive(Debug, Clone, Copy)]
struct Pending {
    id: u32,
    command: Command,
    /// Instant of the order.
    since: u64,
    /// Settings read for a start: only the second message asks for it.
    fresh: Option<Settings>,
}

impl Pending {
    /// See the two constants.
    fn life(&self) -> u64 {
        match self.command {
            Command::Stop => STOP_LIFE_MS,
            _ => COMMAND_LIFE_MS,
        }
    }
}

/// Master of one furnace.
#[derive(Debug)]
pub struct Client {
    address: u8,
    link: Link,
    /// The last machine heard at this address was a furnace that this table describes. Without it,
    /// not even a stop is sent: its register could mean anything in another machine.
    known: bool,
    status: Option<Status>,
    settings: Option<Settings>,
    /// Instant of the last measurements, or of the first message before any.
    alive: Option<u64>,
    status_due: u64,
    settings_due: u64,
    /// No message before this instant: pause after a silence.
    pause_until: u64,
    clock_tries: u8,
    pending: Option<Pending>,
    in_flight: Option<(Query, Purpose)>,
    last_command: Option<CommandReport>,
    ids: u32,
}

impl Client {
    /// Client of the furnace at this address of the bus (1 to 247, 1 at first).
    pub fn new(address: u8) -> Self {
        Self {
            address,
            link: Link::Connecting,
            known: false,
            status: None,
            settings: None,
            alive: None,
            status_due: 0,
            settings_due: 0,
            pause_until: 0,
            clock_tries: 0,
            pending: None,
            in_flight: None,
            last_command: None,
            ids: 0,
        }
    }

    /// State to show.
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            link: self.link,
            status: self.status.clone(),
            settings: self.settings,
            start_blocker: self.status.as_ref().and_then(Status::start_blocker),
            last_command: self.last_command,
        }
    }

    /// Accepts an order of the operator, and returns its number. Its result comes later, in
    /// [`Snapshot::last_command`].
    ///
    /// # Errors
    ///
    /// The order is useless or dangerous now. A stop is only refused as long as no furnace was ever
    /// heard: it replaces any other command, and is tried even on a lost link.
    pub fn submit(&mut self, command: Command, now: u64) -> Result<u32, SubmitError> {
        // The stop has its own path, with as few conditions as possible.
        if command == Command::Stop {
            if !self.known {
                return Err(SubmitError::NotConnected);
            }
        } else {
            self.check(command)?;
        }
        // Never the same for two commands of one session, so that an old answer cannot end a new
        // one.
        self.ids = self.ids.wrapping_add(1);
        let id = self.ids;
        self.pending = Some(Pending {
            id,
            command,
            since: now,
            fresh: None,
        });
        self.last_command = Some(CommandReport {
            id,
            command,
            result: CommandResult::Pending,
        });
        info!("furnace: command {command:?}");
        Ok(id)
    }

    /// Checks everything but a stop. The furnace checks again: this only gives a better reason
    /// than its plain "busy".
    fn check(&self, command: Command) -> Result<(), SubmitError> {
        let status = self.status.as_ref().ok_or(SubmitError::NotConnected)?;
        if self.pending.is_some() {
            return Err(SubmitError::CommandPending);
        }
        let (Command::Start { target_c } | Command::SetTarget { target_c }) = command else {
            return Ok(());
        };
        if target_c > MAX_TARGET {
            return Err(SubmitError::OutOfRange);
        }
        if let Command::Start { .. } = command {
            return status
                .start_blocker()
                .map_or(Ok(()), |blocker| Err(SubmitError::Blocked(blocker)));
        }
        // What the person reads on the panel of the furnace is what will happen.
        if status.request == Request::Waiting {
            return Err(SubmitError::Blocked(StartBlocker::Waiting));
        }
        let above = self.settings.is_some_and(|s| target_c > s.target_c);
        if status.program != Program::Rest && above {
            return Err(SubmitError::OnlyLower);
        }
        Ok(())
    }

    /// Bytes to send now, `None` when there is nothing to do yet.
    ///
    /// Each message returned must be followed by [`Client::answered`]. `now` never goes back;
    /// `date` is the local time, `None` if this computer does not know it.
    pub fn next(&mut self, now: u64, date: Option<Date>) -> Option<Vec<u8>> {
        // Counts from the first message, so that a furnace switched off at the start is seen.
        let alive = *self.alive.get_or_insert(now);
        if self.link != Link::Lost && now.saturating_sub(alive) > LOST_MS {
            self.lose();
        }
        if self
            .pending
            .is_some_and(|p| now.saturating_sub(p.since) > p.life())
        {
            self.finish(CommandResult::NoAnswer);
        }
        if now < self.pause_until {
            return None;
        }
        let (query, purpose) = self.choose(now, date)?;
        let frame = query.frame().to_vec();
        self.in_flight = Some((query, purpose));
        Some(frame)
    }

    /// Next message, the most urgent first.
    fn choose(&mut self, now: u64, date: Option<Date>) -> Option<(Query, Purpose)> {
        let address = self.address;
        if let Some(p) = self.pending {
            return Some(match (p.command, p.fresh) {
                (Command::Stop, _) => (Query::stop(address), Purpose::Command(p.id)),
                (Command::SetTarget { target_c }, _) => {
                    (Query::target(address, target_c), Purpose::Command(p.id))
                }
                // The start goes with the speed and the power of the furnace in the same message.
                // They are read again just before: somebody may have changed them at its panel.
                (Command::Start { .. }, None) => (Query::settings(address), Purpose::Prepare(p.id)),
                (Command::Start { target_c }, Some(settings)) => (
                    Query::ask_start(
                        address,
                        Settings {
                            target_c,
                            ..settings
                        },
                    ),
                    Purpose::Command(p.id),
                ),
            });
        }
        // Before the rest: the first line of the log after a connection gets a right date.
        if self.link == Link::Connected && self.clock_tries > 0 {
            self.clock_tries -= 1;
            if let Some(date) = date {
                return Some((Query::clock(address, date), Purpose::Clock));
            }
        }
        if now >= self.status_due {
            return Some((Query::status(address), Purpose::Status));
        }
        if self.link == Link::Connected && now >= self.settings_due {
            return Some((Query::settings(address), Purpose::Settings));
        }
        None
    }

    /// Gives the answer to the last message, `None` when nothing complete came in time.
    pub fn answered(&mut self, now: u64, frame: Option<&[u8]>) {
        let Some((query, purpose)) = self.in_flight.take() else {
            return;
        };
        let Some(answer) = frame.and_then(|frame| query.answer(frame)) else {
            self.pause_until = now + RETRY_MS;
            // A start is never sent twice: the first one may have arrived, and its person may
            // already have refused it.
            if let Purpose::Command(id) = purpose
                && self
                    .pending
                    .is_some_and(|p| p.id == id && matches!(p.command, Command::Start { .. }))
            {
                self.finish(CommandResult::NoAnswer);
            }
            return;
        };
        match (purpose, answer) {
            (Purpose::Status, Answer::Values(values)) => self.measured(now, &values),
            // Not a furnace, or not one that this table describes. The link is soon lost.
            (Purpose::Status, _) => self.status_due = now + POLL_MS,
            (Purpose::Settings, answer) => {
                self.settings_due = now + SETTINGS_MS;
                if let Answer::Values(values) = answer {
                    self.settings = Settings::decode(&values);
                }
            }
            (Purpose::Clock, answer) => {
                self.clock_tries = 0;
                if let Answer::Refused(reason) = answer {
                    warn!("furnace: date refused ({reason:?})");
                }
            }
            (Purpose::Prepare(id), answer) => {
                let settings = match answer {
                    Answer::Values(values) => Settings::decode(&values),
                    _ => None,
                };
                self.settings = settings;
                // A stop may have replaced the start while the message was on the wire.
                match self.pending.as_mut().filter(|p| p.id == id) {
                    Some(p) if settings.is_some() => p.fresh = settings,
                    Some(_) => self.finish(CommandResult::RefusedOther),
                    None => {}
                }
            }
            (Purpose::Command(id), answer) => {
                // Whatever the answer, the screen must soon show the real state.
                (self.status_due, self.settings_due) = (now, now);
                if self.pending.is_some_and(|p| p.id == id) {
                    self.finish(match answer {
                        Answer::Refused(Refusal::Busy) => CommandResult::RefusedBusy,
                        Answer::Refused(Refusal::Value) => CommandResult::RefusedValue,
                        Answer::Refused(_) => CommandResult::RefusedOther,
                        Answer::Written | Answer::Values(_) => CommandResult::Done,
                    });
                }
            }
        }
    }

    /// Takes new measurements.
    fn measured(&mut self, now: u64, values: &[u16]) {
        self.alive = Some(now);
        self.status_due = now + POLL_MS;
        if values.first() != Some(&VERSION) {
            if self.link != Link::Unsupported {
                warn!("furnace: unknown table of registers {:?}", values.first());
            }
            self.finish(CommandResult::NoAnswer);
            self.lose();
            (self.link, self.known) = (Link::Unsupported, false);
            return;
        }
        // The size was checked with the answer: this never gives `None`.
        self.status = Status::decode(values);
        if self.link != Link::Connected {
            info!("furnace: connected");
            (self.link, self.known) = (Link::Connected, true);
            // Perhaps switched off meanwhile: its clock and its settings are to be seen again.
            self.clock_tries = CLOCK_TRIES;
            self.settings_due = now;
        }
    }

    /// The link is gone: nothing old may be shown, and only a stop is still worth sending.
    fn lose(&mut self) {
        if self.link == Link::Connected {
            warn!("furnace: link lost");
        }
        self.link = Link::Lost;
        (self.status, self.settings) = (None, None);
        if self.pending.is_some_and(|p| p.command != Command::Stop) {
            self.finish(CommandResult::NoAnswer);
        }
    }

    /// Ends the command that waits, and keeps its result for the screens.
    fn finish(&mut self, result: CommandResult) {
        if let Some(p) = self.pending.take() {
            info!("furnace: {:?}: {result:?}", p.command);
            self.last_command = Some(CommandReport {
                id: p.id,
                command: p.command,
                result,
            });
        }
    }
}
