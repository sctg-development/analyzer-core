//! Modbus slave core shared by the SCTG gas analyzers.
//!
//! The crate is deliberately small and free of any product knowledge: it only knows the
//! Modbus protocol. A product plugs its data in by implementing [`pdu::DataModel`].
//!
//! Layers:
//! * [`pdu`] — function codes and exceptions, transport independent;
//! * [`rtu`] — serial framing (CRC, frame assembly robust to Linux timing, RS-485 direction);
//! * [`tcp`] — MBAP framing, one thread per client.
//!
//! The implementation is synchronous (plain threads): it needs no async runtime, which keeps
//! it usable on a small embedded Linux target. An application built on an async runtime
//! calls it from a blocking task.
//!
//! The crate is developed to the same SIL expectations as the analyzers: line coverage is
//! gated at 80 % in CI.

pub mod pdu;
pub mod rtu;
pub mod tcp;

pub use pdu::{DataModel, Exception, handle};
