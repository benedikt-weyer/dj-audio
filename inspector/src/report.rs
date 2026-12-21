//! What the analyses of `dj-audio-analysis` find in a song, each timed, and why one could not
//! be made: the beats and downbeats with the key (Beat This!, libKeyFinder), the structure on
//! that grid (sections and cues), the energy and vocals (Essentia's models through ONNX
//! Runtime), and the overview of the three bands.

use std::path::{Path, PathBuf};
use std::time::Instant;

use dj_audio_analysis::{beats, character, events, onnx, overview, structure, waveform};
use serde::{Deserialize, Serialize};

/// The analyses, in the order they are made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stage {
    Beats,
    Overview,
    Waveform,
    Structure,
    Moments,
    Character,
}

impl Stage {
    pub fn name(self) -> &'static str {
        match self {
            Stage::Beats => "Beats and key",
            Stage::Overview => "Overview",
            Stage::Waveform => "Waveform",
            Stage::Moments => "Drop-outs and ratchets",
            Stage::Structure => "Structure",
            Stage::Character => "Energy and vocals",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub path: PathBuf,
    /// Seconds.
    pub duration: f64,
    pub sample_rate: u32,
    pub beats: Vec<f64>,
    pub downbeats: Vec<f64>,
    /// How many beats were put in where the network found none, and how many it found too many
    /// were taken out (`beats::regularize`).
    #[serde(default)]
    pub filled_beats: usize,
    #[serde(default)]
    pub removed_beats: usize,
    /// Each beat's number, a bar starting at a multiple of four: counted from the first
    /// downbeat, and where the kick and bass come back after a breakdown (two bars and more
    /// without them) on a bar's first beat again (`numbers`). Empty: counted from the first
    /// downbeat throughout.
    #[serde(default)]
    pub numbers: Vec<i64>,
    /// The index of the first beat that starts a bar (bars are counted from it).
    pub first_downbeat: usize,
    /// From the median gap between beats.
    pub bpm: Option<f64>,
    /// libKeyFinder's key, by name.
    pub key: Option<String>,
    pub sections: Vec<Section>,
    pub cues: Vec<Cue>,
    pub character: Option<Character>,
    /// The overview's steps: the low, mid and high band, 0 to 255.
    pub overview: Vec<[u8; 3]>,
    /// The waveform, as Open DJ Lighting draws it: the mean level of the low (below 150 Hz),
    /// mid and high (above 5 kHz) band over each beat, against the song's loud beats (their
    /// 95th percentile is 255).
    pub levels: Vec<[u8; 3]>,
    /// The same for each half beat, for drawing the waveform finer (empty in an older report).
    #[serde(default)]
    pub half_levels: Vec<[u8; 3]>,
    /// Where the structure put the mix out, if it was moved after the last drop-out (the cue
    /// "Mix out" is where it is now).
    #[serde(default)]
    pub mix_out_from_structure: Option<f64>,
    /// The drop-outs and ratchets (`events`), found on the waveform's low band.
    #[serde(default)]
    pub moments: Vec<Moment>,
    /// How long each analysis took, in milliseconds.
    pub timings: Vec<(Stage, u64)>,
    /// What could not be made, and why.
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Section {
    pub start: f64,
    pub end: f64,
    /// Full, Beat, Break or Quiet.
    pub state: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Moment {
    /// Drop-out or Ratchet.
    pub kind: String,
    pub start: f64,
    pub end: f64,
    /// Its length in beats (a drop-out's in halves).
    pub beats: f64,
    /// A ratchet's kick hits a beat (0 for a drop-out).
    pub hits_per_beat: u32,
    /// How much of the low band a drop-out leaves (0: all of it pulled; up to 0.55: partly).
    #[serde(default)]
    pub depth: f32,
    /// A drop-out where the kick went on: only the bass between the kicks was pulled.
    #[serde(default)]
    pub kick_kept: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cue {
    /// The pad (1 to 6) and its label.
    pub pad: u8,
    pub name: String,
    pub seconds: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Character {
    /// 1 to `character::ENERGY_MAX`.
    pub energy: u8,
    pub score: f64,
    pub vocal: bool,
    pub voice: f64,
    pub loudness: Option<f64>,
    pub flux: f64,
    pub arousal: f64,
    pub aggressive: f64,
    pub engagement: f64,
    pub relaxed: f64,
}

/// libKeyFinder's keys (0 to 23) by name.
pub fn key_name(key: u32) -> Option<&'static str> {
    const NAMES: [&str; 24] = [
        "A major",
        "A minor",
        "B♭ major",
        "B♭ minor",
        "B major",
        "B minor",
        "C major",
        "C minor",
        "D♭ major",
        "D♭ minor",
        "D major",
        "D minor",
        "E♭ major",
        "E♭ minor",
        "E major",
        "E minor",
        "F major",
        "F minor",
        "G♭ major",
        "G♭ minor",
        "G major",
        "G minor",
        "A♭ major",
        "A♭ minor",
    ];
    NAMES.get(key as usize).copied()
}

/// The folders the models are looked for in, best first: `$DJ_AUDIO_MODELS`, then the data
/// folders of Open Engine Lib and Open DJ Lighting (which use the same models). The beat models
/// are files in one of them, Essentia's in an `essentia` folder in one.
pub fn model_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(dir) = std::env::var_os("DJ_AUDIO_MODELS") {
        dirs.extend(std::env::split_paths(&dir));
    }
    if let Some(data) = dirs::data_dir() {
        for app in ["open-engine-lib", "open-dj-lighting"] {
            dirs.push(data.join(app).join("models"));
        }
    }
    dirs
}

/// Loads ONNX Runtime from `$DJ_AUDIO_ONNXRUNTIME` (once): why it can't be, if it can't.
fn onnx_runtime() -> Result<(), String> {
    let path = std::env::var_os("DJ_AUDIO_ONNXRUNTIME").ok_or_else(|| {
        "energy and vocals need ONNX Runtime: set DJ_AUDIO_ONNXRUNTIME to its library".to_owned()
    })?;
    onnx::load(Path::new(&path)).map(|_| ())
}

/// Runs every analysis on the song at `path`. `progress` is told the stage and how far the
/// whole is (0 to 1); it may be called from several threads. Fails only if the file can't be
/// read at all; an analysis that fails is in the notes.
pub fn analyze(path: &Path, progress: &(dyn Fn(Stage, f32) + Sync)) -> Result<Report, String> {
    let dirs = model_dirs();
    let mut report = Report {
        path: path.to_path_buf(),
        duration: 0.0,
        sample_rate: 0,
        beats: Vec::new(),
        downbeats: Vec::new(),
        filled_beats: 0,
        removed_beats: 0,
        numbers: Vec::new(),
        first_downbeat: 0,
        bpm: None,
        key: None,
        sections: Vec::new(),
        cues: Vec::new(),
        character: None,
        overview: Vec::new(),
        levels: Vec::new(),
        half_levels: Vec::new(),
        moments: Vec::new(),
        mix_out_from_structure: None,
        timings: Vec::new(),
        notes: Vec::new(),
    };
    let timed = |report: &mut Report, stage: Stage, since: Instant| {
        report
            .timings
            .push((stage, since.elapsed().as_millis() as u64));
    };

    progress(Stage::Beats, 0.0);
    let started = Instant::now();
    match beats::analyze(path, &dirs, &|_, share| {
        progress(Stage::Beats, share * 0.55)
    }) {
        Ok(found) => {
            report.duration = found.frames as f64 / f64::from(found.sample_rate.max(1));
            report.sample_rate = found.sample_rate;
            report.key = found.key.and_then(key_name).map(str::to_owned);
            report.first_downbeat = found
                .downbeats
                .first()
                .and_then(|first| {
                    found
                        .beats
                        .iter()
                        .position(|beat| (beat - first).abs() < 0.03)
                })
                .unwrap_or(0);
            report.bpm = bpm(&found.beats);
            // (The holes the network leaves in quiet parts filled, so that bars counted from
            // the first downbeat stay on the bars after them: the structure's grid and cues.)
            let (beats, added, removed) = beats::regularize(&found.beats);
            report.filled_beats = added;
            report.removed_beats = removed;
            // (Where the first downbeat is in the beats filled.)
            report.first_downbeat = found
                .downbeats
                .first()
                .and_then(|first| beats.iter().position(|beat| (beat - first).abs() < 0.03))
                .unwrap_or(0);
            report.beats = beats;
            report.downbeats = found.downbeats;
        }
        Err(beats::Error::NotFound) => return Err(format!("there is no file {}", path.display())),
        Err(beats::Error::NoModels(dirs)) => report.notes.push(format!(
            "no beats: the models ({} and {}) are in none of {}",
            beats::MEL_MODEL,
            beats::BEAT_MODELS[0],
            dirs.iter()
                .map(|d| d.display().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        )),
        Err(beats::Error::Failed(error)) => report.notes.push(format!("no beats: {error}")),
        Err(beats::Error::Unavailable) => report
            .notes
            .push("no beats: this build has no beat analysis".to_owned()),
    }
    timed(&mut report, Stage::Beats, started);

    progress(Stage::Overview, 0.55);
    let started = Instant::now();
    match overview::analyze_file(path) {
        Ok(levels) => report.overview = levels.entries(),
        Err(error) => report.notes.push(format!("no overview: {error:?}")),
    }
    timed(&mut report, Stage::Overview, started);

    progress(Stage::Waveform, 0.6);
    let started = Instant::now();
    let split = waveform::Split {
        low_mid_hz: events::LOW_MID_HZ,
        mid_high_hz: 5_000,
    };
    // (Kept for the moments, found once the structure says where the breaks are.)
    let mut columns = Vec::new();
    match waveform::analyze_file(path, split) {
        Ok(peaks) => {
            if report.duration == 0.0 {
                report.duration = peaks.duration_seconds;
            }
            report.levels = levels(&report.beats, &peaks.columns);
            report.half_levels = levels(&halves(&report.beats), &peaks.columns);
            report.numbers = numbers(&report.levels, report.first_downbeat);
            columns = peaks.columns;
        }
        Err(error) => report.notes.push(format!("no waveform: {error:?}")),
    }
    timed(&mut report, Stage::Waveform, started);

    progress(Stage::Structure, 0.65);
    let started = Instant::now();
    if report.beats.len() < 8 {
        report
            .notes
            .push("no structure: it needs the beats".to_owned());
    } else {
        let grid: Vec<structure::Beat> = report
            .beats
            .iter()
            .enumerate()
            .map(|(index, &seconds)| structure::Beat {
                seconds,
                number: report.number(index),
            })
            .collect();
        match structure::analyze(path, &grid) {
            Ok(found) => {
                // The moments, from the waveform's peaks (their low band is split the same),
                // not in the breaks.
                let started = Instant::now();
                report.moments = events::find(&report.beats, &columns, &found.sections)
                    .into_iter()
                    .map(|event| Moment {
                        kind: event.kind.name().to_owned(),
                        start: event.start,
                        end: event.end,
                        beats: event.beats,
                        hits_per_beat: event.hits_per_beat,
                        depth: event.depth,
                        kick_kept: event.kick_kept,
                    })
                    .collect();
                report
                    .timings
                    .push((Stage::Moments, started.elapsed().as_millis() as u64));
                report.sections = found
                    .sections
                    .iter()
                    .map(|&(start, end, state)| Section {
                        start,
                        end,
                        state: format!("{state:?}"),
                    })
                    .collect();
                report.cues = found
                    .cues
                    .iter()
                    .map(|&(cue, seconds)| Cue {
                        pad: structure::CUES[cue].0,
                        name: structure::CUES[cue].1.to_owned(),
                        seconds,
                    })
                    .collect();
                // The mix out after the last drop-out, leaving some bars.
                let found_events = events::find(&report.beats, &columns, &found.sections);
                if let Some(cue) = report.cues.iter_mut().find(|cue| cue.name == "Mix out") {
                    let moved =
                        events::mix_out(cue.seconds, &found_events, &found.sections, &report.beats);
                    if (moved - cue.seconds).abs() > 1e-6 {
                        report.mix_out_from_structure = Some(cue.seconds);
                        cue.seconds = moved;
                    }
                }
                report.cues.sort_by(|a, b| a.seconds.total_cmp(&b.seconds));
            }
            Err(error) => report.notes.push(format!("no structure: {error}")),
        }
    }
    timed(&mut report, Stage::Structure, started);

    progress(Stage::Character, 0.8);
    let started = Instant::now();
    match (onnx_runtime(), character::find_models(&dirs)) {
        (Err(error), _) => report.notes.push(error),
        (Ok(()), None) => report.notes.push(format!(
            "no energy: Essentia's models are in no `{}` folder of a models folder",
            character::FOLDER
        )),
        (Ok(()), Some(models)) => match character::analyze(path, &models, report.bpm) {
            Ok(found) => {
                report.character = Some(Character {
                    energy: found.energy,
                    score: found.score,
                    vocal: found.vocal,
                    voice: found.voice,
                    loudness: found.features.loudness,
                    flux: found.features.flux,
                    arousal: found.features.arousal,
                    aggressive: found.features.aggressive,
                    engagement: found.features.engagement,
                    relaxed: found.features.relaxed,
                })
            }
            Err(error) => report.notes.push(format!("no energy: {error}")),
        },
    }
    timed(&mut report, Stage::Character, started);
    progress(Stage::Character, 1.0);
    // (Nothing could read it: no song.)
    if report.duration == 0.0 {
        return Err(format!(
            "it can't be read as a song: {}",
            report.notes.join("; ")
        ));
    }
    Ok(report)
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

/// The mean of each band's columns (`waveform::COLUMNS_PER_SECOND`) over each beat, against the
/// loud beats: each band's 95th percentile is 255.
pub fn levels(beats: &[f64], columns: &[[f32; 3]]) -> Vec<[u8; 3]> {
    let per_second = f64::from(waveform::COLUMNS_PER_SECOND);
    let mut means: Vec<[f32; 3]> = Vec::with_capacity(beats.len());
    for (index, &start) in beats.iter().enumerate() {
        let end = beats.get(index + 1).copied().unwrap_or(start + 0.5);
        let (from, to) = (
            (start * per_second) as usize,
            ((end * per_second) as usize).max(1),
        );
        let slice = &columns[from.min(columns.len())..to.min(columns.len())];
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
        .map(|mean| [0, 1, 2].map(|band| (mean[band] / loud[band] * 255.0).clamp(0.0, 255.0) as u8))
        .collect()
}

/// What a part of a song is, named as Open DJ Lighting names its sections.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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

impl Report {
    /// The sections named by where they are: before the first full mix the intro, after the
    /// last the outro; between them the full mix is a drop, a break or a quiet part a breakdown,
    /// a beat that leads into a full mix a build-up, any other beat a groove. Runs of the same
    /// are joined. A breakdown whose mids and highs climb towards the drop (a riser, often
    /// without a kick, so the structure calls it a break) ends where the climb starts: from there
    /// to the drop it is a build-up ([`Report::rise`]).
    pub fn parts(&self) -> Vec<(f64, f64, Part)> {
        let mut parts = self.plain_parts();
        // A full part shorter than eight bars with a drop after it (a moment of kick at the top
        // of a build-up) is not a drop: it belongs to the build-up.
        if let Some(bpm) = self.bpm {
            let bar = 240.0 / bpm;
            let count = parts.len();
            for index in 0..count {
                let (start, end, part) = parts[index];
                let later_drop = parts[index + 1..].iter().any(|p| p.2 == Part::Drop);
                if part == Part::Drop && end - start < 8.0 * bar - 0.01 && later_drop && index > 0 {
                    parts[index].2 = Part::BuildUp;
                }
            }
            // (Joined with its neighbours of the same kind.)
            let mut joined: Vec<(f64, f64, Part)> = Vec::new();
            for part in parts {
                match joined.last_mut() {
                    Some(last) if last.2 == part.2 => last.1 = part.1,
                    _ => joined.push(part),
                }
            }
            parts = joined;
        }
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
            if let Some(at) = self.rise(from, to) {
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

    /// Where the mids and highs start to climb towards `to` in the stretch from `from` (a
    /// breakdown to its drop), on a bar: if they rise, smoothed over four bars, by at least a
    /// quarter of their range from their lowest point over at least four bars, at a fifth of
    /// the way up; and some of the breakdown (two bars) is left before it.
    pub fn rise(&self, from: f64, to: f64) -> Option<f64> {
        let bar = 240.0 / self.bpm?;
        let points: Vec<(f64, f64)> = self
            .beats
            .iter()
            .zip(&self.levels)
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
        // The peak (in the last part, before a pause just before the drop) and the lowest
        // point before it.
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
        let on_bar = self
            .beats
            .iter()
            .enumerate()
            .rev()
            .find(|(index, beat)| **beat <= start + 0.01 && self.number(*index).rem_euclid(4) == 0)
            .map_or(start, |(_, beat)| *beat);
        (on_bar >= from + 2.0 * bar).then_some(on_bar)
    }

    /// The parts as the sections say, before build-ups are found in breakdowns.
    fn plain_parts(&self) -> Vec<(f64, f64, Part)> {
        let full = |s: &Section| s.state == "Full";
        let first = self.sections.iter().position(full);
        let last = self.sections.iter().rposition(full);
        let mut parts: Vec<(f64, f64, Part)> = Vec::new();
        for (index, section) in self.sections.iter().enumerate() {
            let part = match (first, last) {
                (Some(first), _) if index < first => Part::Intro,
                (_, Some(last)) if index > last => Part::Outro,
                (None, _) => Part::Groove,
                _ if full(section) => Part::Drop,
                _ if section.state == "Break" || section.state == "Quiet" => Part::Breakdown,
                _ if self.sections.get(index + 1).is_some_and(full) => Part::BuildUp,
                _ => Part::Groove,
            };
            match parts.last_mut() {
                Some(previous) if previous.2 == part => previous.1 = section.end,
                _ => parts.push((section.start, section.end, part)),
            }
        }
        parts
    }
}

/// The beats' numbers (see [`Report::numbers`]) from their `levels`: one after the other from
/// the first downbeat (number 0), but the first beat where the low band is full again after two
/// bars and more without it (a breakdown's end: its drop) is a bar's first beat, the count
/// moving on to the next multiple of four if it is not.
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

/// The tempo from the median gap between beats.
pub fn bpm(beats: &[f64]) -> Option<f64> {
    let mut gaps: Vec<f64> = beats.windows(2).map(|pair| pair[1] - pair[0]).collect();
    if gaps.is_empty() {
        return None;
    }
    gaps.sort_by(f64::total_cmp);
    let median = gaps[gaps.len() / 2];
    (median > 0.0).then(|| 60.0 / median)
}

impl Report {
    /// The number of the beat `index` (a bar starts at a multiple of four).
    pub fn number(&self, index: usize) -> i64 {
        self.numbers
            .get(index)
            .copied()
            .unwrap_or(index as i64 - self.first_downbeat as i64)
    }

    /// The numbers, without the long lists (beats, overview): what the MCP server says first.
    pub fn summary(&self) -> serde_json::Value {
        serde_json::json!({
            "path": self.path,
            "duration": (self.duration * 100.0).round() / 100.0,
            "sample_rate": self.sample_rate,
            "bpm": self.bpm.map(|b| (b * 100.0).round() / 100.0),
            "key": self.key,
            "beats": self.beats.len(),
            "downbeats": self.downbeats.len(),
            "filled_beats": self.filled_beats,
            "removed_beats": self.removed_beats,
            "first_downbeat": self.beats.get(self.first_downbeat),
            "parts": self.parts().iter().map(|(start, end, part)| serde_json::json!({
                "part": part.name(),
                "start": (start * 100.0).round() / 100.0,
                "end": (end * 100.0).round() / 100.0,
            })).collect::<Vec<_>>(),
            "moments": self.moments.iter().map(|m| serde_json::json!({
                "kind": m.kind,
                "start": (m.start * 100.0).round() / 100.0,
                "end": (m.end * 100.0).round() / 100.0,
                "beats": m.beats,
                "hits_per_beat": (m.hits_per_beat > 0).then_some(m.hits_per_beat),
                "left": (m.kind == "Drop-out").then(|| (f64::from(m.depth) * 100.0).round() / 100.0),
                "kick_kept": (m.kind == "Drop-out").then_some(m.kick_kept),
            })).collect::<Vec<_>>(),
            "sections": self.sections,
            "cues": self.cues,
            "mix_out_from_structure": self.mix_out_from_structure,
            "character": self.character,
            "timings_ms": self.timings.iter().map(|(s, ms)| (s.name(), ms)).collect::<Vec<_>>(),
            "notes": self.notes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tempo_is_from_the_median_gap_and_keys_have_names() {
        let beats: Vec<f64> = (0..20).map(|i| i as f64 * 0.5).collect();
        assert_eq!(bpm(&beats), Some(120.0));
        assert_eq!(bpm(&[1.0]), None);
        assert_eq!(key_name(1), Some("A minor"));
        assert_eq!(key_name(24), None);
    }

    #[test]
    fn sections_are_named_by_where_they_are_and_beats_get_levels() {
        let section = |start: f64, state: &str| Section {
            start,
            end: start + 10.0,
            state: state.to_owned(),
        };
        let report = Report {
            sections: vec![
                section(0.0, "Beat"),
                section(10.0, "Full"),
                section(20.0, "Break"),
                section(30.0, "Beat"),
                section(40.0, "Full"),
                section(50.0, "Full"),
                section(60.0, "Quiet"),
            ],
            ..empty()
        };
        let parts: Vec<Part> = report.parts().iter().map(|p| p.2).collect();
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
        assert_eq!(report.parts()[4], (40.0, 60.0, Part::Drop), "joined");

        // A loud beat, then a quiet one.
        let mut columns = vec![[1.0f32, 0.5, 0.2]; 50];
        columns.extend(vec![[0.1f32, 0.05, 0.02]; 50]);
        let levels = levels(&[0.0, 0.5], &columns);
        assert_eq!(levels[0], [255, 255, 255]);
        assert!(levels[1][0] < 40);
    }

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
        let section = |start: f64, end: f64, state: &str| Section {
            start,
            end,
            state: state.to_owned(),
        };
        let report = Report {
            beats,
            levels,
            bpm: Some(120.0),
            sections: vec![
                section(0.0, 32.0, "Full"),
                section(32.0, 96.0, "Break"),
                section(96.0, 128.0, "Full"),
            ],
            ..empty()
        };
        let parts: Vec<(f64, f64, Part)> = report.parts();
        assert_eq!(parts.len(), 4, "{parts:?}");
        assert_eq!(parts[1].2, Part::Breakdown);
        assert_eq!(parts[2].2, Part::BuildUp);
        let start = parts[2].0;
        assert!(
            (56.0..70.0).contains(&start),
            "where the climb starts: {start}"
        );
        assert_eq!(start % 2.0, 0.0, "on a bar");

        // A flat break stays a breakdown.
        let flat = Report {
            levels: report
                .levels
                .iter()
                .map(|l| if l[0] == 5 { [5, 40, 40] } else { *l })
                .collect(),
            ..report
        };
        assert_eq!(flat.parts().len(), 3);
    }

    fn empty() -> Report {
        Report {
            path: PathBuf::new(),
            duration: 70.0,
            sample_rate: 44_100,
            beats: Vec::new(),
            downbeats: Vec::new(),
            filled_beats: 0,
            removed_beats: 0,
            numbers: Vec::new(),
            first_downbeat: 0,
            bpm: None,
            key: None,
            sections: Vec::new(),
            cues: Vec::new(),
            character: None,
            overview: Vec::new(),
            levels: Vec::new(),
            half_levels: Vec::new(),
            moments: Vec::new(),
            mix_out_from_structure: None,
            timings: Vec::new(),
            notes: Vec::new(),
        }
    }
}
