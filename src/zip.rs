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

/// An archive read back: one saved by a host, whose files may be deflated.
pub struct Archive {
    bytes: Vec<u8>,
    files: Vec<Held>,
}

struct Held {
    name: String,
    deflated: bool,
    crc: u32,
    packed: usize,
    size: usize,
    header: usize,
}

fn broken(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.to_string())
}

impl Archive {
    pub fn open(path: &std::path::Path) -> io::Result<Self> {
        Self::read_from(std::fs::read(path)?)
    }

    pub fn read_from(bytes: Vec<u8>) -> io::Result<Self> {
        let u16_at = |at: usize| bytes.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize);
        let u32_at = |at: usize| {
            bytes
                .get(at..at + 4)
                .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        };
        let not_zip = || broken("not a ZIP archive");
        // The directory is found from the end, behind a comment of 64 KiB at most.
        let end = (0..=bytes.len().saturating_sub(22))
            .rev()
            .take(1 << 16)
            .find(|&at| u32_at(at) == Some(0x0605_4b50))
            .ok_or_else(not_zip)?;
        let count = u16_at(end + 10).ok_or_else(not_zip)?;
        let mut at = u32_at(end + 16).ok_or_else(not_zip)? as usize;
        if count == 0xFFFF || at == u32::MAX as usize {
            return Err(broken("archives beyond 4 GB are not read"));
        }
        let mut files = Vec::with_capacity(count);
        for _ in 0..count {
            if u32_at(at) != Some(0x0201_4b50) {
                return Err(not_zip());
            }
            let field = |offset: usize| u32_at(at + offset).map(|value| value as usize).ok_or_else(not_zip);
            let method = u16_at(at + 10).ok_or_else(not_zip)?;
            let lengths = [u16_at(at + 28), u16_at(at + 30), u16_at(at + 32)];
            let [Some(name), Some(extra), Some(comment)] = lengths else {
                return Err(not_zip());
            };
            let text = bytes.get(at + 46..at + 46 + name).ok_or_else(not_zip)?;
            if method != 0 && method != 8 {
                return Err(broken("a file of the archive is packed in a way that is not read"));
            }
            files.push(Held {
                name: String::from_utf8_lossy(text).into_owned(),
                deflated: method == 8,
                crc: field(16)? as u32,
                packed: field(20)?,
                size: field(24)?,
                header: field(42)?,
            });
            at += 46 + name + extra + comment;
        }
        Ok(Self { bytes, files })
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.files.iter().map(|file| file.name.as_str())
    }

    pub fn holds(&self, name: &str) -> bool {
        self.files.iter().any(|file| file.name == name)
    }

    /// A file of the archive, unpacked and checked against its checksum.
    pub fn read(&self, name: &str) -> io::Result<Vec<u8>> {
        let file = self
            .files
            .iter()
            .find(|file| file.name == name)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("{name}: not in the archive")))?;
        let cut = || broken("the archive is cut short");
        let header = self.bytes.get(file.header..file.header + 30).ok_or_else(cut)?;
        let skip = |at: usize| u16::from_le_bytes([header[at], header[at + 1]]) as usize;
        let start = file.header + 30 + skip(26) + skip(28);
        let packed = self.bytes.get(start..start + file.packed).ok_or_else(cut)?;
        let data = if file.deflated {
            miniz_oxide::inflate::decompress_to_vec_with_limit(packed, file.size)
                .map_err(|_| broken("a file of the archive does not unpack"))?
        } else {
            packed.to_vec()
        };
        let mut crc = Crc::new();
        crc.update(&data);
        if data.len() != file.size || crc.value() != file.crc {
            return Err(broken("a file of the archive is damaged"));
        }
        Ok(data)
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

    #[test]
    fn an_archive_is_read_back_stored_or_deflated() {
        let mut zip = Zip::new(std::io::Cursor::new(Vec::new()));
        zip.add("project.xml", &b"<Project/>"[..]).unwrap();
        zip.add("audio/a b.wav", &[7u8; 5000][..]).unwrap();
        let bytes = zip.finish().unwrap().into_inner();
        let archive = Archive::read_from(bytes).unwrap();
        assert_eq!(archive.names().collect::<Vec<_>>(), ["project.xml", "audio/a b.wav"]);
        assert_eq!(archive.read("project.xml").unwrap(), b"<Project/>");
        assert_eq!(archive.read("audio/a b.wav").unwrap(), vec![7u8; 5000]);
        assert!(archive.read("absent").is_err());

        // The same file deflated, as `zip -9` writes it: "hello hello hello hello\n".
        let packed = [0xcbu8, 0x48, 0xcd, 0xc9, 0xc9, 0x57, 0xc8, 0x40, 0x27, 0xb9, 0x00];
        let text = b"hello hello hello hello\n";
        let mut crc = Crc::new();
        crc.update(text);
        let mut bytes = local_header("t", crc.value(), text.len() as u32);
        bytes[8] = 8;
        bytes[18..22].copy_from_slice(&(packed.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&packed);
        let directory = bytes.len() as u32;
        bytes.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        bytes.extend_from_slice(&[20, 0, 20, 0, 0, 0, 8, 0, 0, 0, 0, 0]);
        bytes.extend_from_slice(&crc.value().to_le_bytes());
        bytes.extend_from_slice(&(packed.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&(text.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&[1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        bytes.push(b't');
        bytes.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        bytes.extend_from_slice(&[0, 0, 0, 0, 1, 0, 1, 0]);
        bytes.extend_from_slice(&47u32.to_le_bytes());
        bytes.extend_from_slice(&directory.to_le_bytes());
        bytes.extend_from_slice(&[0, 0]);
        let archive = Archive::read_from(bytes.clone()).unwrap();
        assert_eq!(archive.read("t").unwrap(), text);
        // A damaged file is refused.
        bytes[32] ^= 0x10;
        assert!(Archive::read_from(bytes).unwrap().read("t").is_err());
    }
}
