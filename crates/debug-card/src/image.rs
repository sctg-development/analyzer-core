//! Copies a debug image and writes the settings in its FAT partition.

use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::path::Path;

use crate::{Context, Error, Result};

/// File of the settings in the FAT partition. `import.sh` of the image reads the same name.
///
/// One archive and not a folder: the folders made by the library `fatfs` 0.3 are not accepted by the
/// programs that check a disk (long names for "." and ".."), and one file is easier to erase.
pub const SETTINGS: &str = "debug-card.tar";
/// File that marks a debug image. A normal image has no program to import the settings: the secrets
/// would stay there, readable, and nothing would work.
pub const MARKER: &str = "debug-card-image.txt";
/// First line of [`MARKER`]: format of the settings that the image understands.
pub const FORMAT: &str = "format=1";

/// Size of the copies. Large enough to be fast, a multiple of every sector size.
pub(crate) const CHUNK: usize = 4 << 20;

/// One file of the settings: its path inside [`SETTINGS`], with `/`, and its content.
pub type SettingsFile = (String, Vec<u8>);

/// Copies an image, compressed (`.xz`) or not, into `target`.
///
/// Empty parts are skipped, not written: the copy of a disk of several gigabytes that is mostly empty
/// stays small and fast where the file system allows it.
///
/// # Errors
///
/// The image cannot be read, or the disk is full.
pub fn copy(image: &Path, target: &mut File) -> Result<()> {
    let name = image.display();
    let mut file =
        BufReader::with_capacity(CHUNK, File::open(image).context(format!("opening {name}"))?);
    // The content decides, not the name: a browser or a person may have renamed the file.
    let mut start = [0u8; 6];
    let known = file.read_exact(&mut start).is_ok() && start == [0xFD, b'7', b'z', b'X', b'Z', 0];
    file.rewind().context(format!("reading {name}"))?;
    // `true`: a file may hold several compressed parts, one after the other.
    let mut source: Box<dyn Read> = if known {
        Box::new(lzma_rust2::XzReader::new(file, true))
    } else {
        Box::new(file)
    };
    // One buffer for the whole copy: an image is larger than the memory of some computers.
    let mut chunk = vec![0u8; CHUNK];
    let mut size = 0u64;
    loop {
        let n = fill(&mut source, &mut chunk).context(format!("reading {name}"))?;
        if n == 0 {
            // The end, and not an error: the size of a compressed image is only known here.
            break;
        }
        size += n as u64;
        if chunk[..n].iter().all(|b| *b == 0) {
            // Moving beyond the end of a file leaves a hole, that costs nothing.
            target
                .seek(SeekFrom::Start(size))
                .context("writing the image")?;
        } else {
            target.write_all(&chunk[..n]).context("writing the image")?;
        }
    }
    // Needed when the end was skipped.
    target.set_len(size).context("writing the image")
}

/// Reads until `buffer` is full or the source ends. Gives the number of bytes.
pub(crate) fn fill(source: &mut impl Read, buffer: &mut [u8]) -> io::Result<usize> {
    let mut n = 0;
    while n < buffer.len() {
        match source.read(&mut buffer[n..]) {
            Ok(0) => break,
            Ok(more) => n += more,
            // A signal of the system, such as a change of the size of the window: nothing was lost.
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}

/// Writes the settings in a copied image.
///
/// # Errors
///
/// Not a debug image, one that already has settings, or a partition that is full.
pub fn write_settings(disk: &mut (impl Read + Write + Seek), files: &[SettingsFile]) -> Result<()> {
    let partition = Partition::first(disk)?;
    let damaged = |_| Error::new("the first partition is not a readable FAT partition");
    let system = fatfs::FileSystem::new(partition, fatfs::FsOptions::new()).map_err(damaged)?;
    let root = system.root_dir();

    let mut marker = String::new();
    // The size is limited: the file could be something else with this name.
    let known = root
        .open_file(MARKER)
        .and_then(|file| file.take(200).read_to_string(&mut marker));
    if known.is_err() {
        return Err(Error::new(
            "this is not a debug image: take the file with \"debug\" in its name",
        ));
    }
    if marker.lines().next() != Some(FORMAT) {
        return Err(Error::new("this image needs another version of debug-card"));
    }
    // Two settings mixed in one card could give the key of a former technician.
    if root.open_file(SETTINGS).is_ok() {
        return Err(Error::new(
            "this image already has settings: start from the file of the release",
        ));
    }

    let failed = |e: io::Error| Error::new(format!("writing the settings: {e}"));
    // In memory first: an archive that is cut would be refused by the card, on site.
    let mut archive = tar::Builder::new(Vec::new());
    for (path, content) in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(content.len() as u64);
        // Some of them are secrets, wherever the archive is opened.
        header.set_mode(0o600);
        // Always `/` in `path`, as made by this crate, also on Windows.
        archive
            .append_data(&mut header, path, content.as_slice())
            .map_err(failed)?;
    }
    let archive = archive.into_inner().map_err(failed)?;
    let mut file = root.create_file(SETTINGS).map_err(failed)?;
    file.write_all(&archive).map_err(failed)?;
    file.flush().map_err(failed)?;
    // The borrows of the file system must end before it is closed.
    drop((file, root));
    system.unmount().map_err(failed)
}

/// The first partition of a disk, seen as a file: positions start from 0, and nothing outside can be
/// read or written.
struct Partition<'a, D> {
    disk: &'a mut D,
    /// First byte of the partition in the disk.
    start: u64,
    /// Bytes.
    size: u64,
    /// Present position, from the start of the partition.
    position: u64,
}

impl<'a, D: Read + Seek> Partition<'a, D> {
    /// Finds the first partition in the table of the disk (MBR, as on every Raspberry Pi).
    fn first(disk: &'a mut D) -> Result<Self> {
        let mut sector = [0u8; 512];
        // Whatever was read before by the caller.
        let read = disk
            .seek(SeekFrom::Start(0))
            .and_then(|_| disk.read_exact(&mut sector));
        // Smallest byte first, as everything in this table.
        let number = |at: usize| {
            u64::from(u32::from_le_bytes([
                sector[at],
                sector[at + 1],
                sector[at + 2],
                sector[at + 3],
            ]))
        };
        // First entry: type at 450, first sector at 454, number of sectors at 458.
        let (kind, start, size) = (sector[450], number(454), number(458));
        // 0x0B and 0x0C: FAT32. 0x06 and 0x0E: FAT16, for a small partition.
        let fat = matches!(kind, 0x06 | 0x0B | 0x0C | 0x0E);
        // Also refuses an empty file and a photo: this tool often gets a wrong name.
        if read.is_err() || sector[510..] != [0x55, 0xAA] || !fat || start == 0 || size == 0 {
            return Err(Error::new("this is not the disk image of a Raspberry Pi"));
        }
        // In sectors of 512 bytes in the table, whatever the card.
        Ok(Self {
            disk,
            start: start * 512,
            size: size * 512,
            position: 0,
        })
    }
}

impl<D: Seek> Partition<'_, D> {
    /// Moves the disk to the present position. Gives the number of bytes allowed from there.
    fn place(&mut self, wanted: usize) -> io::Result<usize> {
        // Each time: the disk has only one position, and it is not ours.
        self.disk
            .seek(SeekFrom::Start(self.start + self.position))?;
        let left = self.size.saturating_sub(self.position);
        Ok(wanted.min(usize::try_from(left).unwrap_or(usize::MAX)))
    }
}

impl<D: Read + Seek> Read for Partition<'_, D> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let n = self.place(buffer.len())?;
        let n = self.disk.read(&mut buffer[..n])?;
        self.position += n as u64;
        Ok(n)
    }
}

impl<D: Write + Seek> Write for Partition<'_, D> {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        let n = self.place(buffer.len())?;
        let n = self.disk.write(&buffer[..n])?;
        self.position += n as u64;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.disk.flush()
    }
}

impl<D: Seek> Seek for Partition<'_, D> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let position = match to {
            // Beyond the end is allowed, as in a file: reading there gives nothing.
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(n) => self.size.checked_add_signed(n),
            SeekFrom::Current(n) => self.position.checked_add_signed(n),
        };
        self.position = position.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.position)
    }
}
