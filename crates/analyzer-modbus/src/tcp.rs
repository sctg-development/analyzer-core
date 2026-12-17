//! Modbus TCP transport.
//!
//! MBAP header (7 bytes): transaction id, protocol id (must be 0), length (unit id + PDU),
//! unit id. The response repeats the transaction and unit ids. Any unit id is accepted
//! (SCADA systems commonly use 1, 0 or 255 for a TCP device).
//!
//! One thread per client, at most [`MAX_CLIENTS`] simultaneous clients (extra connections
//! are closed immediately). The listener polls a stop flag so that the server can be shut
//! down cleanly (SIGTERM).

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use log::{info, warn};

use crate::pdu::{DataModel, handle};

/// Maximum number of simultaneous TCP clients.
pub const MAX_CLIENTS: usize = 8;

/// Starts the server; returns the bound address (useful with port 0) and the listener
/// thread.
pub fn start(
    bind: &str,
    model: Arc<dyn DataModel>,
    stop: Arc<AtomicBool>,
) -> io::Result<(SocketAddr, JoinHandle<()>)> {
    let listener = TcpListener::bind(bind)?;
    listener.set_nonblocking(true)?;
    let addr = listener.local_addr()?;
    info!("Modbus TCP server listening on {addr}");
    let clients = Arc::new(AtomicUsize::new(0));
    let handle = std::thread::Builder::new()
        .name("modbus-tcp".into())
        .spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, peer)) => {
                        if clients.load(Ordering::Relaxed) >= MAX_CLIENTS {
                            warn!("Modbus TCP: too many clients, {peer} refused");
                            continue;
                        }
                        clients.fetch_add(1, Ordering::Relaxed);
                        let (model, stop, clients) = (model.clone(), stop.clone(), clients.clone());
                        let spawned = std::thread::Builder::new()
                            .name("modbus-client".into())
                            .spawn(move || {
                                if let Err(e) = serve_client(stream, model.as_ref(), &stop) {
                                    info!("Modbus TCP client {peer}: {e}");
                                }
                                clients.fetch_sub(1, Ordering::Relaxed);
                            });
                        if spawned.is_err() {
                            warn!("Modbus TCP: cannot spawn a client thread");
                        }
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(50))
                    }
                    Err(e) => {
                        warn!("Modbus TCP accept: {e}");
                        std::thread::sleep(Duration::from_millis(200));
                    }
                }
            }
        })?;
    Ok((addr, handle))
}

/// Reads exactly `buf.len()` bytes; `Ok(false)` if the stop flag was raised meanwhile.
fn read_full(stream: &mut TcpStream, buf: &mut [u8], stop: &AtomicBool) -> io::Result<bool> {
    let mut got = 0;
    while got < buf.len() {
        if stop.load(Ordering::Relaxed) {
            return Ok(false);
        }
        match stream.read(&mut buf[got..]) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => got += n,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                continue;
            }
            Err(e) => return Err(e),
        }
    }
    Ok(true)
}

fn serve_client(mut stream: TcpStream, model: &dyn DataModel, stop: &AtomicBool) -> io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_millis(200)))?;
    stream.set_nodelay(true)?;
    let mut header = [0u8; 7];
    loop {
        if !read_full(&mut stream, &mut header, stop)? {
            return Ok(());
        }
        let tid = [header[0], header[1]];
        let protocol = u16::from_be_bytes([header[2], header[3]]);
        let len = u16::from_be_bytes([header[4], header[5]]) as usize;
        let unit = header[6];
        if protocol != 0 || !(2..=254).contains(&len) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid MBAP header",
            ));
        }
        let mut pdu = vec![0u8; len - 1];
        if !read_full(&mut stream, &mut pdu, stop)? {
            return Ok(());
        }
        let resp = handle(&pdu, model);
        let mut frame = Vec::with_capacity(7 + resp.len());
        frame.extend(tid);
        frame.extend([0, 0]);
        frame.extend(((resp.len() + 1) as u16).to_be_bytes());
        frame.push(unit);
        frame.extend(resp);
        stream.write_all(&frame)?;
    }
}

/// Minimal blocking Modbus TCP client (tests, diagnostics).
pub struct Client {
    stream: TcpStream,
    tid: u16,
}

impl Client {
    pub fn connect(addr: SocketAddr) -> io::Result<Self> {
        let stream = TcpStream::connect(addr)?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        Ok(Self { stream, tid: 0 })
    }

    /// Sends a request PDU to unit 1 and returns the response PDU.
    pub fn request(&mut self, pdu: &[u8]) -> io::Result<Vec<u8>> {
        self.tid = self.tid.wrapping_add(1);
        let mut f = Vec::new();
        f.extend(self.tid.to_be_bytes());
        f.extend([0, 0]);
        f.extend(((pdu.len() + 1) as u16).to_be_bytes());
        f.push(1);
        f.extend_from_slice(pdu);
        self.stream.write_all(&f)?;
        let mut h = [0u8; 7];
        self.stream.read_exact(&mut h)?;
        if u16::from_be_bytes([h[0], h[1]]) != self.tid {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "transaction id mismatch",
            ));
        }
        let mut resp = vec![0u8; u16::from_be_bytes([h[4], h[5]]) as usize - 1];
        self.stream.read_exact(&mut resp)?;
        Ok(resp)
    }
}
