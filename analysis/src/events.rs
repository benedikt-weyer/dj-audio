//! Short moments in a track's full parts, from its low band (below 150 Hz: the kick and the
//! bass) on its beats:
//!
//! - a **drop-out** (pull-out): the kick and bass pulled for a moment, one beat to two bars,
//!   and back (a longer gap is a breakdown, which [`structure`](crate::structure) finds);
//! - a **ratchet** (ratcheting): a roll of kick hits, three or more a beat and at least two
//!   more than the track has a beat in its full parts (so that a rolling bassline, a hit
//!   between the kicks, is not one).
//!
//! It works on the peaks of [`waveform`](crate::waveform) measured with the low band split at
//! [`LOW_MID_HZ`], 100 columns a second, so that a program that draws the waveform anyway
//! needs no second pass over the file ([`find`]); [`analyze_file`] measures them itself.

use std::path::Path;

use crate::waveform::{self, COLUMNS_PER_SECOND, Split};

/// Where the low band ends for the events: below it the kick and the bass.
pub const LOW_MID_HZ: u32 = 150;
/// The longest drop-out, in beats (two bars): longer is a breakdown.
pub const MAX_DROP_OUT_BEATS: usize = 8;
/// A beat is out when its low band is this much below its surroundings (about −10 dB).
const OUT_SHARE: f32 = 0.32;
/// ...and loud again around it at this much of them.
const BACK_SHARE: f32 = 0.6;
/// The beats around a moment that say how loud it is there (each way).
const AROUND: usize = 16;
/// The beats before and after a drop-out that must be full.
const FULL_AROUND: usize = 4;
/// A part is full where its low band is at least this share of the track's loud beats.
const FULL_SHARE: f32 = 0.5;
/// A kick hit is where the low band rises this much (dB) within 30 ms...
const HIT_RISE_DB: f32 = 6.0;
/// ...to at least this share of the loud beats' level...
const HIT_LEVEL: f32 = 0.35;
/// ...at least this long after the hit before (40 ms: a 1/32 note at 190 BPM).
const HIT_GAP_COLUMNS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    DropOut,
    Ratchet,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::DropOut => "Drop-out",
            Kind::Ratchet => "Ratchet",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub kind: Kind,
    /// Seconds.
    pub start: f64,
    pub end: f64,
    /// Its length in beats.
    pub beats: usize,
    /// For a ratchet, the kick hits a beat (the median of its beats); 0 for a drop-out.
    pub hits_per_beat: u32,
}

/// The events of the audio file at `path`, on its `beats` (seconds).
pub fn analyze_file(path: &Path, beats: &[f64]) -> Result<Vec<Event>, String> {
    let split = Split {
        low_mid_hz: LOW_MID_HZ,
        mid_high_hz: waveform::DEFAULT_MID_HIGH_HZ,
    };
    let peaks = waveform::analyze_file(path, split).map_err(|error| match error {
        waveform::AnalyzeError::NotFound => format!("there is no file {}", path.display()),
        waveform::AnalyzeError::Failed(error) => error,
    })?;
    Ok(find(beats, &peaks.columns))
}

/// The events on `beats` (seconds) in `columns`: the waveform's peaks, 100 a second, the low
/// band first and split at [`LOW_MID_HZ`].
pub fn find(beats: &[f64], columns: &[[f32; 3]]) -> Vec<Event> {
    if beats.len() < 2 * AROUND || columns.is_empty() {
        return Vec::new();
    }
    let low: Vec<f32> = columns.iter().map(|column| column[0]).collect();
    let spans = spans(beats, low.len());
    // Each beat's level: the mean of its low band.
    let levels: Vec<f32> = spans
        .iter()
        .map(|&(from, to)| low[from..to].iter().sum::<f32>() / (to - from).max(1) as f32)
        .collect();
    let loud = percentile(&levels, 0.9).max(1e-6);
    let around: Vec<f32> = (0..levels.len())
        .map(|beat| {
            let from = beat.saturating_sub(AROUND);
            let to = (beat + AROUND + 1).min(levels.len());
            percentile(&levels[from..to], 0.75)
        })
        .collect();

    let mut events = drop_outs(beats, &levels, &around, loud);
    events.extend(ratchets(beats, &spans, &low, &levels, loud));
    events.sort_by(|a, b| a.start.total_cmp(&b.start));
    events
}

/// The columns of each beat: from its start to the next beat's (the last as long as the one
/// before).
fn spans(beats: &[f64], columns: usize) -> Vec<(usize, usize)> {
    let per_second = f64::from(COLUMNS_PER_SECOND);
    beats
        .iter()
        .enumerate()
        .map(|(index, &start)| {
            let end = match beats.get(index + 1) {
                Some(&next) => next,
                None => start + (start - beats[index.saturating_sub(1)]).max(0.01),
            };
            let from = ((start * per_second) as usize).min(columns);
            let to = ((end * per_second) as usize).clamp(from, columns);
            (from, to.max((from + 1).min(columns)))
        })
        .collect()
}

/// The value at `share` (0 to 1) of `values` sorted.
fn percentile(values: &[f32], share: f32) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f32::total_cmp);
    sorted[((sorted.len() - 1) as f32 * share).round() as usize]
}

/// Runs of beats far below their surroundings in a full part, one beat to two bars long, with
/// full beats before and after.
fn drop_outs(beats: &[f64], levels: &[f32], around: &[f32], loud: f32) -> Vec<Event> {
    let full = |beat: usize| around[beat] >= FULL_SHARE * loud;
    let out = |beat: usize| full(beat) && levels[beat] < OUT_SHARE * around[beat];
    let back = |beat: usize| levels[beat] >= BACK_SHARE * around[beat] && full(beat);
    let mut events = Vec::new();
    let mut beat = 0;
    while beat < levels.len() {
        if !out(beat) {
            beat += 1;
            continue;
        }
        let start = beat;
        while beat < levels.len() && out(beat) {
            beat += 1;
        }
        let length = beat - start;
        let before = start >= FULL_AROUND && (start - FULL_AROUND..start).all(back);
        let after = beat + FULL_AROUND <= levels.len() && (beat..beat + FULL_AROUND).all(back);
        if length <= MAX_DROP_OUT_BEATS && before && after {
            events.push(Event {
                kind: Kind::DropOut,
                start: beats[start],
                end: beats.get(beat).copied().unwrap_or(beats[beat - 1]),
                beats: length,
                hits_per_beat: 0,
            });
        }
    }
    events
}

/// The kick hits in `low`: columns where it rises sharply to a loud level.
fn hits(low: &[f32], loud: f32) -> Vec<usize> {
    let db = |value: f32| 20.0 * value.max(1e-6).log10();
    let mut hits: Vec<usize> = Vec::new();
    for column in 3..low.len() {
        let before = low[column - 3..column]
            .iter()
            .copied()
            .fold(f32::INFINITY, f32::min);
        let rising = db(low[column]) - db(before) >= HIT_RISE_DB;
        // (On the peak of the rise: the next column is not higher.)
        let top = low.get(column + 1).is_none_or(|next| *next <= low[column]);
        if rising && top && low[column] >= HIT_LEVEL * loud {
            match hits.last() {
                Some(&last) if column - last < HIT_GAP_COLUMNS => {}
                _ => hits.push(column),
            }
        }
    }
    hits
}

/// Runs of beats with three or more kick hits, at least two more than the track's full beats
/// have.
fn ratchets(
    beats: &[f64],
    spans: &[(usize, usize)],
    low: &[f32],
    levels: &[f32],
    loud: f32,
) -> Vec<Event> {
    // (The level of a single column is higher than a beat's mean: the hits' measure.)
    let peak_loud = percentile(low, 0.95).max(1e-6);
    let hits = hits(low, peak_loud);
    let counts: Vec<u32> = spans
        .iter()
        .map(|&(from, to)| hits.iter().filter(|&&hit| hit >= from && hit < to).count() as u32)
        .collect();
    let full_counts: Vec<f32> = counts
        .iter()
        .zip(levels)
        .filter(|(_, level)| **level >= FULL_SHARE * loud)
        .map(|(count, _)| *count as f32)
        .collect();
    let usual = percentile(&full_counts, 0.5).round() as u32;
    let rolling = |beat: usize| counts[beat] >= 3.max(usual + 2);
    let mut events = Vec::new();
    let mut beat = 0;
    while beat < counts.len() {
        if !rolling(beat) {
            beat += 1;
            continue;
        }
        let start = beat;
        while beat < counts.len() && rolling(beat) {
            beat += 1;
        }
        let mut per_beat: Vec<u32> = counts[start..beat].to_vec();
        per_beat.sort_unstable();
        events.push(Event {
            kind: Kind::Ratchet,
            start: beats[start],
            end: beats.get(beat).copied().unwrap_or(beats[beat - 1]),
            beats: beat - start,
            hits_per_beat: per_beat[per_beat.len() / 2],
        });
    }
    events
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A track at 120 BPM (a beat is 50 columns) of `bars` bars of kicks: a short loud hit on
    /// every beat that dies away, and a low bass under it; `hits` says how many hits beat
    /// `beat` has (0: none, the bass too pulled).
    fn track(bars: usize, hits: impl Fn(usize) -> usize) -> (Vec<f64>, Vec<[f32; 3]>) {
        let count = bars * 4;
        let beats: Vec<f64> = (0..count).map(|beat| beat as f64 * 0.5).collect();
        let mut columns = vec![[0.0f32; 3]; count * 50];
        for beat in 0..count {
            let n = hits(beat);
            for column in 0..50 {
                let at = beat * 50 + column;
                if n == 0 {
                    columns[at][0] = 0.01;
                    continue;
                }
                // Each hit: loud, falling to the bass's level.
                let every = 50 / n;
                let since = column % every;
                let kick = 0.9 * (-(since as f32) / 4.0).exp();
                columns[at][0] = kick.max(0.15);
            }
        }
        (beats, columns)
    }

    #[test]
    fn a_kick_pulled_for_a_beat_or_a_bar_is_a_drop_out() {
        // 32 bars of kicks, the kick pulled on beat 40 and over bar 20 (beats 80 to 83).
        let (beats, columns) = track(32, |beat| match beat {
            40 | 80..=83 => 0,
            _ => 1,
        });
        let events = find(&beats, &columns);
        let drop_outs: Vec<(f64, usize)> = events
            .iter()
            .filter(|e| e.kind == Kind::DropOut)
            .map(|e| (e.start, e.beats))
            .collect();
        assert_eq!(drop_outs, [(20.0, 1), (40.0, 4)]);
        assert!(events.iter().all(|e| e.kind == Kind::DropOut), "{events:?}");
    }

    #[test]
    fn a_long_gap_is_a_breakdown_not_a_drop_out() {
        let (beats, columns) = track(32, |beat| if (40..56).contains(&beat) { 0 } else { 1 });
        assert!(find(&beats, &columns).is_empty());
    }

    #[test]
    fn a_roll_of_kicks_is_a_ratchet_and_a_rolling_bass_is_not() {
        // Kicks on the beat, and a roll of four a beat over beats 60 to 63.
        let (beats, columns) = track(32, |beat| if (60..64).contains(&beat) { 4 } else { 1 });
        let events = find(&beats, &columns);
        assert_eq!(events.len(), 1, "{events:?}");
        let ratchet = &events[0];
        assert_eq!(ratchet.kind, Kind::Ratchet);
        assert_eq!(
            (ratchet.start, ratchet.beats, ratchet.hits_per_beat),
            (30.0, 4, 4)
        );

        // Two hits every beat throughout (a kick and a rolling bass): nothing.
        let (beats, columns) = track(32, |_| 2);
        assert!(find(&beats, &columns).is_empty());
    }
}
