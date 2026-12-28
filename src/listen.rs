//! Listening to what the computer plays, to measure a reference while a stream plays it: the
//! sound is taken from the monitor of the output, through `parec` (PipeWire or PulseAudio). It
//! is held in memory while it is measured and is never written anywhere.

use crate::wav::Audio;
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

pub const RATE: u32 = 48_000;
/// The longest that is listened to: a quarter of an hour, far more than a song.
const MOST_SECONDS: usize = 900;

pub struct Listener {
    child: Child,
    reader: Option<JoinHandle<()>>,
    /// 32-bit floats as they come, left and right in turn.
    heard: Arc<Mutex<Vec<u8>>>,
    stopped: Arc<AtomicBool>,
}

impl Listener {
    /// Starts listening to the output the system plays on. `device` names another source, for
    /// the tests.
    pub fn start(device: Option<&str>) -> std::io::Result<Listener> {
        let mut child = Command::new("parec")
            .arg(format!("--device={}", device.unwrap_or("@DEFAULT_MONITOR@")))
            .args(["--format=float32le", "--channels=2", "--latency-msec=100"])
            .arg(format!("--rate={RATE}"))
            .arg("--client-name=Régie")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut pipe = child.stdout.take().ok_or_else(|| std::io::Error::other("no pipe"))?;
        let heard = Arc::new(Mutex::new(Vec::new()));
        let stopped = Arc::new(AtomicBool::new(false));
        let (into, flag) = (heard.clone(), stopped.clone());
        let reader = std::thread::spawn(move || {
            let mut block = [0u8; 16_384];
            while !flag.load(Ordering::Relaxed) {
                match pipe.read(&mut block) {
                    Ok(0) | Err(_) => break,
                    Ok(count) => {
                        let mut heard = into.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                        if heard.len() < MOST_SECONDS * RATE as usize * 8 {
                            heard.extend_from_slice(&block[..count]);
                        }
                    }
                }
            }
        });
        Ok(Listener {
            child,
            reader: Some(reader),
            heard,
            stopped,
        })
    }

    fn with<T>(&self, read: impl FnOnce(&[u8]) -> T) -> T {
        read(&self.heard.lock().unwrap_or_else(|poisoned| poisoned.into_inner()))
    }

    /// Seconds heard so far.
    pub fn seconds(&self) -> f64 {
        self.with(|heard| heard.len() / 8) as f64 / RATE as f64
    }

    /// Highest sample of the last `seconds`, to show that something is coming in.
    pub fn level(&self, seconds: f64) -> f32 {
        self.with(|heard| {
            let whole = heard.len() / 4 * 4;
            let from = whole.saturating_sub((seconds * RATE as f64) as usize * 8);
            heard[from..whole]
                .chunks_exact(4)
                .map(|sample| f32::from_le_bytes([sample[0], sample[1], sample[2], sample[3]]).abs())
                .fold(0.0, f32::max)
        })
    }

    /// Whether the program that listens has given up: no sound server, no such device.
    pub fn failed(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(Some(_)))
    }

    /// Stops, and gives what was heard, the silence before and after taken off.
    pub fn stop(mut self) -> Audio {
        self.end();
        let audio = self.with(|heard| crate::reference::interleaved(heard, RATE));
        trimmed(audio)
    }

    fn end(&mut self) {
        self.stopped.store(true, Ordering::Relaxed);
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.end();
    }
}

/// The sound without the silence it starts and ends with: the time it took to press play.
fn trimmed(mut audio: Audio) -> Audio {
    let loud = |frame: usize| audio.channels.iter().any(|channel| channel[frame].abs() > 1e-4);
    let frames = audio.frames();
    let first = (0..frames).find(|&frame| loud(frame)).unwrap_or(frames);
    let last = (first..frames)
        .rev()
        .find(|&frame| loud(frame))
        .map_or(first, |frame| frame + 1);
    for channel in &mut audio.channels {
        channel.truncate(last);
        channel.drain(..first);
    }
    audio
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_silence_around_what_was_heard_is_taken_off() {
        let mut channel = vec![0.0f32; 1_000];
        channel[200..700].fill(0.5);
        let audio = trimmed(Audio {
            channels: vec![channel.clone(), channel],
            rate: RATE,
        });
        assert_eq!(audio.frames(), 500);
        let silent = trimmed(Audio {
            channels: vec![vec![0.0; 100]; 2],
            rate: RATE,
        });
        assert_eq!(silent.frames(), 0);
    }
}
