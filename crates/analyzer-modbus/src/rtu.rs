//! Modbus RTU transport (RS-485, half duplex).
//!
//! # Framing
//!
//! An RTU frame is `slave address | PDU | CRC-16 (low byte first)`. The standard delimits
//! frames by 3.5 character times of silence, which a Linux user-space process cannot
//! measure reliably (scheduling latency, UART FIFO timeouts, and the 100 ms granularity of
//! the termios read timeout used by `rppal`). The server therefore relies on the **expected
//! length** of each request, deduced from its function code:
//!
//! * FC 1..6: 8 bytes;
//! * FC 15/16: 9 + byte count (byte 6);
//! * any other FC: unknown length — the frame ends at the next silence (read timeout); it
//!   is answered with exception 01 if its CRC is valid.
//!
//! A silence (a read returning no byte) always discards an incomplete frame, so the
//! receiver resynchronises after line noise. Frames with a wrong CRC are ignored
//! silently (no response, as required by the specification); frames for another slave
//! address are ignored; broadcast frames (address 0) are executed without response.
//!
//! # Direction control
//!
//! An RS-485 transceiver (e.g. SP3485) is enabled by a GPIO (DE + /RE tied together, high =
//! transmit, pulled low at rest). The [`SerialLink`] implementation raises it, writes the
//! frame, waits for the UART shift register to be empty (`tcdrain`) and releases it.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::pdu::{DataModel, handle};

/// Byte-oriented half-duplex serial link.
pub trait SerialLink: Send {
    /// Reads available bytes, waiting at most `timeout` for the first one. `Ok(0)` = silence.
    fn read(&mut self, buf: &mut [u8], timeout: Duration) -> io::Result<usize>;
    /// Writes a whole frame (including driver enable / drain / disable).
    fn write_all(&mut self, data: &[u8]) -> io::Result<()>;
}

/// CRC-16/MODBUS (polynomial 0xA001 reflected, initial value 0xFFFF).
pub fn crc16(data: &[u8]) -> u16 {
    let mut crc = 0xFFFFu16;
    for &b in data {
        crc ^= b as u16;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xA001
            } else {
                crc >> 1
            };
        }
    }
    crc
}

/// Appends the CRC (low byte first) to `frame`.
pub fn with_crc(mut frame: Vec<u8>) -> Vec<u8> {
    let crc = crc16(&frame);
    frame.extend(crc.to_le_bytes());
    frame
}

/// True if the last two bytes are the CRC of the others.
pub fn crc_ok(frame: &[u8]) -> bool {
    frame.len() >= 4 && crc16(&frame[..frame.len() - 2]).to_le_bytes() == frame[frame.len() - 2..]
}

/// Expected total length of a request frame starting at `buf[0]`, if it can be known yet.
pub fn expected_request_len(buf: &[u8]) -> Option<usize> {
    match *buf.get(1)? {
        1..=6 => Some(8),
        15 | 16 => buf.get(6).map(|&n| 9 + n as usize),
        _ => None,
    }
}

/// Statistics of the RTU server (for diagnostics and tests).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RtuStats {
    pub frames: u64,
    pub crc_errors: u64,
    pub other_slave: u64,
    pub responses: u64,
}

/// One RTU slave session on an open link.
pub struct RtuSlave<'a> {
    pub model: &'a dyn DataModel,
    pub address: u8,
    pub stats: RtuStats,
    buf: Vec<u8>,
}

impl<'a> RtuSlave<'a> {
    pub fn new(model: &'a dyn DataModel, address: u8) -> Self {
        Self {
            model,
            address,
            stats: RtuStats::default(),
            buf: Vec::with_capacity(260),
        }
    }

    /// Feeds received bytes; returns the response frames to send.
    pub fn receive(&mut self, bytes: &[u8]) -> Vec<Vec<u8>> {
        self.buf.extend_from_slice(bytes);
        let mut out = Vec::new();
        while let Some(len) = expected_request_len(&self.buf) {
            if self.buf.len() < len {
                break;
            }
            let frame: Vec<u8> = self.buf.drain(..len).collect();
            if let Some(r) = self.process(&frame) {
                out.push(r);
            }
        }
        if self.buf.len() > 256 {
            self.buf.clear(); // garbage longer than any valid frame
        }
        out
    }

    /// Silence on the line: ends a frame of unknown length, discards an incomplete one.
    pub fn silence(&mut self) -> Option<Vec<u8>> {
        let frame = std::mem::take(&mut self.buf);
        if frame.len() >= 4 && expected_request_len(&frame).is_none() {
            return self.process(&frame);
        }
        None
    }

    fn process(&mut self, frame: &[u8]) -> Option<Vec<u8>> {
        self.stats.frames += 1;
        if !crc_ok(frame) {
            self.stats.crc_errors += 1;
            return None;
        }
        let addr = frame[0];
        if addr != self.address && addr != 0 {
            self.stats.other_slave += 1;
            return None;
        }
        let resp = handle(&frame[1..frame.len() - 2], self.model);
        if addr == 0 {
            return None; // broadcast: executed, never answered
        }
        self.stats.responses += 1;
        let mut f = vec![addr];
        f.extend(resp);
        Some(with_crc(f))
    }
}

/// Serves requests on `link` until `stop` is set or `reconfigure()` returns true (serial
/// parameters changed: the caller reopens the link).
pub fn serve(
    link: &mut dyn SerialLink,
    model: &dyn DataModel,
    address: u8,
    stop: &AtomicBool,
    reconfigure: &dyn Fn() -> bool,
) -> io::Result<RtuStats> {
    let mut slave = RtuSlave::new(model, address);
    let mut tmp = [0u8; 256];
    // Silence detection: 20 ms (the rppal implementation rounds up to its 100 ms granularity).
    let gap = Duration::from_millis(20);
    while !stop.load(Ordering::Relaxed) {
        let n = link.read(&mut tmp, gap)?;
        if n == 0 {
            if let Some(r) = slave.silence() {
                link.write_all(&r)?;
            }
            if reconfigure() {
                break;
            }
            continue;
        }
        for r in slave.receive(&tmp[..n]) {
            link.write_all(&r)?;
        }
    }
    Ok(slave.stats)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_reference_vectors() {
        // Read holding registers, slave 1, address 0, count 1: 01 03 00 00 00 01 84 0A
        assert_eq!(
            with_crc(vec![1, 3, 0, 0, 0, 1]),
            vec![1, 3, 0, 0, 0, 1, 0x84, 0x0A]
        );
        // "123456789" check value of CRC-16/MODBUS.
        assert_eq!(crc16(b"123456789"), 0x4B37);
        assert!(crc_ok(&[1, 3, 0, 0, 0, 1, 0x84, 0x0A]));
        assert!(!crc_ok(&[1, 3, 0, 0, 0, 1, 0x84, 0x0B]));
    }

    #[test]
    fn expected_lengths() {
        assert_eq!(expected_request_len(&[1]), None);
        assert_eq!(expected_request_len(&[1, 3]), Some(8));
        assert_eq!(expected_request_len(&[1, 16, 0, 0, 0, 2]), None);
        assert_eq!(expected_request_len(&[1, 16, 0, 0, 0, 2, 4]), Some(13));
        assert_eq!(expected_request_len(&[1, 0x2B]), None);
    }
}
