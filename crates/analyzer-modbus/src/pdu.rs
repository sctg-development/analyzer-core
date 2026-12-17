//! Modbus application layer (PDU): request decoding, response / exception encoding.
//!
//! Transport independent: the same [`handle`] function serves Modbus RTU (serial) and
//! Modbus TCP. Supported function codes:
//!
//! | FC | Function | Limits |
//! |---|---|---|
//! | 1 | Read Coils | 1..2000 bits |
//! | 2 | Read Discrete Inputs (same data as coils unless the model separates them) | 1..2000 bits |
//! | 3 | Read Holding Registers | 1..125 registers |
//! | 4 | Read Input Registers (same data as holding registers unless the model separates them) | 1..125 registers |
//! | 5 | Write Single Coil (`FF00` = on, `0000` = off) | |
//! | 6 | Write Single Register | |
//! | 15 | Write Multiple Coils | 1..1968 bits |
//! | 16 | Write Multiple Registers | 1..123 registers |
//!
//! Exceptions: 01 illegal function, 02 illegal data address, 03 illegal data value,
//! 04 server device failure. The response to an exception is `FC | 0x80, code`.

/// Modbus exception codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exception {
    /// 01: function code not supported, or writes disabled.
    IllegalFunction = 1,
    /// 02: address outside a table, crossing a table boundary, or not writable.
    IllegalDataAddress = 2,
    /// 03: malformed request (quantity, byte count) or value rejected by validation.
    IllegalDataValue = 3,
    /// 04: the device could not apply a valid request (e.g. a settings file error).
    ServerDeviceFailure = 4,
}

/// Data behind the slave: the application implements this trait and the protocol layers
/// ([`handle`], [`crate::rtu`], [`crate::tcp`]) call it.
///
/// Addresses are the 0-based addresses found on the wire. An implementation returns an
/// [`Exception`] for anything it cannot serve; the protocol layer turns it into the matching
/// Modbus exception response. Implementations must be cheap and must not block: they run on
/// the transport threads.
///
/// Coils and discrete inputs share [`DataModel::read_bits`], and holding and input registers
/// share [`DataModel::read_registers`], unless the model overrides
/// [`DataModel::read_discrete_inputs`] / [`DataModel::read_input_registers`] to expose
/// separate read-only tables (the usual layout of measurement devices).
pub trait DataModel: Send + Sync {
    /// Coils (function codes 1 and, by default, 2).
    fn read_bits(&self, address: u16, count: u16) -> Result<Vec<bool>, Exception>;
    /// Holding registers (function code 3 and, by default, 4).
    fn read_registers(&self, address: u16, count: u16) -> Result<Vec<u16>, Exception>;
    /// Discrete inputs (function code 2). Defaults to the coil table.
    fn read_discrete_inputs(&self, address: u16, count: u16) -> Result<Vec<bool>, Exception> {
        self.read_bits(address, count)
    }
    /// Input registers (function code 4). Defaults to the holding-register table.
    fn read_input_registers(&self, address: u16, count: u16) -> Result<Vec<u16>, Exception> {
        self.read_registers(address, count)
    }
    /// Writes coils (function codes 5 and 15).
    fn write_bits(&self, address: u16, values: &[bool]) -> Result<(), Exception>;
    /// Writes holding registers (function codes 6 and 16).
    fn write_registers(&self, address: u16, values: &[u16]) -> Result<(), Exception>;
}

fn be16(b: &[u8], i: usize) -> u16 {
    u16::from_be_bytes([b[i], b[i + 1]])
}

fn exception(fc: u8, e: Exception) -> Vec<u8> {
    vec![fc | 0x80, e as u8]
}

fn pack_bits(bits: &[bool]) -> Vec<u8> {
    let mut out = vec![0u8; bits.len().div_ceil(8)];
    for (i, &b) in bits.iter().enumerate() {
        if b {
            out[i / 8] |= 1 << (i % 8);
        }
    }
    out
}

/// Processes one request PDU (function code + data) and returns the response PDU.
pub fn handle(pdu: &[u8], model: &dyn DataModel) -> Vec<u8> {
    let Some(&fc) = pdu.first() else {
        return exception(0, Exception::IllegalFunction);
    };
    match process(fc, pdu, model) {
        Ok(resp) => resp,
        Err(e) => exception(fc, e),
    }
}

fn process(fc: u8, pdu: &[u8], model: &dyn DataModel) -> Result<Vec<u8>, Exception> {
    use Exception::*;
    let need = |n: usize| {
        if pdu.len() < n {
            Err(IllegalDataValue)
        } else {
            Ok(())
        }
    };
    match fc {
        1 | 2 => {
            need(5)?;
            let (addr, count) = (be16(pdu, 1), be16(pdu, 3));
            if !(1..=2000).contains(&count) {
                return Err(IllegalDataValue);
            }
            let bits = if fc == 2 {
                model.read_discrete_inputs(addr, count)?
            } else {
                model.read_bits(addr, count)?
            };
            let packed = pack_bits(&bits);
            let mut out = vec![fc, packed.len() as u8];
            out.extend(packed);
            Ok(out)
        }
        3 | 4 => {
            need(5)?;
            let (addr, count) = (be16(pdu, 1), be16(pdu, 3));
            if !(1..=125).contains(&count) {
                return Err(IllegalDataValue);
            }
            let regs = if fc == 4 {
                model.read_input_registers(addr, count)?
            } else {
                model.read_registers(addr, count)?
            };
            let mut out = vec![fc, (regs.len() * 2) as u8];
            for r in regs {
                out.extend(r.to_be_bytes());
            }
            Ok(out)
        }
        5 => {
            need(5)?;
            let on = match be16(pdu, 3) {
                0xFF00 => true,
                0x0000 => false,
                _ => return Err(IllegalDataValue),
            };
            model.write_bits(be16(pdu, 1), &[on])?;
            Ok(pdu[..5].to_vec()) // echo
        }
        6 => {
            need(5)?;
            model.write_registers(be16(pdu, 1), &[be16(pdu, 3)])?;
            Ok(pdu[..5].to_vec()) // echo
        }
        15 => {
            need(6)?;
            let (addr, count, bytes) = (be16(pdu, 1), be16(pdu, 3), pdu[5] as usize);
            if !(1..=1968).contains(&count)
                || bytes != (count as usize).div_ceil(8)
                || pdu.len() < 6 + bytes
            {
                return Err(IllegalDataValue);
            }
            let bits: Vec<bool> = (0..count as usize)
                .map(|i| pdu[6 + i / 8] & (1 << (i % 8)) != 0)
                .collect();
            model.write_bits(addr, &bits)?;
            Ok(pdu[..5].to_vec())
        }
        16 => {
            need(6)?;
            let (addr, count, bytes) = (be16(pdu, 1), be16(pdu, 3), pdu[5] as usize);
            if !(1..=123).contains(&count) || bytes != count as usize * 2 || pdu.len() < 6 + bytes {
                return Err(IllegalDataValue);
            }
            let regs: Vec<u16> = (0..count as usize).map(|i| be16(pdu, 6 + 2 * i)).collect();
            model.write_registers(addr, &regs)?;
            Ok(pdu[..5].to_vec())
        }
        _ => Err(IllegalFunction),
    }
}

/// Request builders and response parsers — a minimal client used by the tests and handy
/// for diagnostics.
pub mod client {
    use super::{Exception, be16};

    pub fn read_bits(fc: u8, addr: u16, count: u16) -> Vec<u8> {
        let mut v = vec![fc];
        v.extend(addr.to_be_bytes());
        v.extend(count.to_be_bytes());
        v
    }

    pub fn read_registers(fc: u8, addr: u16, count: u16) -> Vec<u8> {
        read_bits(fc, addr, count)
    }

    pub fn write_coil(addr: u16, on: bool) -> Vec<u8> {
        let mut v = vec![5];
        v.extend(addr.to_be_bytes());
        v.extend(if on { [0xFF, 0x00] } else { [0, 0] });
        v
    }

    pub fn write_registers(addr: u16, values: &[u16]) -> Vec<u8> {
        let mut v = vec![16];
        v.extend(addr.to_be_bytes());
        v.extend((values.len() as u16).to_be_bytes());
        v.push((values.len() * 2) as u8);
        for x in values {
            v.extend(x.to_be_bytes());
        }
        v
    }

    fn check(resp: &[u8]) -> Result<(), u8> {
        match resp.first() {
            Some(fc) if fc & 0x80 != 0 => Err(*resp.get(1).unwrap_or(&0)),
            None => Err(0),
            _ => Ok(()),
        }
    }

    /// Registers of a FC 3/4 response, or the exception code.
    pub fn parse_registers(resp: &[u8]) -> Result<Vec<u16>, u8> {
        check(resp)?;
        let n = resp[1] as usize / 2;
        Ok((0..n).map(|i| be16(resp, 2 + 2 * i)).collect())
    }

    /// Bits of a FC 1/2 response (`count` first bits), or the exception code.
    pub fn parse_bits(resp: &[u8], count: usize) -> Result<Vec<bool>, u8> {
        check(resp)?;
        Ok((0..count)
            .map(|i| resp[2 + i / 8] & (1 << (i % 8)) != 0)
            .collect())
    }

    /// `Ok(())` for an echo / write response, or the exception code.
    pub fn parse_write(resp: &[u8]) -> Result<(), u8> {
        check(resp)
    }

    /// Exception code as an enum value (for assertions).
    pub fn exception_code(e: Exception) -> u8 {
        e as u8
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// 16 registers and 16 bits, writable.
    struct Mem {
        regs: Mutex<[u16; 16]>,
        bits: Mutex<[bool; 16]>,
    }

    impl DataModel for Mem {
        fn read_bits(&self, a: u16, n: u16) -> Result<Vec<bool>, Exception> {
            let b = self.bits.lock().unwrap();
            b.get(a as usize..(a + n) as usize)
                .map(|s| s.to_vec())
                .ok_or(Exception::IllegalDataAddress)
        }
        fn read_registers(&self, a: u16, n: u16) -> Result<Vec<u16>, Exception> {
            let r = self.regs.lock().unwrap();
            r.get(a as usize..(a + n) as usize)
                .map(|s| s.to_vec())
                .ok_or(Exception::IllegalDataAddress)
        }
        fn write_bits(&self, a: u16, v: &[bool]) -> Result<(), Exception> {
            let mut b = self.bits.lock().unwrap();
            b.get_mut(a as usize..a as usize + v.len())
                .ok_or(Exception::IllegalDataAddress)?
                .copy_from_slice(v);
            Ok(())
        }
        fn write_registers(&self, a: u16, v: &[u16]) -> Result<(), Exception> {
            let mut r = self.regs.lock().unwrap();
            r.get_mut(a as usize..a as usize + v.len())
                .ok_or(Exception::IllegalDataAddress)?
                .copy_from_slice(v);
            Ok(())
        }
    }

    fn mem() -> Mem {
        Mem {
            regs: Mutex::new(std::array::from_fn(|i| i as u16 * 0x101)),
            bits: Mutex::new([false; 16]),
        }
    }

    #[test]
    fn read_and_write_registers() {
        let m = mem();
        let r = handle(&client::read_registers(3, 2, 3), &m);
        assert_eq!(r, vec![3, 6, 0x02, 0x02, 0x03, 0x03, 0x04, 0x04]);
        assert_eq!(
            client::parse_registers(&r).unwrap(),
            vec![0x202, 0x303, 0x404]
        );
        let w = handle(&client::write_registers(1, &[7, 8]), &m);
        assert_eq!(w, vec![16, 0, 1, 0, 2]);
        assert_eq!(
            client::parse_registers(&handle(&client::read_registers(4, 1, 2), &m)).unwrap(),
            vec![7, 8]
        );
        // FC 6 echo.
        assert_eq!(
            handle(&[6, 0, 0, 0x12, 0x34], &m),
            vec![6, 0, 0, 0x12, 0x34]
        );
    }

    #[test]
    fn coils() {
        let m = mem();
        assert_eq!(
            handle(&client::write_coil(9, true), &m),
            vec![5, 0, 9, 0xFF, 0]
        );
        assert_eq!(
            client::parse_bits(&handle(&client::read_bits(1, 8, 3), &m), 3).unwrap(),
            vec![false, true, false]
        );
        // FC 15: bits 0..9 = 1010000011
        assert_eq!(
            handle(&[15, 0, 0, 0, 10, 2, 0b0000_0101, 0b10], &m),
            vec![15, 0, 0, 0, 10]
        );
        let b = client::parse_bits(&handle(&client::read_bits(2, 0, 10), &m), 10).unwrap();
        assert_eq!(
            b,
            vec![
                true, false, true, false, false, false, false, false, false, true
            ]
        );
        assert_eq!(handle(&[5, 0, 1, 0x12, 0x34], &m), vec![0x85, 3]);
    }

    #[test]
    fn exceptions() {
        let m = mem();
        assert_eq!(handle(&[0x2B, 0x0E], &m), vec![0xAB, 1]);
        assert_eq!(handle(&client::read_registers(3, 15, 2), &m), vec![0x83, 2]);
        assert_eq!(handle(&client::read_registers(3, 0, 0), &m), vec![0x83, 3]);
        assert_eq!(
            handle(&client::read_registers(3, 0, 126), &m),
            vec![0x83, 3]
        );
        assert_eq!(handle(&[16, 0, 0, 0, 2, 3, 0, 0, 0], &m), vec![0x90, 3]); // bad byte count
        assert_eq!(handle(&[3, 0], &m), vec![0x83, 3]); // truncated
    }
}
