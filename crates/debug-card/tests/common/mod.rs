//! A small debug image, made for each test. No real image is needed, and no key of a person: every key
//! and token here is made for the test and opens nothing.

// Each test file uses a part of these helpers.
// Without this line, the compiler would warn about the others in each of them, which are compiled
// separately.
#![allow(dead_code)]

use std::io::{Cursor, Read, Seek, SeekFrom, Write};
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use debug_card::access::HostIdentity;
use debug_card::image::{FORMAT, MARKER};
use debug_card::network::{Network, StaticAddress};
use debug_card::prepare::Request;

/// First sector of the FAT partition.
const START: u64 = 64;
/// Its number of sectors: enough for FAT16.
const SECTORS: u64 = 32_768;

/// A disk with one FAT partition, that holds the marker of a debug image when there is one.
pub fn disk(marker: Option<&str>) -> Vec<u8> {
    // In memory: a real card is never needed.
    let mut fat = Cursor::new(vec![0u8; (SECTORS * 512) as usize]);
    fatfs::format_volume(&mut fat, fatfs::FormatVolumeOptions::new()).unwrap();
    {
        // The file system must be closed before its bytes are used.
        let system = fatfs::FileSystem::new(&mut fat, fatfs::FsOptions::new()).unwrap();
        let root = system.root_dir();
        // An ordinary file of the partition, that must stay.
        root.create_file("config.txt")
            .unwrap()
            .write_all(b"enable_uart=1\n")
            .unwrap();
        if let Some(text) = marker {
            root.create_file(MARKER)
                .unwrap()
                .write_all(text.as_bytes())
                .unwrap();
        }
    }
    // The table of the partitions, with one entry. The positions are those of the MBR format.
    let mut disk = vec![0u8; (START * 512) as usize];
    // FAT32, as on the real images, although this small one is FAT16 inside: nothing reads the difference.
    disk[450] = 0x0C;
    disk[454..458].copy_from_slice(&(START as u32).to_le_bytes());
    disk[458..462].copy_from_slice(&(SECTORS as u32).to_le_bytes());
    // Signature of a table.
    disk[510..512].copy_from_slice(&[0x55, 0xAA]);
    disk.extend(fat.into_inner());
    // Something after the partition, as the Linux one: it must stay unchanged.
    disk.extend([0xA5; 5000]);
    disk
}

/// Reads one file of the FAT partition, `None` when it does not exist.
pub fn read_fat(image: &Path, name: &str) -> Option<Vec<u8>> {
    let mut file = std::fs::File::open(image).unwrap();
    // Written again here, without the code under test: the same mistake on both sides would stay hidden.
    file.seek(SeekFrom::Start(START * 512)).unwrap();
    let mut fat = vec![0u8; (SECTORS * 512) as usize];
    file.read_exact(&mut fat).unwrap();
    let system = fatfs::FileSystem::new(Cursor::new(fat), fatfs::FsOptions::new()).unwrap();
    let mut content = Vec::new();
    // Any failure means "absent" for the tests.
    system
        .root_dir()
        .open_file(name)
        .ok()?
        .read_to_end(&mut content)
        .ok()?;
    Some(content)
}

/// Reads one file of the settings, `None` when it does not exist.
///
/// The archive as a whole is checked at the same time: one that is cut stops the test.
pub fn setting(image: &Path, name: &str) -> Option<Vec<u8>> {
    let archive = read_fat(image, "debug-card.tar")?;
    for entry in tar::Archive::new(archive.as_slice()).entries().unwrap() {
        let mut entry = entry.unwrap();
        // Compared as bytes: a path of Windows would have another separator.
        if entry.path_bytes().as_ref() == name.as_bytes() {
            let mut content = Vec::new();
            entry.read_to_end(&mut content).unwrap();
            return Some(content);
        }
    }
    None
}

/// A token with the right shape, which belongs to no tunnel.
pub fn token() -> String {
    // Built in two pieces, so that no tool that looks for lost keys takes it for one.
    format!("eyJ{}", "Throwaway0".repeat(12))
}

/// Folder with everything that a preparation needs.
pub fn request(folder: &Path) -> Request {
    // Gives the path, which is what a request holds.
    let write = |name: &str, content: &[u8]| -> PathBuf {
        let path = folder.join(name);
        std::fs::write(&path, content).unwrap();
        path
    };
    // Compressed, as in a release.
    let mut compressed =
        lzma_rust2::XzWriter::new(Vec::new(), lzma_rust2::XzOptions::with_preset(0)).unwrap();
    compressed.write_all(&disk(Some(FORMAT))).unwrap();
    let image = write("debug.img.xz", &compressed.finish().unwrap());
    Request {
        image,
        // "4711" is the secret that no result may show.
        config: write(
            "client.toml",
            b"channels = 1\n[passwords]\nmenu = \"4711\"\n",
        ),
        data: None,
        keep_fields: vec![],
        // A new key each time. Its private half is lost at once.
        ssh_key: write(
            "key.pub",
            HostIdentity::generate().unwrap().public.as_bytes(),
        ),
        // With an end of line, as an editor leaves it.
        tunnel: Some(write("token.txt", format!("{}\n", token()).as_bytes())),
        lan: false,
        // Addresses reserved for the documentation: they exist nowhere.
        network: Network::Static(
            StaticAddress::new(
                "192.0.2.10/24",
                Ipv4Addr::new(192, 0, 2, 1),
                &[Ipv4Addr::new(192, 0, 2, 53)],
            )
            .unwrap(),
        ),
        expires: Duration::from_secs(14 * 86400),
        output: folder.join("card.img"),
    }
}

/// Date of the preparations: 2027-01-01.
pub fn now() -> SystemTime {
    // Fixed: the result of a test must not depend on the day.
    SystemTime::UNIX_EPOCH + Duration::from_secs(1_798_761_600)
}
