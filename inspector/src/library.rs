//! The songs imported, with what their analysis found: one JSON file in the user's data folder
//! (`$DJ_AUDIO_INSPECTOR_DATA`, else `dj-audio-inspector` there), which the window and the MCP
//! server both read and write (each whole, so the other sees it when it reads again).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::report::Report;

const FILE: &str = "library.json";

/// An imported song.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Song {
    /// From its path: 12 hex digits.
    pub id: String,
    pub path: PathBuf,
    /// What its analysis found (`None` until it is analysed).
    #[serde(default)]
    pub report: Option<Report>,
    /// Why it could not be analysed.
    #[serde(default)]
    pub error: Option<String>,
}

impl Song {
    /// Its file's name.
    pub fn name(&self) -> String {
        self.path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.path.display().to_string())
    }
}

/// The id of the song at `path`.
pub fn id_of(path: &Path) -> String {
    let digest = Sha256::digest(path.to_string_lossy().as_bytes());
    digest[..6]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[derive(Debug, Clone)]
pub struct Library {
    dir: PathBuf,
    pub songs: Vec<Song>,
}

impl Library {
    /// The user's library (`$DJ_AUDIO_INSPECTOR_DATA`, else in the data folder).
    pub fn default_dir() -> PathBuf {
        std::env::var_os("DJ_AUDIO_INSPECTOR_DATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                dirs::data_dir()
                    .unwrap_or_else(std::env::temp_dir)
                    .join("dj-audio-inspector")
            })
    }

    /// The library kept in `dir` (empty if there is none yet, or it can't be read).
    pub fn open(dir: &Path) -> Self {
        let songs = std::fs::read_to_string(dir.join(FILE))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        Self {
            dir: dir.to_path_buf(),
            songs,
        }
    }

    /// Reads it again (the other of the window and the MCP server may have changed it).
    pub fn reload(&mut self) {
        *self = Self::open(&self.dir);
    }

    pub fn save(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let json = serde_json::to_string(&self.songs).map_err(std::io::Error::other)?;
        // (Through a temporary file, so that the other never reads half of it.)
        let temporary = self.dir.join(format!(".{FILE}.{}.tmp", std::process::id()));
        std::fs::write(&temporary, json)?;
        std::fs::rename(temporary, self.dir.join(FILE))
    }

    pub fn song(&self, id: &str) -> Option<&Song> {
        self.songs.iter().find(|song| song.id == id)
    }

    /// Adds the song at `path` (made absolute), if it is not there yet: its id.
    pub fn import(&mut self, path: &Path) -> Result<String, String> {
        let path =
            std::fs::canonicalize(path).map_err(|error| format!("{}: {error}", path.display()))?;
        if !path.is_file() {
            return Err(format!("{} is not a file", path.display()));
        }
        let id = id_of(&path);
        if self.song(&id).is_none() {
            self.songs.push(Song {
                id: id.clone(),
                path,
                report: None,
                error: None,
            });
        }
        Ok(id)
    }

    /// Keeps what the analysis of the song `id` found.
    pub fn set_result(&mut self, id: &str, result: Result<Report, String>) {
        if let Some(song) = self.songs.iter_mut().find(|song| song.id == id) {
            match result {
                Ok(report) => {
                    song.report = Some(report);
                    song.error = None;
                }
                Err(error) => {
                    song.report = None;
                    song.error = Some(error);
                }
            }
        }
    }

    /// Takes the song `id` out (its file stays): whether it was there.
    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.songs.len();
        self.songs.retain(|song| song.id != id);
        self.songs.len() != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn songs_are_imported_once_kept_and_removed() {
        let dir = std::env::temp_dir().join(format!("dj-audio-inspector-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let song = dir.join("song.wav");
        std::fs::write(&song, b"RIFF").unwrap();

        let mut library = Library::open(&dir.join("data"));
        assert!(library.songs.is_empty());
        let id = library.import(&song).unwrap();
        assert_eq!(library.import(&song).unwrap(), id, "once");
        assert_eq!(library.songs.len(), 1);
        assert!(library.import(&dir.join("none.wav")).is_err());
        library.set_result(&id, Err("no beats".into()));
        library.save().unwrap();

        let again = Library::open(&dir.join("data"));
        assert_eq!(again.songs, library.songs, "kept");
        assert_eq!(again.song(&id).unwrap().error.as_deref(), Some("no beats"));
        assert_eq!(again.song(&id).unwrap().name(), "song.wav");
        let mut again = again;
        assert!(again.remove(&id));
        assert!(!again.remove(&id));
        let _ = std::fs::remove_dir_all(dir);
    }
}
