//! Short moments in a track's full parts, from its low band (below 150 Hz: the kick and the
//! bass) on its beats:
//!
//! - a **drop-out** (pull-out): the kick and bass pulled for a moment, half a beat to two bars,
//!   and back (a longer gap is a breakdown, which [`structure`](crate::structure) finds); all of
//!   the low end, or part of it (a partial drop-out: its `depth` says how much is left), or the
//!   bass between the kicks while the kick goes on (`kick_kept`);
//! - a **ratchet** (ratcheting): a roll of kick hits, three or more a beat and at least two
//!   more than the track has a beat in its full parts (so that a rolling bassline, a hit
//!   between the kicks, is not one).
//!
//! It works on the peaks of [`waveform`](crate::waveform) measured with the low band split at
//! [`LOW_MID_HZ`], 100 columns a second, so that a program that draws the waveform anyway
//! needs no second pass over the file ([`find`]); [`analyze_file`] measures them itself.

use std::path::Path;

use crate::structure::State;
use crate::waveform::{self, COLUMNS_PER_SECOND, Split};

/// The bars a mix out should leave before the end of the track ([`leaves_bars`]).
pub const MIN_MIX_OUT_BARS: usize = 8;

/// Where the low band ends for the events: below it the kick and the bass.
pub const LOW_MID_HZ: u32 = 150;
/// The longest drop-out, in beats (two bars): longer is a breakdown.
pub const MAX_DROP_OUT_BEATS: usize = 8;
/// A half beat is out when its low band is at most this share of its surroundings (about
/// −5 dB): partly pulled, or all.
const OUT_SHARE: f32 = 0.55;
/// The beats around a moment that say how loud it is there (each way).
const AROUND: usize = 16;
/// The half beats before and after a drop-out that must be full: half a beat (a stutter, half
/// a beat pulled in beat after beat, is one drop-out a beat).
const FULL_AROUND: usize = 1;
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
    /// Its length in beats (a drop-out's in halves).
    pub beats: f64,
    /// For a ratchet, the kick hits a beat (the median of its beats); 0 for a drop-out.
    pub hits_per_beat: u32,
    /// For a drop-out, how much of the low band is left in it against its surroundings: 0 all
    /// gone, 0.55 the most a partial one has. 0 for a ratchet.
    pub depth: f32,
    /// For a drop-out, the kick went on in it: only what is between the kicks (the bass) was
    /// pulled, beat after beat.
    pub kick_kept: bool,
}

/// The events of the audio file at `path`, on its `beats` (seconds), in its full parts: not in
/// the breaks and quiet parts of `sections` (the structure's; empty: anywhere).
pub fn analyze_file(
    path: &Path,
    beats: &[f64],
    sections: &[(f64, f64, State)],
) -> Result<Vec<Event>, String> {
    let split = Split {
        low_mid_hz: LOW_MID_HZ,
        mid_high_hz: waveform::DEFAULT_MID_HIGH_HZ,
    };
    let peaks = waveform::analyze_file(path, split).map_err(|error| match error {
        waveform::AnalyzeError::NotFound => format!("there is no file {}", path.display()),
        waveform::AnalyzeError::Failed(error) => error,
    })?;
    Ok(find(beats, &peaks.columns, sections))
}

/// The events on `beats` (seconds) in `columns`: the waveform's peaks, 100 a second, the low
/// band first and split at [`LOW_MID_HZ`]; none in the breaks and quiet parts of `sections`
/// (the structure's; empty, or without a full part: anywhere).
pub fn find(beats: &[f64], columns: &[[f32; 3]], sections: &[(f64, f64, State)]) -> Vec<Event> {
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

    let mut events = drop_outs(beats, &low, loud);
    events.extend(ratchets(beats, &spans, &low, &levels, loud));
    let _ = around;
    // (Not in a break: a gap there is the break's. Only where the track has full parts: in one
    // that has none, its "breaks" are what it has.)
    let has_full = sections.iter().any(|section| section.2 == State::Full);
    let in_break = |event: &Event| {
        let middle = (event.start + event.end) / 2.0;
        has_full
            && sections.iter().any(|&(start, end, state)| {
                start <= middle && middle < end && matches!(state, State::Break | State::Quiet)
            })
    };
    events.retain(|event| !in_break(event));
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

/// Runs of half beats below their surroundings in a full part, half a beat to two bars long,
/// with a full half beat before and after.
fn drop_outs(beats: &[f64], low: &[f32], loud: f32) -> Vec<Event> {
    // The half beats: where each starts, and its level (the mean of its low band).
    let mut starts: Vec<f64> = Vec::with_capacity(beats.len() * 2);
    for (index, &beat) in beats.iter().enumerate() {
        let next = beats
            .get(index + 1)
            .copied()
            .unwrap_or(beat + (beat - beats[index.saturating_sub(1)]).max(0.01));
        starts.push(beat);
        starts.push((beat + next) / 2.0);
    }
    let end_of = |half: usize| {
        starts
            .get(half + 1)
            .copied()
            .unwrap_or(starts[half] + (starts[half] - starts[half.saturating_sub(1)]))
    };
    let spans = spans(&starts, low.len());
    let levels: Vec<f32> = spans
        .iter()
        .map(|&(from, to)| low[from..to].iter().sum::<f32>() / (to - from).max(1) as f32)
        .collect();
    // (Against the halves in the same place of their beats: the first half has the kick, the
    // second its tail and the bass.)
    let around: Vec<f32> = (0..levels.len())
        .map(|half| {
            let from = half.saturating_sub(2 * AROUND);
            let to = (half + 2 * AROUND + 1).min(levels.len());
            let same: Vec<f32> = (from..to)
                .filter(|other| other % 2 == half % 2)
                .map(|other| levels[other])
                .collect();
            percentile(&same, 0.75)
        })
        .collect();
    // (A part is full by its beats' first halves.)
    let full = |half: usize| around[half - half % 2] >= FULL_SHARE * loud;
    let out = |half: usize| full(half) && levels[half] <= OUT_SHARE * around[half];
    // (Around a drop-out the low end need only not be pulled: it may come back gradually.)
    let not_out = |half: usize| full(half) && !out(half);
    // The runs of pulled half beats...
    let mut runs: Vec<(usize, usize, bool)> = Vec::new();
    let mut half = 0;
    while half < levels.len() {
        if !out(half) {
            half += 1;
            continue;
        }
        let start = half;
        while half < levels.len() && out(half) {
            half += 1;
        }
        // ...one with the one before if only a kick (a beat's first half) is between them: the
        // bass pulled beat after beat, the kick kept.
        match runs.last_mut() {
            Some(last) if start == last.1 + 1 && last.1 % 2 == 0 => {
                last.1 = half;
                last.2 = true;
            }
            _ => runs.push((start, half, false)),
        }
    }
    let mut events = Vec::new();
    for (start, end, kick_kept) in runs {
        let length = end - start;
        let before = start >= FULL_AROUND && (start - FULL_AROUND..start).all(not_out);
        let after = end + FULL_AROUND <= levels.len() && (end..end + FULL_AROUND).all(not_out);
        if length <= 2 * MAX_DROP_OUT_BEATS && before && after {
            let depth = (start..end)
                .filter(|&h| out(h))
                .map(|h| levels[h] / around[h].max(1e-6))
                .fold(f32::INFINITY, f32::min);
            events.push(Event {
                kind: Kind::DropOut,
                start: starts[start],
                end: end_of(end - 1),
                beats: length as f64 / 2.0,
                hits_per_beat: 0,
                depth: depth.clamp(0.0, 1.0),
                kick_kept,
            });
        }
    }
    events
}

/// The mix out (seconds): where the low end comes back for the last time, the end of the last
/// drop-out of `events` or of the last part of `sections` without the full mix that the track
/// goes on after (a breakdown, a build-up: where its drop starts), whichever is later, on the
/// first beat at or after it; `found` (the
/// structure's) if there is neither. A mix out should never cut a drop-out off, nor start in
/// one. Whether it leaves `min_bars` bars before the end of the track: [`leaves_bars`].
pub fn mix_out(found: f64, events: &[Event], sections: &[(f64, f64, State)], beats: &[f64]) -> f64 {
    let drop_out_ends = events
        .iter()
        .filter(|event| event.kind == Kind::DropOut)
        .map(|event| event.end);
    let track_end = beats.last().copied().unwrap_or(f64::INFINITY);
    // (A breakdown or a build-up; not an ending of beat or quiet: the track goes on after it.)
    let breakdown_ends = sections
        .iter()
        .filter(|section| section.2 != State::Full)
        .map(|section| section.1)
        .filter(|&end| end < track_end - 1.0);
    let Some(last) = drop_out_ends.chain(breakdown_ends).max_by(f64::total_cmp) else {
        return found;
    };
    // (On the first beat at or after it: one before would still be in the drop-out, which may
    // end half-way through a beat.)
    beats
        .iter()
        .copied()
        .find(|&beat| beat >= last - 0.02)
        .unwrap_or(last)
}

/// Whether a mix out at `at` (seconds) leaves `min_bars` bars of `beats` before the end.
pub fn leaves_bars(at: f64, beats: &[f64], min_bars: usize) -> bool {
    beats.iter().filter(|&&beat| beat >= at - 0.01).count() > min_bars * 4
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
            beats: (beat - start) as f64,
            hits_per_beat: per_beat[per_beat.len() / 2],
            depth: 0.0,
            kick_kept: false,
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
        let events = find(&beats, &columns, &[]);
        let drop_outs: Vec<(f64, f64)> = events
            .iter()
            .filter(|e| e.kind == Kind::DropOut)
            .map(|e| (e.start, e.beats))
            .collect();
        assert_eq!(drop_outs, [(20.0, 1.0), (40.0, 4.0)]);
        assert!(events.iter().all(|e| e.kind == Kind::DropOut), "{events:?}");
        assert!(
            events.iter().all(|e| e.depth < 0.1),
            "all of it pulled: {events:?}"
        );

        // Not where the structure says the track has a break...
        let sections = [(0.0, 30.0, State::Full), (30.0, 64.0, State::Break)];
        let events = find(&beats, &columns, &sections);
        assert_eq!(events.len(), 1, "{events:?}");
        // ...unless it has no full part at all.
        let sections = [(0.0, 30.0, State::Beat), (30.0, 64.0, State::Break)];
        assert_eq!(find(&beats, &columns, &sections).len(), 2);
    }

    #[test]
    fn a_long_gap_is_a_breakdown_not_a_drop_out() {
        let (beats, columns) = track(32, |beat| if (40..56).contains(&beat) { 0 } else { 1 });
        assert!(find(&beats, &columns, &[]).is_empty());
    }

    #[test]
    fn a_roll_of_kicks_is_a_ratchet_and_a_rolling_bass_is_not() {
        // Kicks on the beat, and a roll of four a beat over beats 60 to 63.
        let (beats, columns) = track(32, |beat| if (60..64).contains(&beat) { 4 } else { 1 });
        let events = find(&beats, &columns, &[]);
        assert_eq!(events.len(), 1, "{events:?}");
        let ratchet = &events[0];
        assert_eq!(ratchet.kind, Kind::Ratchet);
        assert_eq!(
            (ratchet.start, ratchet.beats, ratchet.hits_per_beat),
            (30.0, 4.0, 4)
        );

        // Two hits every beat throughout (a kick and a rolling bass): nothing.
        let (beats, columns) = track(32, |_| 2);
        assert!(find(&beats, &columns, &[]).is_empty());
    }

    #[test]
    fn half_a_beat_pulled_or_the_low_end_lowered_is_a_drop_out_too() {
        // Kicks with a bass under them, the second half of beat 40 pulled, and beats 60 and 61
        // at a third of their level (partly pulled).
        let count = 32 * 4;
        let beats: Vec<f64> = (0..count).map(|beat| beat as f64 * 0.5).collect();
        let mut columns = vec![[0.0f32; 3]; count * 50];
        for (at, column) in columns.iter_mut().enumerate() {
            let (beat, within) = (at / 50, at % 50);
            let mut level = (0.9 * (-(within as f32) / 6.0).exp()).max(0.4);
            if beat == 40 && within >= 25 {
                level = 0.01;
            }
            if beat == 60 || beat == 61 {
                level *= 0.35;
            }
            column[0] = level;
        }
        let events = find(&beats, &columns, &[]);
        let found: Vec<(f64, f64, bool)> = events
            .iter()
            .map(|e| (e.start, e.beats, e.depth < 0.1))
            .collect();
        assert_eq!(
            found,
            [(20.25, 0.5, true), (30.0, 2.0, false)],
            "{events:?}"
        );
    }

    #[test]
    fn the_bass_pulled_beat_after_beat_under_the_kick_is_one_drop_out() {
        // The second half of beats 40, 41 and 42 pulled (the kick on each beat kept), and
        // beats 60 and 61 pulled, coming back at three fifths in beat 62.
        let count = 32 * 4;
        let beats: Vec<f64> = (0..count).map(|beat| beat as f64 * 0.5).collect();
        let mut columns = vec![[0.0f32; 3]; count * 50];
        for (at, column) in columns.iter_mut().enumerate() {
            let (beat, within) = (at / 50, at % 50);
            let mut level = (0.9 * (-(within as f32) / 6.0).exp()).max(0.4);
            if (40..=42).contains(&beat) && within >= 25 {
                level = 0.02;
            }
            if beat == 60 || beat == 61 {
                level = 0.01;
            }
            if beat == 62 {
                level *= 0.6;
            }
            column[0] = level;
        }
        let events = find(&beats, &columns, &[]);
        let found: Vec<(f64, f64, bool)> = events
            .iter()
            .map(|e| (e.start, e.beats, e.kick_kept))
            .collect();
        assert_eq!(
            found,
            [(20.25, 2.5, true), (30.0, 2.0, false)],
            "{events:?}"
        );
    }

    #[test]
    fn the_mix_out_is_where_the_low_end_comes_back_for_the_last_time() {
        // 64 bars at 120 BPM (a beat is 0.5 s, a bar 2 s).
        let beats: Vec<f64> = (0..256).map(|beat| beat as f64 * 0.5).collect();
        let drop_out = |start: f64, end: f64| Event {
            kind: Kind::DropOut,
            start,
            end,
            beats: (end - start) * 2.0,
            hits_per_beat: 0,
            depth: 0.0,
            kick_kept: false,
        };
        let sections = [
            (0.0, 40.0, State::Full),
            (40.0, 56.0, State::Break),
            (56.0, 128.0, State::Full),
        ];
        // The end of the last drop-out (on the beat at or after it), earlier or later than the
        // structure's; one ending half-way through a beat: the next beat.
        let events = [drop_out(68.0, 70.1), drop_out(88.0, 90.0)];
        assert_eq!(mix_out(64.0, &events, &sections, &beats), 90.0);
        assert_eq!(
            mix_out(64.0, &[drop_out(88.0, 90.25)], &sections, &beats),
            90.5
        );
        assert_eq!(mix_out(100.0, &events, &sections, &beats), 90.0);
        // The end of the breakdown, when no drop-out is after it.
        assert_eq!(
            mix_out(100.0, &[drop_out(20.0, 21.0)], &sections, &beats),
            56.0
        );
        // Neither: the structure's.
        assert_eq!(
            mix_out(100.0, &[], &[(0.0, 128.0, State::Full)], &beats),
            100.0
        );
        // A quiet ending is no breakdown.
        let ending = [(0.0, 120.0, State::Full), (120.0, 127.5, State::Quiet)];
        assert_eq!(mix_out(100.0, &[], &ending, &beats), 100.0);
        // The end of a build-up (a beat leading into the drop) after the last breakdown.
        let build_up = [
            (0.0, 40.0, State::Full),
            (40.0, 56.0, State::Break),
            (56.0, 72.0, State::Full),
            (72.0, 80.0, State::Beat),
            (80.0, 128.0, State::Full),
        ];
        assert_eq!(
            mix_out(60.0, &[drop_out(20.0, 21.0)], &build_up, &beats),
            80.0
        );
        // After 90 s nineteen bars are left; after 126 s not even eight.
        assert!(leaves_bars(90.0, &beats, 8));
        assert!(!leaves_bars(126.0, &beats, 8));
    }
}
