//! Listening to the mix before and after, switching from one to the other at the same place.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};
use regie::mix::Mix;
use regie::wav::Audio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// What the window and the sound card share.
struct Shared {
    mix: Mutex<Option<Arc<Mix>>>,
    /// What is heard in place of the stems as they were, and of the proposed mix if the second
    /// is there: a mix without one decision, or a track alone.
    other: Mutex<Option<(Arc<Audio>, Option<Arc<Audio>>)>>,
    /// Where the playback is, in frames of the mix, as the bits of an `f64`.
    position: AtomicU64,
    playing: AtomicBool,
    /// Whether the proposed mix is heard, or the stems as they were.
    after: AtomicBool,
}

pub struct Player {
    shared: Arc<Shared>,
    /// Kept alive: dropping it stops the sound.
    _stream: Option<cpal::Stream>,
    /// Why there is no sound, when there is none.
    pub error: Option<String>,
}

fn stream<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    shared: Arc<Shared>,
) -> Result<cpal::Stream, cpal::BuildStreamError> {
    let channels = config.channels as usize;
    let device_rate = config.sample_rate.0 as f64;
    // How much of the proposed mix is heard, 0 to 1: it glides over 15 ms when the listener
    // switches, so that the switch does not click.
    let mut blend = 1.0f32;
    let glide = (1.0 / (0.015 * device_rate)) as f32;
    device.build_output_stream(
        config,
        move |data: &mut [T], _| {
            let silence = |data: &mut [T]| data.iter_mut().for_each(|sample| *sample = T::from_sample(0.0));
            // The window only holds this lock to swap one pointer for another.
            let Ok(guard) = shared.mix.try_lock() else {
                return silence(data);
            };
            let Some(mix) = guard.as_ref().filter(|_| shared.playing.load(Ordering::Relaxed)) else {
                return silence(data);
            };
            let Ok(other) = shared.other.try_lock() else {
                return silence(data);
            };
            let (first, second) = match other.as_ref() {
                Some((first, second)) => (
                    &first.channels,
                    second.as_ref().map_or(&mix.after.channels, |audio| &audio.channels),
                ),
                None => (&mix.before.channels, &mix.after.channels),
            };
            let step = mix.rate as f64 / device_rate;
            let frames = first[0].len().min(second[0].len());
            let mut position = f64::from_bits(shared.position.load(Ordering::Relaxed));
            let target = if shared.after.load(Ordering::Relaxed) { 1.0 } else { 0.0 };
            for frame in data.chunks_mut(channels) {
                let at = position as usize;
                if at + 1 >= frames {
                    shared.playing.store(false, Ordering::Relaxed);
                    position = 0.0;
                    silence(frame);
                    continue;
                }
                blend += (target - blend).clamp(-glide, glide);
                let between = (position - at as f64) as f32;
                let mut sides = [0.0f32; 2];
                for (side, value) in sides.iter_mut().enumerate() {
                    let read = |channels: &[Vec<f32>]| {
                        let channel = &channels[side.min(channels.len() - 1)];
                        channel[at] + (channel[at + 1] - channel[at]) * between
                    };
                    *value = read(second) * blend + read(first) * (1.0 - blend);
                }
                match frame.len() {
                    1 => frame[0] = T::from_sample((sides[0] + sides[1]) * 0.5),
                    _ => {
                        frame[0] = T::from_sample(sides[0]);
                        frame[1] = T::from_sample(sides[1]);
                        for extra in &mut frame[2..] {
                            *extra = T::from_sample(0.0);
                        }
                    }
                }
                position += step;
            }
            shared.position.store(position.to_bits(), Ordering::Relaxed);
        },
        |_| {},
        None,
    )
}

impl Player {
    pub fn new() -> Self {
        let shared = Arc::new(Shared {
            mix: Mutex::new(None),
            other: Mutex::new(None),
            position: AtomicU64::new(0f64.to_bits()),
            playing: AtomicBool::new(false),
            after: AtomicBool::new(true),
        });
        let opened = (|| -> Result<cpal::Stream, String> {
            let device = cpal::default_host().default_output_device().ok_or("no output device")?;
            let supported = device.default_output_config().map_err(|error| error.to_string())?;
            let config: cpal::StreamConfig = supported.clone().into();
            let built = match supported.sample_format() {
                cpal::SampleFormat::F32 => stream::<f32>(&device, &config, shared.clone()),
                cpal::SampleFormat::I16 => stream::<i16>(&device, &config, shared.clone()),
                cpal::SampleFormat::I32 => stream::<i32>(&device, &config, shared.clone()),
                cpal::SampleFormat::U16 => stream::<u16>(&device, &config, shared.clone()),
                other => return Err(format!("sample format {other:?}")),
            };
            let stream = built.map_err(|error| error.to_string())?;
            stream.play().map_err(|error| error.to_string())?;
            Ok(stream)
        })();
        let (stream, error) = match opened {
            Ok(stream) => (Some(stream), None),
            Err(error) => (None, Some(error)),
        };
        Self {
            shared,
            _stream: stream,
            error,
        }
    }

    /// Gives the player another mix. The place in the song is kept if it still exists.
    pub fn load(&self, mix: Option<Arc<Mix>>) {
        let frames = mix.as_ref().map_or(0, |mix| mix.after.frames());
        if let Ok(mut held) = self.shared.mix.lock() {
            *held = mix;
        }
        if f64::from_bits(self.shared.position.load(Ordering::Relaxed)) >= frames as f64 {
            self.shared.position.store(0f64.to_bits(), Ordering::Relaxed);
            self.shared.playing.store(false, Ordering::Relaxed);
        }
    }

    /// Puts `first` in place of the stems as they were and, if given, `second` in place of the
    /// proposed mix; `None` goes back to those two.
    pub fn compare(&self, other: Option<(Arc<Audio>, Option<Arc<Audio>>)>) {
        if let Ok(mut held) = self.shared.other.lock() {
            *held = other;
        }
    }

    pub fn playing(&self) -> bool {
        self.shared.playing.load(Ordering::Relaxed)
    }

    pub fn set_playing(&self, playing: bool) {
        self.shared
            .playing
            .store(playing && self.error.is_none(), Ordering::Relaxed);
    }

    pub fn after(&self) -> bool {
        self.shared.after.load(Ordering::Relaxed)
    }

    pub fn set_after(&self, after: bool) {
        self.shared.after.store(after, Ordering::Relaxed);
    }

    /// Where the playback is, in frames of the mix.
    pub fn position(&self) -> f64 {
        f64::from_bits(self.shared.position.load(Ordering::Relaxed))
    }

    pub fn seek(&self, frame: f64) {
        self.shared.position.store(frame.max(0.0).to_bits(), Ordering::Relaxed);
    }
}
