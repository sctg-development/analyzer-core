//! Who can enter the card, and how the technician recognizes it.
//!
//! Only by SSH with the key of the technician, without any password. The identity of the card is made
//! here and not on the card: its public half is then known before the first connection, and nobody
//! between the two can take its place.

use ssh_key::{LineEnding, PrivateKey, PublicKey, private::Ed25519Keypair};

use crate::{Error, Result};

/// Name under which the identity of the card is written in the file for SSH. The real address changes
/// with each intervention, this name does not.
pub const HOST_ALIAS: &str = "debug-card";

/// SSH identity of one card. Its private half has no printable form, on purpose.
pub struct HostIdentity {
    /// For the card only.
    pub(crate) private: String,
    /// Public half, as in a `.pub` file.
    pub public: String,
    /// SHA-256 fingerprint, as OpenSSH shows it.
    pub fingerprint: String,
}

impl HostIdentity {
    /// Makes a new identity.
    ///
    /// # Errors
    ///
    /// The system gives no random numbers.
    pub fn generate() -> Result<Self> {
        let mut seed = [0u8; 32];
        getrandom::fill(&mut seed).map_err(|_| Error::new("the system gives no random numbers"))?;
        let pair = Ed25519Keypair::from_seed(&seed);
        // The library erases the pair itself.
        seed.fill(0);
        let failed = |_| Error::new("the identity of the card could not be made");
        let key = PrivateKey::new(pair.into(), HOST_ALIAS).map_err(failed)?;
        Ok(Self {
            private: key.to_openssh(LineEnding::LF).map_err(failed)?.to_string(),
            public: key.public_key().to_openssh().map_err(failed)?,
            fingerprint: key.fingerprint(Default::default()).to_string(),
        })
    }

    /// Line for a `known_hosts` file.
    pub fn known_hosts(&self) -> String {
        format!("{HOST_ALIAS} {}\n", self.public)
    }
}

/// Checks the public key of the technician and gives its line for the card.
///
/// # Errors
///
/// Not exactly one public key. A private key given by mistake is refused with a message of its own.
pub fn authorized_key(text: &str) -> Result<String> {
    if text.contains("PRIVATE KEY") {
        return Err(Error::new(
            "this is a PRIVATE key: give the file that ends with .pub, and never lend this one",
        ));
    }
    let mut lines = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'));
    // One card, one technician: a second line would open the card to somebody else unnoticed.
    let (Some(line), None) = (lines.next(), lines.next()) else {
        return Err(Error::new("exactly one SSH public key is expected"));
    };
    let key = PublicKey::from_openssh(line).map_err(|_| Error::new("not an SSH public key"))?;
    // Written again from the key: options before it, such as a command, are not accepted.
    key.to_openssh()
        .map(|line| line + "\n")
        .map_err(|_| Error::new("not an SSH public key"))
}

/// Checks the shape of a tunnel token.
///
/// Cloudflare shows it inside a command to copy: the whole command is the usual mistake.
///
/// # Errors
///
/// Not a token. The message does not show it.
pub fn tunnel_token(text: &str) -> Result<String> {
    let token = text.trim();
    // Base64 of a JSON object, which always starts with these letters.
    let shape = token.starts_with("eyJ")
        && (60..=2000).contains(&token.len())
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+/=-_".contains(&b));
    if !shape {
        return Err(Error::new(
            "not a tunnel token: the file must only hold the long word that starts with eyJ, without the command around it",
        ));
    }
    Ok(token.into())
}
