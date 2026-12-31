//! Furnace in memory, for the simulated modes of the products and for the tests.
//!
//! It follows the rules of the real slave that matter to a master: registers, refusals, person who
//! accepts, end of the delay, silence of the bus. **It is not a model of the furnace**: its
//! temperature only follows the set-point, and its measured power is invented. The rules are
//! compared with the real program by `tests/real_furnace.rs`.

use std::io;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use analyzer_modbus::rtu::{SerialLink, crc_ok, with_crc};

use crate::protocol::{COMMAND_ASK, COMMAND_STOP, MAX_TARGET, SILENCE_S, VERSION};

/// Number of registers written with function 16.
const SETTINGS: usize = 10;
/// Temperature of the room (°C).
// Also the lowest temperature: a cold furnace stays there.
const ROOM: f64 = 25.0;
/// Speed of the free cooling (°C per second), invented.
const COOLING: f64 = 0.05;

/// State of the simulated furnace.
#[derive(Debug)]
struct State {
    address: u8,
    /// Set-point, speed, power, and clock.
    // In the order of the registers, the place of the command staying at 0.
    settings: [u16; SETTINGS],
    // Permission given with the keys of the furnace.
    allowed: bool,
    accept_minutes: u16,
    /// Seconds after which an invisible person accepts, `None`: nobody comes.
    accepts_after: Option<f64>,
    // Number of the fault, 0 without: the simulated furnace never fails by itself.
    fault: u16,
    heating: bool,
    /// The heating was accepted from the bus: it depends on the bus.
    remote: bool,
    // Temperature of the body (°C). The tube has no probe here.
    body: f64,
    /// Set-point of the moment.
    ramp: f64,
    // Number of the register "last request", 1 while it waits.
    request: u16,
    // Seconds left to accept, then seconds since the last message.
    left: f64,
    silent: f64,
    // Seconds with a program running.
    run: f64,
    /// Cable cut: the furnace neither hears nor answers.
    unplugged: bool,
    /// See [`VERSION`]; another one plays a furnace of the future.
    version: u16,
    /// Real time multiplied by this passes in the furnace; 0 for the tests, which use `advance`.
    speed: f64,
    // Last time that the real time was counted.
    last: Instant,
}

/// Simulated furnace. The clones are the same furnace: one goes to the service as its serial port,
/// the others play the person in front of it.
#[derive(Debug, Clone)]
pub struct SimFurnace(Arc<Mutex<State>>);

impl SimFurnace {
    /// Cold furnace at this address, whose owner allows the requests, with the settings of a new
    /// one. Time passes `speed` times faster than the real one, 0 for [`SimFurnace::advance`] only.
    pub fn new(address: u8, speed: f64) -> Self {
        Self(Arc::new(Mutex::new(State {
            address,
            // First values of the real one: 25 degrees, 3 degrees per minute, 150 W.
            settings: [25, 30, 150, 0, 2000, 1, 1, 0, 0, 0],
            allowed: true,
            accept_minutes: 5,
            // Nobody by default: a test that forgets the person must see the request expire.
            accepts_after: None,
            // Everything at rest, as after a power cut.
            fault: 0,
            heating: false,
            remote: false,
            body: ROOM,
            ramp: ROOM,
            request: 0,
            left: 0.0,
            silent: 0.0,
            run: 0.0,
            unplugged: false,
            version: VERSION,
            speed,
            last: Instant::now(),
        })))
    }

    /// An invisible person accepts each request after this time, in seconds of the furnace. For the
    /// demonstrations, where nobody stands in front of a furnace.
    pub fn accept_after(self, seconds: f64) -> Self {
        self.state().accepts_after = Some(seconds);
        self
    }

    /// The person presses OK twice. Without a request, nothing happens.
    pub fn accept(&self) {
        self.state().accept();
    }

    /// The person presses BACK.
    pub fn refuse(&self) {
        self.state().end(3);
    }

    /// REMOTE START and TIME TO ACCEPT of the menu.
    pub fn set_permission(&self, allowed: bool, accept_minutes: u16) {
        let mut state = self.state();
        (state.allowed, state.accept_minutes) = (allowed, accept_minutes);
    }

    /// A fault appears, 0 clears it as the keys do.
    pub fn set_fault(&self, number: u16) {
        self.state().fault = number;
    }

    /// Cuts or repairs the cable.
    pub fn set_unplugged(&self, unplugged: bool) {
        self.state().unplugged = unplugged;
    }

    /// Plays another version of the table of registers.
    pub fn set_version(&self, version: u16) {
        self.state().version = version;
    }

    /// The furnace heats.
    pub fn is_heating(&self) -> bool {
        self.state().heating
    }

    /// Last date received: year, month, day, hour, minute, second.
    pub fn date(&self) -> [u16; 6] {
        let state = self.state();
        std::array::from_fn(|place| state.settings[4 + place])
    }

    /// Lets time pass in the furnace (s).
    pub fn advance(&self, seconds: f64) {
        self.state().advance(seconds);
    }

    /// Answer to a frame, `None` when the real furnace would say nothing.
    pub fn answer(&self, frame: &[u8]) -> Option<Vec<u8>> {
        self.state().answer(frame)
    }

    /// The state, with the real time taken into account.
    fn state(&self) -> MutexGuard<'_, State> {
        // A test that failed in another thread must not hide its own message behind a poisoned
        // lock.
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        // Counted at each access instead of in a thread: the furnace needs no life of its own.
        let seconds = state.last.elapsed().as_secs_f64() * state.speed;
        state.last = Instant::now();
        state.advance(seconds);
        state
    }

    /// The end of the cable, to give to [`crate::Furnace::start`].
    pub fn link(&self) -> SimLink {
        SimLink {
            furnace: self.clone(),
            answer: Vec::new(),
        }
    }
}

impl State {
    /// Ends the request that waits, with its reason.
    fn end(&mut self, reason: u16) {
        if self.request == 1 {
            (self.request, self.left) = (reason, 0.0);
        }
    }

    /// See [`SimFurnace::accept`].
    fn accept(&mut self) {
        // The keys do nothing without a request, as on the real panel.
        if self.request == 1 && self.fault == 0 {
            self.end(2);
            (self.heating, self.remote) = (true, true);
            // The climb begins at the real temperature, not at the one of the room.
            (self.ramp, self.silent) = (self.body, 0.0);
        }
    }

    /// See [`SimFurnace::advance`].
    fn advance(&mut self, seconds: f64) {
        // Before the rest: the silence counts even while a request waits.
        self.silent += seconds;
        if self.request == 1 {
            self.left -= seconds;
            let waited = f64::from(self.accept_minutes) * 60.0 - self.left;
            // Same order as the real program: an impossible start is cancelled before it is
            // accepted.
            if self.fault != 0 || !self.allowed {
                self.end(5);
            } else if self.accepts_after.is_some_and(|after| waited >= after) {
                self.accept();
            } else if self.left <= 0.0 {
                self.end(4);
            }
        }
        // The guarantee on which every master relies.
        let abandoned = self.remote && self.silent > f64::from(SILENCE_S);
        if self.fault != 0 || abandoned {
            self.heating = false;
        }
        // The next heating, started by the keys, no longer depends on the bus.
        self.remote &= self.heating;
        if self.heating {
            let target = f64::from(self.settings[0]);
            // Tenths of a degree per minute, hence 600.
            let step = f64::from(self.settings[1]) / 600.0 * seconds;
            // Towards the set-point from both sides: it may have been lowered.
            self.ramp += (target - self.ramp).clamp(-step, step);
            // Free cooling, without any law of physics: only its direction matters on a screen.
            self.body = self.ramp;
            self.run += seconds;
        } else {
            self.body = (self.body - COOLING * seconds).max(ROOM);
        }
    }

    /// Measurement registers.
    fn measures(&self) -> [u16; 20] {
        let tenths = |value: f64| (value * 10.0).round() as i16 as u16;
        // Invented, but plausible on a screen: 66 W hold 750 degrees according to its manual.
        let watts = if self.heating {
            (self.body - ROOM) * 0.09
        } else {
            0.0
        };
        // Whole seconds, in two registers.
        let run = self.run as u32;
        [
            // Same order as the manual of the furnace.
            self.version,
            u16::from(self.heating),
            self.fault,
            tenths(self.body),
            // No probe in the gas tube, the usual case: the value is unknown.
            0x8000,
            if self.heating {
                tenths(self.ramp)
            } else {
                0x8000
            },
            tenths(watts),
            // Resistance of a cold 115 V coil, 230 V mains, then the two temperatures of the box.
            tenths(26.5),
            tenths(230.0),
            tenths(30.0),
            tenths(35.0),
            // Turns of a fan that works.
            2400,
            self.request,
            // Rounded up, so that 0 is only read when it is over.
            self.left.max(0.0).ceil() as u16,
            self.accept_minutes,
            u16::from(self.allowed),
            (run >> 16) as u16,
            run as u16,
            // No energy meter: nothing in the products uses it.
            0,
            0,
        ]
    }

    /// See [`SimFurnace::answer`].
    fn answer(&mut self, frame: &[u8]) -> Option<Vec<u8>> {
        // The standard wants a silence for a damaged message or another address.
        if self.unplugged || !crc_ok(frame) || frame[0] != self.address {
            return None;
        }
        // Even a refused message shows that somebody is there.
        self.silent = 0.0;
        let function = frame[1];
        let body = self
            .work(function, &frame[2..frame.len() - 2])
            .unwrap_or_else(|reason| vec![function | 0x80, reason]);
        Some(with_crc([&[self.address][..], &body].concat()))
    }

    /// Does what a function asks. The error is the number of the refusal.
    fn work(&mut self, function: u8, data: &[u8]) -> Result<Vec<u8>, u8> {
        // Every function begins with the number of a register and one more word.
        let words: Vec<u16> = data
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_be_bytes(*pair))
            .collect();
        match function {
            3 | 4 => {
                let &[start, count] = &words[..] else {
                    return Err(3);
                };
                // Function 4 gives the measurements, function 3 the settings.
                let table = if function == 4 {
                    self.measures().to_vec()
                } else {
                    self.settings.to_vec()
                };
                let (start, count) = (usize::from(start), usize::from(count));
                if !(1..=125).contains(&count) {
                    return Err(3);
                }
                // Refused as a whole when only the end is out of the table.
                let asked = table.get(start..start + count).ok_or(2)?;
                let mut out = vec![function, 2 * count as u8];
                out.extend(asked.iter().flat_map(|value| value.to_be_bytes()));
                Ok(out)
            }
            // One register. The products do not use it, but the real furnace accepts it.
            6 if data.len() == 4 => {
                self.write(usize::from(words[0]), &words[1..])?;
                Ok([&[6], data].concat())
            }
            16 => {
                // Size in bytes, after the place and the count.
                let bytes = *data.get(4).ok_or(3)?;
                let values: Vec<u16> = data[5..]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|pair| u16::from_be_bytes(*pair))
                    .collect();
                // The two counts and the real size must agree.
                if usize::from(bytes) != data.len() - 5
                    || usize::from(words[1]) != values.len()
                    || values.is_empty()
                {
                    return Err(3);
                }
                self.write(usize::from(words[0]), &values)?;
                Ok([&[16], &data[..4]].concat())
            }
            6 => Err(3),
            _ => Err(1),
        }
    }

    /// Writes settings: all of them, or nothing.
    fn write(&mut self, start: usize, values: &[u16]) -> Result<(), u8> {
        // Checked on a copy: a refusal must change nothing.
        let mut new = self.settings;
        let end = start + values.len();
        new.get_mut(start..end).ok_or(2)?.copy_from_slice(values);
        // The command is never kept: it reads as 0.
        let command = std::mem::take(&mut new[3]);
        // First, so that nothing else in the message can prevent a stop.
        if command == COMMAND_STOP {
            self.end(5);
            self.heating = false;
            return Ok(());
        }
        if command > COMMAND_ASK {
            return Err(3);
        }
        // The six numbers of the clock go together.
        if end > 4 && (start > 4 || end < SETTINGS) {
            return Err(2);
        }
        if !is_date(&new[4..]) {
            return Err(3);
        }
        // Only a real change is judged: writing the same values back is always right.
        let old = self.settings;
        if new[..3] != old[..3] {
            let allowed =
                new[0] <= MAX_TARGET && (1..=100).contains(&new[1]) && (10..=500).contains(&new[2]);
            if !allowed {
                return Err(3);
            }
            // While it heats, only the set-point may change, and only downwards.
            let more = new[0] > old[0] || new[1..3] != old[1..3];
            if self.request == 1 || (self.heating && more) {
                return Err(6);
            }
        }
        // After the checks of the values, so that a wrong value is told as such.
        if command == COMMAND_ASK {
            if !self.allowed || self.request == 1 || self.heating || self.fault != 0 {
                return Err(6);
            }
            self.request = 1;
            self.left = f64::from(self.accept_minutes) * 60.0;
        }
        self.settings = new;
        Ok(())
    }
}

/// The six numbers of the clock are a real date, from 2000.
fn is_date(date: &[u16]) -> bool {
    let &[year, month, day, hour, minute, second] = date else {
        return false;
    };
    let days = match month {
        2 if year.is_multiple_of(4) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        // No day exists in the thirteenth month.
        _ => 0,
    };
    year >= 2000 && (1..=days).contains(&day) && hour < 24 && minute < 60 && second < 60
}

/// Serial port whose other end is the simulated furnace.
#[derive(Debug)]
pub struct SimLink {
    furnace: SimFurnace,
    /// Bytes not read yet.
    answer: Vec<u8>,
}

impl SerialLink for SimLink {
    fn read(&mut self, buf: &mut [u8], timeout: Duration) -> io::Result<usize> {
        if self.answer.is_empty() {
            // Same pace as a real silence, otherwise a lost link would be a busy loop.
            // Zero when the port is only emptied.
            std::thread::sleep(timeout);
            return Ok(0);
        }
        // In small parts, as a real port gives them.
        let count = self.answer.len().min(buf.len()).min(7);
        buf[..count].copy_from_slice(&self.answer[..count]);
        self.answer.drain(..count);
        Ok(count)
    }

    fn write_all(&mut self, data: &[u8]) -> io::Result<()> {
        // An unread answer is lost, as when a new question covers it on the bus.
        self.answer = self.furnace.answer(data).unwrap_or_default();
        Ok(())
    }
}
