//! Plays the pages' video and sound with Aurea: its readers, its decoders and the GPU's.
//!
//! A page's thread fills the players; the UI thread draws them. A video only runs while it is
//! drawn, so one that is out of sight is drawn under the page, a pixel in size.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

use aurea::AureaResult;
use aurea::media::{MediaBuffer, MediaSource, Next, Track};
use aurea::render::{CanvasId, DrawingContext, Rect, request_canvas_redraw};
use aurea::sound::{Playback, Sound};
use aurea::ui::{Theme, UiState, Video, VideoState};
use celeris::media::{MediaBackend, MediaPlayer, MediaStatus};

/// The players of one window's pages.
#[derive(Default)]
pub struct Media {
    players: Mutex<HashMap<u64, Weak<Player>>>,
    /// The canvas to draw again when a picture comes.
    canvas: Mutex<Option<CanvasId>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How the UI thread draws the players.
#[derive(Default)]
pub struct Screen {
    ui: UiState<u64>,
    theme: Theme,
    /// The videos the page painting showed.
    drawn: Vec<u64>,
    next: Option<Instant>,
}

impl Screen {
    fn show(&mut self, ctx: &mut dyn DrawingContext, id: u64, video: &Video, rect: Rect) -> AureaResult<()> {
        let mut ui = self.ui.frame(ctx, &self.theme);
        video.show(&mut ui, id, rect)?;
        drop(ui);
        if let Some(at) = self.ui.next_frame_at() {
            self.next = Some(self.next.map_or(at, |next| next.min(at)));
        }
        Ok(())
    }

    /// Runs the videos the last painting did not show. What is painted next covers them.
    pub fn run_hidden(&mut self, ctx: &mut dyn DrawingContext, media: &Media, corner: (f32, f32)) -> AureaResult<()> {
        self.next = None;
        let drawn = std::mem::take(&mut self.drawn);
        for (id, video) in media.videos() {
            if !drawn.contains(&id) && (video.size().is_none() || !video.is_paused()) {
                self.show(ctx, id, &video, Rect::new(corner.0, corner.1, 1.0, 1.0))?;
                media.started(id);
            }
        }
        Ok(())
    }

    /// Draws the picture of player `id` into `rect`.
    pub fn paint(&mut self, ctx: &mut dyn DrawingContext, media: &Media, id: u64, rect: Rect) -> AureaResult<()> {
        let Some(video) = media.player(id).and_then(|player| player.video()) else { return Ok(()) };
        self.drawn.push(id);
        self.show(ctx, id, &video, rect)?;
        media.started(id);
        Ok(())
    }

    /// When a next picture is due.
    pub fn next_frame_at(&self) -> Option<Instant> {
        self.next
    }
}

impl Media {
    /// Draws canvas `id` again when a picture comes.
    pub fn attach(&self, id: CanvasId) {
        *lock(&self.canvas) = Some(id);
    }

    fn wake(&self) {
        if let Some(id) = *lock(&self.canvas) {
            request_canvas_redraw(id);
        }
    }

    fn player(&self, id: u64) -> Option<Arc<Player>> {
        lock(&self.players).get(&id)?.upgrade()
    }

    /// How each player is, for tests.
    #[cfg(test)]
    pub fn report(&self) -> Vec<(MediaStatus, Vec<(f64, f64)>)> {
        let players: Vec<Arc<Player>> = lock(&self.players).values().filter_map(Weak::upgrade).collect();
        players.iter().map(|player| (player.status(), player.buffered(None))).collect()
    }

    /// Its worker runs from now on, on the device of the UI thread's canvases.
    fn started(&self, id: u64) {
        if let Some(player) = self.player(id) {
            player.started.store(true, Ordering::Relaxed);
        }
    }

    fn videos(&self) -> Vec<(u64, Video)> {
        let players: Vec<Arc<Player>> = {
            let mut players = lock(&self.players);
            players.retain(|_, player| player.strong_count() > 0);
            players.values().filter_map(Weak::upgrade).collect()
        };
        players.iter().filter_map(|player| Some((player.id, player.video()?))).collect()
    }
}

/// [`Media`] as the pages have it.
pub struct Backend(pub Arc<Media>);

impl Backend {
    fn add(&self, source: Option<MediaSource>, output: Output) -> Arc<dyn MediaPlayer> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let player = Arc::new(Player {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            media: Arc::clone(&self.0),
            source,
            buffers: Mutex::default(),
            started: AtomicBool::new(false),
            state: Mutex::new(State { output, plays: false, volume: 1.0, start: Duration::ZERO, told_size: None }),
        });
        lock(&self.0.players).insert(player.id, Arc::downgrade(&player));
        player
    }

    fn paused(&self, video: Video) -> Video {
        video.pause();
        match *lock(&self.0.canvas) {
            Some(id) => video.redraw(aurea::task::wake_canvas(id)),
            None => video,
        }
    }
}

impl MediaBackend for Backend {
    fn supports(&self, mime: &str) -> bool {
        supports(mime)
    }

    fn stream(&self) -> Arc<dyn MediaPlayer> {
        self.add(Some(MediaSource::new()), Output::None)
    }

    fn file(&self, bytes: Vec<u8>, video: bool) -> Arc<dyn MediaPlayer> {
        let output = if video {
            Output::Video(self.paused(Video::from_bytes(bytes)))
        } else {
            Sound::from_bytes(bytes).map_or(Output::Broken, |sound| Output::Sound(sound.prepare()))
        };
        let player = self.add(None, output);
        self.0.wake();
        player
    }
}

enum Output {
    /// A stream that has no buffer yet.
    None,
    Broken,
    Video(Video),
    Sound(Playback),
}

struct State {
    output: Output,
    plays: bool,
    volume: f32,
    /// Where to start, when it was moved before there was something to play.
    start: Duration,
    /// The picture's size by the head of the stream.
    told_size: Option<(u32, u32)>,
}

struct Player {
    id: u64,
    media: Arc<Media>,
    /// What the page's buffers fill, for a stream.
    source: Option<MediaSource>,
    buffers: Mutex<Vec<MediaBuffer>>,
    /// Whether the UI thread has drawn it. Asking a video before that how it is would start it here.
    started: AtomicBool,
    state: Mutex<State>,
}

impl Player {
    fn video(&self) -> Option<Video> {
        match &lock(&self.state).output {
            Output::Video(video) => Some(video.clone()),
            _ => None,
        }
    }

    /// Has a stream play as `output`, as far as it was told what to do before.
    fn start(&self, state: &mut State, output: Output) {
        match &output {
            Output::Video(video) => {
                video.set_volume(state.volume);
                if !state.start.is_zero() {
                    video.seek(state.start);
                }
                if state.plays {
                    video.play();
                }
            }
            Output::Sound(sound) => {
                sound.set_volume(state.volume);
                if !state.start.is_zero() {
                    sound.seek(state.start);
                }
                if state.plays {
                    sound.play();
                }
            }
            Output::None | Output::Broken => {}
        }
        state.output = output;
    }

    /// The size of a stream's picture before one is decoded: a live stream has none at the start,
    /// and the page only goes to where it has some once it knows the size. None until each buffer
    /// has something.
    fn told_size(&self) -> Option<(u32, u32)> {
        let source = self.source.as_ref()?;
        let buffers = lock(&self.buffers);
        if buffers.iter().any(|buffer| [Track::Video, Track::Sound].iter().all(|track| buffer.buffered(*track).is_empty())) {
            return None;
        }
        let first = buffers.iter().find_map(|buffer| Some(buffer.buffered(Track::Video).first()?.start))?;
        drop(buffers);
        let mut reader = source.reader(Track::Video);
        reader.seek(first);
        let Next::Packet(packet) = reader.poll(std::task::Waker::noop()) else { return None };
        let (width, height) = packet.format.size;
        let size = if packet.format.quarter_turns.is_multiple_of(2) { (width, height) } else { (height, width) };
        (size.0 > 0 && size.1 > 0).then_some(size)
    }

    fn buffer(&self, index: usize) -> Option<MediaBuffer> {
        lock(&self.buffers).get(index).cloned()
    }
}

fn time(seconds: f64) -> Duration {
    Duration::try_from_secs_f64(seconds.max(0.0)).unwrap_or(Duration::MAX)
}

impl MediaPlayer for Player {
    fn id(&self) -> u64 {
        self.id
    }

    fn status(&self) -> MediaStatus {
        let mut state = lock(&self.state);
        // A stream of sound only starts once there is some, so its buffers are all known.
        if matches!(state.output, Output::None)
            && let Some(source) = self.source.as_ref().filter(|source| source.has(Track::Sound))
        {
            let sound = Output::Sound(Sound::from_media(source).prepare());
            self.start(&mut state, sound);
        }
        let has_sound = |playing: bool| self.source.as_ref().map_or(playing, |source| source.has(Track::Sound));
        let known = self.source.as_ref().and_then(MediaSource::duration);
        let seconds = |duration: Option<Duration>| known.or(duration).map(|d| d.as_secs_f64());
        if state.told_size.is_none() && matches!(&state.output, Output::Video(video) if video.size().is_none()) {
            state.told_size = self.told_size();
        }
        match &state.output {
            Output::None => MediaStatus { position: state.start.as_secs_f64(), duration: seconds(None), ..MediaStatus::default() },
            Output::Broken => MediaStatus { failed: true, ..MediaStatus::default() },
            Output::Video(video) => {
                let size = video.size().map(|size| (size.width, size.height)).or(state.told_size);
                let failed = self.started.load(Ordering::Relaxed) && matches!(video.state(), VideoState::Failed(_));
                MediaStatus {
                    position: video.position().as_secs_f64(),
                    duration: seconds(video.duration()),
                    size,
                    // Told together with the size: the page learns of both at once.
                    has_sound: size.is_some() && has_sound(true),
                    ended: video.is_ended(),
                    failed,
                }
            }
            Output::Sound(sound) => MediaStatus {
                position: sound.position().as_secs_f64(),
                duration: seconds(sound.duration()),
                size: None,
                has_sound: has_sound(true),
                ended: sound.is_ended(),
                failed: sound.error().is_some(),
            },
        }
    }

    fn play(&self) {
        let mut state = lock(&self.state);
        state.plays = true;
        match &state.output {
            Output::Video(video) => video.play(),
            Output::Sound(sound) => sound.play(),
            Output::None | Output::Broken => {}
        }
        drop(state);
        self.media.wake();
    }

    fn pause(&self) {
        let mut state = lock(&self.state);
        state.plays = false;
        match &state.output {
            Output::Video(video) => video.pause(),
            Output::Sound(sound) => sound.pause(),
            Output::None | Output::Broken => {}
        }
    }

    fn seek(&self, seconds: f64) {
        let mut state = lock(&self.state);
        match &state.output {
            Output::Video(video) => video.seek(time(seconds)),
            Output::Sound(sound) => sound.seek(time(seconds)),
            Output::None | Output::Broken => state.start = time(seconds),
        }
        drop(state);
        self.media.wake();
    }

    fn set_volume(&self, volume: f32) {
        let mut state = lock(&self.state);
        state.volume = volume;
        match &state.output {
            Output::Video(video) => video.set_volume(volume),
            Output::Sound(sound) => sound.set_volume(volume),
            Output::None | Output::Broken => {}
        }
    }

    fn add_buffer(&self, video: bool) -> usize {
        let Some(source) = &self.source else { return 0 };
        let mut buffers = lock(&self.buffers);
        buffers.push(source.add_buffer());
        let index = buffers.len() - 1;
        drop(buffers);
        let mut state = lock(&self.state);
        if video && matches!(state.output, Output::None) {
            let picture = Backend(Arc::clone(&self.media)).paused(Video::from_media(source));
            self.start(&mut state, Output::Video(picture));
            drop(state);
            self.media.wake();
        }
        index
    }

    fn append(&self, buffer: usize, bytes: &[u8]) -> Result<(), String> {
        let buffer = self.buffer(buffer).ok_or("no such buffer")?;
        buffer.append(bytes).map_err(|error| error.to_string())?;
        self.media.wake();
        Ok(())
    }

    fn abort(&self, buffer: usize) {
        if let Some(buffer) = self.buffer(buffer) {
            buffer.abort();
        }
    }

    fn set_offset(&self, buffer: usize, seconds: f64) {
        if let Some(buffer) = self.buffer(buffer) {
            buffer.set_offset((seconds * 1e9) as i64);
        }
    }

    fn remove(&self, buffer: usize, from: f64, to: f64) {
        if let Some(buffer) = self.buffer(buffer) {
            buffer.remove(time(from)..time(to));
        }
    }

    fn buffer_size(&self, buffer: usize) -> usize {
        self.buffer(buffer).map_or(0, |buffer| buffer.len())
    }

    fn buffered(&self, buffer: Option<usize>) -> Vec<(f64, f64)> {
        let ranges = match buffer {
            Some(index) => self.buffer(index).map_or_else(Vec::new, |buffer| {
                let sound = buffer.buffered(Track::Sound);
                let video = buffer.buffered(Track::Video);
                if video.is_empty() { sound } else { video }
            }),
            None => self.source.as_ref().map_or_else(Vec::new, MediaSource::buffered),
        };
        ranges.iter().map(|range| (range.start.as_secs_f64(), range.end.as_secs_f64())).collect()
    }

    fn finish(&self) {
        if let Some(source) = &self.source {
            source.finish();
        }
    }

    fn set_duration(&self, seconds: Option<f64>) {
        if let Some(source) = &self.source {
            source.set_duration(seconds.map(time));
        }
    }
}

/// Whether Aurea plays `mime`: its container, its codecs, and the numbers YouTube asks about.
fn supports(mime: &str) -> bool {
    let mut parts = mime.split(';').map(str::trim);
    let kind = parts.next().unwrap_or_default().to_ascii_lowercase();
    let Some((track, container)) = kind.split_once('/') else { return false };
    let video = track == "video";
    if !video && track != "audio" {
        return false;
    }
    let webm = match container {
        "webm" => true,
        "mp4" | "x-m4v" | "x-m4a" | "m4a" => false,
        // Whole files of sound; these have no codecs to tell.
        "mpeg" | "mp3" | "wav" | "wave" | "x-wav" | "flac" | "x-flac" | "ogg" | "opus" | "oga" | "aac" => return !video,
        _ => return false,
    };
    // The codecs of the type, split at commas inside the quotes.
    for part in parts {
        let (name, value) = part.split_once('=').unwrap_or((part, ""));
        let value = value.trim().trim_matches(['"', '\'']);
        let most = |limit: f64| value.parse::<f64>().is_ok_and(|n| n > 0.0 && n <= limit);
        let fits = match name.trim().to_ascii_lowercase().as_str() {
            "codecs" => value.split(',').all(|codec| codec_plays(codec.trim(), webm, video)),
            "width" => most(7680.0),
            "height" => most(4320.0),
            "framerate" => most(240.0),
            "bitrate" => most(300_000_000.0),
            "channels" => most(8.0),
            "eotf" => value == "bt709",
            "cryptoblockformat" | "decode-to-texture" => value == "false",
            _ => true,
        };
        if !fits {
            return false;
        }
    }
    true
}

fn codec_plays(codec: &str, webm: bool, video: bool) -> bool {
    let lower = codec.to_ascii_lowercase();
    let mut fields = lower.split('.');
    let name = fields.next().unwrap_or_default();
    let fields: Vec<&str> = fields.collect();
    match name {
        // 8-bit, 4:2:0: Baseline, Main and High.
        "avc1" | "avc3" => !webm && video && fields.first().is_none_or(|p| ["42", "4d", "64"].iter().any(|known| p.starts_with(known))),
        "vp8" | "vp08" => webm && video,
        "vp9" => webm && video,
        "vp09" => video && fields.first().is_none_or(|profile| *profile == "00") && fields.get(2).is_none_or(|bits| *bits == "08"),
        "av01" => video && fields.first().is_none_or(|profile| *profile == "0") && fields.get(2).is_none_or(|bits| *bits == "08"),
        // AAC-LC and what builds on it.
        "mp4a" => !webm && matches!(fields.as_slice(), [] | ["40"] | ["40", "2" | "02" | "5" | "05" | "29"]),
        "opus" => true,
        "vorbis" => webm,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_live_stream_tells_its_size_far_from_the_start() {
        let player = Backend(Arc::default()).stream();
        let (picture, more) = (player.add_buffer(true), player.add_buffer(true));
        player.set_offset(picture, 46_790.0);
        player.append(picture, include_bytes!("testdata/picture.webm")).unwrap();
        assert!(player.buffered(None)[0].0 >= 46_790.0);
        assert_eq!(player.status().size, None, "the other buffer has nothing yet");
        player.append(more, include_bytes!("testdata/picture.webm")).unwrap();
        let (width, height) = player.status().size.unwrap();
        assert!(width > 0 && height > 0);
        assert_eq!(player.status().position, 0.0);
    }

    #[test]
    fn types_that_play_and_ones_that_do_not() {
        for mime in [
            "video/mp4",
            "video/mp4; codecs=\"avc1.64001f, mp4a.40.2\"",
            "video/webm; codecs=\"vp9\"",
            "video/mp4; codecs=\"av01.0.05M.08\"; width=1920; height=1080; framerate=60",
            "video/webm; codecs=vp09.00.51.08.01.01.01.01.00",
            "audio/webm; codecs=\"opus\"; channels=2",
            "audio/mpeg",
        ] {
            assert!(supports(mime), "{mime}");
        }
        for mime in [
            "",
            "video/x-foo",
            "video/mp4; codecs=\"hev1.1.6.L93.B0\"",
            "video/webm; codecs=\"vp09.02.51.10.01.09.16.09.00\"",
            "video/mp4; codecs=\"av01.0.05M.10\"",
            "video/webm; codecs=\"vp9\"; width=99999",
            "video/webm; codecs=\"vp9\"; framerate=9999",
            "video/webm; codecs=\"vp9\"; eotf=catavision",
            "video/webm; codecs=\"vp9\"; cryptoblockformat=subsample",
            "audio/webm; codecs=\"opus\"; channels=99",
            "audio/mp4; codecs=\"ec-3\"",
        ] {
            assert!(!supports(mime), "{mime}");
        }
    }
}
