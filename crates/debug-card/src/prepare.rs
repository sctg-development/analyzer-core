//! The whole preparation of a card, from the files of the technician to the image to write.
//!
//! The time is an argument and nothing is printed: a test can then compare a complete result.

use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::access::{self, HostIdentity};
use crate::image::{self, SettingsFile};
use crate::network::Network;
use crate::redact::{self, Format};
use crate::{Context, Error, Result, expiry};

/// Largest file taken from the instrument. The real ones are a thousand times smaller: more means a
/// wrong folder.
const MAX_FILE: u64 = 10 << 20;

/// What the technician asks.
#[derive(Debug, Clone)]
pub struct Request {
    /// Debug image of the release, compressed or not.
    pub image: PathBuf,
    /// Configuration copied from the instrument.
    pub config: PathBuf,
    /// Folder of data copied from the instrument, such as its calibration tables.
    pub data: Option<PathBuf>,
    /// Fields that look like a secret and are none. In the configuration only.
    pub keep_fields: Vec<String>,
    /// SSH public key of the technician.
    pub ssh_key: PathBuf,
    /// File with the token of the tunnel.
    pub tunnel: Option<PathBuf>,
    /// Also open SSH to the network of the site, for a technician who is there.
    pub lan: bool,
    /// Address of the card.
    pub network: Network,
    /// The card closes after this time.
    pub expires: Duration,
    /// Image to create.
    pub output: PathBuf,
}

/// What was done, for the technician. Holds no secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// Secrets replaced: file and field.
    pub replaced: Vec<String>,
    /// Files of the data folder that were left out.
    pub skipped: Vec<String>,
    /// Fingerprint of the card.
    pub fingerprint: String,
    /// File to give to SSH so that it recognizes the card.
    pub known_hosts: PathBuf,
    /// End of the intervention, in seconds since 1970.
    pub expires: u64,
}

/// Prepares a card.
///
/// Everything is checked before the output exists. An output that could not be finished is erased: it
/// may already hold secrets.
///
/// # Errors
///
/// A file cannot be read or is not what it should be, nobody could enter the card, or the output exists.
pub fn prepare(request: &Request, now: SystemTime) -> Result<Report> {
    // The first check, because it is about the whole request and not about one file.
    if request.tunnel.is_none() && !request.lan {
        return Err(Error::new(
            "nobody could enter this card: give a tunnel, or allow the network of the site",
        ));
    }
    let mut files: Vec<SettingsFile> = Vec::new();
    let mut replaced = Vec::new();
    let mut skipped = Vec::new();

    // The small files before the long copy: a mistake is told within a second.
    let key = access::authorized_key(&read(&request.ssh_key)?).context_file(&request.ssh_key)?;
    files.push(("authorized_keys".into(), key.into()));
    if let Some(path) = &request.tunnel {
        let token = access::tunnel_token(&read(path)?).context_file(path)?;
        files.push(("tunnel-token".into(), token.into()));
    }
    // New for each card, never read from a file: two cards must not be taken for each other.
    let identity = HostIdentity::generate()?;
    files.push((
        "ssh_host_ed25519_key".into(),
        identity.private.clone().into(),
    ));
    files.push((
        "ssh_host_ed25519_key.pub".into(),
        format!("{}\n", identity.public).into(),
    ));
    // Without this file, the card asks the network for its address.
    if let Network::Static(address) = &request.network {
        files.push(("network.nmconnection".into(), address.connection().into()));
    }

    let format = Format::of(&request.config)
        .ok_or_else(|| Error::new("the configuration must be a .toml, .yaml or .json file"))?;
    let config = redact::redact(&read(&request.config)?, format, &request.keep_fields)
        .context_file(&request.config)?;
    // The name of the file first: the data folder has its own list.
    replaced.extend(
        config
            .fields
            .iter()
            .map(|field| format!("{}: {field}", file_name(&request.config))),
    );
    // One name whatever the product: the script of the product knows what to do with it.
    files.push(("config".into(), config.text.into()));
    if let Some(folder) = &request.data {
        collect(folder, "", &mut files, &mut replaced, &mut skipped)?;
    }

    // From the clock of this computer. The card compares it with its own.
    let expires = expiry::seconds(now + request.expires);
    // One value by line, only letters and digits: the script of the card refuses anything else.
    let settings = format!(
        "{}\ncreated={}\nexpires={expires}\nlan={}\n",
        image::FORMAT,
        expiry::seconds(now),
        if request.lan { "yes" } else { "no" }
    );
    files.push(("settings".into(), settings.into()));

    let known_hosts = with_suffix(&request.output, ".known_hosts");
    // First, although it is useful last: a former file must not be replaced by the one of another card.
    let mut hosts = create(&known_hosts)?;
    let result = create(&request.output).and_then(|mut target| {
        let done = image::copy(&request.image, &mut target)
            .and_then(|()| image::write_settings(&mut target, &files))
            .and_then(|()| target.sync_all().context("writing the image"));
        if done.is_err() {
            // Closed first: Windows does not erase an open file.
            drop(target);
            let _ = fs::remove_file(&request.output);
        }
        done
    });
    let result = result.and_then(|()| {
        use std::io::Write;
        hosts
            .write_all(identity.known_hosts().as_bytes())
            .context("writing the identity of the card")
    });
    if result.is_err() {
        drop(hosts);
        let _ = fs::remove_file(&known_hosts);
    }
    result?;
    Ok(Report {
        replaced,
        skipped,
        fingerprint: identity.fingerprint,
        known_hosts,
        expires,
    })
}

/// Takes the files of a data folder that this tool can read, hence clean, and names the others.
///
/// Records and logs are left out: they are useful on the desk of the technician, not on the card, and
/// nobody can say what they hold.
fn collect(
    folder: &Path,
    below: &str,
    files: &mut Vec<SettingsFile>,
    replaced: &mut Vec<String>,
    skipped: &mut Vec<String>,
) -> Result<()> {
    let action = || format!("reading {}", folder.display());
    let mut entries = fs::read_dir(folder)
        .and_then(|entries| entries.collect::<std::io::Result<Vec<_>>>())
        .context(action())?;
    // The order of a folder depends on the system: two runs must give the same report.
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let name = format!("{below}{}", entry.file_name().to_string_lossy());
        // Not followed when it is a link: it could lead anywhere on the computer of the technician.
        let kind = entry.file_type().context(action())?;
        let format = Format::of(&entry.path());
        if kind.is_dir() {
            collect(&entry.path(), &format!("{name}/"), files, replaced, skipped)?;
        } else if let (true, Some(format)) = (kind.is_file(), format) {
            let clean =
                redact::redact(&read(&entry.path())?, format, &[]).context_file(&entry.path())?;
            replaced.extend(clean.fields.iter().map(|field| format!("{name}: {field}")));
            files.push((format!("data/{name}"), clean.text.into()));
        } else {
            skipped.push(name);
        }
    }
    Ok(())
}

/// Reads a text file of a reasonable size.
fn read(path: &Path) -> Result<String> {
    let action = format!("reading {}", path.display());
    if fs::metadata(path).context(&action)?.len() > MAX_FILE {
        // Read before any check of the content: a disk image given by mistake would fill the memory.
        return Err(Error::new(format!(
            "{action}: too large, this is probably another file"
        )));
    }
    // Its own message: the one of the system would say nothing useful.
    String::from_utf8(fs::read(path).context(&action)?)
        .map_err(|_| Error::new(format!("{action}: not a text file")))
}

/// Creates a file that only its owner can read, and never replaces one.
fn create(path: &Path) -> Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
        .open(path)
        .context(format!("creating {}", path.display()))
}

/// Name of a file without its folder, for a message.
fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// Adds a suffix after the whole name: `card.img` gives `card.img.known_hosts`.
fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

/// Says which file an error is about.
trait ContextFile<T> {
    /// Adds the name of the file before the message.
    fn context_file(self, path: &Path) -> Result<T>;
}

impl<T> ContextFile<T> for Result<T> {
    fn context_file(self, path: &Path) -> Result<T> {
        self.map_err(|e| Error::new(format!("{}: {e}", path.display())))
    }
}
