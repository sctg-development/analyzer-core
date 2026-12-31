//! Writes a prepared image on a card.
//!
//! The only part of the tool that can destroy something: a wrong name erases another disk. Hence four
//! protections, from the most to the least automatic: only a removable or external disk of an ordinary
//! card size, never the one of the running system, nothing mounted, and the name of the disk typed again.
//!
//! Not on Windows: it only lets a program write on a disk after locking its volumes, which needs code
//! that could not be tested. Raspberry Pi Imager does it (*Use custom*).

use std::fs::{File, OpenOptions};
use std::io::{BufRead, Read, Seek, Write};
use std::path::Path;
use std::process::Command;

use crate::image::{CHUNK, fill};
use crate::{Context, Error, Result};

/// Larger than any card for this use: a bigger external disk is probably a backup.
const MAX_SIZE: u64 = 256_000_000_000;

/// What the system says about a disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Disk {
    /// Short name, such as `disk4` or `sdb`.
    pub name: String,
    /// Bytes.
    pub size: u64,
    /// A whole disk, not one of its partitions.
    pub whole: bool,
    /// A card, or a disk outside the computer.
    pub external: bool,
    /// Holds the running system.
    pub system: bool,
    /// Something of it is in use.
    pub mounted: bool,
}

impl Disk {
    /// Refuses a disk that is probably not the card.
    ///
    /// # Errors
    ///
    /// The reason, for the technician.
    pub fn check(&self, image: u64) -> Result<()> {
        let refuse = |why: &str| {
            Err(Error::new(format!(
                "{}: {why}. Nothing was written",
                self.name
            )))
        };
        if self.system {
            return refuse("this disk holds the running system");
        }
        if !self.whole {
            return refuse("this is a part of a disk, give the whole disk");
        }
        if !self.external {
            return refuse("this disk is inside the computer");
        }
        if self.size > MAX_SIZE {
            return refuse("too large to be a card for this use");
        }
        if self.size < image {
            return refuse("smaller than the image");
        }
        Ok(())
    }

    /// Reads the answers of `diskutil info -plist` (macOS), for the disk and for `/`.
    ///
    /// # Errors
    ///
    /// Not the expected answer: a disk that is not understood is never written.
    pub fn from_diskutil(disk: &[u8], root: &[u8]) -> Result<Self> {
        let error = || Error::new("diskutil gave an unknown answer");
        let read = |bytes| plist::from_bytes::<plist::Dictionary>(bytes).map_err(|_| error());
        let (disk, root) = (read(disk)?, read(root)?);
        let flag = |name: &str| disk.get(name).and_then(plist::Value::as_boolean);
        let text = |from: &plist::Dictionary, name: &str| {
            from.get(name)
                .and_then(plist::Value::as_string)
                .map(String::from)
        };
        let name = text(&disk, "DeviceIdentifier").ok_or_else(error)?;
        // The system is on a virtual disk (APFS), made from partitions of real ones.
        let mut used = vec![text(&root, "ParentWholeDisk").ok_or_else(error)?];
        for store in root
            .get("APFSPhysicalStores")
            .and_then(plist::Value::as_array)
            .into_iter()
            .flatten()
        {
            used.extend(
                store
                    .as_dictionary()
                    .and_then(|s| text(s, "APFSPhysicalStore")),
            );
        }
        let system = used.iter().any(|part| {
            // disk1 holds disk1s2, not disk10.
            part.strip_prefix(&name)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('s'))
        });
        Ok(Self {
            // The name of this field depends on the version of macOS.
            size: disk
                .get("TotalSize")
                .or_else(|| disk.get("Size"))
                .and_then(plist::Value::as_unsigned_integer)
                .ok_or_else(error)?,
            whole: flag("WholeDisk").ok_or_else(error)?,
            // A built-in card reader is "internal" with a removable media.
            external: !flag("Internal").ok_or_else(error)?
                || flag("RemovableMedia").unwrap_or(false),
            system,
            // Volumes are closed by diskutil itself, after the confirmation.
            mounted: false,
            name,
        })
    }

    /// Reads the answer of `lsblk --json --bytes --output NAME,TYPE,SIZE,RM,HOTPLUG,MOUNTPOINTS` (Linux).
    ///
    /// # Errors
    ///
    /// Not the expected answer.
    pub fn from_lsblk(json: &[u8]) -> Result<Self> {
        /// Everything mounted on a disk, also through its partitions, encryption or volumes.
        fn mounts(node: &serde_json::Value, found: &mut Vec<String>) {
            let list = |name: &str| node[name].as_array().cloned().unwrap_or_default();
            // A partition that is not mounted has an empty value in this list.
            found.extend(
                list("mountpoints")
                    .iter()
                    .filter_map(|m| m.as_str().map(String::from)),
            );
            list("children")
                .iter()
                .for_each(|child| mounts(child, found));
        }
        let error = || Error::new("lsblk gave an unknown answer");
        let json: serde_json::Value = serde_json::from_slice(json).map_err(|_| error())?;
        // The question was about one disk: there is one answer.
        let disk = &json["blockdevices"][0];
        let mut used = Vec::new();
        mounts(disk, &mut used);
        Ok(Self {
            name: disk["name"].as_str().ok_or_else(error)?.into(),
            size: disk["size"].as_u64().ok_or_else(error)?,
            whole: disk["type"].as_str().ok_or_else(error)? == "disk",
            external: disk["rm"].as_bool().ok_or_else(error)?
                || disk["hotplug"].as_bool().unwrap_or(false),
            // Also folders that a system may have on another disk: losing them is as bad.
            system: used.iter().any(|m| {
                ["/", "/boot", "/usr", "/var", "/home", "[SWAP]"].contains(&m.as_str())
                    || m.starts_with("/boot/")
            }),
            mounted: !used.is_empty(),
        })
    }

    /// Asks the system about a disk.
    ///
    /// # Errors
    ///
    /// Unknown disk, or a system on which this tool does not write.
    pub fn find(device: &Path) -> Result<Self> {
        let name = device.to_string_lossy();
        // Chosen while the program runs, not when it is compiled: the two readings are tested everywhere.
        if cfg!(target_os = "macos") {
            Self::from_diskutil(
                &run("diskutil", &["info", "-plist", &name])?,
                &run("diskutil", &["info", "-plist", "/"])?,
            )
        } else if cfg!(target_os = "linux") {
            Self::from_lsblk(&run(
                "lsblk",
                &[
                    "--json",
                    "--bytes",
                    "--output",
                    "NAME,TYPE,SIZE,RM,HOTPLUG,MOUNTPOINTS",
                    &name,
                ],
            )?)
        } else {
            Err(Error::new(
                "this tool does not write a card on this system: use Raspberry Pi Imager, \"Use custom\"",
            ))
        }
    }
}

/// Runs a program of the system and gives its answer.
fn run(program: &str, arguments: &[&str]) -> Result<Vec<u8>> {
    let output = Command::new(program)
        .args(arguments)
        .output()
        .context(program)?;
    // Without its own message, which speaks of its options and not of the card.
    if !output.status.success() {
        return Err(Error::new(format!(
            "{program} refused {}",
            arguments.last().unwrap_or(&"")
        )));
    }
    Ok(output.stdout)
}

/// Asks the technician to type the name of the disk. Anything else stops.
///
/// Not a "yes": the fingers answer it before the eyes have read the name.
///
/// # Errors
///
/// Another answer, or no answer.
pub fn confirm(disk: &Disk, answers: &mut impl BufRead, messages: &mut impl Write) -> Result<()> {
    let expected = format!("ERASE {}", disk.name);
    // The size is what a person recognizes: a card is not a disk of 2000 GB.
    let gigabytes = disk.size / 1_000_000_000;
    let asked = write!(
        messages,
        "Everything on {} ({gigabytes} GB) will be lost.\nType {expected} to continue: ",
        disk.name
    )
    .and_then(|()| messages.flush());
    let mut answer = String::new();
    asked
        .and_then(|()| answers.read_line(&mut answer))
        .context("asking for the confirmation")?;
    if answer.trim() != expected {
        return Err(Error::new("not confirmed: nothing was written"));
    }
    Ok(())
}

/// Copies an image on a disk, then reads it again and compares: a worn card accepts everything.
///
/// Whole blocks only, because a raw disk refuses another size. The end is completed with zeros.
///
/// # Errors
///
/// A write or a read fails, or the card does not give back what it received.
pub fn write(
    image: &mut (impl Read + Seek),
    device: &mut (impl Read + Write + Seek),
) -> Result<()> {
    /// Largest usual sector.
    const SECTOR: usize = 4096;
    let (mut source, mut copy) = (vec![0u8; CHUNK], vec![0u8; CHUNK]);
    // First everything is written, then everything is read: a block that is read at once may come from a
    // memory of the reader and not from the card.
    for check in [false, true] {
        image.rewind().context("reading the image")?;
        device.rewind().context("reading the card")?;
        loop {
            let n = fill(image, &mut source).context("reading the image")?;
            if n == 0 {
                break;
            }
            // What follows the image in its last block must not come from the previous copy.
            let whole = n.next_multiple_of(SECTOR);
            source[n..whole].fill(0);
            if check {
                device
                    .read_exact(&mut copy[..whole])
                    .context("reading the card again")?;
                if copy[..whole] != source[..whole] {
                    return Err(Error::new(
                        "the card does not give back what was written: use another one",
                    ));
                }
            } else {
                device
                    .write_all(&source[..whole])
                    .context("writing the card")?;
            }
        }
        device.flush().context("writing the card")?;
    }
    Ok(())
}

/// Checks, confirms, then writes `image` on the disk `device`.
///
/// # Errors
///
/// See [`Disk::check`], [`confirm`] and [`write`].
pub fn write_card(
    image: &Path,
    device: &Path,
    answers: &mut impl BufRead,
    messages: &mut impl Write,
) -> Result<()> {
    let mut source = File::open(image).context(format!("opening {}", image.display()))?;
    let size = source.metadata().context("reading the image")?.len();
    let disk = Disk::find(device)?;
    // Before the question: a person who is asked expects that "yes" is possible.
    disk.check(size)?;
    if disk.mounted {
        return Err(Error::new(format!(
            "{} is in use: unmount it first. Nothing was written",
            disk.name
        )));
    }
    confirm(&disk, answers, messages)?;
    // The raw device of macOS is about ten times faster than the other one.
    let path = if cfg!(target_os = "macos") {
        run("diskutil", &["unmountDisk", &disk.name])?;
        format!("/dev/r{}", disk.name)
    } else {
        format!("/dev/{}", disk.name)
    };
    let mut target = OpenOptions::new()
        .read(true)
        .write(true)
        .open(&path)
        .context(format!(
            "opening {path}, which needs the rights of the administrator"
        ))?;
    write(&mut source, &mut target)?;
    target.sync_all().context("writing the card")
}
