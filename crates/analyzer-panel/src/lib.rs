//! Front panel common to the SCTG gas analyzers.
//!
//! An operator who knows one analyzer of the range must be able to read all the others, whatever
//! they measure and however they do it. This crate holds what must therefore be identical:
//!
//! * [`Panel`]: the state of an instrument, in words that depend on no measurement principle;
//! * [`History`]: the trend of the last hours;
//! * [`lcd`]: the same state on a 20x4 character display;
//! * [`assets`]: the same state in a web page, as a component that any site can include;
//! * `http` (feature): a small web server, for the products that have none.
//!
//! A product only fills a [`Panel`]. It cannot change the appearance, on purpose.
//!
//! # Three rules
//!
//! 1. **No value rather than a false one.** A channel in failure shows no concentration, even if
//!    the product still gives its last one: see [`Panel::new`].
//! 2. **Alarm and condition are two different things.** The alarm speaks of the gas, the
//!    condition of the instrument. A gas alarm on a healthy analyzer is not a failure.
//! 3. **Read only.** Nothing here can change a measurement.
//!
//! # Example
//!
//! ```
//! use analyzer_panel::{AlarmLevel, Channel, Condition, Identity, Panel, Text};
//!
//! let identity = Identity {
//!     model: "Demo".into(),
//!     principle: Text::new("Paper tape", "Bande de papier", "纸带法"),
//!     ..Identity::default()
//! };
//! let mut channel = Channel::new(1, "H2S", "ppm");
//! channel.value = Some(12.5);
//! channel.alarm = AlarmLevel::High;
//!
//! let panel = Panel::new(identity, vec![channel], vec![]);
//! assert_eq!(panel.alarm, AlarmLevel::High);
//! assert_eq!(panel.condition, Condition::Normal);
//! ```

#![warn(missing_docs)]

pub mod assets;
mod history;
#[cfg(feature = "http")]
pub mod http;
pub mod lcd;
mod model;

pub use history::{History, Point};
pub use model::{
    AlarmLevel, Channel, Condition, Detail, Identity, Lang, Message, Panel, SCHEMA, Text,
};
