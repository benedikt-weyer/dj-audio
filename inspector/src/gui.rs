//! The window: the songs imported (from a file dialog, or dropped on it), each analysed in the
//! background, and the song picked with what was found: the numbers (tempo, key, energy,
//! vocals and Essentia's features), the timeline (the waveform as Open DJ Lighting draws it, the
//! low, mid and high level of each beat, with the cues; the bars; the parts: intro, groove,
//! build-up, drop, breakdown, outro; the moments: drop-outs and ratchets; the library's own
//! overview), how long each analysis took,
//! and what failed. The song plays through `dj-audio-playback`; a click on the timeline moves
//! there.
//!
//! For looking at it where no screen capture tool works: `DJ_AUDIO_INSPECTOR_SCREENSHOT=<file.ppm>`
//! saves a picture of the window a few seconds after it opens (the first song picked).

use std::path::PathBuf;
use std::time::Duration;

use dj_audio_playback::engine::{Command, Engine as Player, QueueItem, State, Status};
use dj_audio_playback::player::Start;
use iced::futures::channel::mpsc;
use iced::mouse;
use iced::widget::canvas::{self, Action, Frame, Geometry, Path, Stroke, Text};
use iced::widget::{
    Column, button, canvas as canvas_widget, column, container, progress_bar, row, scrollable, text,
};
use iced::{
    Background, Border, Color, Element, Event, Fill, Point, Rectangle, Renderer, Size,
    Subscription, Task, Theme,
};

use crate::library::{Library, Song};
use crate::report::{self, Report, Stage};
use dj_audio_analysis::parts::{self, Part};

const SMALL: f32 = 13.0;
/// The lengths, in bars, the zoomed-in timeline can show.
const ZOOMS: [u32; 4] = [4, 8, 16, 32];
/// What the file dialog offers.
const EXTENSIONS: [&str; 7] = ["mp3", "flac", "wav", "ogg", "m4a", "mp4", "aiff"];

pub fn run() -> iced::Result {
    iced::application(App::new, App::update, App::view)
        .title("dj-audio inspector")
        .subscription(App::subscription)
        .theme(|_: &App| Theme::Dark)
        .window_size((1280.0, 820.0))
        .run()
}

/// What an analysis running in the background says.
#[derive(Debug, Clone)]
enum Progress {
    At(Stage, f32),
    Done(Box<Result<Report, String>>),
}

#[derive(Debug, Clone)]
enum Message {
    Import,
    Picked(Vec<PathBuf>),
    Window(Box<Event>),
    Reload,
    Select(String),
    Analyze(String),
    Analysis(String, Progress),
    Remove(String),
    Play,
    Pause,
    Stop,
    Seek(f64),
    Tick,
    Played(Box<Status>),
    /// Put this on the clipboard.
    Copy(String),
    /// How many bars the zoomed-in timeline shows.
    Zoom(u32),
    /// The waveform per half beat (true) or per beat.
    HalfBeats(bool),
    /// Switch between them (the H key).
    ToggleHalfBeats,
    ScreenshotDue,
    Screenshot(iced::window::Screenshot),
}

struct App {
    library: Library,
    picked: Option<String>,
    /// The song being analysed, its stage and how far it is; the ones waiting.
    analysing: Option<(String, Stage, f32)>,
    waiting: Vec<String>,
    player: Option<std::sync::Arc<Player>>,
    /// The song loaded into the player, and what it said last.
    loaded: Option<String>,
    status: Status,
    error: Option<String>,
    /// Where the playhead is (or was last put, when nothing plays), in seconds.
    cursor: f64,
    /// How many bars the zoomed-in timeline shows.
    zoom_bars: u32,
    /// The waveform per half beat (else per beat).
    half_beats: bool,
    /// Where to save a picture of the window, until it is taken.
    screenshot: Option<PathBuf>,
}

impl App {
    fn new() -> (Self, Task<Message>) {
        let app = Self {
            library: Library::open(&Library::default_dir()),
            picked: None,
            analysing: None,
            waiting: Vec::new(),
            player: None,
            loaded: None,
            status: Status::default(),
            error: None,
            cursor: 0.0,
            zoom_bars: 16,
            half_beats: true,
            screenshot: std::env::var_os("DJ_AUDIO_INSPECTOR_SCREENSHOT").map(PathBuf::from),
        };
        let mut app = app;
        if app.screenshot.is_some() {
            app.picked = app.library.songs.first().map(|song| song.id.clone());
        }
        (app, Task::none())
    }

    fn subscription(&self) -> Subscription<Message> {
        // Songs dropped on the window, and the H key (beats or half beats).
        let drops = iced::event::listen_with(|event, _, _| match event {
            Event::Window(iced::window::Event::FileDropped(_)) => {
                Some(Message::Window(Box::new(event)))
            }
            Event::Keyboard(iced::keyboard::Event::KeyPressed {
                key: iced::keyboard::Key::Character(ref character),
                modifiers,
                ..
            }) if character.as_str() == "h" && modifiers.is_empty() => {
                Some(Message::ToggleHalfBeats)
            }
            _ => None,
        });
        let playing = if self.status.state == State::Playing {
            iced::time::every(Duration::from_millis(50)).map(|_| Message::Tick)
        } else {
            Subscription::none()
        };
        let screenshot = if self.screenshot.is_some() {
            iced::time::every(Duration::from_secs(3)).map(|_| Message::ScreenshotDue)
        } else {
            Subscription::none()
        };
        Subscription::batch([drops, playing, screenshot])
    }

    /// Imports the songs at `paths` and puts the new ones (and those not analysed) in the
    /// queue.
    fn import(&mut self, paths: Vec<PathBuf>) -> Task<Message> {
        self.library.reload();
        let mut added = Vec::new();
        for path in paths {
            match self.library.import(&path) {
                Ok(id) => added.push(id),
                Err(error) => self.error = Some(error),
            }
        }
        if let Err(error) = self.library.save() {
            self.error = Some(error.to_string());
        }
        if let Some(first) = added.first() {
            self.picked = Some(first.clone());
        }
        for id in added {
            let analysed = self.library.song(&id).is_some_and(|s| s.report.is_some());
            if !analysed && !self.waiting.contains(&id) {
                self.waiting.push(id);
            }
        }
        self.next_analysis()
    }

    /// Starts the next analysis, if none runs.
    fn next_analysis(&mut self) -> Task<Message> {
        if self.analysing.is_some() || self.waiting.is_empty() {
            return Task::none();
        }
        let id = self.waiting.remove(0);
        let Some(path) = self.library.song(&id).map(|song| song.path.clone()) else {
            return self.next_analysis();
        };
        self.analysing = Some((id.clone(), Stage::Beats, 0.0));
        let (sender, receiver) = mpsc::unbounded();
        std::thread::spawn(move || {
            let progress = sender.clone();
            let result = report::analyze(&path, &move |stage, share| {
                let _ = progress.unbounded_send(Progress::At(stage, share));
            });
            let _ = sender.unbounded_send(Progress::Done(Box::new(result)));
        });
        Task::run(receiver, move |event| Message::Analysis(id.clone(), event))
    }

    /// The player (its thread is started the first time).
    fn player(&mut self) -> std::sync::Arc<Player> {
        self.player
            .get_or_insert_with(|| std::sync::Arc::new(Player::spawn()))
            .clone()
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Import => {
                return Task::perform(
                    async {
                        rfd::AsyncFileDialog::new()
                            .set_title("Songs to analyse")
                            .add_filter("Audio", &EXTENSIONS)
                            .pick_files()
                            .await
                            .map(|files| files.iter().map(|f| f.path().to_path_buf()).collect())
                            .unwrap_or_default()
                    },
                    Message::Picked,
                );
            }
            Message::Picked(paths) => return self.import(paths),
            Message::Window(event) => {
                if let Event::Window(iced::window::Event::FileDropped(path)) = *event {
                    return self.import(vec![path]);
                }
            }
            Message::Reload => self.library.reload(),
            Message::Select(id) => {
                if self.picked.as_ref() != Some(&id) {
                    self.cursor = 0.0;
                }
                self.picked = Some(id);
            }
            Message::Analyze(id) => {
                if !self.waiting.contains(&id) {
                    self.waiting.push(id);
                }
                return self.next_analysis();
            }
            Message::Analysis(id, Progress::At(stage, share)) => {
                if let Some(running) = &mut self.analysing
                    && running.0 == id
                {
                    (running.1, running.2) = (stage, share);
                }
            }
            Message::Analysis(id, Progress::Done(result)) => {
                self.analysing = None;
                // (Read again first: the MCP server may have changed it meanwhile.)
                self.library.reload();
                self.library.set_result(&id, *result);
                if let Err(error) = self.library.save() {
                    self.error = Some(error.to_string());
                }
                return self.next_analysis();
            }
            Message::Remove(id) => {
                self.library.reload();
                self.library.remove(&id);
                if let Err(error) = self.library.save() {
                    self.error = Some(error.to_string());
                }
                if self.picked.as_ref() == Some(&id) {
                    self.picked = None;
                }
            }
            Message::Play => {
                let Some(song) = self.picked_song().cloned() else {
                    return Task::none();
                };
                if self.loaded.as_ref() == Some(&song.id) && self.status.state == State::Paused {
                    let player = self.player();
                    return Task::perform(
                        async move { player.send(Command::TogglePause).await },
                        |status| Message::Played(Box::new(status)),
                    );
                }
                return self.play_from(&song, 0.0);
            }
            Message::Pause => {
                let player = self.player();
                return Task::perform(
                    async move { player.send(Command::TogglePause).await },
                    |status| Message::Played(Box::new(status)),
                );
            }
            Message::Stop => {
                self.loaded = None;
                let player = self.player();
                return Task::perform(async move { player.send(Command::Stop).await }, |status| {
                    Message::Played(Box::new(status))
                });
            }
            Message::Copy(text) => return iced::clipboard::write(text),
            Message::Zoom(bars) => self.zoom_bars = bars,
            Message::HalfBeats(half) => self.half_beats = half,
            Message::ToggleHalfBeats => self.half_beats = !self.half_beats,
            Message::Seek(seconds) => {
                self.cursor = seconds;
                let Some(song) = self.picked_song().cloned() else {
                    return Task::none();
                };
                if self.loaded.as_ref() == Some(&song.id) {
                    let player = self.player();
                    return Task::perform(
                        async move {
                            player
                                .send(Command::Seek(Duration::from_secs_f64(seconds)))
                                .await
                        },
                        |status| Message::Played(Box::new(status)),
                    );
                }
                return self.play_from(&song, seconds);
            }
            Message::Tick => {
                let player = self.player();
                return Task::perform(async move { player.send(Command::Poll).await }, |status| {
                    Message::Played(Box::new(status))
                });
            }
            Message::ScreenshotDue => {
                return iced::window::latest()
                    .and_then(iced::window::screenshot)
                    .map(Message::Screenshot);
            }
            Message::Screenshot(picture) => {
                if let Some(path) = self.screenshot.take() {
                    // (A binary PPM: RGB, the alpha left out.)
                    let (width, height) = (picture.size.width, picture.size.height);
                    let mut bytes = format!("P6\n{width} {height}\n255\n").into_bytes();
                    for pixel in picture.rgba.as_chunks::<4>().0 {
                        bytes.extend_from_slice(&pixel[..3]);
                    }
                    match std::fs::write(&path, bytes) {
                        Ok(()) => eprintln!("dj-audio-inspector: saved {}", path.display()),
                        Err(error) => eprintln!("dj-audio-inspector: {}: {error}", path.display()),
                    }
                }
            }
            Message::Played(status) if self.loaded.is_some() && status.state != State::Stopped => {
                if let Some(error) = &status.error {
                    self.error = Some(format!("it can't be played: {}", error.detail));
                }
                self.cursor = status.position.as_secs_f64();
                self.status = *status;
            }
            Message::Played(status) => {
                if let Some(error) = &status.error {
                    self.error = Some(format!("it can't be played: {}", error.detail));
                }
                self.status = *status;
            }
        }
        Task::none()
    }

    fn play_from(&mut self, song: &Song, seconds: f64) -> Task<Message> {
        self.loaded = Some(song.id.clone());
        self.error = None;
        let player = self.player();
        let path = song.path.clone();
        Task::perform(
            async move {
                player
                    .send(Command::Play {
                        queue: vec![QueueItem {
                            track_id: 0,
                            path,
                            fallback: None,
                            streaming: false,
                            stems: None,
                        }],
                        position: 0,
                        start: Start {
                            paused: false,
                            at: Duration::from_secs_f64(seconds.max(0.0)),
                        },
                    })
                    .await
            },
            |status| Message::Played(Box::new(status)),
        )
    }

    /// The stretch the zoomed-in timeline shows: `zoom_bars` bars around the playhead (or where
    /// it was put), within the song.
    fn zoomed_stretch(&self, report: &Report) -> (f64, f64) {
        let bar = 240.0 / report.bpm.unwrap_or(128.0);
        let length = (f64::from(self.zoom_bars) * bar).min(report.duration.max(1e-3));
        let from = (self.cursor - length / 2.0).clamp(0.0, (report.duration - length).max(0.0));
        (from, from + length)
    }

    fn picked_song(&self) -> Option<&Song> {
        self.library.song(self.picked.as_deref()?)
    }

    /// Where the playhead is on the picked song, if it is the one loaded.
    fn playhead(&self) -> Option<f64> {
        (self.picked.is_some() && self.picked == self.loaded && self.status.state != State::Stopped)
            .then_some(self.status.position.as_secs_f64())
    }

    fn view(&self) -> Element<'_, Message> {
        let mut top = row![
            text("dj-audio inspector").size(24).width(Fill),
            text("Drop songs on the window, or").size(12).color(muted()),
            button(text("Import songs…").size(SMALL)).on_press(Message::Import),
            button(text("Read the library again").size(SMALL))
                .style(button::secondary)
                .on_press(Message::Reload),
        ]
        .spacing(10)
        .align_y(iced::Center);
        if let Some((id, stage, share)) = &self.analysing {
            let name = self.library.song(id).map(Song::name).unwrap_or_default();
            top = top.push(
                column![
                    text(format!("{name}: {}", stage.name()))
                        .size(11)
                        .color(muted()),
                    progress_bar(0.0..=1.0, *share).girth(6),
                ]
                .width(260),
            );
        }
        let mut page = column![top].spacing(12);
        if let Some(error) = &self.error {
            page = page.push(text(error).size(12).color(danger()));
        }
        page = page.push(
            row![
                container(scrollable(self.song_list()))
                    .width(320)
                    .height(Fill),
                container(scrollable(self.details()))
                    .width(Fill)
                    .height(Fill),
            ]
            .spacing(16)
            .height(Fill),
        );
        container(page).padding(16).into()
    }

    fn song_list(&self) -> Element<'_, Message> {
        let mut list = Column::new().spacing(2);
        if self.library.songs.is_empty() {
            list = list.push(
                text("No songs yet: import some, or drop them here.")
                    .size(SMALL)
                    .color(muted()),
            );
        }
        for song in &self.library.songs {
            let state = match (&song.report, &song.error) {
                _ if self.analysing.as_ref().is_some_and(|a| a.0 == song.id) => {
                    "analysing…".to_owned()
                }
                _ if self.waiting.contains(&song.id) => "waiting".to_owned(),
                (Some(report), _) => [
                    report.bpm.map(|bpm| format!("{bpm:.1} BPM")),
                    report.key.clone(),
                    report
                        .character
                        .as_ref()
                        .map(|c| format!("energy {}", c.energy)),
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" · "),
                (None, Some(_)) => "failed".to_owned(),
                (None, None) => "not analysed".to_owned(),
            };
            let picked = self.picked.as_ref() == Some(&song.id);
            list = list.push(
                button(column![
                    text(song.name()).size(SMALL),
                    text(state).size(11).color(muted()),
                ])
                .width(Fill)
                .style(if picked {
                    button::primary
                } else {
                    button::text
                })
                .on_press(Message::Select(song.id.clone())),
            );
        }
        list.into()
    }

    fn details(&self) -> Element<'_, Message> {
        let Some(song) = self.picked_song() else {
            return text("Pick a song to see what the analyses found.")
                .size(SMALL)
                .color(muted())
                .into();
        };
        let playing = self.loaded.as_ref() == Some(&song.id) && self.status.state == State::Playing;
        let mut content = column![
            text(song.name()).size(20),
            text(song.path.display().to_string())
                .size(11)
                .color(muted()),
            row![
                if playing {
                    button(text("Pause").size(SMALL)).on_press(Message::Pause)
                } else {
                    button(text("Play").size(SMALL)).on_press(Message::Play)
                },
                button(text("Stop").size(SMALL))
                    .style(button::secondary)
                    .on_press(Message::Stop),
                button(text("Analyse again").size(SMALL))
                    .style(button::secondary)
                    .on_press_maybe(
                        (!self.waiting.contains(&song.id))
                            .then(|| Message::Analyze(song.id.clone()))
                    ),
                button(text("Remove").size(SMALL))
                    .style(button::text)
                    .on_press(Message::Remove(song.id.clone())),
            ]
            .spacing(8),
        ]
        .spacing(8);
        if let Some(error) = &song.error {
            content = content.push(
                text(format!("Not analysed: {error}"))
                    .size(SMALL)
                    .color(danger()),
            );
        }
        // Where the playhead is, to copy for referencing.
        let at = stamp(self.cursor);
        content = content.push(
            row![
                text("Playhead").size(12).color(muted()),
                text(at.clone()).size(16).font(iced::Font::MONOSPACE),
                button(text("Copy").size(12))
                    .style(button::secondary)
                    .on_press(Message::Copy(at)),
                text("(click the timeline to move it; a moment's time below jumps there)")
                    .size(11)
                    .color(muted()),
            ]
            .spacing(8)
            .align_y(iced::Center),
        );
        let Some(report) = &song.report else {
            return content.into();
        };
        content = content.push(facts(report));
        let zoomed = self.zoomed_stretch(report);
        content = content.push(
            canvas_widget(Timeline::whole(
                report,
                self.playhead(),
                Some(zoomed),
                self.half_beats,
            ))
            .width(Fill)
            .height(Timeline::HEIGHT),
        );
        let mut zoom = row![text("Zoomed in:").size(12).color(muted())]
            .spacing(6)
            .align_y(iced::Center);
        for bars in ZOOMS {
            zoom = zoom.push(
                button(text(format!("{bars} bars")).size(11))
                    .style(if self.zoom_bars == bars {
                        button::primary
                    } else {
                        button::secondary
                    })
                    .on_press(Message::Zoom(bars)),
            );
        }
        zoom = zoom.push(
            text("(follows the playhead)")
                .size(11)
                .color(muted())
                .width(Fill),
        );
        zoom = zoom.push(text("Waveform per").size(12).color(muted()));
        for (half, name) in [(false, "beat"), (true, "half beat")] {
            zoom = zoom.push(
                button(text(name).size(11))
                    .style(if self.half_beats == half {
                        button::primary
                    } else {
                        button::secondary
                    })
                    .on_press(Message::HalfBeats(half)),
            );
        }
        zoom = zoom.push(text("(H)").size(11).color(muted()));
        content = content.push(zoom);
        content = content.push(
            canvas_widget(Timeline {
                report,
                playhead: self.playhead(),
                from: zoomed.0,
                to: zoomed.1,
                zoomed: true,
                mark: None,
                half_beats: self.half_beats,
            })
            .width(Fill)
            .height(Timeline::ZOOMED_HEIGHT),
        );
        content = content.push(legend());
        content = content.push(row![timings(report), notes(report)].spacing(16));
        content = content.push(moments(report));
        content.into()
    }
}

fn muted() -> Color {
    Color::from_rgb(0.6, 0.62, 0.68)
}

fn danger() -> Color {
    Color::from_rgb(1.0, 0.45, 0.45)
}

fn card<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(content)
        .padding(10)
        .width(Fill)
        .style(|theme: &Theme| container::Style {
            background: Some(Background::Color(
                theme.extended_palette().background.weak.color,
            )),
            border: Border {
                radius: 8.0.into(),
                ..Border::default()
            },
            ..container::Style::default()
        })
        .into()
}

/// A time to refer to: m:ss.cc.
fn stamp(seconds: f64) -> String {
    let hundredths = (seconds.max(0.0) * 100.0).round() as u64;
    format!(
        "{}:{:02}.{:02}",
        hundredths / 6000,
        hundredths / 100 % 60,
        hundredths % 100
    )
}

/// The drop-outs and ratchets, each with its time (a click jumps there, Copy copies it), how
/// long it is and how deep (a drop-out: how much of the low end is left) or how fast (a
/// ratchet: its hits a beat).
fn moments(report: &Report) -> Element<'_, Message> {
    let dropouts = report
        .moments
        .iter()
        .filter(|m| m.kind == "Drop-out")
        .count();
    let mut list = column![
        text(format!(
            "Moments: {} drop-outs, {} ratchets",
            dropouts,
            report.moments.len() - dropouts
        ))
        .size(14)
    ]
    .spacing(2);
    for moment in &report.moments {
        let at = stamp(moment.start);
        let beats = if moment.beats == 1.0 {
            "1 beat".to_owned()
        } else {
            format!("{} beats", moment.beats)
        };
        let what = if moment.kind == "Ratchet" {
            format!("Ratchet · {beats} · {} hits a beat", moment.hits_per_beat)
        } else if moment.kick_kept {
            format!(
                "Drop-out, kick kept · {beats} · the bass between the kicks pulled ({:.0} % left)",
                moment.depth * 100.0
            )
        } else if moment.depth < 0.1 {
            format!("Drop-out · {beats} · all of the low end")
        } else {
            format!(
                "Partial drop-out · {beats} · {:.0} % of the low end left",
                moment.depth * 100.0
            )
        };
        list = list.push(
            row![
                button(text(at.clone()).size(12).font(iced::Font::MONOSPACE))
                    .style(button::text)
                    .on_press(Message::Seek(moment.start)),
                text(what)
                    .size(12)
                    .color(moment_color(&moment.kind))
                    .width(Fill),
                button(text("Copy").size(11))
                    .style(button::text)
                    .on_press(Message::Copy(at)),
            ]
            .spacing(8)
            .align_y(iced::Center),
        );
    }
    card(list)
}

/// mm:ss.
fn clock(seconds: f64) -> String {
    let seconds = seconds.max(0.0).round() as u64;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// The numbers: tempo, key, energy, vocals, and Essentia's features.
fn facts(report: &Report) -> Element<'_, Message> {
    let fact = |name: &'static str, value: String| {
        column![text(name).size(11).color(muted()), text(value).size(16)].spacing(2)
    };
    let or_dash = |value: Option<String>| value.unwrap_or_else(|| "—".to_owned());
    let mut line = row![
        fact("Tempo", or_dash(report.bpm.map(|b| format!("{b:.2} BPM")))),
        fact("Key", or_dash(report.key.clone())),
        fact("Length", clock(report.duration)),
        fact(
            "Beats",
            if report.filled_beats + report.removed_beats > 0 {
                format!(
                    "{} ({} filled in, {} taken out)",
                    report.beats.len(),
                    report.filled_beats,
                    report.removed_beats
                )
            } else {
                format!(
                    "{} ({} downbeats)",
                    report.beats.len(),
                    report.downbeats.len()
                )
            }
        ),
        fact(
            "First downbeat",
            or_dash(
                report
                    .beats
                    .get(report.first_downbeat)
                    .map(|s| format!("{s:.2} s"))
            ),
        ),
    ]
    .spacing(28);
    if let Some(c) = &report.character {
        line = line.push(fact(
            "Energy",
            format!(
                "{} of {}",
                c.energy,
                dj_audio_analysis::character::ENERGY_MAX
            ),
        ));
        line = line.push(fact(
            "Vocals",
            format!("{} ({:.2})", if c.vocal { "yes" } else { "no" }, c.voice),
        ));
    }
    let mut content = column![line].spacing(8);
    if let (Some(was), Some(now)) = (
        report.mix_out_from_structure,
        report.cues.iter().find(|cue| cue.name == "Mix out"),
    ) {
        content = content.push(
            text(format!(
                "Mix out at {}: where the low end comes back for the last time, at the end of the last drop-out, breakdown or build-up (the structure had it at {}){}",
                stamp(now.seconds),
                stamp(was),
                if dj_audio_analysis::events::leaves_bars(
                    now.seconds,
                    &report.beats,
                    dj_audio_analysis::events::MIN_MIX_OUT_BARS
                ) {
                    String::new()
                } else {
                    format!(
                        "; it leaves fewer than {} bars",
                        dj_audio_analysis::events::MIN_MIX_OUT_BARS
                    )
                }
            ))
            .size(11)
            .color(muted()),
        );
    }
    if let Some(c) = &report.character {
        content = content.push(
            text(format!(
                "score {:.3} · loudness {} · flux {:.3} · arousal {:.3} · aggressive {:.3} · engagement {:.3} · relaxed {:.3}",
                c.score,
                c.loudness.map_or("—".to_owned(), |l| format!("{l:.1} LUFS")),
                c.flux,
                c.arousal,
                c.aggressive,
                c.engagement,
                c.relaxed
            ))
            .size(11)
            .color(muted()),
        );
    }
    card(content)
}

fn timings(report: &Report) -> Element<'_, Message> {
    let mut list = column![text("How long each took").size(14)].spacing(3);
    for (stage, ms) in &report.timings {
        list = list.push(text(format!("{}: {:.1} s", stage.name(), *ms as f64 / 1000.0)).size(12));
    }
    let total: u64 = report.timings.iter().map(|(_, ms)| ms).sum();
    list = list.push(
        text(format!("All: {:.1} s", total as f64 / 1000.0))
            .size(12)
            .color(muted()),
    );
    card(list)
}

fn notes(report: &Report) -> Element<'_, Message> {
    let mut list = column![text("What failed").size(14)].spacing(3);
    if report.notes.is_empty() {
        list = list.push(text("Nothing.").size(12).color(muted()));
    }
    for note in &report.notes {
        list = list.push(text(note).size(12).color(danger()));
    }
    card(list)
}

/// The colors of the low, mid and high band (as Open DJ Lighting's).
const BANDS: [Color; 3] = [
    Color::from_rgb(0.95, 0.35, 0.25),
    Color::from_rgb(0.40, 0.85, 0.45),
    Color::from_rgb(0.35, 0.65, 1.00),
];

/// A part's color (as Open DJ Lighting's sections).
fn part_color(part: Part) -> Color {
    match part {
        Part::Intro | Part::Outro => Color::from_rgb(0.32, 0.34, 0.40),
        Part::Groove => Color::from_rgb(0.20, 0.45, 0.42),
        Part::BuildUp => Color::from_rgb(0.75, 0.55, 0.15),
        Part::Drop => Color::from_rgb(0.80, 0.22, 0.25),
        Part::Breakdown => Color::from_rgb(0.15, 0.40, 0.80),
    }
}

/// A moment's color: drop-outs white, ratchets orange.
fn moment_color(kind: &str) -> Color {
    if kind == "Ratchet" {
        Color::from_rgb(1.0, 0.62, 0.15)
    } else {
        Color::from_rgb(0.92, 0.92, 0.95)
    }
}

/// A cue's color, from the structure's pads.
fn cue_color(pad: u8) -> Color {
    let argb = dj_audio_analysis::structure::CUES
        .iter()
        .find(|cue| cue.0 == pad)
        .map_or(0xffff_ffff, |cue| cue.2);
    let channel = |shift: u32| ((argb >> shift) & 0xff) as f32 / 255.0;
    Color::from_rgb(channel(16), channel(8), channel(0))
}

fn legend<'a>() -> Element<'a, Message> {
    let swatch = |color: Color, name: &'static str| {
        row![
            container(text(""))
                .width(12)
                .height(12)
                .style(move |_: &Theme| container::Style {
                    background: Some(Background::Color(color)),
                    ..container::Style::default()
                }),
            text(name).size(11).color(muted()),
        ]
        .spacing(4)
        .align_y(iced::Center)
    };
    let mut line = row![].spacing(12).align_y(iced::Center);
    for (color, name) in BANDS.iter().zip(["Low", "Mid", "High"]) {
        line = line.push(swatch(*color, name));
    }
    for part in [
        Part::Intro,
        Part::Groove,
        Part::BuildUp,
        Part::Drop,
        Part::Breakdown,
    ] {
        line = line.push(swatch(part_color(part), part.name()));
    }
    line.into()
}

/// The song over its length: the waveform (each beat's low, mid and high level) with the cues
/// as lines, the bars, the parts, and the library's overview; the playhead. A click plays from
/// there.
struct Timeline<'a> {
    report: &'a Report,
    playhead: Option<f64>,
    /// The stretch of the song it shows, in seconds (the whole of it, or zoomed in).
    from: f64,
    to: f64,
    /// Zoomed in: every beat in the bars row, no overview. Else: the zoomed stretch marked.
    zoomed: bool,
    mark: Option<(f64, f64)>,
    /// The waveform per half beat (else per beat).
    half_beats: bool,
}

impl Timeline<'_> {
    const TITLES: f32 = 96.0;
    /// The cues' names, on two lines.
    const CUES: f32 = 28.0;
    const WAVEFORM: f32 = 120.0;
    const PARTS: f32 = 22.0;
    /// A row of moments of one kind (drop-outs, ratchets).
    const MOMENT_ROW: f32 = 14.0;
    const MOMENTS: f32 = 2.0 * Self::MOMENT_ROW + 2.0;
    const OVERVIEW: f32 = 40.0;
    const HEIGHT: f32 =
        Self::CUES + Self::WAVEFORM + Self::PARTS + Self::MOMENTS + Self::OVERVIEW + 14.0;
    /// Zoomed in, without the overview.
    const ZOOMED_HEIGHT: f32 = Self::HEIGHT - Self::OVERVIEW - 4.0;

    /// The whole song, marking the stretch `mark` (the zoomed one).
    fn whole(
        report: &Report,
        playhead: Option<f64>,
        mark: Option<(f64, f64)>,
        half_beats: bool,
    ) -> Timeline<'_> {
        Timeline {
            report,
            playhead,
            from: 0.0,
            to: report.duration.max(1e-3),
            zoomed: false,
            mark,
            half_beats,
        }
    }
}

impl canvas::Program<Message> for Timeline<'_> {
    type State = ();

    fn update(
        &self,
        _: &mut (),
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<Action<Message>> {
        if let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) = event {
            let point = cursor.position_in(bounds)?;
            if point.x < Self::TITLES {
                return None;
            }
            let share = (point.x - Self::TITLES) / (bounds.width - Self::TITLES).max(1.0);
            let seconds = self.from + f64::from(share) * (self.to - self.from);
            return Some(Action::publish(Message::Seek(seconds)).and_capture());
        }
        None
    }

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let report = self.report;
        let mut frame = Frame::new(renderer, bounds.size());
        frame.fill_rectangle(
            Point::ORIGIN,
            bounds.size(),
            Color::from_rgb(0.07, 0.07, 0.09),
        );
        let width = (bounds.width - Self::TITLES).max(1.0);
        let span = (self.to - self.from).max(1e-3);
        let x = |seconds: f64| Self::TITLES + ((seconds - self.from) / span) as f32 * width;
        // (The titles are drawn last, over a column of their own: zoomed in, what is before the
        // stretch would be under them.)
        let titles: std::cell::RefCell<Vec<(String, f32, f32)>> = Default::default();
        let title = |_: &mut Frame, content: &str, top: f32, height: f32| {
            titles.borrow_mut().push((content.to_owned(), top, height));
        };
        let draw_title = |frame: &mut Frame, content: &str, top: f32, height: f32| {
            frame.fill_text(Text {
                content: content.to_owned(),
                position: Point::new(6.0, top + (height - 11.0) / 2.0),
                color: Color::from_rgb(0.75, 0.77, 0.82),
                size: 11.0.into(),
                ..Text::default()
            });
        };

        // The cues' names, a line down where one would run into the one before.
        let mut ends = [f32::NEG_INFINITY; 2];
        for cue in &report.cues {
            let at = x(cue.seconds);
            let line = usize::from(at < ends[0] + 4.0);
            ends[line] = at + 3.0 + cue.name.chars().count() as f32 * 6.2;
            frame.fill_text(Text {
                content: cue.name.clone(),
                position: Point::new(at + 3.0, 1.0 + line as f32 * 13.0),
                color: cue_color(cue.pad),
                size: 11.0.into(),
                ..Text::default()
            });
            frame.fill_rectangle(
                Point::new(at, 0.0),
                Size::new(2.0, Self::CUES),
                cue_color(cue.pad),
            );
        }
        title(&mut frame, "Cues", 0.0, Self::CUES);

        // The waveform: three lanes, the low band at the bottom.
        let waveform = Self::CUES;
        let lane = Self::WAVEFORM / 3.0;
        // (Each half beat, if the report has them; else each beat.)
        let (starts, columns) = if !self.half_beats || report.half_levels.is_empty() {
            (report.beats.clone(), &report.levels)
        } else {
            (parts::halves(&report.beats), &report.half_levels)
        };
        for (beat, level) in columns.iter().enumerate() {
            let Some(&start) = starts.get(beat) else {
                break;
            };
            if start > self.to {
                break;
            }
            let end = starts.get(beat + 1).copied().unwrap_or(start + 0.25);
            if end < self.from {
                continue;
            }
            let (from, to) = (x(start), x(end).max(x(start) + 1.0));
            for (band, color) in BANDS.iter().enumerate() {
                let bottom = waveform + lane * (3 - band) as f32;
                let height = f32::from(level[band]) / 255.0 * (lane - 1.0);
                frame.fill_rectangle(
                    Point::new(from, bottom - height),
                    Size::new(to - from, height),
                    Color { a: 0.85, ..*color },
                );
            }
        }
        title(&mut frame, "Waveform", waveform, Self::WAVEFORM);
        // The cues, as lines through it.
        for cue in &report.cues {
            let at = x(cue.seconds);
            frame.stroke(
                &Path::line(
                    Point::new(at, waveform),
                    Point::new(at, waveform + Self::WAVEFORM),
                ),
                Stroke::default()
                    .with_width(2.0)
                    .with_color(cue_color(cue.pad)),
            );
        }

        // (The beats, bars and phrases are lines through the graph, drawn last.)
        let top = waveform + Self::WAVEFORM + 2.0;

        // The parts, named where they fit.
        for (start, end, part) in report.parts() {
            let (from, to) = (x(start), x(end));
            frame.fill_rectangle(
                Point::new(from, top),
                Size::new((to - from - 1.0).max(1.0), Self::PARTS),
                part_color(part),
            );
            if to - from > 56.0 {
                frame.fill_text(Text {
                    content: part.name().to_owned(),
                    position: Point::new(from + 4.0, top + 4.0),
                    color: Color::WHITE,
                    size: 12.0.into(),
                    ..Text::default()
                });
            }
        }
        title(&mut frame, "Parts", top, Self::PARTS);

        // The moments: a row for each kind, named on the left; marked on the waveform too.
        let top = top + Self::PARTS + 2.0;
        for (row, kind) in ["Drop-out", "Ratchet"].into_iter().enumerate() {
            let row_top = top + row as f32 * (Self::MOMENT_ROW + 2.0);
            let color = moment_color(kind);
            for moment in report.moments.iter().filter(|m| m.kind == kind) {
                let (from, to) = (x(moment.start), x(moment.end).max(x(moment.start) + 3.0));
                // (A partial drop-out paler: the more of the low end is left, the paler.)
                let strength = 1.0 - moment.depth.clamp(0.0, 0.8);
                frame.fill_rectangle(
                    Point::new(from, waveform),
                    Size::new(to - from, Self::WAVEFORM),
                    Color {
                        a: 0.3 * strength,
                        ..color
                    },
                );
                frame.fill_rectangle(
                    Point::new(from, row_top),
                    Size::new(to - from, Self::MOMENT_ROW),
                    Color {
                        a: strength,
                        ..color
                    },
                );
            }
            let name = if kind == "Ratchet" {
                "Ratchets"
            } else {
                "Drop-outs"
            };
            title(&mut frame, name, row_top, Self::MOMENT_ROW);
        }

        // The library's overview (`overview.rs`): its steps over the whole length.
        // The beats, bars and phrases (sixteen bars): lines through the graph above the
        // overview, each kind where its lines are far enough apart to be seen.
        let grid_bottom = top + Self::MOMENTS;
        let pixels_per_beat = width / (span as f32 / (60.0 / report.bpm.unwrap_or(128.0) as f32));
        for (index, &beat) in report.beats.iter().enumerate() {
            if beat < self.from || beat > self.to {
                continue;
            }
            let number = report.number(index);
            let (bar, phrase) = (number.rem_euclid(4) == 0, number.rem_euclid(64) == 0);
            // (Bars and phrases amber, beats white.)
            let color = if phrase && pixels_per_beat * 64.0 >= 6.0 {
                Color::from_rgba(1.0, 0.72, 0.2, 0.6)
            } else if bar && pixels_per_beat * 4.0 >= 6.0 {
                Color::from_rgba(1.0, 0.72, 0.2, 0.32)
            } else if pixels_per_beat >= 6.0 {
                Color::from_rgba(1.0, 1.0, 1.0, 0.09)
            } else {
                continue;
            };
            frame.fill_rectangle(Point::new(x(beat), 0.0), Size::new(1.0, grid_bottom), color);
        }

        let top = top + Self::MOMENTS + 4.0;
        let steps = if self.zoomed {
            0.0
        } else {
            report.overview.len().max(1) as f32
        };
        let step = width / steps;
        for (index, level) in report.overview.iter().enumerate().take(steps as usize) {
            let from = Self::TITLES + index as f32 * step;
            // (The bands on top of each other, from the middle.)
            let mut height = 0.0;
            for (band, color) in BANDS.iter().enumerate() {
                let part = f32::from(level[band]) / 255.0 * Self::OVERVIEW / 3.0;
                frame.fill_rectangle(
                    Point::new(from, top + Self::OVERVIEW - height - part),
                    Size::new(step.max(1.0), part),
                    Color { a: 0.8, ..*color },
                );
                height += part;
            }
        }
        if !self.zoomed {
            title(&mut frame, "Overview", top, Self::OVERVIEW);
        }

        // The zoomed stretch, framed.
        if let Some((from, to)) = self.mark {
            let (left, right) = (x(from), x(to));
            frame.stroke(
                &Path::rectangle(
                    Point::new(left, 1.0),
                    Size::new((right - left).max(2.0), bounds.height - 2.0),
                ),
                Stroke::default()
                    .with_width(1.5)
                    .with_color(Color::from_rgba(1.0, 1.0, 1.0, 0.6)),
            );
        }

        if let Some(seconds) = self.playhead {
            let at = x(seconds);
            frame.stroke(
                &Path::line(Point::new(at, 0.0), Point::new(at, bounds.height)),
                Stroke::default().with_width(2.0).with_color(Color::WHITE),
            );
        }
        // The titles' column over what may be under it.
        frame.fill_rectangle(
            Point::ORIGIN,
            Size::new(Self::TITLES - 1.0, bounds.height),
            Color::from_rgb(0.07, 0.07, 0.09),
        );
        for (content, top, height) in titles.take() {
            draw_title(&mut frame, &content, top, height);
        }
        frame.fill_rectangle(
            Point::new(Self::TITLES - 1.0, 0.0),
            Size::new(1.0, bounds.height),
            Color::from_rgb(0.2, 0.2, 0.25),
        );
        vec![frame.into_geometry()]
    }
}
