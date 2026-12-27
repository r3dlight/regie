//! A ZIP archive with its files stored as they are, which is all a DAWproject file needs: sound
//! does not compress, and nothing has to be pulled in to write it.

use std::io::{self, Read, Seek, SeekFrom, Write};

/// The classic format holds no file and no archive beyond this size.
const LIMIT: u64 = u32::MAX as u64 - 1;

struct Entry {
    name: String,
    crc: u32,
    size: u32,
    offset: u32,
}

pub struct Zip<W: Write + Seek> {
    out: W,
    entries: Vec<Entry>,
    at: u64,
}

fn too_large() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "more than 4 GB does not fit in the archive",
    )
}

impl<W: Write + Seek> Zip<W> {
    pub fn new(out: W) -> Self {
        Self {
            out,
            entries: Vec::new(),
            at: 0,
        }
    }

    /// Adds a file read from `source`. Its length and checksum are written once it has gone by.
    pub fn add(&mut self, name: &str, mut source: impl Read) -> io::Result<()> {
        let offset = self.at;
        if offset > LIMIT {
            return Err(too_large());
        }
        self.out.write_all(&local_header(name, 0, 0))?;
        let mut crc = Crc::new();
        let mut size = 0u64;
        let mut buffer = vec![0u8; 1 << 16];
        loop {
            let read = source.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            crc.update(&buffer[..read]);
            self.out.write_all(&buffer[..read])?;
            size += read as u64;
            if size > LIMIT {
                return Err(too_large());
            }
        }
        let header = 30 + name.len() as u64;
        self.at = offset + header + size;
        // Back to the header, now that the checksum and the length are known.
        self.out.seek(SeekFrom::Start(offset))?;
        self.out.write_all(&local_header(name, crc.value(), size as u32))?;
        self.out.seek(SeekFrom::Start(self.at))?;
        self.entries.push(Entry {
            name: name.to_string(),
            crc: crc.value(),
            size: size as u32,
            offset: offset as u32,
        });
        Ok(())
    }

    /// Writes the directory that closes the archive.
    pub fn finish(mut self) -> io::Result<W> {
        if self.at > LIMIT || self.entries.len() > u16::MAX as usize - 1 {
            return Err(too_large());
        }
        let start = self.at;
        let mut directory = Vec::new();
        for entry in &self.entries {
            directory.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            directory.extend_from_slice(&20u16.to_le_bytes()); // made by
            directory.extend_from_slice(&20u16.to_le_bytes()); // needed to extract
            directory.extend_from_slice(&FLAGS.to_le_bytes());
            directory.extend_from_slice(&[0; 2]); // stored
            directory.extend_from_slice(&TIME.to_le_bytes());
            directory.extend_from_slice(&DATE.to_le_bytes());
            directory.extend_from_slice(&entry.crc.to_le_bytes());
            directory.extend_from_slice(&entry.size.to_le_bytes());
            directory.extend_from_slice(&entry.size.to_le_bytes());
            directory.extend_from_slice(&(entry.name.len() as u16).to_le_bytes());
            directory.extend_from_slice(&[0; 12]); // extra, comment, disk, attributes
            directory.extend_from_slice(&entry.offset.to_le_bytes());
            directory.extend_from_slice(entry.name.as_bytes());
        }
        directory.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        directory.extend_from_slice(&[0; 4]);
        directory.extend_from_slice(&(self.entries.len() as u16).to_le_bytes());
        directory.extend_from_slice(&(self.entries.len() as u16).to_le_bytes());
        let length = directory.len() as u32 - 12;
        directory.extend_from_slice(&length.to_le_bytes());
        directory.extend_from_slice(&(start as u32).to_le_bytes());
        directory.extend_from_slice(&[0; 2]);
        self.out.write_all(&directory)?;
        self.out.flush()?;
        Ok(self.out)
    }
}

/// Names are in UTF-8.
const FLAGS: u16 = 1 << 11;
/// Every file is dated the first of January 2024 at midnight: the archive then only depends on
/// what is in it.
const TIME: u16 = 0;
const DATE: u16 = ((2024 - 1980) << 9) | (1 << 5) | 1;

fn local_header(name: &str, crc: u32, size: u32) -> Vec<u8> {
    let mut header = Vec::with_capacity(30 + name.len());
    header.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
    header.extend_from_slice(&20u16.to_le_bytes());
    header.extend_from_slice(&FLAGS.to_le_bytes());
    header.extend_from_slice(&[0; 2]);
    header.extend_from_slice(&TIME.to_le_bytes());
    header.extend_from_slice(&DATE.to_le_bytes());
    header.extend_from_slice(&crc.to_le_bytes());
    header.extend_from_slice(&size.to_le_bytes());
    header.extend_from_slice(&size.to_le_bytes());
    header.extend_from_slice(&(name.len() as u16).to_le_bytes());
    header.extend_from_slice(&[0; 2]);
    header.extend_from_slice(name.as_bytes());
    header
}

/// CRC-32 of the ZIP format (polynomial 0xEDB88320).
struct Crc(u32);

impl Crc {
    fn new() -> Self {
        Self(!0)
    }

    fn update(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            let mut value = (self.0 ^ byte as u32) & 0xFF;
            for _ in 0..8 {
                value = if value & 1 == 1 {
                    (value >> 1) ^ 0xEDB8_8320
                } else {
                    value >> 1
                };
            }
            self.0 = (self.0 >> 8) ^ value;
        }
    }

    fn value(&self) -> u32 {
        !self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn the_checksum_is_the_standard_one() {
        let mut crc = Crc::new();
        crc.update(b"123456789");
        assert_eq!(crc.value(), 0xCBF4_3926);
    }

    #[test]
    fn the_archive_lists_its_files_where_they_are() {
        let mut zip = Zip::new(Cursor::new(Vec::new()));
        zip.add("project.xml", &b"<Project/>"[..]).unwrap();
        zip.add("audio/voix é.wav", &[7u8; 100_000][..]).unwrap();
        let bytes = zip.finish().unwrap().into_inner();
        let u32_at = |i: usize| u32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]) as usize;
        // The end record: two entries, and where the directory starts.
        let end = bytes.len() - 22;
        assert_eq!(u32_at(end), 0x0605_4b50);
        assert_eq!(bytes[end + 10], 2);
        let directory = u32_at(end + 16);
        assert_eq!(u32_at(directory), 0x0201_4b50);
        // The first file: its header says ten bytes, and they follow its name.
        assert_eq!(u32_at(0), 0x0403_4b50);
        assert_eq!(u32_at(18), 10);
        assert_eq!(&bytes[30..41], b"project.xml");
        assert_eq!(&bytes[41..51], b"<Project/>");
        // The second starts right after, and the directory points at it.
        let second = u32_at(directory + 46 + 11 + 42);
        assert_eq!(second, 51);
        assert_eq!(u32_at(second + 18), 100_000);
    }
}
