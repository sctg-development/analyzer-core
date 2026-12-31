//! Thread that joins the [`Client`] to a serial port.
//!
//! The product opens the port and gives it as a [`SerialLink`]: the way to drive the RS-485
//! transceiver depends on its board.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use analyzer_modbus::rtu::SerialLink;
use log::{error, info};

use crate::client::{Client, Command, Snapshot, SubmitError};
use crate::protocol::{Date, answer_len};

/// Time given to the furnace to begin its answer, and then between two parts of it. The longest
/// answer takes 52 ms at 9600 bits per second; the rest is for a busy Linux.
const ANSWER: Duration = Duration::from_millis(300);
/// Longest wait for a complete answer: on a noisy bus, bytes could come for ever.
const WHOLE_ANSWER: Duration = Duration::from_secs(1);
/// Pause of the loop when nothing is to be sent. Also more than the silence of 3.5 characters
/// (4 ms at 9600) that the standard wants between two messages.
const IDLE: Duration = Duration::from_millis(20);
/// Pause before a port that failed is opened again.
const REOPEN: Duration = Duration::from_secs(5);

/// Opens the serial port. Called again after each error, a USB adapter can be unplugged.
pub type OpenLink = Box<dyn FnMut() -> io::Result<Box<dyn SerialLink>> + Send>;
/// Gives the local time, `None` while this computer does not know it.
pub type Now = fn() -> Option<Date>;

/// Handle on the furnace, shared by the screens. Cheap to clone; no call waits for the bus.
#[derive(Clone)]
pub struct Furnace {
    client: Arc<Mutex<Client>>,
    /// Origin of the milliseconds of the client: never goes back, unlike the clock of the wall.
    origin: Instant,
}

impl Furnace {
    /// Handle on the furnace at this address. Nothing is sent before [`Furnace::start`].
    pub fn new(address: u8) -> Self {
        Self {
            client: Arc::new(Mutex::new(Client::new(address))),
            origin: Instant::now(),
        }
    }

    /// Present state.
    pub fn snapshot(&self) -> Snapshot {
        self.client().snapshot()
    }

    /// Gives an order. See [`Client::submit`].
    ///
    /// # Errors
    ///
    /// Same as [`Client::submit`]. The answer of the furnace itself comes later in the state.
    pub fn submit(&self, command: Command) -> Result<u32, SubmitError> {
        let now = self.now();
        self.client().submit(command, now)
    }

    /// Starts the thread, until `stop` is raised.
    ///
    /// When it ends, the furnace hears nothing any more and stops by itself after 60 s if it was
    /// started from the bus. Nothing is sent to stop it at once: a restart of the program, for an
    /// update for example, must not spoil hours of heating.
    ///
    /// # Errors
    ///
    /// The system refuses a new thread. A port that cannot be opened is not an error here: it is
    /// logged, shown as a lost link, and tried again.
    pub fn start(
        &self,
        mut open: OpenLink,
        now: Now,
        stop: Arc<AtomicBool>,
    ) -> io::Result<JoinHandle<()>> {
        let furnace = self.clone();
        std::thread::Builder::new()
            .name("furnace".into())
            .spawn(move || {
                // One line per outage: an adapter left unplugged must not fill the disk.
                let mut told = false;
                while !stop.load(Ordering::Relaxed) {
                    let result = open().and_then(|mut link| {
                        info!("furnace: serial port open");
                        told = false;
                        furnace.serve(link.as_mut(), now, &stop)
                    });
                    if let Err(e) = result
                        && !std::mem::replace(&mut told, true)
                    {
                        error!("furnace: serial port: {e}");
                    }
                    furnace.wait_closed(&stop);
                }
            })
    }

    /// Talks to the furnace until `stop`, or until the port fails.
    fn serve(&self, link: &mut dyn SerialLink, now: Now, stop: &AtomicBool) -> io::Result<()> {
        while !stop.load(Ordering::Relaxed) {
            // The lock is released before the bus is used: a screen never waits for the furnace.
            let frame = self.client().next(self.now(), now());
            if let Some(frame) = frame {
                let answer = exchange(link, &frame);
                let heard = answer.as_ref().ok().and_then(Option::as_deref);
                self.client().answered(self.now(), heard);
                answer?;
            }
            std::thread::sleep(IDLE);
        }
        Ok(())
    }

    /// Waits before the port is opened again. The client goes on: without it, the last values
    /// would stay on the screens as if the furnace still answered.
    fn wait_closed(&self, stop: &AtomicBool) {
        let start = Instant::now();
        while start.elapsed() < REOPEN && !stop.load(Ordering::Relaxed) {
            let mut client = self.client();
            if client.next(self.now(), None).is_some() {
                client.answered(self.now(), None);
            }
            drop(client);
            std::thread::sleep(IDLE);
        }
    }

    /// Milliseconds since the creation of the handle.
    fn now(&self) -> u64 {
        self.origin.elapsed().as_millis() as u64
    }

    /// The client. A thread that failed while it held the lock leaves a state that the next
    /// answer corrects: better than a second failure, in the thread of a screen.
    fn client(&self) -> MutexGuard<'_, Client> {
        self.client.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Sends a message and collects the answer. `Ok(None)`: nothing complete came in time.
///
/// # Errors
///
/// Failure of the port itself, not of the furnace.
pub fn exchange(link: &mut dyn SerialLink, frame: &[u8]) -> io::Result<Option<Vec<u8>>> {
    let mut chunk = [0u8; 256];
    // A late answer to the message before would be taken for the answer to this one.
    if link.read(&mut chunk, Duration::ZERO)? > 0 {
        log::debug!("furnace: late bytes dropped");
    }
    link.write_all(frame)?;
    let start = Instant::now();
    let mut answer = Vec::new();
    while start.elapsed() < WHOLE_ANSWER {
        let count = link.read(&mut chunk, ANSWER)?;
        if count == 0 {
            return Ok(None);
        }
        answer.extend_from_slice(&chunk[..count]);
        match answer_len(&answer) {
            Ok(Some(length)) if answer.len() >= length => {
                // More bytes than announced: two machines speak at once, nothing is sure.
                return Ok((answer.len() == length).then_some(answer));
            }
            Ok(_) => {}
            Err(()) => return Ok(None),
        }
    }
    Ok(None)
}
