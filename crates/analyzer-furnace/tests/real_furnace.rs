//! Comparison with a conversation recorded on the real program of the furnace.
//!
//! The program itself is in another repository, so its answers are kept in a file. Two things are
//! checked: this crate sends and understands exactly these bytes, and the simulated furnace gives
//! the same answers, otherwise the tests of the products would prove nothing.

use analyzer_furnace::protocol::{Answer, Date, Query, Settings};
use analyzer_furnace::simulation::SimFurnace;
use analyzer_furnace::{Fault, Program, Request, Status};

/// The conversation.
const RECORD: &str = include_str!("data/real_furnace.txt");
/// Address of the recorded furnace: not the first one, so that a forgotten setting is seen.
const ADDRESS: u8 = 17;

/// Bytes of a hexadecimal text.
fn bytes(text: &str) -> Vec<u8> {
    // Two letters per byte, without spaces.
    let digits = text.as_bytes().chunks(2);
    digits
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

/// Question built by this crate for a line of the file, `None` for an event at the furnace.
fn query(words: &[&str], n: &[u16]) -> Option<Query> {
    // Only the functions of the crate: nothing is written by hand here.
    Some(match words[0] {
        "status" => Query::status(ADDRESS),
        "settings" => Query::settings(ADDRESS),
        "stop" => Query::stop(ADDRESS),
        "target" => Query::target(ADDRESS, n[0]),
        "ask" => Query::ask_start(
            ADDRESS,
            Settings {
                target_c: n[0],
                rate_tenths: n[1],
                power_limit_w: n[2],
            },
        ),
        // All six numbers, even wrong ones: the furnace is the one who judges a date.
        "clock" => Query::clock(
            ADDRESS,
            Date {
                year: n[0],
                month: n[1],
                day: n[2],
                hour: n[3],
                minute: n[4],
                second: n[5],
            },
        ),
        // An event at the furnace: see below.
        _ => return None,
    })
}

/// Plays an event on the simulated furnace.
fn event(sim: &SimFurnace, words: &[&str], n: &[u16]) {
    match words[0] {
        "accept" => sim.accept(),
        "refuse" => sim.refuse(),
        "wait" => sim.advance(f64::from(n[0])),
        "forbid" => sim.set_permission(false, 5),
        "allow" => sim.set_permission(true, 5),
        // The real one calls it fault 1; it only appears while it heats.
        "unplug" => sim.set_fault(1),
        other => panic!("unknown event {other}"),
    }
}

/// Program, fault, request, seconds left, minutes to accept, permission.
type Decisions = (Program, Option<Fault>, Request, u16, u16, bool);

/// What a master decides upon. The temperatures of the simulation are invented, hence not compared.
fn decisions(answer: &Answer) -> Result<Decisions, Answer> {
    match answer {
        // Only the measurements have twenty registers.
        Answer::Values(values) if values.len() == 20 => {
            let s = Status::decode(values).unwrap();
            Ok((
                s.program,
                s.fault,
                s.request,
                s.seconds_left,
                // Time and permission: what the operator is told.
                s.accept_minutes,
                s.remote_allowed,
            ))
        }
        // Settings, writes and refusals are compared as they are.
        other => Err(other.clone()),
    }
}

/// Every question is sent as recorded, every answer is understood, and the simulation agrees.
#[test]
fn same_conversation() {
    let sim = SimFurnace::new(ADDRESS, 0.0);
    // The recorded furnace was set at 300 degrees before.
    let first = Query::target(ADDRESS, 300);
    sim.answer(first.frame()).unwrap();
    // Counts the questions really compared.
    let mut questions = 0;
    for line in RECORD
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        // Question, bytes sent, bytes received.
        let mut parts = line.split(" | ");
        let words: Vec<&str> = parts.next().unwrap().split(' ').collect();
        // Every word after the first one is a number.
        let numbers: Vec<u16> = words[1..].iter().map(|w| w.parse().unwrap()).collect();
        // No bytes on the line of an event.
        let Some(query) = query(&words, &numbers) else {
            event(&sim, &words, &numbers);
            continue;
        };
        questions += 1;
        assert_eq!(query.frame(), bytes(parts.next().unwrap()), "{line}");
        // Both furnaces receive the same question.
        let real = query.answer(&bytes(parts.next().unwrap())).expect(line);
        let simulated = query.answer(&sim.answer(query.frame()).unwrap()).unwrap();
        assert_eq!(decisions(&simulated), decisions(&real), "{line}");
    }
    // A file cut by mistake would pass without this.
    assert!(questions > 30, "{questions}");
}

/// Values read by eye in the record, so that the decoding is not only compared with itself.
#[test]
fn decoded_values() {
    // In the order of the record, whose events are known.
    let heating = RECORD.lines().filter(|l| l.starts_with("status"));
    let answers = heating.map(|l| bytes(l.rsplit(" | ").next().unwrap()));
    // Only the question gives its meaning to an answer.
    let query = Query::status(ADDRESS);
    let states: Vec<Status> = answers
        .map(|a| match query.answer(&a) {
            // Anything else would mean that the record itself is damaged.
            Some(Answer::Values(values)) => Status::decode(&values).unwrap(),
            other => panic!("{other:?}"),
        })
        .collect();
    // Before the mains is on: the power side is silent, its values are unknown and not zero.
    let first = &states[0];
    assert_eq!((first.body_c, first.tube_c), (Some(25.0), None));
    assert_eq!((first.power_w, first.box_c), (None, Some(35.0)));
    // 30 s after the start: 0x0101 = 25.7, 0x0103 = 25.9, 0x0073 = 11.5 W, 0x08fc = 230 V.
    let heating = states
        .iter()
        .rfind(|s| s.program == Program::Heating)
        .unwrap();
    assert_eq!(heating.body_c, Some(25.7));
    assert_eq!(heating.setpoint_c, Some(25.9));
    assert_eq!(heating.power_w, Some(11.5));
    assert_eq!((heating.mains_v, heating.run_s), (Some(230.0), 32));
    // The last one: a probe unplugged during the heating.
    assert_eq!(states.last().unwrap().fault, Some(Fault(1)));
}
