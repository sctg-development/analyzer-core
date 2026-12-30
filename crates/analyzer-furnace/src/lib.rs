//! Remote control of the zirconium conversion furnace, an accessory of some installations.
//!
//! The furnace has its own controller, its own protections and its own panel. An analyzer is a
//! Modbus RTU master that reads it, sets it, stops it, and **asks** for a start. A person in front
//! of the furnace gives the start, or not: no function of this crate can heat anything alone.
//!
//! | Module | Role |
//! |---|---|
//! | [`protocol`] | registers, limits, frames and faults: what the furnace says |
//! | [`client`] | what to send next and what to believe, without any thread, port or clock |
//! | [`service`] | thread that joins the client to a serial port |
//! | [`simulation`] | furnace in memory, for the demonstrations and the tests |
//! | [`texts`] | page and menu of the furnace, the same on every analyzer of the range |
//! | [`messages`] | what the front panel tells the operator |
//!
//! The product keeps three things: the *factory* setting that makes the furnace exist at all, the
//! way to open its serial port, and its own screens, which draw [`texts::View`].
//!
//! # What protects the installation
//!
//! The safety is in the furnace, never here. This crate only takes care not to weaken it:
//!
//! * the furnace stops a heating started from the bus after 60 s of silence. The client reads it
//!   every second as long as the program lives, and does nothing else to keep it alive;
//! * a start is sent once. Without answer it is reported as such, never sent again later;
//! * a start that could not leave at once is forgotten: nobody expects it any more;
//! * after a lost link the last values disappear, instead of looking alive.

pub mod client;
pub mod messages;
pub mod protocol;
pub mod service;
pub mod simulation;
pub mod texts;

pub use client::{Client, Command, CommandReport, CommandResult, Link, Snapshot, SubmitError};
pub use protocol::{Fault, MAX_TARGET, Program, Refusal, Request, Settings, StartBlocker, Status};
pub use service::Furnace;
