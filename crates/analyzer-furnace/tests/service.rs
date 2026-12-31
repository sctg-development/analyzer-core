//! The thread and the serial port, in real time: the only slow tests, some seconds together.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use analyzer_furnace::service::exchange;
use analyzer_furnace::simulation::SimFurnace;
use analyzer_furnace::{Command, Furnace, Link, Program, Snapshot};
use analyzer_modbus::rtu::SerialLink;

/// Waits for a state, and fails after some seconds with the last one.
fn until(furnace: &Furnace, what: &str, done: impl Fn(&Snapshot) -> bool) {
    // Long enough for a loaded machine: the port is opened again after 5 s, a loss is seen after 5
    // s more.
    let start = Instant::now();
    while !done(&furnace.snapshot()) {
        // The state tells more than the name of the step.
        let state = furnace.snapshot();
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "{what}: {state:?}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A port that fails at first, then a furnace whose person accepts after a while.
#[test]
fn thread_and_port() {
    // Twenty times faster: the person accepts after one real second.
    let sim = SimFurnace::new(3, 20.0).accept_after(20.0);
    let furnace = Furnace::new(3);
    let (stop, tries) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicU32::new(0)),
    );
    // The thread takes its own handles; the test keeps the others.
    let (port, counter) = (sim.clone(), tries.clone());
    let open = Box::new(move || {
        // Like an adapter plugged in a moment after the start.
        if counter.fetch_add(1, Ordering::Relaxed) == 0 {
            return Err(io::Error::other("no such port"));
        }
        Ok(Box::new(port.link()) as Box<dyn SerialLink>)
    });
    // No date: a computer that does not know the time must work all the same.
    let thread = furnace.start(open, || None, stop.clone()).unwrap();
    // Nobody asks for it: the connection is the work of the service.
    until(&furnace, "connection", |s| s.link == Link::Connected);
    // Opened once more, and only once.
    assert_eq!(tries.load(Ordering::Relaxed), 2);
    // From here on, the test does what a screen does.
    furnace.submit(Command::Start { target_c: 100 }).unwrap();
    // Three steps in one: asked, accepted by the invisible person, seen by the polling.
    until(&furnace, "heating", |s| {
        s.status
            .as_ref()
            .is_some_and(|s| s.program == Program::Heating)
    });
    // The answers never waited for an unplugged furnace; now they do.
    sim.set_unplugged(true);
    until(&furnace, "loss", |s| s.link == Link::Lost);
    // The thread must end by itself, otherwise the program could not stop.
    stop.store(true, Ordering::Relaxed);
    thread.join().unwrap();
}

/// Port that gives these bytes, whatever is sent.
struct Noise(Vec<Vec<u8>>);

impl SerialLink for Noise {
    fn read(&mut self, buf: &mut [u8], timeout: Duration) -> io::Result<usize> {
        // The first reading of an exchange empties the port: nothing is late here.
        if timeout.is_zero() || self.0.is_empty() {
            // Nothing more to say: a silence.
            return Ok(0);
        }
        let part = self.0.remove(0);
        buf[..part.len()].copy_from_slice(&part);
        Ok(part.len())
    }

    fn write_all(&mut self, _: &[u8]) -> io::Result<()> {
        Ok(())
    }
}

/// Noise, answers cut and answers too long are a silence.
#[test]
fn noise_on_the_bus() {
    let hears = |parts: &[&[u8]]| {
        // A port may cut an answer anywhere: each part is one reading.
        let parts = parts.iter().map(|part| part.to_vec()).collect();
        exchange(&mut Noise(parts), &[0]).unwrap()
    };
    // Nobody, an unknown function, an answer cut, an answer too long.
    assert_eq!(hears(&[]), None);
    assert_eq!(hears(&[&[1, 0x55]]), None);
    assert_eq!(hears(&[&[1, 16, 0]]), None);
    assert_eq!(hears(&[&[1, 16, 0, 3, 0, 1, 9, 9, 9]]), None);
    // In two parts: complete. Its checksum is judged later, with its question.
    let whole = hears(&[&[1], &[0x90, 6, 9, 9]]);
    assert_eq!(whole, Some(vec![1, 0x90, 6, 9, 9]));
}
