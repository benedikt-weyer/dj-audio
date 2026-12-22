//! What the analyses of `dj-audio-analysis` find in a song, each timed, and why one could not
//! be made: the beats and downbeats with the key (Beat This!, libKeyFinder), the structure on
//! that grid (sections and cues), the energy and vocals (Essentia's models through ONNX
//! Runtime), and the overview of the three bands.

use std::path::{Path, PathBuf};
use std::time::Instant;

use dj_audio_analysis::{beats, character, events, onnx, overview, parts, structure, waveform};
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
            report.bpm = bpm(&found.beats);
            // (The holes the network leaves in quiet parts filled, so that bars counted from
            // the first downbeat stay on the bars after them: the structure's grid and cues.)
            let (beats, added, removed) = beats::regularize(&found.beats);
            report.filled_beats = added;
            report.removed_beats = removed;
            // (Where bars start in the beats made steadier: most of the network's downbeats.)
            report.first_downbeat = parts::first_downbeat(&beats, &found.downbeats);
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
        low_mid_hz: parts::LOW_MID_HZ,
        mid_high_hz: parts::MID_HIGH_HZ,
    };
    // (Kept for the moments, found once the structure says where the breaks are.)
    let mut columns = Vec::new();
    match waveform::analyze_file(path, split) {
        Ok(peaks) => {
            if report.duration == 0.0 {
                report.duration = peaks.duration_seconds;
            }
            report.levels = parts::levels(&report.beats, &peaks.columns);
            report.half_levels = parts::levels(&parts::halves(&report.beats), &peaks.columns);
            report.numbers = parts::numbers(&report.levels, report.first_downbeat);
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
                // (The breakdowns and drops where the parts have them.)
                let found_cues =
                    parts::cues(&report.parts(), &found.cues, report.bpm.unwrap_or(128.0));
                report.cues = found_cues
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

impl Report {
    /// The parts (`parts::parts`): named by where they are, with the build-ups found in
    /// breakdowns.
    pub fn parts(&self) -> Vec<(f64, f64, parts::Part)> {
        let sections: Vec<(f64, f64, structure::State)> = self
            .sections
            .iter()
            .map(|section| {
                let state = match section.state.as_str() {
                    "Full" => structure::State::Full,
                    "Break" => structure::State::Break,
                    "Quiet" => structure::State::Quiet,
                    _ => structure::State::Beat,
                };
                (section.start, section.end, state)
            })
            .collect();
        let numbers: Vec<i64> = (0..self.beats.len()).map(|i| self.number(i)).collect();
        parts::parts(
            &sections,
            &self.beats,
            &self.levels,
            &numbers,
            self.bpm.unwrap_or(128.0),
        )
    }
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
}
