//! Putting a voice in time: the take is cut where it dips, each piece slides towards the nearest
//! line of the grid, and a short fade closes each cut. Nothing is stretched: a piece keeps its
//! length and its sound, only its place changes, so only what is separated from its neighbours by
//! a deep dip of the level can move: words and phrases, not the syllables inside them.
//!
//! The grid is not taken on trust. Its step comes from the tempo, but where its lines fall is read
//! from what the other tracks play, and if they do not play on a grid of that tempo, the voice is
//! left where it is.

use std::f64::consts::TAU;

/// Seconds between two readings of the level.
pub const HOP: f64 = 0.005;
/// Lowest level read, in decibels.
const FLOOR: f32 = -90.0;
/// A sound starts where the level rises by this much within [`RISE_WITHIN`]. A choice.
const RISE: f32 = 10.0;
const RISE_WITHIN: f64 = 0.060;
/// Two starts are at least this far apart: shorter than the shortest syllable that is sung.
const APART: f64 = 0.100;
/// A start counts if it reaches this far under the loud moments of the track, in decibels.
const UNDER_THE_LOUD: f32 = 25.0;
/// The cut goes to the lowest point of the level in this much time before a start.
const DIP_WITHIN: f64 = 0.120;
/// A take is only cut where it dips this far under its loud moments, in decibels: between words
/// and phrases, where a gap of a few hundredths of a second is silence in silence. A dip between
/// two syllables of a held phrase is not a place to cut: sliding one against the other would
/// open a hole in the sound or sing a piece of it twice. A choice.
pub const QUIET: f32 = 24.0;
/// The instant of a start is where the level comes within this of the top it rises to.
const NEAR_THE_TOP: f32 = 6.0;
/// A piece moves only if its start is nearer to a line than this share of the step, and than
/// [`FARTHEST`] seconds: further away, it was probably sung between the lines on purpose. Choices.
pub const REACH: f64 = 0.35;
pub const FARTHEST: f64 = 0.080;
/// A start this near to its line is in time: twice what the level is read to, and under what a
/// listener tells apart. It is not cut.
pub const IN_TIME: f64 = 0.010;
/// Fade at each end of a piece, in seconds.
pub const FADE: f64 = 0.005;
/// How well the other tracks must sit on the grid for it to be trusted, 0 to 1: the length of the
/// mean of their starts turned around the step of the grid. Starts at random give about one over
/// the root of their number. A choice.
pub const FIT_NEEDED: f64 = 0.4;
/// Fewer starts than this say nothing about a grid.
pub const STARTS_NEEDED: usize = 16;

/// Level of a channel every [`HOP`], in decibels, read over two hops.
pub fn envelope(mono: &[f32], rate: u32) -> Vec<f32> {
    let hop = ((rate as f64 * HOP) as usize).max(1);
    let mut sums = Vec::with_capacity(mono.len() / hop + 1);
    for slice in mono.chunks(hop) {
        sums.push(slice.iter().map(|x| (*x as f64) * (*x as f64)).sum::<f64>());
    }
    (0..sums.len())
        .map(|n| {
            let power = (sums[n] + sums[n.saturating_sub(1)]) / (2 * hop) as f64;
            (10.0 * power.max(1e-12).log10()).max(FLOOR as f64) as f32
        })
        .collect()
}

/// The mean of the channels.
pub fn mono(channels: &[Vec<f32>]) -> Vec<f32> {
    let frames = channels.iter().map(Vec::len).max().unwrap_or(0);
    let mut sum = vec![0.0f32; frames];
    for channel in channels {
        for (slot, x) in sum.iter_mut().zip(channel) {
            *slot += x / channels.len() as f32;
        }
    }
    sum
}

/// Where a sound starts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Start {
    /// Reading of the level where the sound is taken to start.
    pub at: usize,
    /// The lowest reading before it: where a cut does least harm.
    pub dip: usize,
    /// How far the level rises, in decibels.
    pub rise: f32,
}

/// The level that the loud moments of a track reach: what it is above a twentieth of the time.
fn loud(envelope: &[f32]) -> f32 {
    let mut sorted = envelope.to_vec();
    sorted.sort_by(f32::total_cmp);
    sorted.get(sorted.len() * 19 / 20).copied().unwrap_or(FLOOR)
}

/// The starts of the sounds of a track, from its level.
pub fn starts(envelope: &[f32]) -> Vec<Start> {
    let frames = |seconds: f64| (seconds / HOP).round() as usize;
    let (within, apart, dip_within) = (frames(RISE_WITHIN), frames(APART), frames(DIP_WITHIN));
    let floor = loud(envelope) - UNDER_THE_LOUD;
    let mut found: Vec<Start> = Vec::new();
    let mut n = 1;
    while n < envelope.len() {
        let low = envelope[n.saturating_sub(within)..n]
            .iter()
            .copied()
            .fold(f32::INFINITY, f32::min);
        if envelope[n] < floor || envelope[n] - low < RISE {
            n += 1;
            continue;
        }
        // The top the level rises to, and the instant it comes near it.
        let ahead = &envelope[n..(n + apart).min(envelope.len())];
        let top = ahead.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let from = n.saturating_sub(dip_within);
        let dip = (from..n)
            .min_by(|a, b| envelope[*a].total_cmp(&envelope[*b]))
            .unwrap_or(from);
        let at = (dip..n + ahead.len())
            .find(|&k| envelope[k] >= top - NEAR_THE_TOP)
            .unwrap_or(n);
        if found.last().is_none_or(|last| dip > last.at && at >= last.at + apart) {
            found.push(Start {
                at,
                dip,
                rise: top - envelope[dip],
            });
        }
        n = at.max(n) + apart;
    }
    found
}

/// Players drift against the click: a guitar sits 60 ms behind it in a verse and on it in the
/// next. The voice was sung with them, not with the click, so where the lines fall is read again
/// passage by passage: over this many seconds around each instant, every [`DRIFT_EVERY`]
/// seconds. Long enough to hold a few bars of starts, short enough to follow a hand. Choices.
pub const DRIFT_OVER: f64 = 12.0;
pub const DRIFT_EVERY: f64 = 3.0;
/// A passage with fewer starts than this says nothing: it takes what its neighbours say.
const DRIFT_STARTS: usize = 8;

/// The lines the voice is put on.
#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    /// Seconds between two lines.
    pub step: f64,
    /// Where the lines fall against the start of the files, in seconds, within half a step, over
    /// the whole song.
    pub offset: f64,
    /// How well the tracks it was read from sit on it, 0 to 1; `None` if it was not read from any.
    pub fit: Option<f64>,
    /// How far the lines are from `offset` around each instant, in seconds, every
    /// [`DRIFT_EVERY`] seconds from the start of the song: positive where the tracks play later.
    /// Empty if they were not read passage by passage.
    pub drift: Vec<f64>,
}

impl Grid {
    /// The grid of a tempo, in lines per beat, as the starts of the other tracks place it.
    /// `starts` are in seconds, with a weight each.
    ///
    /// A player sits on the beat and its half far better than on the sixteenth: a hand that is
    /// thirty milliseconds loose spreads its starts over a fifth of a step of a sixteenth at
    /// 100 BPM, and no more than a tenth of that of an eighth. So the fit is also read on the
    /// coarser grids of the same tempo, down to the beat, and the one the tracks sit on best
    /// says how far the grid is trusted and where its lines fall: every line of a coarser grid
    /// is a line of this one.
    pub fn read(bpm: f64, per_beat: u32, starts: &[(f64, f64)]) -> Grid {
        let per_beat = per_beat.max(1);
        let step = 60.0 / bpm / per_beat as f64;
        if starts.len() < STARTS_NEEDED {
            return Grid {
                step,
                offset: 0.0,
                fit: None,
                drift: Vec::new(),
            };
        }
        // The offset and the fit of the starts against lines this far apart.
        let against = |step: f64| {
            let (mut x, mut y, mut total) = (0.0, 0.0, 0.0);
            for (at, weight) in starts {
                let turn = TAU * (at / step).fract();
                x += weight * turn.cos();
                y += weight * turn.sin();
                total += weight;
            }
            (y.atan2(x) / TAU * step, (x * x + y * y).sqrt() / total.max(1e-12))
        };
        let (mut offset, mut fit) = against(step);
        // The step the tracks sit on best: the one their drift is read on.
        let mut judged = step;
        let mut lines = per_beat;
        while lines % 2 == 0 {
            lines /= 2;
            let wide = 60.0 / bpm / lines as f64;
            let (coarse, held) = against(wide);
            if held > fit {
                // Brought back to within half a step of the fine grid.
                (offset, fit, judged) = (coarse - (coarse / step).round() * step, held, wide);
            }
        }
        let mut grid = Grid {
            step,
            offset,
            fit: Some(fit),
            drift: Vec::new(),
        };
        if grid.trusted() {
            grid.drift = drift(starts, offset, judged);
        }
        grid
    }

    /// Where the lines fall around an instant, in seconds.
    pub fn offset_at(&self, seconds: f64) -> f64 {
        let Some(last) = self.drift.len().checked_sub(1) else {
            return self.offset;
        };
        let place = (seconds / DRIFT_EVERY).clamp(0.0, last as f64);
        let (before, share) = (place.floor() as usize, place.fract());
        let after = (before + 1).min(last);
        self.offset + self.drift[before] + (self.drift[after] - self.drift[before]) * share
    }

    /// The least and the most the lines move from `offset` along the song, in seconds.
    pub fn drifts(&self) -> Option<(f64, f64)> {
        let least = self.drift.iter().copied().reduce(f64::min)?;
        let most = self.drift.iter().copied().reduce(f64::max)?;
        Some((least, most))
    }

    /// Whether the voice may be put on it.
    pub fn trusted(&self) -> bool {
        self.fit.is_none_or(|fit| fit >= FIT_NEEDED)
    }

    /// From an instant to the nearest line, in seconds: positive if the line comes after.
    pub fn to_line(&self, seconds: f64) -> f64 {
        let lines = (seconds - self.offset_at(seconds)) / self.step;
        (lines.round() - lines) * self.step
    }
}

/// How far the starts sit from lines `step` apart and offset by `offset`, around each instant of
/// the song: see [`Grid::drift`]. A passage that says nothing, for want of starts or because
/// they do not agree, takes what the nearest ones that do say; if none does, there is no drift.
fn drift(starts: &[(f64, f64)], offset: f64, step: f64) -> Vec<f64> {
    let end = starts.iter().map(|start| start.0).fold(0.0, f64::max);
    let count = (end / DRIFT_EVERY).ceil() as usize + 1;
    let read: Vec<Option<f64>> = (0..count)
        .map(|index| {
            let centre = index as f64 * DRIFT_EVERY;
            let (mut x, mut y, mut total, mut heard) = (0.0, 0.0, 0.0, 0);
            for (at, weight) in starts {
                // Starts count for less towards the ends of the passage.
                let near = 1.0 - (at - centre).abs() / (DRIFT_OVER / 2.0);
                if near <= 0.0 {
                    continue;
                }
                let turn = TAU * ((at - offset) / step).fract();
                x += weight * near * turn.cos();
                y += weight * near * turn.sin();
                total += weight * near;
                heard += 1;
            }
            let fit = (x * x + y * y).sqrt() / total.max(1e-12);
            (heard >= DRIFT_STARTS && fit >= FIT_NEEDED).then(|| y.atan2(x) / TAU * step)
        })
        .collect();
    if read.iter().all(Option::is_none) {
        return Vec::new();
    }
    (0..count)
        .map(|index| {
            let before = (0..=index).rev().find_map(|at| read[at].map(|value| (at, value)));
            let after = (index..count).find_map(|at| read[at].map(|value| (at, value)));
            match (before, after) {
                (Some((from, a)), Some((to, b))) if to > from => {
                    a + (b - a) * (index - from) as f64 / (to - from) as f64
                }
                (Some((_, value)), _) | (_, Some((_, value))) => value,
                (None, None) => 0.0,
            }
        })
        .collect()
}

/// A stretch of the take and how far it slides, in samples: positive is later.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    pub from: usize,
    pub to: usize,
    pub shift: i64,
}

/// A take cut in pieces that follow one another without overlapping.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Aligned {
    pub pieces: Vec<Piece>,
    /// Length of the fade at each end of a piece, in samples.
    pub fade: usize,
    /// Starts that were within reach of a line, and how far from it they were on average before
    /// and after, in milliseconds.
    pub within_reach: usize,
    pub was_off_ms: f64,
    pub is_off_ms: f64,
    /// Starts found in all, those inside a phrase included.
    pub starts: usize,
}

impl Aligned {
    /// Whether anything moved.
    pub fn moved(&self) -> bool {
        self.pieces.iter().any(|piece| piece.shift != 0)
    }
}

/// Cuts a take at the dips before its starts and slides each piece `strength` of the way to the
/// nearest line (1 for all the way). `follow` says how far the tracks the grid was read from are
/// slid at an instant, in seconds, when they are themselves brought back to the tempo: each piece
/// goes with them, so that the voice stays where it was sung against them.
pub fn align(mono: &[f32], rate: u32, grid: &Grid, strength: f64, follow: &dyn Fn(f64) -> f64) -> Aligned {
    let envelope = envelope(mono, rate);
    let starts = starts(&envelope);
    let hop = ((rate as f64 * HOP) as usize).max(1);
    let strength = strength.clamp(0.0, 1.0);
    let reach = (REACH * grid.step).min(FARTHEST);
    let (mut within_reach, mut was, mut is) = (0, 0.0, 0.0);
    // Where each piece begins in the take, and its slide. The first holds what comes before the
    // first start and stays put.
    let with = |seconds: f64| (follow(seconds) * rate as f64).round() as i64;
    let mut cuts: Vec<(usize, i64)> = vec![(0, with(0.0))];
    let quiet = loud(&envelope) - QUIET;
    for start in starts.iter().filter(|start| envelope[start.dip] <= quiet) {
        let away = grid.to_line(start.at as f64 * HOP);
        let mut own = 0;
        if away.abs() <= reach {
            if away.abs() > IN_TIME {
                own = (strength * away * rate as f64).round() as i64;
            }
            within_reach += 1;
            was += away.abs();
            is += (away - own as f64 / rate as f64).abs();
        }
        let shift = own + with(start.at as f64 * HOP);
        let cut = (start.dip * hop).min(mono.len());
        // A slide of less than a millisecond from the piece before is not worth a cut.
        let previous = cuts.last().map_or(0, |last| last.1);
        if (shift - previous).abs() < (rate / 1000) as i64 {
            continue;
        }
        if cut > cuts.last().map_or(0, |last| last.0) {
            cuts.push((cut, shift));
        } else if let Some(last) = cuts.last_mut() {
            last.1 = shift;
        }
    }
    let mut pieces: Vec<Piece> = Vec::with_capacity(cuts.len());
    for (n, &(from, shift)) in cuts.iter().enumerate() {
        let mut to = cuts.get(n + 1).map_or(mono.len(), |next| next.0);
        // Where the next piece slides earlier than this one, the tail of this one gives way: it
        // is the end of a sound that dies, when the head of the next one is its start.
        if let Some(&(_, next)) = cuts.get(n + 1) {
            if shift > next {
                to = to.saturating_sub((shift - next) as usize).max(from);
            }
        }
        // Nothing is played from before the start of the song.
        let from = from.max((-shift).max(0) as usize).min(to);
        if to > from {
            pieces.push(Piece { from, to, shift });
        }
    }
    let scale = 1000.0 / within_reach.max(1) as f64;
    Aligned {
        pieces,
        fade: (rate as f64 * FADE) as usize,
        within_reach,
        was_off_ms: was * scale,
        is_off_ms: is * scale,
        starts: starts.len(),
    }
}

/// The gain of a piece at one of its samples: it fades in and out, but not at the two ends of the
/// take, and never for more than a quarter of its length.
fn fade_gain(piece: &Piece, at: usize, fade: usize, length: usize) -> f32 {
    let fade = fade.min((piece.to - piece.from) / 4).max(1);
    let mut gain = 1.0f32;
    if piece.from > 0 {
        gain = gain.min((at - piece.from) as f32 / fade as f32);
    }
    if piece.to < length {
        gain = gain.min((piece.to - 1 - at) as f32 / fade as f32);
    }
    gain.clamp(0.0, 1.0)
}

/// The take as its pieces play it.
pub fn render(channels: &[Vec<f32>], aligned: &Aligned) -> Vec<Vec<f32>> {
    channels
        .iter()
        .map(|channel| {
            let mut out = vec![0.0f32; channel.len()];
            for piece in &aligned.pieces {
                for at in piece.from..piece.to.min(channel.len()) {
                    let place = at as i64 + piece.shift;
                    if place >= 0 && (place as usize) < out.len() {
                        out[place as usize] += channel[at] * fade_gain(piece, at, aligned.fade, channel.len());
                    }
                }
            }
            out
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    /// Sung syllables: each starts at the given second and lasts 0.2 s, with a quick rise and a
    /// slow fall, on a little noise.
    fn syllables(at: &[f64], seconds: f64) -> Vec<f32> {
        let mut seed = 7u32;
        let mut out: Vec<f32> = (0..(seconds * RATE as f64) as usize)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                ((seed >> 8) as f32 / (1u32 << 23) as f32 - 1.0) * 0.0005
            })
            .collect();
        for start in at {
            let first = (start * RATE as f64) as usize;
            for n in 0..(0.2 * RATE as f64) as usize {
                let time = n as f64 / RATE as f64;
                let shape = (time / 0.008).min(1.0) * (-time / 0.07).exp();
                if let Some(slot) = out.get_mut(first + n) {
                    *slot += (0.5 * shape * (TAU * 220.0 * time).sin()) as f32;
                }
            }
        }
        out
    }

    fn found(take: &[f32]) -> Vec<f64> {
        starts(&envelope(take, RATE))
            .iter()
            .map(|start| start.at as f64 * HOP)
            .collect()
    }

    #[test]
    fn the_starts_of_the_syllables_are_found_where_they_are() {
        let sung = [0.5, 1.03, 1.47, 2.0, 2.52];
        let starts = found(&syllables(&sung, 3.0));
        assert_eq!(starts.len(), sung.len(), "{starts:?}");
        for (found, sung) in starts.iter().zip(sung) {
            assert!((found - sung).abs() < 0.012, "{found} for {sung}");
        }
    }

    #[test]
    fn each_piece_goes_the_asked_share_of_the_way_to_its_line() {
        // A grid of half a second; syllables up to 40 ms early or late.
        let sung = [0.5, 1.03, 1.47, 2.0, 2.52];
        let take = syllables(&sung, 3.0);
        let grid = Grid {
            step: 0.5,
            offset: 0.0,
            fit: None,
            drift: Vec::new(),
        };
        for (strength, left) in [(1.0, 0.0), (0.5, 0.5)] {
            let aligned = align(&take, RATE, &grid, strength, &|_| 0.0);
            assert_eq!(aligned.within_reach, 5);
            let after = found(&render(std::slice::from_ref(&take), &aligned)[0]);
            assert_eq!(after.len(), sung.len(), "{after:?}");
            for (after, sung) in after.iter().zip(sung) {
                let line = (sung * 2.0).round() / 2.0;
                let wanted = line + left * (sung - line);
                assert!((after - wanted).abs() < 0.008, "{after} for {wanted} at {strength}");
            }
            assert!(
                aligned.is_off_ms <= aligned.was_off_ms * left + 1000.0 * IN_TIME / 2.0,
                "{aligned:?}"
            );
        }
    }

    #[test]
    fn what_is_on_the_line_or_far_from_it_is_not_cut() {
        // On the lines, and one syllable a fifth of a second off: out of reach.
        let take = syllables(&[0.5, 1.0, 1.2, 1.5], 2.5);
        let grid = Grid {
            step: 0.5,
            offset: 0.0,
            fit: None,
            drift: Vec::new(),
        };
        let aligned = align(&take, RATE, &grid, 1.0, &|_| 0.0);
        assert!(!aligned.moved(), "{:?}", aligned.pieces);
        assert_eq!(aligned.pieces.len(), 1);
        assert_eq!(render(std::slice::from_ref(&take), &aligned)[0], take);
    }

    #[test]
    fn the_pieces_never_overlap_and_lose_nothing_but_tails() {
        let sung = [0.46, 1.04, 1.46, 2.04, 2.5];
        let take = syllables(&sung, 3.0);
        let grid = Grid {
            step: 0.5,
            offset: 0.0,
            fit: None,
            drift: Vec::new(),
        };
        let aligned = align(&take, RATE, &grid, 1.0, &|_| 0.0);
        assert!(aligned.pieces.len() >= 4);
        for pair in aligned.pieces.windows(2) {
            assert!(pair[0].to <= pair[1].from, "the take is read once: {pair:?}");
            assert!(
                pair[0].to as i64 + pair[0].shift <= pair[1].from as i64 + pair[1].shift,
                "two pieces play at once: {pair:?}"
            );
        }
    }

    #[test]
    fn a_held_phrase_moves_in_one_piece() {
        // Two phrases of three syllables that run into one another: the level only falls by a
        // few decibels between the syllables. The first is 40 ms late, the second 40 ms early.
        let take = syllables(&[0.54, 0.69, 0.84, 1.96, 2.11, 2.26], 3.5);
        let level = envelope(&take, RATE);
        assert!(starts(&level).len() >= 2);
        let grid = Grid {
            step: 0.5,
            offset: 0.0,
            fit: None,
            drift: Vec::new(),
        };
        let aligned = align(&take, RATE, &grid, 1.0, &|_| 0.0);
        assert_eq!(
            aligned.pieces.len(),
            3,
            "the lead-in and the two phrases: {:?}",
            aligned.pieces
        );
        assert_eq!(aligned.within_reach, 2);
        for (piece, wanted) in aligned.pieces[1..].iter().zip([-0.04, 0.04]) {
            assert!((piece.shift as f64 / RATE as f64 - wanted).abs() < 0.008, "{piece:?}");
        }
    }

    #[test]
    fn the_grid_is_read_from_what_the_band_plays() {
        // A band on eighth notes at 120, everything 20 ms late: the lines are where it plays.
        let played: Vec<(f64, f64)> = (0..40).map(|n| (n as f64 * 0.25 + 0.02, 1.0)).collect();
        let grid = Grid::read(120.0, 4, &played);
        assert!((grid.step - 0.125).abs() < 1e-9);
        assert!((grid.offset - 0.02).abs() < 0.001, "{grid:?}");
        assert!(grid.trusted() && grid.fit.unwrap() > 0.95);
        assert!((grid.to_line(1.0) - 0.02).abs() < 0.001);
        // The same band against a tempo that is not its own: no grid to trust.
        let wrong = Grid::read(97.0, 4, &played);
        assert!(!wrong.trusted(), "{wrong:?}");
        // Too few starts to tell: the lines of the tempo, as they are.
        let few = Grid::read(120.0, 4, &played[..5]);
        assert!(few.trusted() && few.fit.is_none() && few.offset == 0.0);
    }

    #[test]
    fn a_loose_hand_on_eighth_notes_still_gives_a_grid_of_sixteenths() {
        // A guitar at 100 BPM, 20 ms late, each stroke up to 45 ms early or late: too loose to
        // sit on the sixteenths, which are 150 ms apart, but plainly on the eighths.
        let mut seed = 7u32;
        let mut loose = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f64 / (1u32 << 24) as f64 * 0.09 - 0.045
        };
        let played: Vec<(f64, f64)> = (0..400).map(|n| (n as f64 * 0.3 + 0.02 + loose(), 1.0)).collect();
        let grid = Grid::read(100.0, 4, &played);
        assert!((grid.step - 0.15).abs() < 1e-9);
        assert!(grid.trusted(), "{grid:?}");
        assert!((grid.offset - 0.02).abs() < 0.008, "{grid:?}");
        // Against another tempo it is still no grid.
        assert!(!Grid::read(93.0, 4, &played).trusted());
    }

    #[test]
    fn the_lines_follow_a_player_who_drifts_against_the_click() {
        // Eighth notes at 100 BPM for two minutes: on the click in the first, 50 ms behind it
        // in the second.
        let late = |at: f64| if at < 60.0 { 0.0 } else { 0.05 };
        let played: Vec<(f64, f64)> = (0..400)
            .map(|n| n as f64 * 0.3)
            .map(|at| (at + late(at), 1.0))
            .collect();
        let grid = Grid::read(100.0, 4, &played);
        assert!(grid.trusted(), "{grid:?}");
        assert!((grid.offset_at(20.0) - 0.0).abs() < 0.005, "{}", grid.offset_at(20.0));
        assert!(
            (grid.offset_at(100.0) - 0.05).abs() < 0.005,
            "{}",
            grid.offset_at(100.0)
        );
        // A word sung with the player in the second minute is on a line, not 50 ms off one.
        assert!(grid.to_line(90.0 + 0.05).abs() < 0.005);
        let (least, most) = grid.drifts().unwrap();
        assert!((most - least - 0.05).abs() < 0.008, "{least} {most}");
        // A passage where nothing plays takes what is played around it.
        let gap: Vec<(f64, f64)> = played
            .iter()
            .copied()
            .filter(|(at, _)| !(70.0..100.0).contains(at))
            .collect();
        let grid = Grid::read(100.0, 4, &gap);
        assert!((grid.offset_at(85.0) - 0.05).abs() < 0.005, "{}", grid.offset_at(85.0));
    }
}
