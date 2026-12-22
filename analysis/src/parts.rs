//! A track's parts, from its beats and the structure's sections: the levels of its bands on
//! each beat, the bars (numbered from the first downbeat, and counted afresh where the kick and
//! bass come back after a breakdown: a breakdown need not last whole bars of the network's
//! beats), and the parts named by where they are: intro, groove, build-up, drop, breakdown,
//! outro. A breakdown whose mids and highs climb into its drop (a riser, often without a kick,
//! so the structure calls it a break) ends where the climb starts: from there it is a build-up;
//! a full part shorter than eight bars before a later drop (a moment of kick at the top of a
//! build-up) belongs to the build-up too.
//!
//! The levels come from the peaks of [`waveform`](crate::waveform) split at [`LOW_MID_HZ`] and
//! [`MID_HIGH_HZ`] (as [`events`](crate::events) uses them), so that a program measuring them
//! once has all of it.

use crate::structure::State;
use crate::waveform::COLUMNS_PER_SECOND;

/// Where the low band ends (the kick and the bass below it) and the high begins (hats, cymbals).
pub const LOW_MID_HZ: u32 = crate::events::LOW_MID_HZ;
pub const MID_HIGH_HZ: u32 = 5_000;

/// What a part of a track is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Intro,
    Groove,
    BuildUp,
    Drop,
    Breakdown,
    Outro,
}

impl Part {
    pub fn name(self) -> &'static str {
        match self {
            Part::Intro => "Intro",
            Part::Groove => "Groove",
            Part::BuildUp => "Build-up",
            Part::Drop => "Drop",
            Part::Breakdown => "Breakdown",
            Part::Outro => "Outro",
        }
    }
}

/// Where each half beat of `beats` starts (the last beat's second half as long as its first).
pub fn halves(beats: &[f64]) -> Vec<f64> {
    let mut halves = Vec::with_capacity(beats.len() * 2);
    for (index, &beat) in beats.iter().enumerate() {
        let next = beats
            .get(index + 1)
            .copied()
            .unwrap_or_else(|| beat + (beat - beats[index.saturating_sub(1)]).max(0.01));
        halves.push(beat);
        halves.push((beat + next) / 2.0);
    }
    halves
}

/// How loud each band is from each of `starts` (seconds: beats, or half beats) to the next:
/// the mean of the waveform's peaks there (`columns`, 100 a second), against the track's loud
/// ones (each band's 95th percentile is 255).
pub fn levels(starts: &[f64], columns: &[[f32; 3]]) -> Vec<[u8; 3]> {
    let per_second = f64::from(COLUMNS_PER_SECOND);
    let mut means: Vec<[f32; 3]> = Vec::with_capacity(starts.len());
    for (index, &start) in starts.iter().enumerate() {
        let end = match (starts.get(index + 1), index.checked_sub(1)) {
            (Some(&next), _) => next,
            (None, Some(before)) => start + (start - starts[before]),
            (None, None) => start + 0.5,
        };
        let from = ((start * per_second).max(0.0) as usize).min(columns.len());
        let to = (((end * per_second).max(0.0) as usize).max(from + 1)).min(columns.len());
        let slice = &columns[from..to];
        let mut mean = [0.0f32; 3];
        for column in slice {
            for (sum, value) in mean.iter_mut().zip(column) {
                *sum += value;
            }
        }
        let count = slice.len().max(1) as f32;
        means.push(mean.map(|sum| sum / count));
    }
    let mut loud = [1e-6f32; 3];
    for (band, top) in loud.iter_mut().enumerate() {
        let mut values: Vec<f32> = means.iter().map(|m| m[band]).collect();
        values.sort_by(f32::total_cmp);
        if let Some(&value) = values.get(values.len() * 95 / 100) {
            *top = value.max(1e-6);
        }
    }
    means
        .iter()
        .map(|mean| {
            [0, 1, 2].map(|band| (mean[band] / loud[band] * 255.0).round().clamp(0.0, 255.0) as u8)
        })
        .collect()
}

/// The first beat that starts a bar: of the four ways to count bars of four beats, the one that
/// has most of the network's `downbeats` on a bar's first beat (it misses some and finds a few
/// that aren't, but in 4/4 the count is clear). The earliest on a tie.
pub fn first_downbeat(beats: &[f64], downbeats: &[f64]) -> usize {
    let mut votes = [0usize; 4];
    for &downbeat in downbeats {
        let after = beats.partition_point(|&at| at < downbeat);
        let nearest = [after.checked_sub(1), (after < beats.len()).then_some(after)]
            .into_iter()
            .flatten()
            .min_by(|&a, &b| {
                (beats[a] - downbeat)
                    .abs()
                    .total_cmp(&(beats[b] - downbeat).abs())
            });
        if let Some(beat) = nearest
            && (beats[beat] - downbeat).abs() < 0.07
        {
            votes[beat % 4] += 1;
        }
    }
    let best = *votes.iter().max().expect("four");
    votes.iter().position(|&count| count == best).unwrap_or(0)
}

/// Each beat's number, a bar starting at a multiple of four: one after the other from the first
/// downbeat (number 0), but the first beat where the low band (`levels`, a beat each) is full
/// again after two bars and more without it (a breakdown's end: its drop) is a bar's first beat,
/// the count moving on to the next multiple of four if it is not.
pub fn numbers(levels: &[[u8; 3]], first_downbeat: usize) -> Vec<i64> {
    const FULL: u8 = 128;
    const EMPTY: u8 = 50;
    let mut numbers = Vec::with_capacity(levels.len());
    let mut number = -(first_downbeat as i64);
    for (index, level) in levels.iter().enumerate() {
        if index > 0 {
            number += 1;
        }
        let comes_back = index >= 8
            && index > first_downbeat
            && level[0] >= FULL
            && levels[index - 8..index]
                .iter()
                .all(|before| before[0] < EMPTY)
            && levels[index..(index + 4).min(levels.len())]
                .iter()
                .all(|after| after[0] >= FULL);
        if comes_back && number.rem_euclid(4) != 0 {
            number += 4 - number.rem_euclid(4);
        }
        numbers.push(number);
    }
    numbers
}

/// The parts (start and end in seconds, what it is) of a track with the structure's `sections`,
/// its `beats` with their `levels` and `numbers` (a beat each), at `bpm`: named by where they
/// are (before the first full mix the intro, after the last the outro; between them the full
/// mix a drop, a break or a quiet part a breakdown, a beat that leads into a full mix a
/// build-up, any other beat a groove; runs of the same joined), with the build-ups found in
/// breakdowns and the short full parts before a drop (see the module).
pub fn parts(
    sections: &[(f64, f64, State)],
    beats: &[f64],
    levels: &[[u8; 3]],
    numbers: &[i64],
    bpm: f64,
) -> Vec<(f64, f64, Part)> {
    let mut parts = plain(sections);
    let bar = 240.0 / bpm.max(1.0);
    // A full part shorter than eight bars with a drop after it belongs to the build-up.
    let count = parts.len();
    for index in 1..count {
        let (start, end, part) = parts[index];
        let later_drop = parts[index + 1..].iter().any(|p| p.2 == Part::Drop);
        if part == Part::Drop && end - start < 8.0 * bar - 0.01 && later_drop {
            parts[index].2 = Part::BuildUp;
        }
    }
    let mut parts = joined(parts);
    // Each stretch from a breakdown to the drop after it.
    let mut index = 0;
    while index < parts.len() {
        if parts[index].2 != Part::Breakdown {
            index += 1;
            continue;
        }
        let Some(drop) = (index..parts.len()).find(|&i| parts[i].2 == Part::Drop) else {
            break;
        };
        if (index..drop).any(|i| parts[i].2 == Part::Outro) {
            break;
        }
        let (from, to) = (parts[index].0, parts[drop].0);
        if let Some(at) = rise(beats, levels, numbers, bar, from, to) {
            parts.splice(
                index..drop,
                [(from, at, Part::Breakdown), (at, to, Part::BuildUp)],
            );
            index += 2;
        } else {
            index = drop;
        }
    }
    parts
}

/// Runs of the same part joined.
fn joined(parts: Vec<(f64, f64, Part)>) -> Vec<(f64, f64, Part)> {
    let mut joined: Vec<(f64, f64, Part)> = Vec::new();
    for part in parts {
        match joined.last_mut() {
            Some(last) if last.2 == part.2 => last.1 = part.1,
            _ => joined.push(part),
        }
    }
    joined
}

/// The parts as the sections say, before build-ups are found in breakdowns.
fn plain(sections: &[(f64, f64, State)]) -> Vec<(f64, f64, Part)> {
    let full = |s: &(f64, f64, State)| s.2 == State::Full;
    let first = sections.iter().position(full);
    let last = sections.iter().rposition(full);
    let parts = sections
        .iter()
        .enumerate()
        .map(|(index, section)| {
            let part = match (first, last) {
                (Some(first), _) if index < first => Part::Intro,
                (_, Some(last)) if index > last => Part::Outro,
                (None, _) => Part::Groove,
                _ if full(section) => Part::Drop,
                _ if matches!(section.2, State::Break | State::Quiet) => Part::Breakdown,
                _ if sections.get(index + 1).is_some_and(full) => Part::BuildUp,
                _ => Part::Groove,
            };
            (section.0, section.1, part)
        })
        .collect();
    joined(parts)
}

/// Where the mids and highs start to climb towards `to` in the stretch from `from` (a breakdown
/// to its drop), on a bar: if they rise, smoothed over four bars, by at least a quarter of their
/// range from their lowest point over at least four bars, at a fifth of the way up; and some of
/// the breakdown (two bars) is left before it.
fn rise(
    beats: &[f64],
    levels: &[[u8; 3]],
    numbers: &[i64],
    bar: f64,
    from: f64,
    to: f64,
) -> Option<f64> {
    let points: Vec<(f64, f64)> = beats
        .iter()
        .zip(levels)
        .filter(|(beat, _)| **beat >= from && **beat < to)
        .map(|(beat, level)| (*beat, f64::from(level[1]) + f64::from(level[2])))
        .collect();
    if points.len() < 8 || to - from < 8.0 * bar {
        return None;
    }
    let window = 4.0 * bar;
    let smooth: Vec<(f64, f64)> = points
        .iter()
        .map(|&(at, _)| {
            let near: Vec<f64> = points
                .iter()
                .filter(|(other, _)| (other - at).abs() <= window / 2.0)
                .map(|(_, value)| *value)
                .collect();
            (at, near.iter().sum::<f64>() / near.len() as f64)
        })
        .collect();
    let peak = smooth
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.1.total_cmp(&b.1.1))?
        .0;
    let valley = smooth[..=peak]
        .iter()
        .enumerate()
        .min_by(|a, b| a.1.1.total_cmp(&b.1.1))?
        .0;
    let (low, high) = (smooth[valley].1, smooth[peak].1);
    if high - low < 0.25 * 510.0 || smooth[peak].0 - smooth[valley].0 < 4.0 * bar {
        return None;
    }
    let start = smooth[valley..=peak]
        .iter()
        .find(|(_, value)| *value >= low + 0.2 * (high - low))?
        .0;
    // On the bar at or before it.
    let number = |index: usize| numbers.get(index).copied().unwrap_or(index as i64);
    let on_bar = beats
        .iter()
        .enumerate()
        .rev()
        .find(|(index, beat)| **beat <= start + 0.01 && number(*index).rem_euclid(4) == 0)
        .map_or(start, |(_, beat)| *beat);
    (on_bar >= from + 2.0 * bar).then_some(on_bar)
}

/// The structure's cues (`structure::CUES` indices with seconds) with the breakdowns and drops
/// taken from the `parts`. A breakdown is a stretch between two drops with a breakdown or a
/// build-up in it: its cue is where the first of those starts, its drop's where the drop after
/// it starts. Breakdown 1 is the first, Breakdown 2 the longest after it (from the end of the
/// drop before to the drop after; of two within a bar of each other the earlier). A track whose
/// parts have no drop keeps the structure's; one with a drop but no breakdown has none.
pub fn cues(parts: &[(f64, f64, Part)], cues: &[(usize, f64)], bpm: f64) -> Vec<(usize, f64)> {
    const BREAKDOWNS: [usize; 2] = [1, 4];
    const DROPS: [usize; 2] = [3, 5];
    if !parts.iter().any(|part| part.2 == Part::Drop) {
        return cues.to_vec();
    }
    // (Breakdown cue, drop cue, how long since the drop before.)
    let mut found: Vec<(f64, f64, f64)> = Vec::new();
    let mut after_drop = false;
    let mut drop_end = 0.0;
    let mut start: Option<f64> = None;
    for &(at, end, part) in parts {
        match part {
            Part::Drop => {
                if let (true, Some(from)) = (after_drop, start) {
                    found.push((from, at, at - drop_end));
                }
                after_drop = true;
                drop_end = end;
                start = None;
            }
            Part::Breakdown | Part::BuildUp if after_drop && start.is_none() => start = Some(at),
            _ => {}
        }
    }
    let bar = 240.0 / bpm.max(1.0);
    let mut chosen: Vec<(f64, f64, f64)> = found.first().copied().into_iter().collect();
    let mut second: Option<(f64, f64, f64)> = None;
    for &candidate in found.iter().skip(1) {
        if second.is_none_or(|best| candidate.2 > best.2 + bar) {
            second = Some(candidate);
        }
    }
    chosen.extend(second);

    let mut moved: Vec<(usize, f64)> = cues
        .iter()
        .copied()
        .filter(|(cue, _)| !BREAKDOWNS.contains(cue) && !DROPS.contains(cue))
        .collect();
    for (n, &(breakdown, drop, _)) in chosen.iter().enumerate() {
        moved.push((BREAKDOWNS[n], breakdown));
        moved.push((DROPS[n], drop));
    }
    moved.sort_by(|a, b| a.1.total_cmp(&b.1));
    moved
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_the_kick_comes_back_after_a_breakdown_a_bar_starts() {
        // Kick and bass for 7 beats from the first downbeat (beat 1), twelve beats without
        // them, then back on beat 20: its count would be 19, a bar's fourth beat; it is 20.
        let levels: Vec<[u8; 3]> = (0..40)
            .map(|beat| {
                if (8..20).contains(&beat) {
                    [10, 100, 100]
                } else {
                    [240, 200, 200]
                }
            })
            .collect();
        let numbers = numbers(&levels, 1);
        assert_eq!(numbers[0], -1);
        assert_eq!(numbers[19], 18);
        assert_eq!(numbers[20], 20, "a bar's first beat");
        assert_eq!(numbers[21], 21);
    }

    #[test]
    fn the_first_downbeat_is_the_count_most_downbeats_agree_on() {
        let beats: Vec<f64> = (0..32).map(|beat| beat as f64 * 0.5).collect();
        // Bars from beat 2; one downbeat wrong.
        let downbeats = [1.0, 3.0, 5.0, 7.5, 9.0];
        assert_eq!(first_downbeat(&beats, &downbeats), 2);
        assert_eq!(first_downbeat(&beats, &[]), 0);
    }

    #[test]
    fn levels_are_against_the_loud_beats() {
        // A loud beat, then a quiet one (columns of 10 ms; a beat is 0.5 s).
        let mut columns = vec![[1.0f32, 0.5, 0.2]; 50];
        columns.extend(vec![[0.1f32, 0.05, 0.02]; 50]);
        let levels = levels(&[0.0, 0.5], &columns);
        assert_eq!(levels[0], [255, 255, 255]);
        assert!(levels[1][0] < 40);
        assert_eq!(halves(&[0.0, 0.5]), [0.0, 0.25, 0.5, 0.75]);
    }

    #[test]
    fn parts_are_named_by_where_they_are() {
        // (Parts of 30 s: 16 bars at 128 BPM.)
        let sections = [
            (0.0, 30.0, State::Beat),
            (30.0, 60.0, State::Full),
            (60.0, 90.0, State::Break),
            (90.0, 120.0, State::Beat),
            (120.0, 150.0, State::Full),
            (150.0, 180.0, State::Full),
            (180.0, 210.0, State::Quiet),
        ];
        let parts: Vec<Part> = parts(&sections, &[], &[], &[], 128.0)
            .iter()
            .map(|p| p.2)
            .collect();
        assert_eq!(
            parts,
            [
                Part::Intro,
                Part::Drop,
                Part::Breakdown,
                Part::BuildUp,
                Part::Drop,
                Part::Outro
            ]
        );
    }

    #[test]
    fn a_breakdown_that_climbs_into_the_drop_ends_in_a_build_up() {
        // 120 BPM (a bar 2 s): full to 32 s, a break to 96 s, full after it. In the break the
        // mids and highs stay low to 56 s, then climb to the drop.
        let beats: Vec<f64> = (0..256).map(|beat| beat as f64 * 0.5).collect();
        let levels: Vec<[u8; 3]> = beats
            .iter()
            .map(|&at| {
                let climb = ((at - 56.0) / 40.0).clamp(0.0, 1.0);
                let level = (20.0 + 230.0 * climb) as u8;
                if (32.0..96.0).contains(&at) {
                    [5, level, level]
                } else {
                    [240, 220, 200]
                }
            })
            .collect();
        let numbers: Vec<i64> = (0..256).collect();
        let sections = [
            (0.0, 32.0, State::Full),
            (32.0, 96.0, State::Break),
            (96.0, 128.0, State::Full),
        ];
        let found = parts(&sections, &beats, &levels, &numbers, 120.0);
        assert_eq!(found.len(), 4, "{found:?}");
        assert_eq!((found[1].2, found[2].2), (Part::Breakdown, Part::BuildUp));
        let start = found[2].0;
        assert!(
            (56.0..70.0).contains(&start),
            "where the climb starts: {start}"
        );
        assert_eq!(start % 2.0, 0.0, "on a bar");

        // A flat break stays a breakdown.
        let flat: Vec<[u8; 3]> = levels
            .iter()
            .map(|l| if l[0] == 5 { [5, 40, 40] } else { *l })
            .collect();
        assert_eq!(parts(&sections, &beats, &flat, &numbers, 120.0).len(), 3);

        // A short full part (four bars) at the top of a build-up is part of it.
        let teaser = [
            (0.0, 32.0, State::Full),
            (32.0, 80.0, State::Break),
            (80.0, 88.0, State::Full),
            (88.0, 96.0, State::Break),
            (96.0, 128.0, State::Full),
        ];
        let found: Vec<Part> = parts(&teaser, &[], &[], &[], 120.0)
            .iter()
            .map(|p| p.2)
            .collect();
        assert_eq!(
            found,
            [
                Part::Drop,
                Part::Breakdown,
                Part::BuildUp,
                Part::Breakdown,
                Part::Drop
            ]
        );
    }

    #[test]
    fn the_breakdown_and_drop_cues_follow_the_parts() {
        use Part::*;
        // (120 BPM: a bar is 2 s.) The first stretch is a build-up after a drop; the second, a
        // groove and a breakdown (11 s after the drop before) is the longest after it; the
        // short build-up later (6 s) is not; Breakdown 2 is where the breakdown starts.
        let parts = [
            (0.0, 14.0, Intro),
            (14.0, 62.0, Drop),
            (62.0, 88.0, BuildUp),
            (88.0, 131.0, Drop),
            (131.0, 135.0, Groove),
            (135.0, 142.0, Breakdown),
            (142.0, 160.0, Drop),
            (160.0, 166.0, BuildUp),
            (166.0, 200.0, Drop),
        ];
        let structure = [
            (0, 0.0),
            (1, 6.0),
            (3, 14.0),
            (4, 148.0),
            (5, 173.0),
            (2, 187.0),
        ];
        assert_eq!(
            cues(&parts, &structure, 120.0),
            [
                (0, 0.0),
                (1, 62.0),
                (3, 88.0),
                (4, 135.0),
                (5, 142.0),
                (2, 187.0)
            ]
        );
        // Of two as long, the earlier.
        let even = [
            (0.0, 30.0, Drop),
            (30.0, 40.0, Breakdown),
            (40.0, 60.0, Drop),
            (60.0, 70.0, Breakdown),
            (70.0, 90.0, Drop),
            (90.0, 101.0, Breakdown),
            (101.0, 130.0, Drop),
        ];
        assert_eq!(
            cues(&even, &structure, 120.0),
            [
                (0, 0.0),
                (1, 30.0),
                (3, 40.0),
                (4, 60.0),
                (5, 70.0),
                (2, 187.0)
            ]
        );
        // One breakdown: no second, even if the structure found one.
        let one = [
            (0.0, 30.0, Drop),
            (30.0, 40.0, Breakdown),
            (40.0, 190.0, Drop),
        ];
        assert_eq!(
            cues(&one, &structure, 120.0),
            [(0, 0.0), (1, 30.0), (3, 40.0), (2, 187.0)]
        );
        // A drop but no breakdown: none. No drop: the structure's.
        let drop = [(0.0, 10.0, Intro), (10.0, 190.0, Drop)];
        assert_eq!(cues(&drop, &structure, 120.0), [(0, 0.0), (2, 187.0)]);
        let groove = [(0.0, 190.0, Groove)];
        assert_eq!(cues(&groove, &structure, 120.0), structure);
    }
}
