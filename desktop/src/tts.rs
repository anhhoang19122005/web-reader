//! Reads library chapters aloud. One thread owns the playback, so listening continues into the
//! next chapter while the window is minimized.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io::Cursor,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
};

use eframe::egui::Context;
use rodio::{
    buffer::SamplesBuffer, ChannelCount, Decoder, DeviceSinkBuilder, MixerDeviceSink, Player,
    SampleRate, Source,
};

use crate::{
    remote::{Client, RemoteError, SpeechChunk, SpeechRequest, Voice},
    text::Mark,
};

/// Passages prepared after the current one.
const AHEAD: usize = 2;
const SAVE_EVERY: Duration = Duration::from_secs(5);

/// Everything that changes the audio itself; a change needs a new [`Listening`].
#[derive(Clone)]
pub struct Plan {
    pub chapters: Vec<String>,
    pub voice: Voice,
    pub male: Option<Voice>,
    pub female: Option<Voice>,
    pub rate: f64,
    pub pitch: f64,
    pub dialogue: bool,
    /// Chosen roles by lowercase speaker name.
    pub cast: BTreeMap<String, String>,
}

pub fn has_fixed_pitch(voice: &Voice) -> bool {
    matches!(voice.provider.as_str(), "saydi" | "local" | "vieneu")
}

impl Plan {
    fn request<'a>(&'a self, chapter: &'a str, chunk: &SpeechChunk) -> SpeechRequest<'a> {
        let role = self
            .cast
            .get(&chunk.speaker.to_lowercase())
            .filter(|_| !chunk.speaker.is_empty())
            .unwrap_or(&chunk.role);
        let voice = match role.as_str() {
            "male" => self.male.as_ref(),
            "female" => self.female.as_ref(),
            _ => None,
        }
        .unwrap_or(&self.voice);
        SpeechRequest {
            chapter,
            chunk: chunk.index,
            voice: &voice.id,
            rate: if voice.provider == "vieneu" {
                1.0
            } else {
                self.rate
            },
            pitch: if has_fixed_pitch(voice) {
                0.0
            } else {
                self.pitch
            },
            dialogue: self.dialogue,
        }
    }
}

/// Chapter index and UTF-16 offset to remember as reading progress.
type Report = Box<dyn Fn(usize, usize) + Send + Sync>;

struct Passage {
    /// Interleaved samples.
    samples: Vec<f32>,
    channels: ChannelCount,
    rate: SampleRate,
    marks: Vec<Mark>,
}

impl Passage {
    fn seconds(&self) -> f64 {
        self.samples.len() as f64 / f64::from(self.channels.get()) / f64::from(self.rate.get())
    }

    /// The rest of the passage from `from` seconds, at `speed` without changing the pitch.
    fn source(&self, from: f64, speed: f64) -> SamplesBuffer {
        let channels = usize::from(self.channels.get());
        let frame = (from * f64::from(self.rate.get())) as usize;
        let rest = &self.samples[(frame * channels).min(self.samples.len())..];
        let samples = if speed == 1.0 {
            rest.to_vec()
        } else {
            stretch(rest, channels, self.rate.get(), speed)
        };
        SamplesBuffer::new(self.channels, self.rate, samples)
    }
}

/// The passage in the loudspeaker.
struct Playing {
    player: Player,
    passage: Arc<Passage>,
    /// Second of the passage at which `player` started.
    base: f64,
    speed: f64,
}

impl Playing {
    fn time(&self) -> f64 {
        (self.base + self.player.get_pos().as_secs_f64() * self.speed).min(self.passage.seconds())
    }
}

type Key = (usize, usize);

struct State {
    stopped: bool,
    paused: bool,
    volume: f32,
    speed: f64,
    chapter: usize,
    index: usize,
    /// Share of the passage to skip when it is loaded.
    seek: f64,
    /// Offset to start from, until the chapter's passages are known.
    from: Option<usize>,
    playing: Option<Playing>,
    chunks: HashMap<usize, Arc<Vec<SpeechChunk>>>,
    ready: HashMap<Key, Arc<Passage>>,
    /// `None` stands for the chapter's list of passages.
    pending: HashSet<(usize, Option<usize>)>,
    /// Prepared in advance without success; tried again once they are needed.
    skipped: HashSet<(usize, Option<usize>)>,
    finished: Option<Result<(), String>>,
}

impl State {
    fn chunk(&self) -> Option<&SpeechChunk> {
        self.chunks.get(&self.chapter)?.get(self.index)
    }

    /// Even pace, as in the web reader: exact enough for progress.
    fn position(&self) -> Option<(usize, usize)> {
        let chunk = self.chunk()?;
        let share = self.playing.as_ref().map_or(self.seek, |playing| {
            playing.time() / playing.passage.seconds().max(0.001)
        });
        let length = chunk.end.saturating_sub(chunk.start) as f64;
        Some((self.chapter, chunk.start + (length * share) as usize))
    }

    fn move_to(&mut self, chapter: usize, index: usize, seek: f64) {
        (self.chapter, self.index, self.seek) = (chapter, index, seek);
        self.playing = None;
    }
}

struct Engine {
    ctx: Context,
    client: Client,
    plan: Plan,
    report: Report,
    state: Mutex<State>,
    wake: Condvar,
}

/// What the interface shows about the passage being read.
pub struct Status {
    pub chapter: usize,
    /// Passage index and count; the count is zero until the chapter's passages are known.
    pub index: usize,
    pub count: usize,
    /// UTF-16 range of the passage.
    pub range: (usize, usize),
    pub time: f64,
    pub duration: f64,
    pub marks: Vec<Mark>,
    pub paused: bool,
    /// The audio is still being made.
    pub loading: bool,
}

/// Dropping this stops the sound and reports the position.
pub struct Listening {
    engine: Arc<Engine>,
    _device: MixerDeviceSink,
}

impl Listening {
    /// Starts at the UTF-16 offset `from` of `plan.chapters[chapter]`.
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        ctx: &Context,
        client: Client,
        plan: Plan,
        chapter: usize,
        from: usize,
        (volume, speed): (f32, f64),
        paused: bool,
        report: Report,
    ) -> Result<Self, String> {
        let mut device = DeviceSinkBuilder::open_default_sink()
            .map_err(|_| "Không mở được loa. Hãy kiểm tra thiết bị âm thanh của Windows.")?;
        device.log_on_drop(false);
        let mixer = device.mixer().clone();
        let engine = Engine::new(ctx.clone(), client, plan, (chapter, from), report);
        {
            let mut state = engine.state();
            (state.volume, state.speed, state.paused) = (volume, speed, paused);
        }
        let worker = engine.clone();
        thread::spawn(move || worker.run(|| Player::connect_new(&mixer)));
        Ok(Self {
            engine,
            _device: device,
        })
    }

    pub fn status(&self) -> Status {
        let state = self.engine.state();
        let playing = state.playing.as_ref();
        Status {
            chapter: state.chapter,
            index: state.index,
            count: state
                .chunks
                .get(&state.chapter)
                .map_or(0, |chunks| chunks.len()),
            range: state
                .chunk()
                .map_or((0, 0), |chunk| (chunk.start, chunk.end)),
            time: playing.map_or(0.0, Playing::time),
            duration: playing.map_or(0.0, |playing| playing.passage.seconds()),
            marks: playing.map_or(Vec::new(), |playing| playing.passage.marks.clone()),
            paused: state.paused,
            loading: playing.is_none(),
        }
    }

    /// Chapter and UTF-16 offset being spoken.
    pub fn position(&self) -> Option<(usize, usize)> {
        self.engine.state().position()
    }

    /// Characters who speak in the current chapter, in dialogue mode.
    pub fn speakers(&self) -> Vec<String> {
        let state = self.engine.state();
        let mut names: Vec<String> = Vec::new();
        for chunk in state
            .chunks
            .get(&state.chapter)
            .into_iter()
            .flat_map(|c| c.iter())
        {
            if !chunk.speaker.is_empty() && !names.contains(&chunk.speaker) {
                names.push(chunk.speaker.clone());
            }
        }
        names
    }

    /// Set once nothing is left to play, with the reason when it failed.
    pub fn finished(&self) -> Option<Result<(), String>> {
        self.engine.state().finished.clone()
    }

    fn change(&self, change: impl FnOnce(&mut State)) {
        change(&mut self.engine.state());
        self.engine.wake.notify_all();
    }

    pub fn toggle(&self) {
        self.change(|state| {
            state.paused = !state.paused;
            if let Some(playing) = &state.playing {
                if state.paused {
                    playing.player.pause();
                } else {
                    playing.player.play();
                }
            }
        });
        self.report();
    }

    pub fn set_volume(&self, volume: f32) {
        self.change(|state| {
            state.volume = volume;
            if let Some(playing) = &state.playing {
                playing.player.set_volume(volume);
            }
        });
    }

    pub fn set_speed(&self, speed: f64) {
        self.change(|state| {
            state.speed = speed;
            if let Some(playing) = &state.playing {
                let seek = playing.time() / playing.passage.seconds().max(0.001);
                state.move_to(state.chapter, state.index, seek);
            }
        });
    }

    /// Moves within the current passage; `share` is 0..1.
    pub fn seek(&self, share: f64) {
        self.change(|state| state.move_to(state.chapter, state.index, share));
        self.report();
    }

    /// Moves to another passage of the current chapter.
    pub fn go(&self, index: usize) {
        self.change(|state| {
            state.paused = false;
            state.move_to(state.chapter, index, 0.0);
        });
    }

    fn report(&self) {
        if let Some((chapter, at)) = self.position() {
            (self.engine.report)(chapter, at);
        }
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        self.report();
        self.change(|state| {
            state.stopped = true;
            state.playing = None;
        });
    }
}

impl Engine {
    fn new(
        ctx: Context,
        client: Client,
        plan: Plan,
        (chapter, from): (usize, usize),
        report: Report,
    ) -> Arc<Self> {
        Arc::new(Self {
            ctx,
            client,
            plan,
            report,
            state: Mutex::new(State {
                stopped: false,
                paused: false,
                volume: 1.0,
                speed: 1.0,
                chapter,
                index: 0,
                seek: 0.0,
                from: Some(from),
                playing: None,
                chunks: HashMap::new(),
                ready: HashMap::new(),
                pending: HashSet::new(),
                skipped: HashSet::new(),
                finished: None,
            }),
            wake: Condvar::new(),
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn run(self: Arc<Self>, connect: impl Fn() -> Player) {
        let mut saved = Instant::now();
        loop {
            let mut state = self.state();
            if state.stopped || state.finished.is_some() {
                break;
            }
            let shown = (state.chapter, state.index, state.playing.is_some());
            self.advance(&mut state, &connect);
            let started = shown != (state.chapter, state.index, state.playing.is_some());
            let reading = state.playing.is_some() && !state.paused;
            let due = reading && (started || saved.elapsed() >= SAVE_EVERY);
            let position = state.position().filter(|_| due);
            if started || state.finished.is_some() {
                self.ctx.request_repaint();
            }
            if let Some((chapter, at)) = position {
                drop(state);
                (self.report)(chapter, at);
                saved = Instant::now();
                state = self.state();
            }
            let _ = self.wake.wait_timeout(state, Duration::from_millis(40));
        }
        self.ctx.request_repaint();
    }

    /// One step: follow the player, load what is due and prepare what comes next.
    fn advance(self: &Arc<Self>, state: &mut State, connect: &impl Fn() -> Player) {
        if let Some(playing) = &state.playing {
            if !playing.player.empty() {
                self.prepare(state);
                return;
            }
            state.move_to(state.chapter, state.index + 1, 0.0);
        }
        let Some(chunks) = state.chunks.get(&state.chapter).cloned() else {
            if state.chapter < self.plan.chapters.len() {
                self.fetch(state, (state.chapter, None), true);
            } else {
                state.finished = Some(Ok(()));
            }
            return;
        };
        if let Some(from) = state.from.take() {
            // A position past the last passage still reads that passage.
            let index = chunks
                .iter()
                .position(|chunk| from < chunk.end)
                .unwrap_or(chunks.len().saturating_sub(1));
            state.index = index;
            state.seek = chunks.get(index).map_or(0.0, |chunk| {
                let length = chunk.end.saturating_sub(chunk.start).max(1) as f64;
                (from.saturating_sub(chunk.start) as f64 / length).min(1.0)
            });
        }
        if state.index >= chunks.len() {
            state.move_to(state.chapter + 1, 0, 0.0);
            return self.advance(state, connect);
        }
        let key = (state.chapter, state.index);
        let Some(passage) = state.ready.get(&key).cloned() else {
            self.fetch(state, (key.0, Some(key.1)), true);
            return;
        };
        let base = passage.seconds() * state.seek;
        let player = connect();
        player.set_volume(state.volume);
        if state.paused {
            player.pause();
        }
        player.append(passage.source(base, state.speed));
        state.playing = Some(Playing {
            player,
            passage,
            base,
            speed: state.speed,
        });
        state.ready.retain(|&(chapter, index), _| {
            chapter == key.0 && index.abs_diff(key.1) <= AHEAD || chapter == key.0 + 1
        });
        self.prepare(state);
    }

    /// Makes the next passages, one request at a time so the current one is never delayed.
    fn prepare(self: &Arc<Self>, state: &mut State) {
        if !state.pending.is_empty() {
            return;
        }
        let count = state.chunks[&state.chapter].len();
        let mut wanted: Vec<_> = (state.index + 1..count)
            .take(AHEAD)
            .map(|index| (state.chapter, Some(index)))
            .collect();
        let next = state.chapter + 1;
        if wanted.is_empty() && next < self.plan.chapters.len() {
            match state.chunks.get(&next).map(|chunks| chunks.is_empty()) {
                None => wanted.push((next, None)),
                Some(false) => wanted.push((next, Some(0))),
                Some(true) => {}
            }
        }
        let missing = wanted.into_iter().find(|&(chapter, index)| {
            !state.skipped.contains(&(chapter, index))
                && index.is_none_or(|index| !state.ready.contains_key(&(chapter, index)))
        });
        if let Some(item) = missing {
            self.fetch(state, item, false);
        }
    }

    fn fetch(self: &Arc<Self>, state: &mut State, item: (usize, Option<usize>), needed: bool) {
        if needed {
            state.skipped.remove(&item);
        }
        if !state.pending.insert(item) {
            return;
        }
        let engine = self.clone();
        let chunks = state.chunks.get(&item.0).cloned();
        thread::spawn(move || {
            let id = &engine.plan.chapters[item.0];
            // `Ok(None)` is a finished list, `Ok(Some(_))` a finished passage.
            let result = match (item.1, chunks) {
                (Some(index), Some(chunks)) => engine
                    .passage(id, &chunks[index])
                    .map(|passage| Some(Arc::new(passage))),
                _ => engine
                    .client
                    .speech_chunks(id, engine.plan.dialogue)
                    .map(|chunks| {
                        engine.state().chunks.insert(item.0, Arc::new(chunks));
                        None
                    }),
            };
            let mut state = engine.state();
            state.pending.remove(&item);
            match (result, item.1) {
                (Ok(Some(passage)), Some(index)) => {
                    state.ready.insert((item.0, index), passage);
                }
                (Ok(_), _) => {}
                (Err(error), index) => {
                    let current = state.playing.is_none()
                        && state.chapter == item.0
                        && index.is_none_or(|index| index == state.index);
                    if current {
                        state.finished = Some(Err(error.message));
                    } else {
                        state.skipped.insert(item);
                    }
                }
            }
            drop(state);
            engine.wake.notify_all();
        });
    }

    fn passage(&self, chapter: &str, chunk: &SpeechChunk) -> Result<Passage, RemoteError> {
        let request = self.plan.request(chapter, chunk);
        // A signed audio link can expire or point to a purged file, so ask once more.
        let (audio, marks) = self
            .client
            .speech(&request)
            .or_else(|_| self.client.speech(&request))?;
        let source = Decoder::try_from(Cursor::new(audio))
            .map_err(|_| "Không phát được định dạng âm thanh của giọng này.")?;
        let (channels, rate) = (source.channels(), source.sample_rate());
        Ok(Passage {
            samples: source.collect(),
            channels,
            rate,
            marks,
        })
    }
}

/// Changes the tempo but not the pitch (WSOLA): overlaps short windows of the input, each one
/// shifted a little so that it continues the previous window smoothly.
fn stretch(input: &[f32], channels: usize, rate: u32, speed: f64) -> Vec<f32> {
    let hop = rate as usize / 66;
    let search = rate as usize / 100;
    let frames = input.len() / channels;
    if frames < 4 * hop {
        return input.to_vec();
    }
    let sample = |frame: usize| input.get(frame * channels).copied().unwrap_or(0.0);
    let count = (frames as f64 / speed / hop as f64) as usize;
    let mut output = vec![0.0; (count + 1) * hop * channels];
    let mut previous = 0;
    for step in 0..count {
        let ideal = (step as f64 * hop as f64 * speed) as usize;
        let mut at = ideal;
        if step > 0 {
            let natural = previous + hop;
            let mut best = f32::MIN;
            for candidate in (ideal.saturating_sub(search)..=ideal + search).step_by(4) {
                let score = (0..hop)
                    .step_by(4)
                    .map(|i| sample(natural + i) * sample(candidate + i))
                    .sum();
                if score > best {
                    (best, at) = (score, candidate);
                }
            }
        }
        previous = at;
        for i in 0..2 * hop {
            let fade = if i < hop {
                if step == 0 {
                    1.0
                } else {
                    i as f32 / hop as f32
                }
            } else {
                2.0 - i as f32 / hop as f32
            };
            for channel in 0..channels {
                let value = input.get((at + i) * channels + channel).unwrap_or(&0.0);
                output[(step * hop + i) * channels + channel] += value * fade;
            }
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::tests::{client, launch, reply, serve};

    fn voice(id: &str, provider: &str) -> Voice {
        Voice {
            id: id.into(),
            name: id.into(),
            provider: provider.into(),
        }
    }

    fn plan() -> Plan {
        Plan {
            chapters: vec!["c1".into(), "c2".into()],
            voice: voice("v1", "edge"),
            male: Some(voice("m1", "vieneu")),
            female: None,
            rate: 1.2,
            pitch: 5.0,
            dialogue: true,
            cast: [("lan".to_owned(), "male".to_owned())].into(),
        }
    }

    #[test]
    fn roles_choose_the_voice_and_its_limits() {
        let plan = plan();
        let chunk = |role: &str, speaker: &str| SpeechChunk {
            index: 0,
            start: 0,
            end: 1,
            role: role.into(),
            speaker: speaker.into(),
        };
        let chosen = |role, speaker| {
            let request = plan.request("c1", &chunk(role, speaker));
            (request.voice.to_owned(), request.rate, request.pitch)
        };
        assert_eq!(chosen("", ""), ("v1".into(), 1.2, 5.0));
        assert_eq!(chosen("male", ""), ("m1".into(), 1.0, 0.0));
        assert_eq!(chosen("female", ""), ("v1".into(), 1.2, 5.0));
        assert_eq!(chosen("female", "Lan"), ("m1".into(), 1.0, 0.0));
    }

    #[test]
    fn plays_from_the_position_into_the_next_chapter() {
        // 8-bit mono PCM at 8 kHz; ASCII bytes keep the canned reply a string.
        let wav = "RIFF\u{2c}\0\0\0WAVEfmt \u{10}\0\0\0\u{1}\0\u{1}\0\u{40}\u{1f}\0\0\u{40}\u{1f}\0\0\u{1}\0\u{8}\0data\u{8}\0\0\0@@@@@@@@";
        let audio =
            r#"{"audioUrl":"/tts/audio/a1?expires=1&sig=x","marks":[{"ms":0,"nonSpace":0}]}"#;
        let ok = |body: &str| reply("200 OK", "", body);
        let (endpoint, server) = serve(vec![
            ok(
                r#"[{"chunkIndex":0,"startCharacter":0,"endCharacter":5},{"chunkIndex":1,"startCharacter":5,"endCharacter":9}]"#,
            ),
            ok(audio),
            ok(wav),
            ok(r#"[{"chunkIndex":0,"startCharacter":0,"endCharacter":4}]"#),
            ok(audio),
            ok(wav),
        ]);
        let reports = Arc::new(Mutex::new(Vec::new()));
        let log = reports.clone();
        let engine = Engine::new(
            Context::default(),
            client(&endpoint, &launch(&endpoint)),
            plan(),
            (0, 7),
            Box::new(move |chapter, at| log.lock().unwrap().push((chapter, at))),
        );
        // Each player is drained at once, as if its passage had been heard.
        engine.clone().run(|| {
            let (player, output) = Player::new();
            thread::spawn(move || {
                for (count, _) in output.enumerate() {
                    if count % 4096 == 0 {
                        thread::sleep(Duration::from_millis(5));
                    }
                }
            });
            player
        });
        assert_eq!(engine.state().finished, Some(Ok(())));
        assert_eq!(*reports.lock().unwrap(), [(0, 7), (1, 0)]);
        let requests = server.join().unwrap();
        assert!(requests[0].starts_with("get /api/tts/chunks/c1?mode=dialogue-v1 "));
        assert!(requests[1].contains("\"chunkIndex\":1"));
        assert!(requests[2].starts_with("get /api/tts/audio/a1?expires=1&sig=x "));
        assert!(requests[3].starts_with("get /api/tts/chunks/c2?mode=dialogue-v1 "));
    }

    #[test]
    fn failures_stop_with_the_reason() {
        let (endpoint, server) = serve(vec![reply(
            "404 Not Found",
            "",
            r#"{"message":"Không tìm thấy chapter."}"#,
        )]);
        let client = client(&endpoint, &launch(&endpoint));
        let engine = Engine::new(
            Context::default(),
            client,
            plan(),
            (0, 0),
            Box::new(|_, _| ()),
        );
        engine.clone().run(|| Player::new().0);
        let expected = Some(Err("Không tìm thấy chapter.".to_owned()));
        assert_eq!(engine.state().finished, expected);
        server.join().unwrap();
    }

    #[test]
    fn stretching_changes_the_length_but_not_the_pitch() {
        let rate = 24_000;
        let tone: Vec<f32> = (0..rate * 2)
            .map(|i| (i as f32 * 220.0 * std::f32::consts::TAU / rate as f32).sin())
            .collect();
        for speed in [0.75, 1.25, 1.5] {
            let output = stretch(&tone, 1, rate, speed);
            let seconds = output.len() as f64 / f64::from(rate);
            assert!((seconds - 2.0 / speed).abs() < 0.05, "{speed}: {seconds}");
            let crossings = output
                .windows(2)
                .filter(|w| w[0] <= 0.0 && w[1] > 0.0)
                .count();
            let pitch = crossings as f64 / seconds;
            assert!((pitch - 220.0).abs() < 8.0, "{speed}: {pitch}");
        }
    }
}
