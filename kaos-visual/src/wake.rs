//! "Hey Abraxas": the voice command, heard on this machine.
//!
//! While the voice command is on, the microphone listens all the time — and
//! idle audio stays on this machine until the wake phrase is heard. During a
//! response, speech also goes to the configured transcriber to recognize
//! "stop". Hearing the wake phrase is done here, against the person's voice:
//!
//! - **Enrollment.** They say "Hey Abraxas" three times. Each take becomes a
//!   print: MFCCs (a mel filterbank over a 512-point FFT, cosine-transformed,
//!   mean- and variance-normalised), the standard description of how speech
//!   sounds. How far apart the three prints are sets how close a match must
//!   be.
//! - **Spotting.** Speech is found by a voice detector that learns the room's
//!   own quiet. The start of every utterance is compared with the prints by
//!   dynamic time warping, with an open end, so "Hey Abraxas" alone and "Hey
//!   Abraxas, open the runs" in one breath both match.
//! - **Conversation.** Once woken, what is said until a pause is sent to the
//!   transcriber, the wake phrase taken off, and handed to Abraxas — and the
//!   conversation stays open: follow-ups need no wake phrase while Abraxas is
//!   answering and for [`FOLLOW_UP`] after, until the person says they are
//!   done ("that's all", "goodbye", "stop listening") or it times out.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::microphone::{loudness, wav, Recording, RATE};

/// How long a conversation stays open after Abraxas's last answer.
pub(crate) const FOLLOW_UP: Duration = Duration::from_secs(30);
/// How many times the phrase is said to learn it.
pub(crate) const TAKES: usize = 3;

const CHUNK_MS: u32 = 50;
const COEFFS: usize = 13;
type Frame = [f32; COEFFS];

// ------------------------------------------------------------ the print

/// Speech as MFCC frames: 25 ms windows every 10 ms, the quiet edges
/// trimmed, each coefficient normalised over the utterance.
fn print(samples: &[i16]) -> Vec<Frame> {
    const WINDOW: usize = 400;
    const HOP: usize = 160;
    const FFT: usize = 512;
    const MELS: usize = 26;
    if samples.len() < WINDOW {
        return Vec::new();
    }
    // Pre-emphasis lifts the consonants the phrase is told apart by.
    let mut signal: Vec<f32> = Vec::with_capacity(samples.len());
    let mut previous = 0.0;
    for &s in samples {
        let x = f32::from(s) / 32768.0;
        signal.push(x - 0.97 * previous);
        previous = x;
    }
    let hamming: Vec<f32> = (0..WINDOW)
        .map(|n| 0.54 - 0.46 * (std::f32::consts::TAU * n as f32 / (WINDOW - 1) as f32).cos())
        .collect();
    let filters = mel_filters(FFT, MELS, 60.0, 7600.0);
    let mut frames = Vec::new();
    let mut energies = Vec::new();
    let mut start = 0;
    while start + WINDOW <= signal.len() {
        let mut re = vec![0.0f32; FFT];
        let mut im = vec![0.0f32; FFT];
        let mut energy = 0.0;
        for n in 0..WINDOW {
            re[n] = signal[start + n] * hamming[n];
            energy += re[n] * re[n];
        }
        fft(&mut re, &mut im);
        let power: Vec<f32> = (0..=FFT / 2)
            .map(|k| re[k] * re[k] + im[k] * im[k])
            .collect();
        let logs: Vec<f32> = filters
            .iter()
            .map(|filter| {
                let sum: f32 = filter.iter().map(|&(k, w)| power[k] * w).sum();
                (sum + 1e-10).ln()
            })
            .collect();
        let mut frame = [0.0; COEFFS];
        for (c, value) in frame.iter_mut().enumerate() {
            let k = (c + 1) as f32;
            *value = logs
                .iter()
                .enumerate()
                .map(|(n, l)| l * (std::f32::consts::PI * k * (n as f32 + 0.5) / MELS as f32).cos())
                .sum();
        }
        frames.push(frame);
        energies.push(energy);
        start += HOP;
    }
    // Only the speech: from the first frame near the loudest to the last.
    let top = energies.iter().copied().fold(0.0f32, f32::max);
    let loud = |e: &f32| *e > top * 0.02;
    let first = energies.iter().position(loud).unwrap_or(0);
    let last = energies
        .iter()
        .rposition(loud)
        .unwrap_or(frames.len().saturating_sub(1));
    let mut frames: Vec<Frame> = frames[first..=last.max(first)].to_vec();
    normalise(&mut frames);
    frames
}

/// Each coefficient to zero mean and unit spread, so a different microphone
/// or distance does not read as a different word.
fn normalise(frames: &mut [Frame]) {
    if frames.is_empty() {
        return;
    }
    let n = frames.len() as f32;
    for c in 0..COEFFS {
        let mean = frames.iter().map(|f| f[c]).sum::<f32>() / n;
        let spread = (frames.iter().map(|f| (f[c] - mean).powi(2)).sum::<f32>() / n)
            .sqrt()
            .max(1e-3);
        for frame in frames.iter_mut() {
            frame[c] = (frame[c] - mean) / spread;
        }
    }
}

/// Triangular filters, evenly spaced on the mel scale, as (bin, weight).
fn mel_filters(fft: usize, count: usize, low: f32, high: f32) -> Vec<Vec<(usize, f32)>> {
    let mel = |hz: f32| 2595.0 * (1.0 + hz / 700.0).log10();
    let hz = |mel: f32| 700.0 * (10f32.powf(mel / 2595.0) - 1.0);
    let bins = fft / 2 + 1;
    let points: Vec<f32> = (0..count + 2)
        .map(|i| hz(mel(low) + (mel(high) - mel(low)) * i as f32 / (count + 1) as f32))
        .map(|f| f * fft as f32 / RATE as f32)
        .collect();
    (0..count)
        .map(|m| {
            let (left, centre, right) = (points[m], points[m + 1], points[m + 2]);
            (0..bins)
                .filter_map(|k| {
                    let k_f = k as f32;
                    let w = if k_f >= left && k_f <= centre {
                        (k_f - left) / (centre - left).max(1e-6)
                    } else if k_f > centre && k_f <= right {
                        (right - k_f) / (right - centre).max(1e-6)
                    } else {
                        0.0
                    };
                    (w > 0.0).then_some((k, w))
                })
                .collect()
        })
        .collect()
}

/// An in-place radix-2 FFT; `re.len()` must be a power of two.
fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let angle = -std::f32::consts::TAU / len as f32;
        for start in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let (s, c) = (angle * k as f32).sin_cos();
                let (a, b) = (start + k, start + k + len / 2);
                let (tr, ti) = (re[b] * c - im[b] * s, re[b] * s + im[b] * c);
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
            }
        }
        len <<= 1;
    }
}

fn distance(a: &Frame, b: &Frame) -> f32 {
    (a.iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum::<f32>() / COEFFS as f32).sqrt()
}

/// Dynamic time warping of `template` against the start of `heard`: the
/// cheapest alignment of the whole template with any prefix of `heard`
/// between half and twice its length, normalised by the path's length.
/// With `whole`, `heard` must be used up too (template against template).
fn warp(template: &[Frame], heard: &[Frame], whole: bool) -> f32 {
    let (n, m) = (template.len(), heard.len());
    if n == 0 || m == 0 {
        return f32::MAX;
    }
    let mut previous = vec![f32::MAX; m + 1];
    let mut current = vec![f32::MAX; m + 1];
    previous[0] = 0.0;
    for i in 1..=n {
        current[0] = f32::MAX;
        for j in 1..=m {
            let best = previous[j - 1].min(previous[j]).min(current[j - 1]);
            current[j] = if best == f32::MAX {
                f32::MAX
            } else {
                best + distance(&template[i - 1], &heard[j - 1])
            };
        }
        std::mem::swap(&mut previous, &mut current);
    }
    let range = if whole {
        m..=m
    } else {
        (n / 2).max(1)..=(n * 2).min(m)
    };
    range
        .filter(|&j| previous[j] < f32::MAX)
        .map(|j| previous[j] / (n + j) as f32)
        .fold(f32::MAX, f32::min)
}

// ------------------------------------------------------------ the voice

/// The person's "Hey Abraxas", learnt: three prints and how close a match
/// must be. Kept beside the config file, never sent anywhere.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Voice {
    prints: Vec<Vec<Frame>>,
    threshold: f32,
}

impl Voice {
    /// Learn the phrase from its takes.
    ///
    /// # Errors
    ///
    /// When a take is too short to be the phrase.
    pub(crate) fn learn(takes: &[Vec<i16>]) -> Result<Self, String> {
        let prints: Vec<Vec<Frame>> = takes.iter().map(|take| print(take)).collect();
        if prints.iter().any(|p| p.len() < 25) {
            return Err("a take was too short to be “Hey Abraxas” — try again".into());
        }
        let mut apart = Vec::new();
        for a in 0..prints.len() {
            for b in 0..prints.len() {
                if a != b {
                    apart.push(warp(&prints[a], &prints[b], true));
                }
            }
        }
        let mean = apart.iter().sum::<f32>() / apart.len().max(1) as f32;
        // Twice as far as the takes are from each other, for a day's
        // difference in voice, and never looser than 0.42: measured on test
        // voices, the phrase itself scored 0.13–0.20 and everything else —
        // "hey alexa" closest, at 0.46 — above it.
        let threshold = (mean * 2.0).clamp(0.28, 0.42);
        Ok(Self { prints, threshold })
    }

    /// How closely `heard` begins with the phrase: the best match, and
    /// whether it is close enough.
    pub(crate) fn hears(&self, heard: &[i16]) -> (f32, bool) {
        let heard = print(heard);
        let score = self
            .prints
            .iter()
            .map(|p| warp(p, &heard, false))
            .fold(f32::MAX, f32::min);
        (score, score <= self.threshold)
    }

    fn path() -> std::path::PathBuf {
        kaos_core::config::path().with_file_name("wake.json")
    }

    /// The learnt voice, if the phrase has been learnt on this machine.
    pub(crate) fn load() -> Option<Self> {
        let text = std::fs::read_to_string(Self::path()).ok()?;
        let value: serde_json::Value = serde_json::from_str(&text).ok()?;
        let prints = value["prints"]
            .as_array()?
            .iter()
            .map(|p| {
                p.as_array()
                    .map(|frames| {
                        frames
                            .iter()
                            .filter_map(|f| {
                                let v: Vec<f32> = f
                                    .as_array()?
                                    .iter()
                                    .filter_map(|x| x.as_f64().map(|x| x as f32))
                                    .collect();
                                v.try_into().ok()
                            })
                            .collect::<Vec<Frame>>()
                    })
                    .unwrap_or_default()
            })
            .collect();
        Some(Self {
            prints,
            threshold: value["threshold"].as_f64()? as f32,
        })
    }

    /// Keep it for the next start.
    pub(crate) fn save(&self) -> Result<(), String> {
        let value = serde_json::json!({
            "version": 1,
            "phrase": "hey abraxas",
            "threshold": self.threshold,
            "prints": self.prints,
        });
        let path = Self::path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        std::fs::write(&path, value.to_string())
            .map_err(|error| format!("could not keep the voice print: {error}"))
    }
}

// ------------------------------------------------------ finding speech

/// What the voice detector found in the latest chunk.
#[derive(Debug, PartialEq)]
pub(crate) enum Heard {
    Nothing,
    /// An utterance under way, this long so far.
    Speaking(Duration),
    /// An utterance that has ended, with its sound.
    Said(Vec<i16>),
}

/// Finds utterances in a stream: voice against the room's own quiet, a
/// little sound kept from before the onset, an end at a long enough pause.
pub(crate) struct Detector {
    floor: Option<f32>,
    before: std::collections::VecDeque<Vec<i16>>,
    utterance: Vec<i16>,
    voiced: u32,
    silent: u32,
    /// How long a pause ends an utterance.
    pause: Duration,
}

impl Detector {
    pub(crate) fn new(pause: Duration) -> Self {
        Self {
            floor: None,
            before: Default::default(),
            utterance: Vec::new(),
            voiced: 0,
            silent: 0,
            pause,
        }
    }

    pub(crate) fn push(&mut self, chunk: &[i16]) -> Heard {
        let level = loudness(chunk);
        // The room's quiet, learnt from the quiet: a first chunk that is
        // already speech must not be taken for it.
        let floor = *self.floor.get_or_insert(level.min(0.05));
        let voice = level > 0.12_f32.max(floor * 2.5);
        if !voice {
            self.floor = Some(floor * 0.95 + level * 0.05);
        }
        let speaking = !self.utterance.is_empty();
        if !speaking {
            if voice {
                for earlier in self.before.drain(..) {
                    self.utterance.extend(earlier);
                }
                self.utterance.extend_from_slice(chunk);
                self.voiced = 1;
                self.silent = 0;
                return Heard::Speaking(self.length());
            }
            self.before.push_back(chunk.to_vec());
            if self.before.len() > 6 {
                self.before.pop_front();
            }
            return Heard::Nothing;
        }
        self.utterance.extend_from_slice(chunk);
        if voice {
            self.voiced += 1;
            self.silent = 0;
        } else {
            self.silent += 1;
        }
        let paused = self.silent * CHUNK_MS >= self.pause.as_millis() as u32;
        let too_long = self.utterance.len() >= RATE as usize * 30;
        if paused || too_long {
            let voiced = self.voiced;
            let said = std::mem::take(&mut self.utterance);
            self.voiced = 0;
            self.silent = 0;
            // A click or a cough is not an utterance.
            if voiced * CHUNK_MS >= 250 {
                return Heard::Said(said);
            }
            return Heard::Nothing;
        }
        Heard::Speaking(self.length())
    }

    fn length(&self) -> Duration {
        Duration::from_millis(self.utterance.len() as u64 * 1000 / u64::from(RATE))
    }

    /// The utterance so far, while it is still going.
    fn so_far(&self) -> &[i16] {
        &self.utterance
    }
}

// ------------------------------------------------------------ learning

/// Learning the phrase: the takes as they are said.
pub(crate) struct Enrollment {
    recording: Recording,
    sound: Receiver<Vec<i16>>,
    detector: Detector,
    pub(crate) takes: Vec<Vec<i16>>,
}

impl Enrollment {
    pub(crate) fn start() -> Result<Self, String> {
        let (recording, sound) = Recording::stream()?;
        Ok(Self {
            recording,
            sound,
            detector: Detector::new(Duration::from_millis(500)),
            takes: Vec::new(),
        })
    }

    pub(crate) fn level(&self) -> f32 {
        self.recording.level()
    }

    /// Take in what arrived; the learnt voice once there are enough takes.
    pub(crate) fn poll(&mut self) -> Option<Result<Voice, String>> {
        if let Some(error) = self.recording.failure() {
            return Some(Err(error));
        }
        for chunk in self.sound.try_iter() {
            if let Heard::Said(take) = self.detector.push(&chunk) {
                // The phrase takes about a second; much longer is not it.
                let secs = take.len() as f32 / RATE as f32;
                if (0.4..3.5).contains(&secs) {
                    self.takes.push(take);
                }
            }
        }
        (self.takes.len() >= TAKES).then(|| Voice::learn(&self.takes[..TAKES]))
    }
}

// ------------------------------------------------------------ listening

/// What the listener tells the window.
#[derive(Debug)]
pub(crate) enum Event {
    /// The phrase was heard; it is listening for what comes next.
    Woken,
    /// What was said is being turned into words.
    Transcribing,
    /// Words for Abraxas.
    Said(String),
    /// Interrupt the response locally; never send this as another request.
    Stop,
    /// The conversation ended: said so, or it went quiet.
    Ended(&'static str),
    Failed(String),
}

/// The voice command, running.
pub(crate) struct Listener {
    stop: Arc<AtomicBool>,
    /// Until when a follow-up needs no wake phrase; pushed on by the window
    /// while Abraxas answers.
    pub(crate) open_until: Arc<Mutex<Option<Instant>>>,
    /// Held while the person records by hand, so the two do not both hear.
    pub(crate) held: Arc<AtomicBool>,
    /// While replying aloud (or working outside a voice conversation), only
    /// the standalone stop command is accepted. Playback cannot enqueue work.
    pub(crate) interrupt_only: Arc<AtomicBool>,
    pub(crate) events: Receiver<Event>,
    level: Arc<std::sync::atomic::AtomicU32>,
}

impl Listener {
    pub(crate) fn start(voice: Voice) -> Result<Self, String> {
        let (recording, sound) = Recording::stream()?;
        let stop = Arc::new(AtomicBool::new(false));
        let open_until = Arc::new(Mutex::new(None));
        let held = Arc::new(AtomicBool::new(false));
        let interrupt_only = Arc::new(AtomicBool::new(false));
        let level = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let (send, events) = std::sync::mpsc::channel();
        {
            let interrupt_only = interrupt_only.clone();
            let (stop, open_until, held, level) = (
                stop.clone(),
                open_until.clone(),
                held.clone(),
                level.clone(),
            );
            std::thread::Builder::new()
                .name("hey-abraxas".into())
                .spawn(move || {
                    let failure = || recording.failure();
                    let transcribe = |said: &[i16]| kaos_agent::hearing::transcribe(&wav(said));
                    listen(
                        &sound,
                        &voice,
                        &stop,
                        &open_until,
                        &held,
                        &interrupt_only,
                        &level,
                        &send,
                        &failure,
                        &transcribe,
                    );
                })
                .map_err(|error| format!("could not start the voice command: {error}"))?;
        }
        Ok(Self {
            stop,
            open_until,
            held,
            interrupt_only,
            events,
            level,
        })
    }

    pub(crate) fn level(&self) -> f32 {
        f32::from_bits(self.level.load(Ordering::Relaxed))
    }

    /// Whether a conversation is open: follow-ups need no wake phrase.
    pub(crate) fn conversing(&self) -> bool {
        self.open_until
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .is_some_and(|until| Instant::now() < until)
    }

    /// Keep the conversation open for a while from now.
    pub(crate) fn keep_open(&self) {
        let mut open = self.open_until.lock().unwrap_or_else(|p| p.into_inner());
        if open.is_some() {
            *open = Some(Instant::now() + FOLLOW_UP);
        }
    }

    pub(crate) fn end_conversation(&self) {
        *self.open_until.lock().unwrap_or_else(|p| p.into_inner()) = None;
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[allow(clippy::too_many_arguments)]
fn listen(
    sound: &Receiver<Vec<i16>>,
    voice: &Voice,
    stop: &AtomicBool,
    open_until: &Mutex<Option<Instant>>,
    held: &AtomicBool,
    interrupt_only: &AtomicBool,
    level: &std::sync::atomic::AtomicU32,
    events: &Sender<Event>,
    failure: &dyn Fn() -> Option<String>,
    transcribe: &dyn Fn(&[i16]) -> Result<String, String>,
) {
    let open = || {
        open_until
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .is_some_and(|until| Instant::now() < until)
    };
    // Asleep, a short pause ends an utterance (the phrase is short); awake,
    // a person gets a longer breath before what they said is taken as done.
    let mut asleep = Detector::new(Duration::from_millis(400));
    let mut awake = Detector::new(Duration::from_millis(1200));
    let mut interrupt = Detector::new(Duration::from_millis(400));
    let mut was_interrupt_only = false;
    let mut checked = false;
    // Woken by the phrase alone: waiting for what comes after it.
    let mut woken_at: Option<Instant> = None;
    let mut ended_said = false;
    while !stop.load(Ordering::Relaxed) {
        let chunk = match sound.recv_timeout(Duration::from_millis(200)) {
            Ok(chunk) => chunk,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                if let Some(error) = failure() {
                    let _ = events.send(Event::Failed(error));
                    return;
                }
                continue;
            }
        };
        level.store(loudness(&chunk).to_bits(), Ordering::Relaxed);
        if held.load(Ordering::Relaxed) {
            asleep = Detector::new(Duration::from_millis(400));
            awake = Detector::new(Duration::from_millis(1200));
            interrupt = Detector::new(Duration::from_millis(400));
            continue;
        }
        let stopping_only = interrupt_only.load(Ordering::Relaxed);
        if stopping_only != was_interrupt_only {
            asleep = Detector::new(Duration::from_millis(400));
            awake = Detector::new(Duration::from_millis(1200));
            interrupt = Detector::new(Duration::from_millis(400));
            checked = false;
            woken_at = None;
            was_interrupt_only = stopping_only;
            if !stopping_only {
                // Transcription may have blocked while playback finished.
                // Its queued audio must not become an ordinary follow-up.
                for _ in sound.try_iter() {}
                continue;
            }
        }
        if stopping_only {
            if let Heard::Said(said) = interrupt.push(&chunk) {
                if transcribe(&said).is_ok_and(|text| is_stop(&text)) {
                    let _ = events.send(Event::Stop);
                }
            }
            continue;
        }
        // A conversation that went quiet closes.
        let conversing = open();
        if !conversing
            && !ended_said
            && open_until
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .is_some()
        {
            *open_until.lock().unwrap_or_else(|p| p.into_inner()) = None;
            let _ = events.send(Event::Ended("the conversation went quiet"));
        }
        ended_said = false;
        if woken_at.is_some_and(|at| at.elapsed() > Duration::from_secs(6))
            && awake.so_far().is_empty()
        {
            woken_at = None;
            let _ = events.send(Event::Ended("nothing followed “Hey Abraxas”"));
        }
        if conversing || woken_at.is_some() {
            if let Heard::Said(said) = awake.push(&chunk) {
                woken_at = None;
                let text = hear(&said, events, transcribe);
                match text {
                    Some(text) if is_stop(&text) => {
                        let _ = events.send(Event::Stop);
                    }
                    Some(text) if ends(&text) => {
                        *open_until.lock().unwrap_or_else(|p| p.into_inner()) = None;
                        ended_said = true;
                        let _ = events.send(Event::Ended("you ended the conversation"));
                    }
                    Some(text) => {
                        *open_until.lock().unwrap_or_else(|p| p.into_inner()) =
                            Some(Instant::now() + FOLLOW_UP);
                        let _ = events.send(Event::Said(text));
                    }
                    None => {}
                }
            }
            continue;
        }
        match asleep.push(&chunk) {
            Heard::Speaking(length) => {
                // Checked once the phrase could be over, so a command said in
                // the same breath is caught before the breath ends.
                if !checked && length >= Duration::from_millis(2400) {
                    checked = true;
                    if voice.hears(asleep.so_far()).1 {
                        let _ = events.send(Event::Woken);
                        // The rest of this breath is the command.
                        awake = Detector::new(Duration::from_millis(1200));
                        // Fed as it came, a chunk at a time: one long push
                        // would be taken for the room's quiet.
                        for part in asleep.so_far().chunks((RATE / 20) as usize) {
                            let _ = awake.push(part);
                        }
                        asleep = Detector::new(Duration::from_millis(400));
                        woken_at = Some(Instant::now());
                    }
                }
            }
            Heard::Said(said) => {
                let already = checked;
                checked = false;
                if already {
                    continue;
                }
                if voice.hears(&said).1 {
                    let _ = events.send(Event::Woken);
                    // The phrase alone: listen for what follows. If it came
                    // with words in the same breath, they are in `said`.
                    let secs = said.len() as f32 / RATE as f32;
                    if secs > 1.8 {
                        if let Some(text) = hear(&said, events, transcribe) {
                            *open_until.lock().unwrap_or_else(|p| p.into_inner()) =
                                Some(Instant::now() + FOLLOW_UP);
                            let _ = events.send(if is_stop(&text) {
                                Event::Stop
                            } else {
                                Event::Said(text)
                            });
                        }
                    } else {
                        awake = Detector::new(Duration::from_millis(1200));
                        woken_at = Some(Instant::now());
                    }
                }
            }
            Heard::Nothing => {}
        }
    }
}

/// Transcribe, and take the wake phrase off; `None` when nothing is left.
fn hear(
    said: &[i16],
    events: &Sender<Event>,
    transcribe: &dyn Fn(&[i16]) -> Result<String, String>,
) -> Option<String> {
    let _ = events.send(Event::Transcribing);
    match transcribe(said) {
        Ok(text) => {
            let text = without_wake(&text);
            (!text.is_empty()).then_some(text)
        }
        Err(error) => {
            if error != "nothing was heard" {
                let _ = events.send(Event::Failed(error));
            }
            None
        }
    }
}

/// Words of a phrase, lowercase letters only.
fn words(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(|w| {
            w.chars()
                .filter(|c| c.is_alphanumeric() || *c == '\'')
                .collect::<String>()
                .to_lowercase()
        })
        .filter(|w| !w.is_empty())
        .collect()
}

fn edits(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut diagonal = row[0];
        row[0] = i;
        for j in 1..=b.len() {
            let above = row[j];
            row[j] = (row[j] + 1)
                .min(row[j - 1] + 1)
                .min(diagonal + usize::from(a[i - 1] != b[j - 1]));
            diagonal = above;
        }
    }
    row[b.len()]
}

/// What was said, without "Hey Abraxas" (as a transcriber may spell it) at
/// its start.
fn without_wake(text: &str) -> String {
    let original: Vec<&str> = text.split_whitespace().collect();
    let lower = words(text);
    let at = lower
        .iter()
        .take(3)
        .position(|w| w.len() >= 5 && edits(w, "abraxas") <= 2);
    let rest = match at {
        Some(at) => &original[(at + 1).min(original.len())..],
        None => &original[..],
    };
    rest.join(" ")
        .trim_start_matches(|c: char| {
            c == ',' || c == '.' || c == '!' || c == '?' || c.is_whitespace()
        })
        .trim()
        .to_string()
}

/// Whether the person is ending the conversation.
fn ends(text: &str) -> bool {
    let said = words(text).join(" ");
    [
        "that's all",
        "thats all",
        "that is all",
        "goodbye",
        "good bye",
        "bye",
        "stop listening",
        "we're done",
        "thank you that's all",
        "thanks that's all",
    ]
    .iter()
    .any(|end| said == *end || said.trim_end_matches(" abraxas") == *end)
}

/// Exact command matching avoids interrupting requests such as "stop the
/// server", quoted instructions, or "don't stop".
pub(crate) fn is_stop(text: &str) -> bool {
    words(text).join(" ") == "stop"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_is_a_standalone_voice_command() {
        for said in ["stop", "STOP!", " Stop. ", "stop?"] {
            assert!(is_stop(said), "{said}");
        }
        for said in [
            "",
            "don't stop",
            "stop the server",
            "stop listening",
            "the word stop",
        ] {
            assert!(!is_stop(said), "{said}");
        }
        assert!(ends("stop listening"), "ending listening remains separate");
    }

    #[test]
    fn ending_playback_discards_audio_buffered_during_transcription() {
        let voice = Voice {
            prints: Vec::new(),
            threshold: 0.0,
        };
        let (send, sound) = std::sync::mpsc::channel();
        let speech: Vec<i16> = (0..(RATE / 20))
            .map(|n| ((n as f32 * 0.1).sin() * 6_000.0) as i16)
            .collect();
        for _ in 0..2 {
            for _ in 0..12 {
                send.send(speech.clone()).unwrap();
            }
            for _ in 0..30 {
                send.send(vec![0; (RATE / 20) as usize]).unwrap();
            }
        }
        drop(send);
        let interrupt_only = AtomicBool::new(true);
        let calls = std::cell::Cell::new(0);
        let (send_events, events) = std::sync::mpsc::channel();
        listen(
            &sound,
            &voice,
            &AtomicBool::new(false),
            &Mutex::new(Some(Instant::now() + FOLLOW_UP)),
            &AtomicBool::new(false),
            &interrupt_only,
            &std::sync::atomic::AtomicU32::new(0),
            &send_events,
            &|| None,
            &|_| {
                calls.set(calls.get() + 1);
                interrupt_only.store(false, Ordering::Relaxed);
                Ok("Words from the speaker".into())
            },
        );
        assert_eq!(calls.get(), 1);
        assert_eq!(
            events.try_iter().count(),
            0,
            "playback must never enqueue a follow-up"
        );
    }

    #[test]
    fn stop_is_heard_during_playback_without_forwarding_other_speech() {
        for interrupt_only in [true, false] {
            let voice = Voice {
                prints: Vec::new(),
                threshold: 0.0,
            };
            let (send, sound) = std::sync::mpsc::channel();
            // Synthetic speech-shaped sound; the injected transcriber supplies
            // words. No microphone, speaker, network, or installed STT needed.
            let speech: Vec<i16> = (0..(RATE / 20))
                .map(|n| ((n as f32 * 0.1).sin() * 6_000.0) as i16)
                .collect();
            for _ in 0..2 {
                for _ in 0..12 {
                    send.send(speech.clone()).unwrap();
                }
                for _ in 0..30 {
                    send.send(vec![0; (RATE / 20) as usize]).unwrap();
                }
            }
            drop(send);
            let answers = Mutex::new(std::collections::VecDeque::from([
                "The next step is to stop the server.",
                "STOP!",
            ]));
            let (send_events, events) = std::sync::mpsc::channel();
            listen(
                &sound,
                &voice,
                &AtomicBool::new(false),
                &Mutex::new(Some(Instant::now() + FOLLOW_UP)),
                &AtomicBool::new(false),
                &AtomicBool::new(interrupt_only),
                &std::sync::atomic::AtomicU32::new(0),
                &send_events,
                &|| None,
                &|_| Ok(answers.lock().unwrap().pop_front().unwrap().into()),
            );
            let events: Vec<_> = events.try_iter().collect();
            assert_eq!(
                events
                    .iter()
                    .filter(|event| matches!(event, Event::Stop))
                    .count(),
                1
            );
            assert!(!events
                .iter()
                .any(|event| matches!(event, Event::Said(text) if is_stop(text))));
            if interrupt_only {
                assert!(
                    events.iter().all(|event| matches!(event, Event::Stop)),
                    "{events:?}"
                );
            }
        }
    }

    #[test]
    fn the_fft_finds_a_tone() {
        let n = 512;
        let mut re: Vec<f32> = (0..n)
            .map(|i| (std::f32::consts::TAU * 32.0 * i as f32 / n as f32).sin())
            .collect();
        let mut im = vec![0.0; n];
        fft(&mut re, &mut im);
        let power: Vec<f32> = (0..n / 2).map(|k| re[k] * re[k] + im[k] * im[k]).collect();
        let peak = power
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap()
            .0;
        assert_eq!(peak, 32);
    }

    #[test]
    fn warping_forgives_speed_but_not_a_different_sound() {
        let tone = |f: f32, secs: f32| -> Vec<i16> {
            (0..(RATE as f32 * secs) as usize)
                .map(|i| {
                    let t = i as f32 / RATE as f32;
                    let sweep = f * (1.0 + t);
                    ((std::f32::consts::TAU * sweep * t).sin() * 8000.0) as i16
                })
                .collect()
        };
        let a = print(&tone(300.0, 1.0));
        let slow = print(&tone(300.0, 1.4));
        let other = print(&tone(1800.0, 1.0));
        let same = warp(&a, &slow, false);
        let different = warp(&a, &other, false);
        assert!(same < different, "same {same} vs different {different}");
    }

    #[test]
    fn the_wake_phrase_comes_off_and_endings_are_heard() {
        assert_eq!(
            without_wake("Hey Abraxas, open the runs tab."),
            "open the runs tab."
        );
        assert_eq!(without_wake("Hey, Abraxis open runs"), "open runs");
        assert_eq!(without_wake("A brax as open runs"), "A brax as open runs");
        assert_eq!(without_wake("open the runs tab"), "open the runs tab");
        assert_eq!(without_wake("Hey Abraxas."), "");
        assert!(ends("That's all."));
        assert!(ends("Goodbye, Abraxas"));
        assert!(ends("stop listening"));
        assert!(!ends("that's all the runs I need, open them"));
    }

    #[test]
    fn utterances_are_found_between_pauses() {
        let mut detector = Detector::new(Duration::from_millis(400));
        let quiet = vec![20i16; 800];
        let voice: Vec<i16> = (0..800)
            .map(|n| ((n as f32 * 0.07).sin() * 9000.0) as i16)
            .collect();
        for _ in 0..10 {
            assert_eq!(detector.push(&quiet), Heard::Nothing);
        }
        for _ in 0..12 {
            assert!(matches!(detector.push(&voice), Heard::Speaking(_)));
        }
        let mut said = None;
        for _ in 0..10 {
            if let Heard::Said(s) = detector.push(&quiet) {
                said = Some(s);
            }
        }
        let said = said.expect("the pause ends it");
        assert!(said.len() >= 12 * 800, "the voice and a little before it");
    }
}

#[cfg(test)]
mod calibration {
    use super::*;

    /// espeak-ng's voice at a speed and pitch, as 16 kHz samples.
    fn spoken(text: &str, speed: u32, pitch: u32) -> Vec<i16> {
        let path = std::env::temp_dir().join(format!(
            "kaos-wake-{}-{speed}-{pitch}.wav",
            std::process::id()
        ));
        let status = std::process::Command::new("espeak-ng")
            .args(["-s", &speed.to_string(), "-p", &pitch.to_string(), "-w"])
            .arg(&path)
            .arg(text)
            .status()
            .expect("espeak-ng for the test voices");
        assert!(status.success());
        let bytes = std::fs::read(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        let rate = u32::from_le_bytes(bytes[24..28].try_into().unwrap());
        let mut at = 12;
        while &bytes[at..at + 4] != b"data" {
            at += 8 + u32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
        }
        let pcm: Vec<i16> = bytes[at + 8..]
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
            .collect();
        let n = pcm.len() as u64 * u64::from(RATE) / u64::from(rate);
        (0..n)
            .map(|k| pcm[(k * u64::from(rate) / u64::from(RATE)) as usize])
            .collect()
    }

    /// A whole conversation, heard: the phrase and a command in one breath,
    /// a follow-up with no phrase, then "that's all" — and before any of it,
    /// speech that is not the phrase, which is ignored and never sent.
    #[test]
    #[ignore]
    fn a_conversation_is_heard_end_to_end() {
        let voice = Voice::learn(&[
            spoken("hey abraxas", 150, 45),
            spoken("hey abraxas", 170, 55),
            spoken("hey abraxas", 185, 40),
        ])
        .unwrap();
        let quiet = |ms: usize| vec![0i16; RATE as usize * ms / 1000];
        let mut stream = Vec::new();
        for part in [
            quiet(600),
            spoken("the weather is nice today", 165, 50),
            quiet(1500),
            spoken("hey abraxas, open the runs tab", 165, 50),
            quiet(2000),
            spoken("and show me the last failure", 165, 50),
            quiet(2000),
            spoken("that's all", 165, 50),
            quiet(2000),
        ] {
            stream.extend(part);
        }
        // What the transcriber would hear, by the order it is asked.
        let answers = std::sync::Mutex::new(std::collections::VecDeque::from([
            "Hey Abraxas, open the runs tab.",
            "And show me the last failure.",
            "That's all.",
        ]));
        let asked = std::sync::atomic::AtomicUsize::new(0);
        let transcribe = |_: &[i16]| {
            asked.fetch_add(1, Ordering::SeqCst);
            Ok(answers
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or("")
                .to_string())
        };
        let (send, sound) = std::sync::mpsc::channel();
        for chunk in stream.chunks((RATE / 20) as usize) {
            send.send(chunk.to_vec()).unwrap();
        }
        drop(send);
        let (events_in, events) = std::sync::mpsc::channel();
        listen(
            &sound,
            &voice,
            &AtomicBool::new(false),
            &Mutex::new(None),
            &AtomicBool::new(false),
            &AtomicBool::new(false),
            &std::sync::atomic::AtomicU32::new(0),
            &events_in,
            &|| None,
            &transcribe,
        );
        let events: Vec<String> = events.try_iter().map(|e| format!("{e:?}")).collect();
        println!("{events:#?}");
        let said: Vec<&String> = events.iter().filter(|e| e.starts_with("Said")).collect();
        assert_eq!(said.len(), 2, "{events:?}");
        assert!(said[0].contains("open the runs tab") && !said[0].contains("Abraxas"));
        assert!(said[1].contains("show me the last failure"));
        assert!(events
            .iter()
            .any(|e| e.contains("you ended the conversation")));
        assert_eq!(
            asked.load(Ordering::SeqCst),
            3,
            "the weather was never sent"
        );
    }

    /// The phrase is told from other speech. Uses espeak-ng for its test
    /// voices; run with `--ignored --nocapture`.
    #[test]
    #[ignore]
    fn hey_abraxas_is_told_from_other_speech() {
        let voice = Voice::learn(&[
            spoken("hey abraxas", 150, 45),
            spoken("hey abraxas", 170, 55),
            spoken("hey abraxas", 185, 40),
        ])
        .unwrap();
        println!("threshold {:.3}", voice.threshold);
        let positives = [
            ("hey abraxas", 160, 50),
            ("hey abraxas", 200, 60),
            ("hey abraxas, open the runs tab", 170, 50),
            ("hey abraxas what is running", 155, 42),
        ];
        let negatives = [
            ("hey alexa", 165, 50),
            ("open the runs tab", 165, 50),
            ("hello there", 165, 50),
            ("abracadabra", 165, 50),
            ("hey, what is running right now", 165, 50),
            ("the weather is nice today", 165, 50),
        ];
        let mut failures = Vec::new();
        for (text, speed, pitch) in positives {
            let (score, heard) = voice.hears(&spoken(text, speed, pitch));
            println!("+ {score:.3} {heard} {text:?}");
            if !heard {
                failures.push(text);
            }
        }
        for (text, speed, pitch) in negatives {
            let (score, heard) = voice.hears(&spoken(text, speed, pitch));
            println!("- {score:.3} {heard} {text:?}");
            if heard {
                failures.push(text);
            }
        }
        assert!(failures.is_empty(), "misjudged: {failures:?}");
    }
}
