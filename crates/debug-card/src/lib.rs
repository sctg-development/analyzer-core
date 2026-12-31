//! Prepares the SD card that a technician uses to find a fault in an instrument on site.
//!
//! The release of a product holds a *debug image*: the normal system with measuring tools, but inert.
//! It has no SSH, no tunnel, no password and no key. This tool copies it and adds one folder of
//! settings for one intervention: the configuration of the customer, the key of the technician, a
//! tunnel, the network and a date of end. The card imports the folder at its first start.
//!
//! The original card of the customer stays untouched: putting it back ends the intervention.
//!
//! # Why only a folder
//!
//! The Linux partition is in ext4, which neither macOS nor Windows can write. The first partition is
//! in FAT, that a small library writes everywhere, without administrator rights nor mount.
//!
//! # Secrets
//!
//! The settings hold the tunnel token and the identity of the card. Nothing here prints one, not even
//! in an error: a message names a file, a field or a line, never a content.
//!
//! | Module | Role |
//! |---|---|
//! | [`redact`] | removes the secrets of the customer from a configuration |
//! | [`access`] | SSH keys and tunnel token |
//! | [`network`] | address of the card |
//! | [`expiry`] | end of the intervention |
//! | [`image`] | copies the image and writes the folder |
//! | [`prepare`] | the whole preparation |
//! | [`disk`] | writes the result on a card, after several refusals |

#![warn(missing_docs)]

pub mod access;
pub mod disk;
pub mod expiry;
pub mod image;
pub mod network;
pub mod prepare;
pub mod redact;

/// Error with a text for the technician.
///
/// Only a text: no caller has to tell the causes apart, a person reads them. It must never hold the
/// content of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(String);

impl Error {
    /// Creates an error from its text.
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

/// Result of the functions of this crate.
pub type Result<T> = std::result::Result<T, Error>;

/// Adds what was being done to an error of the system, such as "reading client.toml".
pub(crate) trait Context<T> {
    /// Replaces the error by "`action`: error".
    fn context(self, action: impl std::fmt::Display) -> Result<T>;
}

impl<T> Context<T> for std::io::Result<T> {
    fn context(self, action: impl std::fmt::Display) -> Result<T> {
        self.map_err(|e| Error(format!("{action}: {e}")))
    }
}
