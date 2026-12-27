//! Reading and writing WAV files, as much of the format as stems come in.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Sound in memory: one vector of samples per channel, all of the same length.
#[derive(Clone, Debug, PartialEq)]
pub struct Audio {
    pub channels: Vec<Vec<f32>>,
    pub rate: u32,
}

impl Audio {
    pub fn frames(&self) -> usize {
        self.channels.first().map_or(0, Vec::len)
    }

    pub fn seconds(&self) -> f64 {
        self.frames() as f64 / self.rate as f64
    }
}

/// What can go wrong with a file, said in words a musician can act on.
#[derive(Debug, PartialEq)]
pub enum WavError {
    Unreadable(String),
    NotWav,
    /// Format tag and bits per sample.
    Unsupported(u16, u16),
    Empty,
}

/// Reads a WAV file: PCM of 8, 16, 24 or 32 bits, or floating point of 32 or 64 bits, with any
/// number of channels, of which the first two are kept.
pub fn read(path: &Path) -> Result<Audio, WavError> {
    let bytes = fs::read(path).map_err(|error| WavError::Unreadable(error.to_string()))?;
    parse(&bytes)
}

pub fn parse(bytes: &[u8]) -> Result<Audio, WavError> {
    if bytes.len() < 12 || (&bytes[..4] != b"RIFF" && &bytes[..4] != b"RF64") || &bytes[8..12] != b"WAVE" {
        return Err(WavError::NotWav);
    }
    let u16_at = |i: usize| u16::from_le_bytes([bytes[i], bytes[i + 1]]);
    let u32_at = |i: usize| u32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]);
    let (mut format, mut channels, mut rate, mut bits, mut align) = (0u16, 0usize, 0u32, 0u16, 0usize);
    let mut at = 12;
    while at + 8 <= bytes.len() {
        let (id, size) = (&bytes[at..at + 4], u32_at(at + 4) as usize);
        let body = at + 8;
        if id == b"fmt " && body + 16 <= bytes.len() {
            format = u16_at(body);
            channels = u16_at(body + 2) as usize;
            rate = u32_at(body + 4);
            align = u16_at(body + 12) as usize;
            bits = u16_at(body + 14);
            if format == 0xFFFE && body + 26 <= bytes.len() {
                format = u16_at(body + 24);
            }
        } else if id == b"data" {
            if channels == 0 || rate == 0 {
                return Err(WavError::NotWav);
            }
            let width = (bits as usize).div_ceil(8);
            let decode: fn(&[u8]) -> f32 = match (format, bits) {
                (1, 8) => |s| (s[0] as f32 - 128.0) / 128.0,
                (1, 16) => |s| i16::from_le_bytes([s[0], s[1]]) as f32 / 32_768.0,
                (1, 24) => |s| (i32::from_le_bytes([0, s[0], s[1], s[2]]) >> 8) as f32 / 8_388_608.0,
                (1, 32) => |s| i32::from_le_bytes([s[0], s[1], s[2], s[3]]) as f32 / 2_147_483_648.0,
                (3, 32) => |s| f32::from_le_bytes([s[0], s[1], s[2], s[3]]),
                (3, 64) => |s| f64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]) as f32,
                _ => return Err(WavError::Unsupported(format, bits)),
            };
            let frame = align.max(width * channels);
            // A size of zero or of all ones is what a recorder leaves when it was cut short, and
            // what RF64 puts there: the data then runs to the end of the file.
            let end = if size == 0 || size == u32::MAX as usize {
                bytes.len()
            } else {
                (body + size).min(bytes.len())
            };
            let kept = channels.min(2);
            let mut out = vec![Vec::with_capacity((end - body) / frame); kept];
            for frame in bytes[body..end].chunks_exact(frame) {
                for (channel, sample) in out.iter_mut().zip(frame.chunks_exact(width)) {
                    let value = decode(sample);
                    channel.push(if value.is_finite() { value } else { 0.0 });
                }
            }
            if out[0].is_empty() {
                return Err(WavError::Empty);
            }
            return Ok(Audio { channels: out, rate });
        }
        at = body + size + (size & 1);
    }
    Err(WavError::NotWav)
}

/// Writes 24-bit PCM, which every host reads. Samples beyond full scale are clipped: the caller
/// is expected to have left headroom.
pub fn write(path: &Path, audio: &Audio) -> io::Result<()> {
    let channels = audio.channels.len();
    let data = audio.frames() * channels * 3;
    let mut out = Vec::with_capacity(44 + data);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&((36 + data) as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&(channels as u16).to_le_bytes());
    out.extend_from_slice(&audio.rate.to_le_bytes());
    out.extend_from_slice(&(audio.rate * channels as u32 * 3).to_le_bytes());
    out.extend_from_slice(&((channels * 3) as u16).to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data as u32).to_le_bytes());
    for frame in 0..audio.frames() {
        for channel in &audio.channels {
            let value = (channel[frame].clamp(-1.0, 1.0) as f64 * 8_388_607.0).round() as i32;
            out.extend_from_slice(&value.to_le_bytes()[..3]);
        }
    }
    fs::File::create(path)?.write_all(&out)
}

fn is_wav(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("wav") || extension.eq_ignore_ascii_case("wave"))
}

/// The stems named on the command line: files, and the WAV files directly inside folders.
pub fn find(inputs: &[PathBuf]) -> std::io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for input in inputs {
        if input.is_dir() {
            let mut inside: Vec<PathBuf> = fs::read_dir(input)?
                .filter_map(|entry| entry.ok().map(|entry| entry.path()))
                .filter(|path| path.is_file() && is_wav(path))
                .collect();
            inside.sort();
            found.extend(inside);
        } else {
            found.push(input.clone());
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(format: u16, channels: u16, bits: u16, data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF\0\0\0\0WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&format.to_le_bytes());
        out.extend_from_slice(&channels.to_le_bytes());
        out.extend_from_slice(&48_000u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(channels * bits / 8).to_le_bytes());
        out.extend_from_slice(&bits.to_le_bytes());
        // A chunk of odd length before the data, as some editors write.
        out.extend_from_slice(b"LIST\x03\0\0\0abc\0");
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(data);
        out
    }

    #[test]
    fn the_usual_sample_formats_are_read_to_the_same_values() {
        let half_16 = header(1, 1, 16, &16_384i16.to_le_bytes());
        let half_24 = header(1, 1, 24, &4_194_304i32.to_le_bytes()[..3]);
        let half_32 = header(1, 1, 32, &1_073_741_824i32.to_le_bytes());
        let half_float = header(3, 1, 32, &0.5f32.to_le_bytes());
        let half_double = header(3, 1, 64, &0.5f64.to_le_bytes());
        for bytes in [half_16, half_24, half_32, half_float, half_double] {
            assert_eq!(parse(&bytes).unwrap().channels, vec![vec![0.5]]);
        }
        let negative = header(1, 1, 24, &(-4_194_304i32).to_le_bytes()[..3]);
        assert_eq!(parse(&negative).unwrap().channels, vec![vec![-0.5]]);
    }

    #[test]
    fn only_the_first_two_channels_are_kept() {
        let mut data = Vec::new();
        for value in [1000i16, 2000, 3000, -1000, -2000, -3000] {
            data.extend_from_slice(&value.to_le_bytes());
        }
        let audio = parse(&header(1, 3, 16, &data)).unwrap();
        assert_eq!(audio.channels.len(), 2);
        assert_eq!(audio.frames(), 2);
        assert!(audio.channels[1][1] < 0.0);
    }

    #[test]
    fn what_is_not_a_wav_file_is_refused_and_not_read_as_noise() {
        assert_eq!(parse(b"ID3 not a wave file at all"), Err(WavError::NotWav));
        assert_eq!(parse(&header(2, 1, 4, &[0; 8])), Err(WavError::Unsupported(2, 4)));
        assert_eq!(parse(&header(1, 1, 16, &[])), Err(WavError::Empty));
    }

    #[test]
    fn what_is_written_is_read_back() {
        let audio = Audio {
            channels: vec![vec![0.0, 0.25, -0.5, 1.5], vec![-1.0, 0.125, 0.0, -2.0]],
            rate: 44_100,
        };
        let path = std::env::temp_dir().join(format!("regie-wav-test-{}.wav", std::process::id()));
        write(&path, &audio).unwrap();
        let back = read(&path).unwrap();
        fs::remove_file(&path).unwrap();
        assert_eq!(back.rate, 44_100);
        for (written, read) in audio.channels.iter().zip(&back.channels) {
            for (a, b) in written.iter().zip(read) {
                assert!((a.clamp(-1.0, 1.0) - b).abs() < 1e-6, "{a} {b}");
            }
        }
    }
}
