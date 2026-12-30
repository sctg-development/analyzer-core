//! Registers and frames of the furnace controller, version 1 of its table.
//!
//! Everything here is copied from the manual of the furnace (section "Modbus and remote start"),
//! and compared with answers recorded on its real program (`tests/data/real_furnace.txt`). Nothing
//! may be added that the furnace does not say.
//!
//! The numbers of the registers start from 0, as on the wire.

use analyzer_modbus::rtu::{crc_ok, with_crc};

/// Version of the table of registers that this crate understands. The furnace changes it when a
/// register changes its meaning, not when one is added.
pub const VERSION: u16 = 1;
/// Number of measurement registers, read with function 4.
pub const STATUS_COUNT: u16 = 20;
/// Number of setting registers read here: the clock, after them, is only written.
pub const SETTINGS_COUNT: u16 = 3;
/// First of the six registers of the clock.
pub const CLOCK_START: u16 = 4;
/// Register of the command.
pub const COMMAND: u16 = 3;
/// Command: stop. Always obeyed.
pub const COMMAND_STOP: u16 = 1;
/// Command: ask a person for the start.
pub const COMMAND_ASK: u16 = 2;
/// Highest set-point that the furnace accepts (°C).
pub const MAX_TARGET: u16 = 750;
/// Silence after which the furnace stops a heating started from the bus (s). Provisional value of
/// its manual; only used here to write messages and by the simulation.
pub const SILENCE_S: u16 = 60;
/// Value of a register whose measurement is unknown.
const UNKNOWN: u16 = 0x8000;

/// Function "read the settings".
const READ_SETTINGS: u8 = 3;
/// Function "read the measurements".
const READ_STATUS: u8 = 4;
/// Function "write several registers". The only one used to write, even for one register: the
/// furnace applies the same rules to both, and one path is easier to check.
const WRITE: u8 = 16;

/// Program that the furnace runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum Program {
    /// No heating.
    Rest,
    /// Normal use: reaches the set-point and holds it.
    Heating,
    /// Drying of a new furnace. Cannot be asked from here: it needs nitrogen.
    Drying,
    /// Calibration of its probes. Cannot be asked from here: it needs a second probe.
    Calibration,
    /// Number that this version does not know. Taken as "something runs".
    Unknown,
}

/// What became of the last start asked on the bus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum Request {
    /// Nothing asked since the furnace was switched on.
    None,
    /// The panel of the furnace shows the request.
    Waiting,
    /// A person accepted. Stays so after the end of the heating.
    Accepted,
    /// A person refused.
    Refused,
    /// Nobody answered in time.
    TooLate,
    /// Taken back by a stop, or impossible meanwhile (fault, other program).
    Cancelled,
    /// Number that this version does not know.
    Unknown,
}

/// Fault of the furnace, by the number of its register (from 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(transparent))]
pub struct Fault(pub u16);

/// The two lines of the panel of the furnace for each fault, in the order of its numbers.
const FAULTS: [(&str, &str); 21] = [
    ("PROBE 1 OPEN", "CHECK ITS CABLE"),
    ("PROBE 2 OPEN", "CABLE OR SWITCH 3"),
    ("TOO HOT", "LET IT COOL DOWN"),
    ("SAFETY CUT-OFF", "PROBE OR TOO HOT"),
    ("PROBE 1 TYPE", "MENU OR SWITCH 1"),
    ("PROBE 2 TYPE", "MENU OR SWITCH 2"),
    ("SAFETY REFERENCE", "BOARD TO REPAIR"),
    ("TERMINALS 0-70 C", "BOX TOO HOT OR COLD"),
    ("PROBES DISAGREE", "CHECK THEIR PLACE"),
    ("NO TEMPERATURE RISE", "PROBE IN ITS HOLE?"),
    ("RELAY WELDED", "UNPLUG THE MAINS"),
    ("NO MAINS VOLTAGE", "PLUG AND FUSE F201"),
    ("POWER SIDE SILENT", "BOARD TO REPAIR"),
    ("OVER CURRENT", "CHECK THE COIL"),
    ("HEAT SINK TOO HOT", "CHECK THE AIR FLOW"),
    ("COIL OPEN", "UNPLUG, MEASURE IT"),
    ("COIL SHORTED", "UNPLUG, MEASURE IT"),
    ("UNKNOWN COIL", "SEE RESISTANCE"),
    ("NOT STABLE", "GAS FLOW? PROBES?"),
    ("SETTINGS LOST", "CHECK THEM ALL"),
    ("BOX TOO HOT", "FAN? SLOTS? ROOM?"),
];

impl Fault {
    /// Title of the fault, at most 20 characters.
    ///
    /// Not translated on purpose: these are the words of the panel of the furnace, where the
    /// operator must go to clear the fault. `UNKNOWN FAULT` for a number of a newer furnace.
    pub fn title(self) -> &'static str {
        self.lines().map_or("UNKNOWN FAULT", |lines| lines.0)
    }

    /// What to look at, in the words of the furnace.
    pub fn advice(self) -> &'static str {
        self.lines().map_or("SEE ITS PANEL", |lines| lines.1)
    }

    /// Both lines, `None` for a number that is not in the list.
    fn lines(self) -> Option<&'static (&'static str, &'static str)> {
        // 0 means "no fault" and never makes a `Fault`; it is still not an index.
        FAULTS.get(usize::from(self.0).checked_sub(1)?)
    }
}

/// Reason why asking for a start is useless now. The furnace would answer a plain "busy" to all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum StartBlocker {
    /// REMOTE START is NO in the menu of the furnace. Only its keys change it.
    NotAllowed,
    /// A fault waits to be cleared with the keys of the furnace.
    Fault,
    /// A program already runs.
    Running,
    /// A request is already on the panel of the furnace.
    Waiting,
}

/// Measurements of the furnace at one instant. `None`: the furnace does not know the value.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Status {
    /// What it does.
    pub program: Program,
    /// What stopped it.
    pub fault: Option<Fault>,
    /// Temperature of the body (°C).
    pub body_c: Option<f64>,
    /// Temperature of the gas tube (°C).
    pub tube_c: Option<f64>,
    /// Set-point of the moment (°C): it climbs slowly to the chosen one.
    pub setpoint_c: Option<f64>,
    /// Power in the coil (W). Unknown without the mains, like the next three.
    pub power_w: Option<f64>,
    /// Resistance of the coil (ohm).
    pub coil_ohm: Option<f64>,
    /// Mains voltage (V).
    pub mains_v: Option<f64>,
    /// Heat sink of the power stage (°C).
    pub heat_sink_c: Option<f64>,
    /// Inside of the box of the controller (°C).
    pub box_c: Option<f64>,
    /// Fan of the box (turns per minute).
    pub fan_rpm: u16,
    /// Last start asked on the bus.
    pub request: Request,
    /// Time left to accept it (s), 0 when nothing waits.
    pub seconds_left: u16,
    /// Time given to accept a start (min): the number to show to the operator.
    pub accept_minutes: u16,
    /// Starts may be asked. A permission given with the keys of the furnace only.
    pub remote_allowed: bool,
    /// Time with a program running, since the beginning (s).
    pub run_s: u32,
    /// Energy used since the beginning (Wh).
    pub energy_wh: f64,
}

/// Signed tenths. `None` for the "unknown" value of the furnace.
fn signed(raw: u16) -> Option<f64> {
    (raw != UNKNOWN).then(|| f64::from(raw as i16) / 10.0)
}

/// Two registers, high half first.
fn wide(high: u16, low: u16) -> u32 {
    u32::from(high) << 16 | u32::from(low)
}

impl Status {
    /// Decodes the measurement registers, read from number 0.
    ///
    /// `None` when there are not [`STATUS_COUNT`] of them. The version is not judged here:
    /// see [`crate::client::Link::Unsupported`].
    pub fn decode(registers: &[u16]) -> Option<Self> {
        let r: &[u16; STATUS_COUNT as usize] = registers.try_into().ok()?;
        Some(Self {
            program: match r[1] {
                0 => Program::Rest,
                1 => Program::Heating,
                2 => Program::Drying,
                3 => Program::Calibration,
                _ => Program::Unknown,
            },
            fault: (r[2] != 0).then_some(Fault(r[2])),
            body_c: signed(r[3]),
            tube_c: signed(r[4]),
            setpoint_c: signed(r[5]),
            power_w: signed(r[6]),
            coil_ohm: signed(r[7]),
            mains_v: signed(r[8]),
            heat_sink_c: signed(r[9]),
            box_c: signed(r[10]),
            fan_rpm: r[11],
            request: match r[12] {
                0 => Request::None,
                1 => Request::Waiting,
                2 => Request::Accepted,
                3 => Request::Refused,
                4 => Request::TooLate,
                5 => Request::Cancelled,
                _ => Request::Unknown,
            },
            seconds_left: r[13],
            accept_minutes: r[14],
            remote_allowed: r[15] == 1,
            run_s: wide(r[16], r[17]),
            energy_wh: f64::from(wide(r[18], r[19])) / 10.0,
        })
    }

    /// Why a start cannot be asked now, `None` when it can.
    ///
    /// The furnace remains the judge: it may still refuse, for a probe without measurement for
    /// example.
    pub fn start_blocker(&self) -> Option<StartBlocker> {
        // The order is the one of the work of the operator: a fault first, at the furnace.
        if self.fault.is_some() {
            Some(StartBlocker::Fault)
        } else if self.program != Program::Rest {
            Some(StartBlocker::Running)
        } else if self.request == Request::Waiting {
            Some(StartBlocker::Waiting)
        } else if !self.remote_allowed {
            Some(StartBlocker::NotAllowed)
        } else {
            None
        }
    }
}

/// Settings of the furnace used by a heating.
///
/// Only the set-point is chosen from an analyzer. The speed and the power protect the ceramic of
/// this very furnace: they are shown, and changed at its own panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Settings {
    /// Set-point (°C).
    pub target_c: u16,
    /// Speed of rise, in tenths of a degree per minute.
    pub rate_tenths: u16,
    /// Highest power (W).
    pub power_limit_w: u16,
}

impl Settings {
    /// Decodes the first setting registers, `None` when there are not [`SETTINGS_COUNT`] of them.
    pub fn decode(registers: &[u16]) -> Option<Self> {
        let &[target_c, rate_tenths, power_limit_w] = registers else {
            return None;
        };
        Some(Self {
            target_c,
            rate_tenths,
            power_limit_w,
        })
    }
}

/// Date for the clock of the furnace, which has no battery. Local time: it dates the log that the
/// operator reads on the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Date {
    /// Full year, from 2000.
    pub year: u16,
    /// 1 to 12.
    pub month: u16,
    /// 1 to 31.
    pub day: u16,
    /// 0 to 23.
    pub hour: u16,
    /// 0 to 59.
    pub minute: u16,
    /// 0 to 59.
    pub second: u16,
}

/// Refusal of the furnace, with the numbers of the standard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// Function unknown to the furnace.
    Function,
    /// Register unknown to the furnace.
    Address,
    /// Value out of its limits.
    Value,
    /// Not now: it heats, a fault waits, a request waits, or requests are not allowed.
    Busy,
    /// Another number.
    Other(u8),
}

/// What an answer says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// Values of the registers asked.
    Values(Vec<u16>),
    /// The write was accepted.
    Written,
    /// Understood and refused.
    Refused(Refusal),
}

/// One question for the furnace: the frame, and what is needed to judge its answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    /// Bytes to send, checksum included.
    frame: Vec<u8>,
}

impl Query {
    /// Reads all the measurements.
    pub fn status(address: u8) -> Self {
        Self::read(address, READ_STATUS, STATUS_COUNT)
    }

    /// Reads the settings.
    pub fn settings(address: u8) -> Self {
        Self::read(address, READ_SETTINGS, SETTINGS_COUNT)
    }

    /// Reads the first `count` registers.
    fn read(address: u8, function: u8, count: u16) -> Self {
        let [high, low] = count.to_be_bytes();
        Self {
            frame: with_crc(vec![address, function, 0, 0, high, low]),
        }
    }

    /// Writes registers in one message: the furnace accepts all of it, or nothing.
    fn write(address: u8, start: u16, values: &[u16]) -> Self {
        let count = values.len() as u16;
        let mut frame = vec![address, WRITE];
        frame.extend(start.to_be_bytes());
        frame.extend(count.to_be_bytes());
        // The count is given twice, in registers and in bytes. At most six registers here.
        frame.push(2 * count as u8);
        frame.extend(values.iter().flat_map(|value| value.to_be_bytes()));
        Self {
            frame: with_crc(frame),
        }
    }

    /// Changes the set-point alone.
    pub fn target(address: u8, target_c: u16) -> Self {
        Self::write(address, 0, &[target_c])
    }

    /// Sets the furnace and asks for the start in the same message, so that the panel of the
    /// furnace cannot show a request with other settings.
    pub fn ask_start(address: u8, settings: Settings) -> Self {
        let values = [
            settings.target_c,
            settings.rate_tenths,
            settings.power_limit_w,
            COMMAND_ASK,
        ];
        Self::write(address, 0, &values)
    }

    /// Stops the heating, or takes back the request that waits.
    pub fn stop(address: u8) -> Self {
        Self::write(address, COMMAND, &[COMMAND_STOP])
    }

    /// Sets the clock. The six numbers go together, otherwise the furnace refuses them.
    pub fn clock(address: u8, date: Date) -> Self {
        let values = [
            date.year,
            date.month,
            date.day,
            date.hour,
            date.minute,
            date.second,
        ];
        Self::write(address, CLOCK_START, &values)
    }

    /// Bytes to send.
    pub fn frame(&self) -> &[u8] {
        &self.frame
    }

    /// Judges a complete answer. `None` when it is damaged, comes from another machine, or answers
    /// another question: it must then be treated as a silence.
    pub fn answer(&self, frame: &[u8]) -> Option<Answer> {
        if !crc_ok(frame) || frame[0] != self.frame[0] {
            return None;
        }
        let function = self.frame[1];
        // Without address nor checksum. `crc_ok` guarantees at least one byte of function.
        let (&said, data) = frame[1..frame.len() - 2].split_first()?;
        if said == function | 0x80 {
            let &[code] = data else { return None };
            return Some(Answer::Refused(match code {
                1 => Refusal::Function,
                2 => Refusal::Address,
                3 => Refusal::Value,
                6 => Refusal::Busy,
                other => Refusal::Other(other),
            }));
        }
        if said != function {
            return None;
        }
        if function == WRITE {
            // A write is answered by its place and its count, unchanged.
            return (data == &self.frame[2..6]).then_some(Answer::Written);
        }
        let (&bytes, values) = data.split_first()?;
        let count = u16::from_be_bytes([self.frame[4], self.frame[5]]);
        // Both the announced size and the real one: a wrong one would shift every value.
        if u16::from(bytes) != 2 * count || values.len() != usize::from(bytes) {
            return None;
        }
        let pairs = values.as_chunks::<2>().0.iter();
        Some(Answer::Values(
            pairs.map(|pair| u16::from_be_bytes(*pair)).collect(),
        ))
    }
}

/// Total length of the answer that starts at `buf[0]`, as soon as it can be known.
///
/// A Linux program cannot measure the short silence that ends a frame, hence this count, as in the
/// slave of `analyzer-modbus`.
///
/// # Errors
///
/// `Err(())` for a function that this crate never uses: the bytes are noise.
#[allow(clippy::result_unit_err)] // Nothing more to say: the caller drops the bytes.
pub fn answer_len(buf: &[u8]) -> Result<Option<usize>, ()> {
    let Some(&function) = buf.get(1) else {
        return Ok(None);
    };
    match function {
        // Refusal: address, function, reason and checksum.
        f if f & 0x80 != 0 => Ok(Some(5)),
        READ_SETTINGS | READ_STATUS => Ok(buf.get(2).map(|&bytes| 5 + usize::from(bytes))),
        WRITE => Ok(Some(8)),
        _ => Err(()),
    }
}
