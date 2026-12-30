//! The master, message by message, with the simulated furnace and an artificial clock.

use analyzer_furnace::protocol::{Date, Query, answer_len};
use analyzer_furnace::simulation::SimFurnace;
use analyzer_furnace::{
    Client, Command, CommandResult, Fault, Link, Program, Refusal, Request, StartBlocker,
    SubmitError,
};
use analyzer_furnace::{messages, protocol};
use analyzer_panel::{Condition, Lang};

// Every number is different, so that two of them exchanged are seen.
const DATE: Date = Date {
    year: 2026,
    month: 12,
    day: 30,
    hour: 10,
    minute: 5,
    second: 7,
};

/// A client, its furnace and the time (ms).
struct Test {
    client: Client,
    furnace: SimFurnace,
    // Never goes back, like the one of the service.
    now: u64,
    /// Functions of the messages sent, with their first register.
    sent: Vec<(u8, u8)>,
}

impl Test {
    /// Connected to a furnace at rest.
    fn new() -> Self {
        let mut test = Self {
            client: Client::new(1),
            // Time only passes with `run`: the tests do not depend on the machine.
            furnace: SimFurnace::new(1, 0.0),
            now: 0,
            sent: Vec::new(),
        };
        // Enough for the measurements, the clock and the settings.
        test.run(2.0);
        assert_eq!(test.client.snapshot().link, Link::Connected);
        test
    }

    /// One message, if there is one to send.
    fn turn(&mut self) -> bool {
        // Same loop as the service, without thread nor port.
        let Some(frame) = self.client.next(self.now, Some(DATE)) else {
            return false;
        };
        // The numbers of the registers are all below 256: one byte is enough.
        self.sent.push((frame[1], frame[3]));
        // No answer at all when the cable is cut.
        let answer = self.furnace.answer(&frame);
        self.client.answered(self.now, answer.as_deref());
        true
    }

    /// Lets time pass, a tenth of a second at a time.
    fn run(&mut self, seconds: f64) {
        // Shorter than every delay of the client.
        for _ in 0..(seconds * 10.0) as u32 {
            // Everything that is due leaves at once: the real pause between two messages is not
            // needed.
            while self.turn() {}
            self.now += 100;
            self.furnace.advance(0.1);
        }
    }

    // At the present instant, like a key pressed now.
    fn submit(&mut self, command: Command) -> Result<u32, SubmitError> {
        self.client.submit(command, self.now)
    }

    // What the screen shows of the last order.
    fn result(&self) -> CommandResult {
        self.client.snapshot().last_command.unwrap().result
    }

    // What the furnace says of the start.
    fn request(&self) -> Request {
        self.client.snapshot().status.unwrap().request
    }

    // What the furnace does.
    fn program(&self) -> Program {
        self.client.snapshot().status.unwrap().program
    }
}

/// The normal story: ask, wait for the person, heat, lower, stop.
#[test]
fn whole_story() {
    let mut t = Test::new();
    // Written at the connection, without any order.
    assert_eq!(t.furnace.date(), [2026, 12, 30, 10, 5, 7]);
    t.submit(Command::Start { target_c: 400 }).unwrap();
    // Nothing was sent yet: an order only fills a place.
    assert_eq!(t.result(), CommandResult::Pending);
    t.run(1.0);
    // Accepted by the furnace is not accepted by the person: nothing heats.
    assert_eq!(t.result(), CommandResult::Done);
    assert_eq!(
        (t.request(), t.program()),
        (Request::Waiting, Program::Rest)
    );
    let status = t.client.snapshot().status.unwrap();
    assert!(status.waits_for_a_person() && status.seconds_left > 295);
    // The number of the furnace, not one of this program.
    assert_eq!(status.accept_minutes, 5);
    // Time alone never starts anything.
    t.run(100.0);
    assert!(!t.furnace.is_heating());

    // Only now, the person.
    t.furnace.accept();
    // Two minutes: the polling alone must keep the furnace awake, whose limit is one minute.
    t.run(120.0);
    assert_eq!(
        (t.request(), t.program()),
        (Request::Accepted, Program::Heating)
    );

    // More heat needs a person again: stop, then a new start.
    let higher = Command::SetTarget { target_c: 401 };
    assert_eq!(t.submit(higher), Err(SubmitError::OnlyLower));
    t.submit(Command::SetTarget { target_c: 390 }).unwrap();
    t.run(1.0);
    assert_eq!(t.client.snapshot().settings.unwrap().target_c, 390);

    // No condition for a stop.
    t.submit(Command::Stop).unwrap();
    t.run(1.0);
    assert_eq!(
        (t.result(), t.program()),
        (CommandResult::Done, Program::Rest)
    );
}

/// The speed and the power of the furnace are read just before the start, and sent back unchanged.
#[test]
fn start_keeps_the_other_settings() {
    let mut t = Test::new();
    // Changed at the panel of the furnace since the last reading.
    // Values that no other place uses.
    let changed = protocol::Settings {
        target_c: 100,
        rate_tenths: 12,
        power_limit_w: 222,
    };
    t.furnace
        // Written by another master in the back of the client, for want of keys in the simulation.
        .answer(Query::ask_start(1, changed).frame())
        .unwrap();
    t.furnace.answer(Query::stop(1).frame()).unwrap();
    // The client still remembers the old values here.
    t.submit(Command::Start { target_c: 300 }).unwrap();
    t.run(1.0);
    let settings = t.client.snapshot().settings.unwrap();
    assert_eq!((settings.rate_tenths, settings.power_limit_w), (12, 222));
    // Only the set-point is the one of the analyzer.
    assert_eq!((settings.target_c, t.request()), (300, Request::Waiting));
}

/// The person refuses, comes too late, or the analyzer takes its request back.
#[test]
fn no_start() {
    let mut t = Test::new();
    // The same order for the three endings.
    let start = Command::Start { target_c: 300 };
    t.submit(start).unwrap();
    t.run(1.0);
    let waiting = Err(SubmitError::Blocked(StartBlocker::Waiting));
    assert_eq!(t.submit(start), waiting);
    // What the person reads must stay true.
    assert_eq!(t.submit(Command::SetTarget { target_c: 200 }), waiting);
    // BACK at the furnace.
    t.furnace.refuse();
    // More than one period of the measurements: the new state is known.
    t.run(1.5);
    assert_eq!(t.request(), Request::Refused);

    t.submit(start).unwrap();
    // Five minutes and a little.
    t.run(302.0);
    assert_eq!(t.request(), Request::TooLate);

    t.submit(start).unwrap();
    t.run(1.0);
    // A stop also takes back a request that nobody has answered.
    t.submit(Command::Stop).unwrap();
    t.run(1.0);
    assert_eq!(t.request(), Request::Cancelled);
    assert!(!t.furnace.is_heating());
}

/// Reasons known before anything is sent.
#[test]
fn useless_commands() {
    // Before any answer.
    let mut new = Client::new(1);
    // Not even a stop.
    for command in [Command::Start { target_c: 300 }, Command::Stop] {
        // No furnace was ever heard: even a stop could reach another machine.
        assert_eq!(new.submit(command, 0), Err(SubmitError::NotConnected));
    }
    let mut t = Test::new();
    let start = Command::Start { target_c: 300 };
    // One degree above the limit of the furnace.
    let hot = Command::SetTarget { target_c: 751 };
    assert_eq!(t.submit(hot), Err(SubmitError::OutOfRange));
    // Asked once more, now that nothing prevents it.
    t.submit(start).unwrap();
    // Two quick presses on the same key.
    assert_eq!(t.submit(start), Err(SubmitError::CommandPending));
    // The stop does not wait for its turn, and the start never leaves.
    t.submit(Command::Stop).unwrap();
    t.run(1.0);
    assert_eq!(t.request(), Request::None);

    t.furnace.set_permission(false, 5);
    t.run(1.5);
    // One reason after the other, the most serious first.
    let blocked = |reason| Err(SubmitError::Blocked(reason));
    assert_eq!(t.submit(start), blocked(StartBlocker::NotAllowed));
    // The fault wins over the permission: it is the first work of the operator.
    t.furnace.set_fault(3);
    t.run(1.5);
    assert_eq!(t.submit(start), blocked(StartBlocker::Fault));
    t.furnace.set_fault(0);
    // Everything in order again: the start works, and then it is too late to ask.
    t.furnace.set_permission(true, 5);
    t.run(1.5);
    t.submit(start).unwrap();
    t.run(1.0);
    t.furnace.accept();
    t.run(1.5);
    // Told with its reason, instead of the plain "busy" of the furnace.
    assert_eq!(t.submit(start), blocked(StartBlocker::Running));
}

/// The furnace changed between the last measurement and the order: its refusal is told.
#[test]
fn refused_by_the_furnace() {
    let mut t = Test::new();
    // The client does not know it yet.
    t.furnace.set_permission(false, 5);
    t.submit(Command::Start { target_c: 300 }).unwrap();
    // Before the next measurement, which would show the permission.
    t.run(0.5);
    assert_eq!(t.result(), CommandResult::RefusedBusy);
}

/// Cable cut during a heating: no old value stays, the furnace stops alone, and nothing starts it
/// again when the cable is back.
#[test]
fn lost_link() {
    let mut t = Test::new();
    t.submit(Command::Start { target_c: 300 }).unwrap();
    t.run(1.0);
    t.furnace.accept();
    // Heating since some seconds.
    t.run(5.0);
    t.furnace.set_unplugged(true);
    // Beyond the 5 s without measurement.
    t.run(7.0);
    let lost = t.client.snapshot();
    assert_eq!(lost.link, Link::Lost);
    // An old temperature would look alive.
    assert!(lost.status.is_none() && lost.settings.is_none());
    let start = Command::Start { target_c: 300 };
    // Refused at once: an order kept for later would be a surprise.
    assert_eq!(t.submit(start), Err(SubmitError::NotConnected));
    // The guarantee of the furnace, not of the analyzer.
    assert!(t.furnace.is_heating());
    t.run(60.0);
    assert!(!t.furnace.is_heating());

    // Repaired: only a person may start again.
    t.furnace.set_unplugged(false);
    // Only what is sent from here on counts.
    t.sent.clear();
    t.run(20.0);
    assert_eq!(t.program(), Program::Rest);
    // The only thing written after a new connection is the clock.
    // Function 16 is the only one that writes.
    let written: Vec<_> = t.sent.iter().filter(|m| m.0 == 16).collect();
    assert_eq!(written, [&(16, 4)]);
}

/// A start whose answer is lost is told as such and never sent again.
#[test]
fn start_sent_once() {
    let mut t = Test::new();
    t.submit(Command::Start { target_c: 300 }).unwrap();
    assert!(t.turn()); // Settings read again.
    // The message that asks for the start, taken by hand.
    let frame = t.client.next(t.now, None).unwrap();
    assert_eq!(frame[1], 16);
    t.furnace.answer(&frame).unwrap();
    // Heard by the furnace, but its answer is lost.
    t.client.answered(t.now, None);
    assert_eq!(t.result(), CommandResult::NoAnswer);
    t.sent.clear();
    // Several periods: a second try would have had the time to leave.
    t.run(3.0);
    assert!(t.sent.iter().all(|&(function, _)| function != 16));
    // The furnace had heard it: only its state tells.
    assert_eq!(t.request(), Request::Waiting);
}

/// A stop goes on during a short cut, but not for ever.
#[test]
fn stop_through_a_bad_link() {
    let mut t = Test::new();
    t.submit(Command::Start { target_c: 300 }).unwrap();
    t.run(1.0);
    t.furnace.accept();
    t.run(2.0);
    // Cut just before the order.
    t.furnace.set_unplugged(true);
    t.submit(Command::Stop).unwrap();
    t.run(10.0);
    // Not given up: a stop is worth trying again.
    assert_eq!(t.result(), CommandResult::Pending);
    t.furnace.set_unplugged(false);
    t.run(2.0);
    assert_eq!(t.result(), CommandResult::Done);
    assert!(!t.furnace.is_heating());

    // This time the cable stays cut.
    t.furnace.set_unplugged(true);
    t.submit(Command::Stop).unwrap();
    // After a minute, the furnace has stopped alone.
    t.run(61.0);
    assert_eq!(t.result(), CommandResult::NoAnswer);
}

/// A set-point asked just before a cut must not leave when the cable is back.
#[test]
fn old_set_point_is_forgotten() {
    let mut t = Test::new();
    t.furnace.set_unplugged(true);
    // Accepted here, since the loss is not known yet.
    t.submit(Command::SetTarget { target_c: 200 }).unwrap();
    t.run(8.0);
    assert_eq!(t.result(), CommandResult::NoAnswer);
    t.furnace.set_unplugged(false);
    // Repaired: the order of before must not leave.
    t.run(5.0);
    assert_eq!(t.client.snapshot().settings.unwrap().target_c, 25);
}

/// A furnace of the future: nothing is shown, nothing is written.
#[test]
fn other_version() {
    let mut t = Test::new();
    // As after an update of the furnace alone.
    t.furnace.set_version(2);
    t.run(2.0);
    let s = t.client.snapshot();
    // Its numbers may mean something else: none is shown.
    assert_eq!((s.link, s.status), (Link::Unsupported, None));
    assert_eq!(t.submit(Command::Stop), Err(SubmitError::NotConnected));
    t.sent.clear();
    t.run(10.0);
    assert!(t.sent.iter().all(|&(function, _)| function == 4));
    // Program updated: everything comes back.
    t.furnace.set_version(1);
    t.run(2.0);
    assert_eq!(t.client.snapshot().link, Link::Connected);
}

/// Damaged or foreign answers are a silence, never a value.
#[test]
fn bad_answers() {
    let furnace = SimFurnace::new(1, 0.0);
    // A short answer, so that each of its bytes can be tried.
    let query = Query::settings(1);
    // Every byte in turn: the checksum must see all of them.
    let good = furnace.answer(query.frame()).unwrap();
    assert!(query.answer(&good).is_some());
    for place in 0..good.len() {
        let mut bad = good.clone();
        bad[place] ^= 0x10;
        assert_eq!(query.answer(&bad), None, "byte {place}");
    }
    // Cut, then empty.
    assert_eq!(query.answer(&good[..4]), None);
    assert_eq!(query.answer(&[]), None);
    // Right answer to another question, and right answer of another machine.
    assert_eq!(Query::status(1).answer(&good), None);
    assert_eq!(Query::stop(1).answer(&good), None);
    assert_eq!(Query::settings(2).answer(&good), None);
    // The length is known before the checksum: it says when to stop reading.
    assert_eq!(answer_len(&good), Ok(Some(good.len())));
    assert_eq!(answer_len(&good[..1]), Ok(None));
    assert_eq!(answer_len(&[1, 7]), Err(()));
    // A client that asked nothing ignores what it hears.
    // Noise at the start, before the first question.
    let mut client = Client::new(1);
    client.answered(0, Some(&good));
    assert_eq!(client.snapshot().link, Link::Connecting);
}

/// Refusals of the furnace with their numbers.
#[test]
fn refusals() {
    // Written by hand: the simulation only gives some of them.
    let refusal = |code| {
        let frame = analyzer_modbus::rtu::with_crc(vec![1, 0x90, code]);
        match Query::stop(1).answer(&frame) {
            Some(protocol::Answer::Refused(refusal)) => refusal,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(refusal(1), Refusal::Function);
    assert_eq!(refusal(2), Refusal::Address);
    assert_eq!(refusal(3), Refusal::Value);
    assert_eq!(refusal(6), Refusal::Busy);
    // A number that the furnace never gives.
    assert_eq!(refusal(4), Refusal::Other(4));
}

/// The words of the furnace fit its panel and the smallest display of the range.
#[test]
fn fault_texts() {
    // The whole list of the furnace.
    for number in 1..=21 {
        let fault = Fault(number);
        // A hole in the list would give the text of an unknown fault.
        assert_ne!(fault.title(), Fault(0).title());
        assert!(fault.title().len() <= 20 && fault.advice().len() <= 20);
    }
    // Two of them read in its program, against a shift of the list.
    assert_eq!(Fault(4).title(), "SAFETY CUT-OFF");
    assert_eq!(Fault(21).advice(), "FAN? SLOTS? ROOM?");
    assert_eq!(Fault(22).title(), "UNKNOWN FAULT");
}

/// The front panel tells what to do, and nothing when all is well.
#[test]
fn panel_messages() {
    let mut t = Test::new();
    // Messages, and their texts together for the searches.
    let texts = |t: &Test, lang| {
        let list = messages::messages(&t.client.snapshot());
        let texts: Vec<String> = list.iter().map(|m| m.text.get(lang).to_string()).collect();
        (list, texts.join("\n"))
    };
    assert!(texts(&t, Lang::En).0.is_empty());
    assert_eq!(messages::details(&t.client.snapshot()).len(), 1);

    // Not the usual 5, to see that the number is read.
    t.furnace.set_permission(true, 7);
    t.submit(Command::Start { target_c: 300 }).unwrap();
    t.run(1.0);
    // A fault that somebody may find dangerous: its advice must be there.
    let (list, text) = texts(&t, Lang::En);
    assert!(text.contains("You have 7 minutes to accept"), "{text}");
    assert_eq!(list[0].condition, Condition::Normal);
    // The words that the operator of the installation reads.
    assert!(texts(&t, Lang::Fr).1.contains("Vous avez 7 minutes"));

    t.furnace.set_fault(11);
    t.run(1.5);
    let (list, text) = texts(&t, Lang::En);
    assert!(text.contains("RELAY WELDED / UNPLUG THE MAINS"), "{text}");
    assert_eq!(list[0].condition, Condition::OutOfSpecification);

    t.furnace.set_version(9);
    t.run(1.5);
    // One message, without any of the old ones.
    assert_eq!(texts(&t, Lang::En).0.len(), 1);
    t.furnace.set_unplugged(true);
    t.run(7.0);
    assert!(texts(&t, Lang::En).1.contains("no answer"));
    assert!(messages::details(&t.client.snapshot()).is_empty());
    assert_eq!(messages::clock(245), "4:05");
}
