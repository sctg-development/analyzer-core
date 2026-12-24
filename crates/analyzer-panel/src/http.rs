//! Small read-only web server, for the products that have none.
//!
//! It serves the page of [`crate::assets`], `panel.json` and `history.json`. There is no account
//! and no encryption, as for a Modbus TCP slave: use it on the network of the installation, never
//! directly on the Internet. In exchange, it can do nothing but show:
//!
//! * only `GET` and `HEAD` exist, and the names of the files are a fixed list;
//! * the body of a request is never read, and its size and duration are limited;
//! * a limited number of visitors are served at the same time, so that the measurement always keeps
//!   the memory and the processor it needs.

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use log::{debug, info, warn};

use crate::assets;

/// Largest number of requests served at the same time.
pub const MAX_REQUESTS: usize = 8;

/// Largest size of a request. Those of a browser take about 1 KB.
const MAX_REQUEST_BYTES: usize = 8 * 1024;

/// Longest time to receive a request, then to send the answer. Without it, a few silent
/// connections would take all the places.
const TIME_LIMIT: Duration = Duration::from_secs(5);

/// Headers of every answer. The policy lets the page load its own files and nothing else, and
/// forbids other sites to show it inside theirs.
const HEADERS: &str = "Cache-Control: no-cache\r\n\
    Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self'; \
    connect-src 'self'; img-src 'self' data:; base-uri 'none'; form-action 'none'; \
    frame-ancestors 'none'\r\n\
    Referrer-Policy: no-referrer\r\n\
    X-Content-Type-Options: nosniff\r\n\
    Connection: close\r\n";

/// Data of the page, given by the product. Called from several threads.
pub trait Source: Send + Sync {
    /// Current state, see [`crate::Panel::to_json`].
    fn panel(&self) -> String;
    /// Trend, see [`crate::History::to_json`].
    fn history(&self) -> String;
}

/// Starts the server.
///
/// # Arguments
///
/// * `bind` - address and port, such as `0.0.0.0:8080`. Port 0 takes a free one
/// * `stop` - set it to end the server, within a tenth of a second
///
/// # Returns
///
/// The real address, and the thread to join after `stop`.
///
/// # Errors
///
/// The address is already in use, or not allowed.
pub fn start(
    bind: &str,
    source: Arc<dyn Source>,
    stop: Arc<AtomicBool>,
) -> io::Result<(SocketAddr, JoinHandle<()>)> {
    let listener = TcpListener::bind(bind)?;
    // `accept` would otherwise wait for a visitor, and never see `stop`.
    listener.set_nonblocking(true)?;
    let address = listener.local_addr()?;
    info!("Panel on http://{address}");
    let thread = std::thread::Builder::new()
        .name("panel-http".into())
        .spawn(move || listen(&listener, &source, &stop))?;
    Ok((address, thread))
}

/// Accepts the visitors until `stop`.
fn listen(listener: &TcpListener, source: &Arc<dyn Source>, stop: &AtomicBool) {
    let active = Arc::new(AtomicUsize::new(0));
    while !stop.load(Ordering::Relaxed) {
        let stream = match listener.accept() {
            Ok((stream, _)) => stream,
            Err(error) => {
                // Usually "nobody yet". Another error, such as too many open files, must not make
                // this loop use the whole processor either.
                if error.kind() != io::ErrorKind::WouldBlock {
                    warn!("Panel: {error}");
                }
                std::thread::sleep(Duration::from_millis(50));
                continue;
            }
        };
        // Taken here and given back on drop, even if the thread cannot start or panics.
        let place = Place(active.clone());
        if active.fetch_add(1, Ordering::Relaxed) >= MAX_REQUESTS {
            // The page asks again by itself a few seconds later.
            debug!("Panel: too many requests");
            continue;
        }
        let source = source.clone();
        let spawned = std::thread::Builder::new()
            .name("panel-request".into())
            .spawn(move || {
                let _place = place;
                if let Err(error) = answer(stream, source.as_ref()) {
                    // A visitor who closes the page is not an event for the journal.
                    debug!("Panel: {error}");
                }
            });
        if let Err(error) = spawned {
            warn!("Panel: {error}");
        }
    }
}

/// One of the [`MAX_REQUESTS`] places.
struct Place(Arc<AtomicUsize>);

impl Drop for Place {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Answers one request, then closes the connection.
fn answer(mut stream: TcpStream, source: &dyn Source) -> io::Result<()> {
    // Some systems give the setting of the listener to the connection.
    stream.set_nonblocking(false)?;
    stream.set_write_timeout(Some(TIME_LIMIT))?;
    let request = read_head(&mut stream)?;
    let mut words = request.split(' ');
    let (method, target) = (
        words.next().unwrap_or_default(),
        words.next().unwrap_or_default(),
    );

    let (status, content_type, body) = if method != "GET" && method != "HEAD" {
        ("405 Method Not Allowed", "text/plain", String::new())
    } else {
        // The page needs no parameter: anything after `?` only defeats a cache.
        let name = target.split('?').next().unwrap_or_default();
        match name.strip_prefix('/') {
            Some("panel.json") => ("200 OK", "application/json", source.panel()),
            Some("history.json") => ("200 OK", "application/json", source.history()),
            Some(name) => match assets::find(name) {
                Some(asset) => ("200 OK", asset.content_type, asset.body.to_string()),
                None => ("404 Not Found", "text/plain", "Not found\n".into()),
            },
            None => ("400 Bad Request", "text/plain", String::new()),
        }
    };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n{HEADERS}\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    if method != "HEAD" {
        stream.write_all(body.as_bytes())?;
    }
    stream.flush()
}

/// Reads a request up to the empty line that ends its headers.
///
/// # Returns
///
/// The first line, such as `GET / HTTP/1.1`.
fn read_head(stream: &mut TcpStream) -> io::Result<String> {
    let end = Instant::now() + TIME_LIMIT;
    let mut received = Vec::new();
    let mut block = [0; 1024];
    loop {
        // Limits the whole request: a byte every few seconds would never reach a simple time-out.
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        stream.set_read_timeout(Some(left))?;
        let count = stream.read(&mut block)?;
        if count == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        received.extend_from_slice(&block[..count]);
        if received.windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
        if received.len() > MAX_REQUEST_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "request too long",
            ));
        }
    }
    let line = received.split(|&b| b == b'\r').next().unwrap_or_default();
    Ok(String::from_utf8_lossy(line).into_owned())
}
