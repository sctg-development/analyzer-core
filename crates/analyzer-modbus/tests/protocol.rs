// Copyright (c) 2025 Ronan LE MEILLAT, SCTG Development
// This file is part of the analyzer-core project and is licensed under the
// SCTG Development Non-Commercial License v1.0 (see LICENSE.md for details).

//! End-to-end behaviour of the Modbus core against an in-memory data model: every function
//! code, every exception path, RTU framing (CRC, partial frames, other slaves, broadcast) and
//! the TCP server (MBAP framing, several clients, shutdown).
//!
//! The device answers fieldbus masters that control or supervise a gas analyzer, so the
//! negative paths matter as much as the successful ones: a malformed request must produce the
//! right exception (or silence on RTU) and must never panic or corrupt the model.

use analyzer_modbus::pdu::client;
use analyzer_modbus::rtu::{
    self, RtuSlave, SerialLink, crc_ok, crc16, expected_request_len, with_crc,
};
use analyzer_modbus::tcp;
use analyzer_modbus::{DataModel, Exception, handle};
use std::io;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// 100 holding registers, 64 coils, plus separate read-only input registers / discrete inputs.
struct Memory {
    holding: Mutex<Vec<u16>>,
    coils: Mutex<Vec<bool>>,
}

impl Memory {
    fn new() -> Self {
        Self {
            holding: Mutex::new((0..100).collect()),
            coils: Mutex::new((0..64).map(|i| i % 3 == 0).collect()),
        }
    }
}

fn range(address: u16, count: u16, len: usize) -> Result<std::ops::Range<usize>, Exception> {
    let (a, c) = (address as usize, count as usize);
    if a + c > len {
        Err(Exception::IllegalDataAddress)
    } else {
        Ok(a..a + c)
    }
}

impl DataModel for Memory {
    fn read_bits(&self, address: u16, count: u16) -> Result<Vec<bool>, Exception> {
        let coils = self.coils.lock().unwrap();
        Ok(coils[range(address, count, coils.len())?].to_vec())
    }
    fn read_registers(&self, address: u16, count: u16) -> Result<Vec<u16>, Exception> {
        let regs = self.holding.lock().unwrap();
        Ok(regs[range(address, count, regs.len())?].to_vec())
    }
    // Separate read-only tables for FC 2 and FC 4.
    fn read_discrete_inputs(&self, address: u16, count: u16) -> Result<Vec<bool>, Exception> {
        range(address, count, 16)?;
        Ok((0..count).map(|i| (address + i) % 2 == 1).collect())
    }
    fn read_input_registers(&self, address: u16, count: u16) -> Result<Vec<u16>, Exception> {
        range(address, count, 8)?;
        Ok((0..count).map(|i| 1000 + address + i).collect())
    }
    fn write_bits(&self, address: u16, values: &[bool]) -> Result<(), Exception> {
        let mut coils = self.coils.lock().unwrap();
        let r = range(address, values.len() as u16, coils.len())?;
        coils[r].copy_from_slice(values);
        Ok(())
    }
    fn write_registers(&self, address: u16, values: &[u16]) -> Result<(), Exception> {
        if address == 90 {
            return Err(Exception::IllegalDataValue); // value rejected by validation
        }
        if address == 91 {
            return Err(Exception::ServerDeviceFailure); // the device could not apply it
        }
        let mut regs = self.holding.lock().unwrap();
        let r = range(address, values.len() as u16, regs.len())?;
        regs[r].copy_from_slice(values);
        Ok(())
    }
}

fn exception_of(resp: &[u8]) -> Option<(u8, u8)> {
    (resp.len() == 2 && resp[0] & 0x80 != 0).then(|| (resp[0] & 0x7F, resp[1]))
}

// ------------------------------------------------------------------------------------ PDU

#[test]
fn read_function_codes_use_the_matching_tables() {
    let m = Memory::new();
    let regs = client::parse_registers(&handle(&client::read_registers(3, 10, 3), &m)).unwrap();
    assert_eq!(regs, [10, 11, 12], "FC 3: holding registers");
    let inputs = client::parse_registers(&handle(&client::read_registers(4, 2, 2), &m)).unwrap();
    assert_eq!(
        inputs,
        [1002, 1003],
        "FC 4: input registers are a separate table"
    );

    let coils = client::parse_bits(&handle(&client::read_bits(1, 0, 6), &m), 6).unwrap();
    assert_eq!(coils, [true, false, false, true, false, false]);
    let discrete = client::parse_bits(&handle(&client::read_bits(2, 0, 4), &m), 4).unwrap();
    assert_eq!(
        discrete,
        [false, true, false, true],
        "FC 2: discrete inputs are separate"
    );
}

#[test]
fn default_models_share_one_table_for_both_function_codes() {
    struct Shared;
    impl DataModel for Shared {
        fn read_bits(&self, _: u16, c: u16) -> Result<Vec<bool>, Exception> {
            Ok(vec![true; c as usize])
        }
        fn read_registers(&self, _: u16, c: u16) -> Result<Vec<u16>, Exception> {
            Ok(vec![7; c as usize])
        }
        fn write_bits(&self, _: u16, _: &[bool]) -> Result<(), Exception> {
            Err(Exception::IllegalFunction)
        }
        fn write_registers(&self, _: u16, _: &[u16]) -> Result<(), Exception> {
            Err(Exception::IllegalFunction)
        }
    }
    let m = Shared;
    assert_eq!(
        client::parse_registers(&handle(&client::read_registers(4, 0, 2), &m)).unwrap(),
        [7, 7]
    );
    assert_eq!(
        client::parse_bits(&handle(&client::read_bits(2, 0, 3), &m), 3).unwrap(),
        [true; 3]
    );
    // Writes are refused by this model with exception 01 on every write function code.
    for pdu in [
        client::write_coil(0, true),
        client::write_registers(0, &[1]),
        vec![6, 0, 0, 0, 1],
        vec![15, 0, 0, 0, 1, 1, 1],
    ] {
        assert_eq!(
            exception_of(&handle(&pdu, &m)),
            Some((pdu[0], 1)),
            "{pdu:?}"
        );
    }
}

#[test]
fn write_function_codes_modify_the_model_and_echo_the_request() {
    let m = Memory::new();
    let resp = handle(&client::write_coil(1, true), &m);
    client::parse_write(&resp).unwrap();
    assert!(m.read_bits(1, 1).unwrap()[0]);
    client::parse_write(&handle(&client::write_coil(1, false), &m)).unwrap();
    assert!(!m.read_bits(1, 1).unwrap()[0]);

    client::parse_write(&handle(&[6, 0, 5, 0x12, 0x34], &m)).unwrap(); // FC 6
    assert_eq!(m.read_registers(5, 1).unwrap(), [0x1234]);

    let resp = handle(&client::write_registers(20, &[1, 2, 3]), &m); // FC 16
    client::parse_write(&resp).unwrap();
    assert_eq!(m.read_registers(20, 3).unwrap(), [1, 2, 3]);
    assert_eq!(
        &resp[1..5],
        &[0, 20, 0, 3],
        "response echoes address and quantity"
    );

    // FC 15: 10 coils starting at 8, bits 0, 2 and 9 set.
    let resp = handle(&[15, 0, 8, 0, 10, 2, 0b0000_0101, 0b0000_0010], &m);
    assert_eq!(&resp[..5], &[15, 0, 8, 0, 10]);
    let coils = m.read_bits(8, 10).unwrap();
    assert!(coils[0] && !coils[1] && coils[2] && coils[9]);
}

#[test]
fn malformed_requests_get_the_right_exception() {
    let m = Memory::new();
    let cases: Vec<(Vec<u8>, u8)> = vec![
        (vec![], 1),                               // empty request
        (vec![7], 1),                              // unsupported function
        (vec![3, 0, 0], 3),                        // truncated
        (client::read_registers(3, 0, 0), 3),      // zero quantity
        (client::read_registers(3, 0, 126), 3),    // above 125
        (client::read_registers(3, 99, 5), 2),     // beyond the table
        (client::read_bits(1, 0, 0), 3),           // zero coils
        (client::read_bits(1, 0, 2001), 3),        // above 2000
        (client::read_bits(1, 60, 10), 2),         // beyond the coil table
        (vec![5, 0, 0, 0x12, 0x34], 3),            // coil value must be FF00 / 0000
        (vec![15, 0, 0, 0, 8, 2, 0xFF, 0xFF], 3),  // wrong byte count
        (vec![15, 0, 0, 0, 0, 0], 3),              // zero quantity
        (vec![15, 0, 0, 0, 16, 2, 0xFF], 3),       // data shorter than announced
        (vec![16, 0, 0, 0, 2, 3, 0, 1, 0, 2], 3),  // byte count != 2 * quantity
        (vec![16, 0, 0, 0, 0, 0], 3),              // zero registers
        (vec![16, 0, 0, 0, 2, 4, 0, 1], 3),        // data shorter than announced
        (client::write_registers(90, &[1]), 3),    // model: value rejected
        (client::write_registers(91, &[1]), 4),    // model: device failure
        (client::write_registers(99, &[1, 2]), 2), // model: address
    ];
    for (pdu, code) in cases {
        let resp = handle(&pdu, &m);
        let fc = pdu.first().copied().unwrap_or(0);
        assert_eq!(
            exception_of(&resp),
            Some((fc, code)),
            "request {pdu:?} -> {resp:?}"
        );
    }
    // The failed writes left the model untouched.
    assert_eq!(m.read_registers(90, 2).unwrap(), [90, 91]);
}

#[test]
fn client_helpers_decode_responses_and_exceptions() {
    assert_eq!(
        client::parse_registers(&[3, 4, 0, 1, 0, 2]).unwrap(),
        [1, 2]
    );
    assert_eq!(client::parse_registers(&[0x83, 2]), Err(2));
    assert_eq!(
        client::parse_bits(&[1, 1, 0b101], 3).unwrap(),
        [true, false, true]
    );
    assert_eq!(client::parse_bits(&[0x81, 1], 3), Err(1));
    assert!(client::parse_write(&[5, 0, 0, 0xFF, 0]).is_ok());
    assert_eq!(client::parse_write(&[0x85, 3]), Err(3));
    assert_eq!(client::exception_code(Exception::IllegalFunction), 1);
    assert_eq!(client::exception_code(Exception::IllegalDataAddress), 2);
    assert_eq!(client::exception_code(Exception::IllegalDataValue), 3);
    assert_eq!(client::exception_code(Exception::ServerDeviceFailure), 4);
}

// ------------------------------------------------------------------------------------ RTU

fn rtu_request(addr: u8, pdu: Vec<u8>) -> Vec<u8> {
    let mut f = vec![addr];
    f.extend(pdu);
    with_crc(f)
}

#[test]
fn crc_helpers_and_expected_lengths() {
    let frame = with_crc(vec![1, 3, 0, 0, 0, 2]);
    assert!(crc_ok(&frame));
    let mut bad = frame.clone();
    bad[2] ^= 1;
    assert!(!crc_ok(&bad));
    assert_eq!(
        crc16(&[1, 3, 0, 0, 0, 2]),
        u16::from_le_bytes([frame[6], frame[7]])
    );
    assert_eq!(expected_request_len(&[]), None, "nothing received yet");
    assert_eq!(expected_request_len(&[1, 3]), Some(8));
    assert_eq!(expected_request_len(&[1, 16, 0, 0, 0, 2, 4]), Some(9 + 4));
    assert_eq!(
        expected_request_len(&[1, 16, 0]),
        None,
        "byte count not received yet"
    );
    assert_eq!(
        expected_request_len(&[1, 99]),
        None,
        "unknown function: wait for silence"
    );
}

#[test]
fn rtu_slave_answers_only_valid_frames_addressed_to_it() {
    let m = Memory::new();
    let mut slave = RtuSlave::new(&m, 5);

    // A request delivered in three chunks (the UART may split it anywhere).
    let req = rtu_request(5, client::read_registers(3, 0, 2));
    assert!(slave.receive(&req[..3]).is_empty());
    assert!(slave.receive(&req[3..6]).is_empty());
    let out = slave.receive(&req[6..]);
    assert_eq!(out.len(), 1);
    assert!(crc_ok(&out[0]));
    assert_eq!(out[0][0], 5);
    assert_eq!(
        client::parse_registers(&out[0][1..out[0].len() - 2]).unwrap(),
        [0, 1]
    );

    // Two requests back to back in one read.
    let mut two = rtu_request(5, client::read_registers(3, 0, 1));
    two.extend(rtu_request(5, client::read_registers(3, 1, 1)));
    assert_eq!(slave.receive(&two).len(), 2);

    // Wrong CRC: silence. Other slave: silence. Broadcast: executed, never answered.
    let mut corrupt = rtu_request(5, client::read_registers(3, 0, 1));
    corrupt[3] ^= 0xFF;
    assert!(slave.receive(&corrupt).is_empty());
    assert!(
        slave
            .receive(&rtu_request(9, client::read_registers(3, 0, 1)))
            .is_empty()
    );
    assert!(
        slave
            .receive(&rtu_request(0, client::write_registers(30, &[77])))
            .is_empty()
    );
    assert_eq!(
        m.read_registers(30, 1).unwrap(),
        [77],
        "broadcast write was applied"
    );

    assert_eq!(slave.stats.crc_errors, 1);
    assert_eq!(slave.stats.other_slave, 1);
    assert_eq!(slave.stats.responses, 3);
    assert_eq!(slave.stats.frames, 6);
}

#[test]
fn rtu_slave_resynchronises_after_noise_and_handles_unknown_functions() {
    let m = Memory::new();
    let mut slave = RtuSlave::new(&m, 5);

    // Incomplete frame, then silence: discarded, the next frame is understood.
    let req = rtu_request(5, client::read_registers(3, 0, 1));
    assert!(slave.receive(&req[..4]).is_empty());
    assert!(slave.silence().is_none());
    assert_eq!(slave.receive(&req).len(), 1);

    // Garbage longer than any frame is dropped.
    assert!(slave.receive(&[0xFF; 300]).is_empty());
    assert_eq!(slave.receive(&req).len(), 1);

    // An unknown function code has no known length: it is answered after the silence,
    // with exception 01, when its CRC is valid.
    let unknown = rtu_request(5, vec![0x2B, 0x0E, 0x01]);
    assert!(slave.receive(&unknown).is_empty());
    let resp = slave.silence().expect("answered at the silence");
    assert_eq!(exception_of(&resp[1..resp.len() - 2]), Some((0x2B, 1)));
    // Too short to be a frame: nothing.
    assert!(slave.receive(&[5, 0x2B]).is_empty());
    assert!(slave.silence().is_none());
}

/// In-memory serial link: serves the scripted reads, then reports silence.
struct ScriptedLink {
    reads: Vec<Vec<u8>>,
    written: Arc<Mutex<Vec<Vec<u8>>>>,
    stop: Arc<AtomicBool>,
    fail_write: bool,
}

impl SerialLink for ScriptedLink {
    fn read(&mut self, buf: &mut [u8], _timeout: Duration) -> io::Result<usize> {
        if self.reads.is_empty() {
            self.stop.store(true, Ordering::Relaxed);
            return Ok(0);
        }
        let chunk = self.reads.remove(0);
        buf[..chunk.len()].copy_from_slice(&chunk);
        Ok(chunk.len())
    }
    fn write_all(&mut self, data: &[u8]) -> io::Result<()> {
        if self.fail_write {
            return Err(io::Error::other("transmitter failure"));
        }
        self.written.lock().unwrap().push(data.to_vec());
        Ok(())
    }
}

#[test]
fn serve_loop_answers_requests_and_stops_on_the_flag() {
    let m = Memory::new();
    let stop = Arc::new(AtomicBool::new(false));
    let written = Arc::new(Mutex::new(Vec::new()));
    let mut link = ScriptedLink {
        reads: vec![
            rtu_request(5, client::read_registers(3, 0, 2)),
            rtu_request(5, vec![0x2B, 0x0E, 0x01]), // answered at the following silence
        ],
        written: written.clone(),
        stop: stop.clone(),
        fail_write: false,
    };
    let stats = rtu::serve(&mut link, &m, 5, &stop, &|| false).unwrap();
    assert_eq!(stats.responses, 2);
    assert_eq!(written.lock().unwrap().len(), 2);
}

#[test]
fn serve_loop_returns_when_reconfiguration_is_requested_and_reports_link_errors() {
    let m = Memory::new();
    let stop = Arc::new(AtomicBool::new(false));
    let mut link = ScriptedLink {
        reads: vec![],
        written: Arc::new(Mutex::new(Vec::new())),
        stop: Arc::new(AtomicBool::new(false)),
        fail_write: false,
    };
    // Silence + reconfigure: the loop ends without needing the stop flag.
    assert!(rtu::serve(&mut link, &m, 5, &stop, &|| true).is_ok());

    let mut failing = ScriptedLink {
        reads: vec![rtu_request(5, client::read_registers(3, 0, 1))],
        written: Arc::new(Mutex::new(Vec::new())),
        stop: stop.clone(),
        fail_write: true,
    };
    assert!(rtu::serve(&mut failing, &m, 5, &stop, &|| false).is_err());
}

// ------------------------------------------------------------------------------------ TCP

fn server() -> (SocketAddr, Arc<AtomicBool>, std::thread::JoinHandle<()>) {
    let stop = Arc::new(AtomicBool::new(false));
    let (addr, handle) = tcp::start("127.0.0.1:0", Arc::new(Memory::new()), stop.clone()).unwrap();
    (addr, stop, handle)
}

#[test]
fn tcp_server_serves_reads_writes_and_exceptions() {
    let (addr, stop, handle) = server();
    let mut c = tcp::Client::connect(addr).unwrap();
    let regs =
        client::parse_registers(&c.request(&client::read_registers(3, 4, 3)).unwrap()).unwrap();
    assert_eq!(regs, [4, 5, 6]);
    client::parse_write(&c.request(&client::write_registers(40, &[9, 8])).unwrap()).unwrap();
    let back =
        client::parse_registers(&c.request(&client::read_registers(3, 40, 2)).unwrap()).unwrap();
    assert_eq!(back, [9, 8]);
    let resp = c.request(&client::read_registers(3, 99, 5)).unwrap();
    assert_eq!(exception_of(&resp), Some((3, 2)));

    // A second client sees the first one's write (one shared model).
    let mut c2 = tcp::Client::connect(addr).unwrap();
    let seen =
        client::parse_registers(&c2.request(&client::read_registers(3, 40, 1)).unwrap()).unwrap();
    assert_eq!(seen, [9]);

    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
}

#[test]
fn tcp_server_drops_clients_that_send_a_malformed_header() {
    use std::io::{Read, Write};
    let (addr, stop, handle) = server();
    // Protocol id 1 is not Modbus: the connection is closed without an answer.
    let mut s = std::net::TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    s.write_all(&[0, 1, 0, 1, 0, 6, 1, 3, 0, 0, 0, 1]).unwrap();
    let mut buf = [0u8; 16];
    assert_eq!(
        s.read(&mut buf).unwrap_or(0),
        0,
        "no response, connection closed"
    );
    // Length field out of range.
    let mut s = std::net::TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    s.write_all(&[0, 1, 0, 0, 0, 0, 1]).unwrap();
    assert_eq!(s.read(&mut buf).unwrap_or(0), 0);
    // The server is still healthy for well-behaved clients.
    let mut c = tcp::Client::connect(addr).unwrap();
    assert!(c.request(&client::read_registers(3, 0, 1)).is_ok());
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
}

#[test]
fn tcp_server_limits_the_number_of_simultaneous_clients() {
    let (addr, stop, handle) = server();
    let mut accepted = Vec::new();
    for _ in 0..tcp::MAX_CLIENTS {
        let mut c = tcp::Client::connect(addr).unwrap();
        assert!(c.request(&client::read_registers(3, 0, 1)).is_ok());
        accepted.push(c);
    }
    // One more: the TCP handshake succeeds but the server closes the connection at once.
    let mut extra = tcp::Client::connect(addr).unwrap();
    assert!(extra.request(&client::read_registers(3, 0, 1)).is_err());
    drop(accepted);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
}

#[test]
fn tcp_binding_an_unusable_address_is_an_error() {
    let stop = Arc::new(AtomicBool::new(false));
    assert!(tcp::start("256.0.0.1:1", Arc::new(Memory::new()), stop).is_err());
}
