//! The MCP server (`dj-audio-inspector mcp`): JSON-RPC 2.0 on stdin and stdout, a message a line.
//! Its tools import songs into the same library the window shows and say what the analyses of
//! `dj-audio-analysis` found in them. An analysis runs while its call waits (a song takes 10 to
//! 30 seconds).

use std::io::{BufRead, Write};
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::library::Library;
use crate::report;

/// The protocol versions spoken, newest first: a client asking for another gets the newest.
const PROTOCOL_VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;

const INSTRUCTIONS: &str = "dj-audio-inspector: tries out the dj-audio-analysis crate on songs. \
import_song analyses a song file (beats and downbeats with Beat This!, the key with \
libKeyFinder, the structure: intro, drops, breakdowns, outro and the cues, the drop-outs and \
ratchets, energy 1-20 and vocals with Essentia's models) and keeps it in the library the inspector's window shows; \
list_songs and get_song say what was found.";

/// The tools: name, description, the properties of its arguments, the required ones.
fn tools() -> Vec<(&'static str, &'static str, Value, Vec<&'static str>)> {
    let id =
        json!({"type": "string", "description": "The song's id (from list_songs or import_song)."});
    vec![
        (
            "import_song",
            "Imports a song file (mp3, flac, wav, ogg, m4a) and analyses it (waits for it); \
             says what was found. A song imported already is analysed again.",
            json!({"path": {"type": "string", "description": "The file's path."}}),
            vec!["path"],
        ),
        (
            "list_songs",
            "The songs in the library: id, name, path, whether analysed, tempo, key, energy.",
            json!({}),
            vec![],
        ),
        (
            "get_song",
            "What the analysis of a song found: tempo, key, the parts (intro, drops, \
             breakdowns, outro), the moments (drop-outs: the kick pulled for a beat to two \
             bars; ratchets: rolls of kick hits, with their hits a beat), the structure's \
             sections and cues, energy and vocals, how long \
             each analysis took, and what failed; with_beats adds the beats and downbeats, \
             with_levels the waveform (low, mid, high level of each beat, 0-255).",
            json!({"id": id, "with_beats": {"type": "boolean"}, "with_levels": {"type": "boolean"}}),
            vec!["id"],
        ),
        (
            "analyze_song",
            "Analyses a song of the library again (after a change to the crate); says what was found.",
            json!({"id": id}),
            vec!["id"],
        ),
        (
            "remove_song",
            "Takes a song out of the library (its file stays).",
            json!({"id": id}),
            vec!["id"],
        ),
    ]
}

/// Serves on stdin and stdout until stdin closes.
pub fn serve() -> std::io::Result<()> {
    let mut server = Server::new(Library::default_dir());
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        if let Some(reply) = server.handle(&line) {
            writeln!(stdout, "{reply}")?;
            stdout.flush()?;
        }
    }
    Ok(())
}

pub struct Server {
    library: PathBuf,
}

impl Server {
    pub fn new(library: PathBuf) -> Self {
        Self { library }
    }

    /// The reply to one message, or none (a notification).
    pub fn handle(&mut self, line: &str) -> Option<Value> {
        let message: Value = match serde_json::from_str(line) {
            Ok(message) => message,
            Err(error) => return Some(error_reply(Value::Null, PARSE_ERROR, &error.to_string())),
        };
        let Some(object) = message.as_object() else {
            return Some(error_reply(
                Value::Null,
                INVALID_REQUEST,
                "one JSON-RPC message a line",
            ));
        };
        let id = object.get("id").cloned();
        let Some(method) = object.get("method").and_then(Value::as_str) else {
            return id.map(|id| error_reply(id, INVALID_REQUEST, "no method"));
        };
        let id = id?;
        let params = object.get("params").cloned().unwrap_or(Value::Null);
        Some(match self.call(method, &params) {
            Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
            Err((code, message)) => error_reply(id, code, &message),
        })
    }

    fn call(&mut self, method: &str, params: &Value) -> Result<Value, (i64, String)> {
        match method {
            "initialize" => {
                let asked = params.get("protocolVersion").and_then(Value::as_str);
                let version = asked
                    .filter(|asked| PROTOCOL_VERSIONS.contains(asked))
                    .unwrap_or(PROTOCOL_VERSIONS[0]);
                Ok(json!({
                    "protocolVersion": version,
                    "capabilities": {"tools": {"listChanged": false}},
                    "serverInfo": {
                        "name": "dj-audio-inspector",
                        "title": "dj-audio inspector",
                        "version": env!("CARGO_PKG_VERSION"),
                    },
                    "instructions": INSTRUCTIONS,
                }))
            }
            "ping" => Ok(json!({})),
            "tools/list" => Ok(
                json!({"tools": tools().into_iter().map(|(name, description, properties, required)| json!({
                "name": name,
                "description": description,
                "inputSchema": {"type": "object", "properties": properties, "required": required},
                "annotations": {"readOnlyHint": matches!(name, "list_songs" | "get_song")},
            })).collect::<Vec<_>>()}),
            ),
            "tools/call" => {
                let name = params
                    .get("name")
                    .and_then(Value::as_str)
                    .ok_or((INVALID_PARAMS, "no tool name".to_owned()))?;
                if !tools().iter().any(|tool| tool.0 == name) {
                    return Err((INVALID_PARAMS, format!("unknown tool: {name}")));
                }
                let arguments = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                // (A tool that fails says why in its result, for the model to read.)
                Ok(match self.tool(name, &arguments) {
                    Ok(result) => json!({
                        "content": [{"type": "text", "text": result.to_string()}],
                        "isError": false,
                    }),
                    Err(error) => json!({
                        "content": [{"type": "text", "text": error}],
                        "isError": true,
                    }),
                })
            }
            _ => Err((METHOD_NOT_FOUND, format!("unknown method: {method}"))),
        }
    }

    fn tool(&mut self, name: &str, arguments: &Value) -> Result<Value, String> {
        let text = |key: &str| {
            arguments
                .get(key)
                .and_then(Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| format!("give {key}"))
        };
        let flag = |key: &str| arguments.get(key).and_then(Value::as_bool) == Some(true);
        let mut library = Library::open(&self.library);
        match name {
            "import_song" => {
                let id = library.import(&PathBuf::from(text("path")?))?;
                library.save().map_err(|e| e.to_string())?;
                self.analyze(&id)
            }
            "analyze_song" => {
                let id = text("id")?;
                library
                    .song(&id)
                    .ok_or_else(|| format!("there is no song {id:?}"))?;
                self.analyze(&id)
            }
            "list_songs" => Ok(json!({"songs": library.songs.iter().map(|song| {
                let report = song.report.as_ref();
                json!({
                    "id": song.id,
                    "name": song.name(),
                    "path": song.path,
                    "analysed": report.is_some(),
                    "bpm": report.and_then(|r| r.bpm).map(|b| (b * 100.0).round() / 100.0),
                    "key": report.and_then(|r| r.key.clone()),
                    "energy": report.and_then(|r| r.character.as_ref()).map(|c| c.energy),
                    "error": song.error,
                })
            }).collect::<Vec<_>>()})),
            "get_song" => {
                let id = text("id")?;
                let song = library
                    .song(&id)
                    .ok_or_else(|| format!("there is no song {id:?}"))?;
                let Some(report) = &song.report else {
                    return Ok(json!({"id": id, "analysed": false, "error": song.error}));
                };
                let mut answer = report.summary();
                answer["id"] = json!(id);
                if flag("with_beats") {
                    answer["beats"] = json!(report.beats);
                    answer["downbeats"] = json!(report.downbeats);
                }
                if flag("with_levels") {
                    answer["levels"] = json!(report.levels);
                }
                Ok(answer)
            }
            "remove_song" => {
                let id = text("id")?;
                if !library.remove(&id) {
                    return Err(format!("there is no song {id:?}"));
                }
                library.save().map_err(|e| e.to_string())?;
                Ok(json!({"removed": id}))
            }
            _ => Err(format!("unknown tool: {name}")),
        }
    }

    /// Analyses the song `id` and keeps what was found: the summary.
    fn analyze(&mut self, id: &str) -> Result<Value, String> {
        let path = Library::open(&self.library)
            .song(id)
            .map(|song| song.path.clone())
            .ok_or_else(|| format!("there is no song {id:?}"))?;
        let result = report::analyze(&path, &|_, _| {});
        // (Read again: the window may have changed it while this ran.)
        let mut library = Library::open(&self.library);
        library.set_result(id, result.clone());
        library.save().map_err(|e| e.to_string())?;
        let mut summary = result?.summary();
        summary["id"] = json!(id);
        Ok(summary)
    }
}

fn error_reply(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shakes_hands_lists_its_tools_and_keeps_songs() {
        let dir =
            std::env::temp_dir().join(format!("dj-audio-inspector-mcp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut server = Server::new(dir.join("data"));
        let ask = |server: &mut Server, message: Value| server.handle(&message.to_string());

        let hello = ask(
            &mut server,
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"protocolVersion": "2025-06-18"}}),
        )
        .unwrap();
        assert_eq!(hello["result"]["protocolVersion"], "2025-06-18");
        assert!(
            ask(
                &mut server,
                json!({"jsonrpc": "2.0", "method": "notifications/initialized"})
            )
            .is_none()
        );
        let listed = ask(
            &mut server,
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
        )
        .unwrap();
        let names: Vec<&str> = listed["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| tool["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            [
                "import_song",
                "list_songs",
                "get_song",
                "analyze_song",
                "remove_song"
            ]
        );

        // A file that is no song: imported, its analysis says why it failed.
        let file = dir.join("noise.wav");
        std::fs::write(&file, b"not audio").unwrap();
        let call = |server: &mut Server, id: u32, name: &str, arguments: Value| {
            ask(
                server,
                json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
                "params": {"name": name, "arguments": arguments}}),
            )
            .unwrap()["result"]
                .clone()
        };
        let imported = call(&mut server, 3, "import_song", json!({"path": file}));
        assert_eq!(imported["isError"], true, "{imported}");
        let songs = call(&mut server, 4, "list_songs", json!({}));
        let songs: Value =
            serde_json::from_str(songs["content"][0]["text"].as_str().unwrap()).unwrap();
        let song = &songs["songs"][0];
        assert_eq!(song["name"], "noise.wav");
        assert_eq!(song["analysed"], false);
        assert!(song["error"].is_string());
        let id = song["id"].as_str().unwrap().to_owned();
        let removed = call(&mut server, 5, "remove_song", json!({"id": id}));
        assert_eq!(removed["isError"], false);
        let unknown = ask(
            &mut server,
            json!({"jsonrpc": "2.0", "id": 6, "method": "tools/call",
            "params": {"name": "nothing"}}),
        )
        .unwrap();
        assert_eq!(unknown["error"]["code"], INVALID_PARAMS);
        let _ = std::fs::remove_dir_all(dir);
    }
}
