//! Bringing the instruments back onto the grid of the tempo.
//!
//! Players drift against the click by tens of milliseconds along a song. [`Grid`] reads that
//! drift passage by passage; here the sound is slid back by as much, a little earlier where the
//! players were late and a little later where they were early. The slide changes slowly, so the
//! sound is stretched or squeezed by a fraction of a percent, not cut: the feel of each stroke
//! against its neighbours is kept, only the passage as a whole comes back to the click.
//!
//! The stretch keeps the pitch. The sound is copied as it is for as long as it stays within a few
//! milliseconds of where it should be; when it does not, the copy jumps a few milliseconds to
//! the place that looks most like what was just played (WSOLA, Verhelst and Roelands 1993), in
//! the overlap of two windows. None of this has been tuned by ear.

use crate::align::{Grid, DRIFT_EVERY};

/// Length of a window of the copy, in seconds. A choice.
const WINDOW: f64 = 0.040;
/// How far the copy may be from where it should be before it jumps, in seconds: under what is
/// heard as early or late, over the period of the lowest notes of a guitar. A choice.
const LOOSE: f64 = 0.012;

/// Where each instant of a sound is played: pairs of seconds in the file and seconds in the song,
/// both rising, with straight lines between them.
#[derive(Clone, Debug, PartialEq)]
pub struct Map {
    points: Vec<(f64, f64)>,
}

impl Map {
    /// The map that takes what plays on `grid` back to the lines of the tempo, `strength` of the
    /// way (1 for all the way), for a sound of `seconds`. Nothing if the grid was not read from
    /// what is played.
    pub fn onto(grid: &Grid, seconds: f64, strength: f64) -> Option<Map> {
        grid.fit?;
        let strength = strength.clamp(0.0, 1.0);
        let count = (seconds / DRIFT_EVERY).ceil() as usize + 1;
        let mut points: Vec<(f64, f64)> = Vec::with_capacity(count);
        for index in 0..count {
            let at = (index as f64 * DRIFT_EVERY).min(seconds);
            let mut played = (at - strength * grid.offset_at(at)).max(0.0);
            // Time does not go back, nor stand still.
            if let Some(&(before, last)) = points.last() {
                if at <= before {
                    continue;
                }
                played = played.max(last + (at - before) * 0.5);
            }
            points.push((at, played));
        }
        (points.len() >= 2).then_some(Map { points })
    }

    /// How far the sound is slid at an instant of the file, in seconds: positive is later.
    pub fn slide_at(&self, seconds: f64) -> f64 {
        self.played(seconds) - seconds
    }

    /// The least and the most the sound is slid, in seconds.
    pub fn slides(&self) -> (f64, f64) {
        let slides = self.points.iter().map(|(at, played)| played - at);
        (
            slides.clone().fold(f64::INFINITY, f64::min),
            slides.fold(f64::NEG_INFINITY, f64::max),
        )
    }

    fn across(points: impl Fn(usize) -> (f64, f64), count: usize, x: f64) -> f64 {
        let mut after = 1;
        while after + 1 < count && points(after).0 < x {
            after += 1;
        }
        let ((x0, y0), (x1, y1)) = (points(after - 1), points(after));
        y0 + (y1 - y0) * (x - x0) / (x1 - x0).max(1e-12)
    }

    /// When an instant of the file is played.
    pub fn played(&self, seconds: f64) -> f64 {
        Self::across(|index| self.points[index], self.points.len(), seconds)
    }

    /// The instant of the file that is played at an instant of the song.
    pub fn source(&self, played: f64) -> f64 {
        Self::across(
            |index| (self.points[index].1, self.points[index].0),
            self.points.len(),
            played,
        )
    }
}

/// The sound as the map plays it, of the same length as it was.
pub fn render(channels: &[Vec<f32>], rate: u32, map: &Map) -> Vec<Vec<f32>> {
    let frames = channels.iter().map(Vec::len).max().unwrap_or(0);
    let window = (((WINDOW * rate as f64) as usize) / 2 * 2).max(4);
    let hop = window / 2;
    let loose = (LOOSE * rate as f64) as i64;
    if frames < 2 * window {
        return channels.to_vec();
    }
    // What the jumps are chosen on: the channels together.
    let heard: Vec<f32> = (0..frames)
        .map(|at| {
            channels
                .iter()
                .map(|channel| channel.get(at).copied().unwrap_or(0.0))
                .sum()
        })
        .collect();
    let sample = |at: i64| -> f32 {
        if at >= 0 && (at as usize) < frames {
            heard[at as usize]
        } else {
            0.0
        }
    };
    // Two halves of a raised cosine add up to one where two windows overlap.
    let shape: Vec<f32> = (0..window)
        .map(|n| 0.5 - 0.5 * (std::f32::consts::TAU * (n as f32 + 0.5) / window as f32).cos())
        .collect();
    let mut out = vec![vec![0.0f32; frames]; channels.len()];
    // Where the window before this one was read from.
    let mut before: Option<i64> = None;
    let mut place = -(hop as i64);
    while place < frames as i64 {
        let centre = (place + hop as i64) as f64 / rate as f64;
        let wanted = (map.source(centre.max(0.0)) * rate as f64).round() as i64 - hop as i64;
        let from = match before {
            // What follows what was just read is the sound itself: kept while it is near enough.
            Some(before) if (before + hop as i64 - wanted).abs() <= loose => before + hop as i64,
            Some(before) => {
                // Otherwise, the place near where it should be that looks most like it.
                let follows = before + hop as i64;
                let like = |candidate: i64| -> f64 {
                    let (mut both, mut own) = (0.0f64, 1e-9f64);
                    for n in (0..hop as i64).step_by(2) {
                        let (a, b) = (sample(follows + n) as f64, sample(candidate + n) as f64);
                        both += a * b;
                        own += b * b;
                    }
                    both / own.sqrt()
                };
                let reach = loose / 2;
                (wanted - reach..=wanted + reach)
                    .max_by(|a, b| like(*a).total_cmp(&like(*b)))
                    .unwrap_or(wanted)
            }
            None => wanted,
        };
        before = Some(from);
        for (channel, out) in channels.iter().zip(&mut out) {
            for (n, weight) in shape.iter().enumerate() {
                let (to, read) = (place + n as i64, from + n as i64);
                if to >= 0 && (to as usize) < frames && read >= 0 && (read as usize) < channel.len() {
                    out[to as usize] += weight * channel[read as usize];
                }
            }
        }
        place += hop as i64;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::align;

    const RATE: u32 = 48_000;

    /// Short plucked notes at these instants, each a decaying sine.
    fn plucked(at: &[f64], seconds: f64) -> Vec<f32> {
        let mut out = vec![0.0f32; (seconds * RATE as f64) as usize];
        for (index, start) in at.iter().enumerate() {
            let from = (start * RATE as f64) as usize;
            let frequency = [196.0, 247.0, 294.0][index % 3];
            for n in 0..(0.25 * RATE as f64) as usize {
                let t = n as f64 / RATE as f64;
                if let Some(sample) = out.get_mut(from + n) {
                    *sample += (0.5 * (-t * 14.0).exp() * (std::f64::consts::TAU * frequency * t).sin()) as f32;
                }
            }
        }
        out
    }

    fn starts(sound: &[f32]) -> Vec<(f64, f64)> {
        let level = align::envelope(sound, RATE);
        align::starts(&level)
            .iter()
            .map(|start| (start.at as f64 * align::HOP, start.rise as f64))
            .collect()
    }

    #[test]
    fn a_player_who_drifts_is_brought_back_to_the_click() {
        // Eighth notes at 100 BPM for a minute and a half: on the click for the first third,
        // then sliding to 60 ms behind it, and staying there.
        let late = |at: f64| 0.06 * ((at - 30.0) / 30.0).clamp(0.0, 1.0);
        let clicks: Vec<f64> = (1..290).map(|n| n as f64 * 0.3).collect();
        let played: Vec<f64> = clicks.iter().map(|at| at + late(*at)).collect();
        let sound = plucked(&played, 90.0);
        let grid = Grid::read(100.0, 4, &starts(&sound));
        assert!(grid.trusted(), "{grid:?}");
        let (least, most) = grid.drifts().unwrap();
        assert!(most - least > 0.045, "{least} {most}");

        let map = Map::onto(&grid, 90.0, 1.0).unwrap();
        let tight = render(&[sound.clone()], RATE, &map).remove(0);
        assert_eq!(tight.len(), sound.len());
        // Read again, what was 60 ms apart along the song is within a few milliseconds.
        let again = Grid::read(100.0, 4, &starts(&tight));
        let (least, most) = again.drifts().unwrap();
        assert!(most - least < 0.012, "{least} {most}");
        assert!(again.offset.abs() < 0.012, "{}", again.offset);
        assert!(again.fit.unwrap() > grid.fit.unwrap());
        // As loud as it was: nothing was sung twice nor left out.
        let power = |sound: &[f32]| sound.iter().map(|x| (*x as f64).powi(2)).sum::<f64>();
        let ratio = power(&tight) / power(&sound);
        assert!((0.93..1.07).contains(&ratio), "{ratio}");
    }

    #[test]
    fn a_player_on_the_click_is_left_as_played() {
        let clicks: Vec<f64> = (1..190).map(|n| n as f64 * 0.3).collect();
        let sound = plucked(&clicks, 60.0);
        let grid = Grid::read(100.0, 4, &starts(&sound));
        let map = Map::onto(&grid, 60.0, 1.0).unwrap();
        let (least, most) = map.slides();
        assert!(least.abs() < 0.008 && most.abs() < 0.008, "{least} {most}");
        // Half of the way is half of the slide.
        let half = Map::onto(&grid, 60.0, 0.5).unwrap();
        assert!((half.slide_at(30.0) - map.slide_at(30.0) * 0.5).abs() < 1e-6);
    }

    #[test]
    fn the_map_reads_both_ways() {
        let map = Map {
            points: vec![(0.0, 0.0), (3.0, 2.95), (6.0, 6.02), (9.0, 9.0)],
        };
        for at in [0.0, 1.0, 3.0, 4.4, 8.9] {
            assert!((map.source(map.played(at)) - at).abs() < 1e-9);
        }
        assert!((map.slide_at(3.0) + 0.05).abs() < 1e-9);
        let (least, most) = map.slides();
        assert!((least + 0.05).abs() < 1e-9 && (most - 0.02).abs() < 1e-9);
    }
}
