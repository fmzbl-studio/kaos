//! The microphone, in the app: no crate, no program run beside it.
//!
//! Sound is taken from the operating system's own audio library, opened at
//! run time the way any program links it — ALSA's `libasound` on Linux,
//! whose "default" capture device goes through PipeWire or PulseAudio on a
//! desktop, and AudioToolbox's Audio Queue on macOS. Nothing is linked at
//! build time, so a machine without the library still builds and runs Kaos,
//! and the microphone says plainly why it cannot listen.
//!
//! What is captured is 16 kHz, 16-bit, mono: what speech recognition wants,
//! asked of the system so it does the resampling. [`wav`] wraps it for the
//! transcriber; [`Recording::level`] is how loud it is right now, for the
//! button to show it is hearing.

use eframe::egui;
use std::ffi::{c_char, c_int, c_void, CString};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The rate everything is captured at.
pub(crate) const RATE: u32 = 16_000;
/// A recording stops itself here, so a forgotten microphone cannot fill the
/// memory or the transcriber's limit.
pub(crate) const LONGEST: Duration = Duration::from_secs(5 * 60);

/// A recording under way.
pub(crate) struct Recording {
    samples: Arc<Mutex<Vec<i16>>>,
    stop: Arc<AtomicBool>,
    level: Arc<AtomicU32>,
    failed: Arc<Mutex<Option<String>>>,
    thread: Option<std::thread::JoinHandle<()>>,
    began: Instant,
}

impl Recording {
    /// Start listening on the system's default input.
    ///
    /// # Errors
    ///
    /// When the platform has no audio library Kaos can open, or the device
    /// refuses to open — said in the words the system used.
    pub(crate) fn start() -> Result<Self, String> {
        Self::open(None)
    }

    /// Listen without keeping: every 50 ms of sound is handed over as it
    /// arrives, for a listener that runs as long as the voice command is on.
    pub(crate) fn stream() -> Result<(Self, std::sync::mpsc::Receiver<Vec<i16>>), String> {
        let (send, receive) = std::sync::mpsc::channel();
        Ok((Self::open(Some(send))?, receive))
    }

    fn open(stream: Option<std::sync::mpsc::Sender<Vec<i16>>>) -> Result<Self, String> {
        let samples = Arc::new(Mutex::new(Vec::with_capacity(RATE as usize * 30)));
        let stop = Arc::new(AtomicBool::new(false));
        let level = Arc::new(AtomicU32::new(0));
        let failed = Arc::new(Mutex::new(None));
        let (ready, opened) = std::sync::mpsc::channel();
        let thread = {
            let (samples, stop, level, failed) =
                (samples.clone(), stop.clone(), level.clone(), failed.clone());
            std::thread::Builder::new()
                .name("microphone".into())
                .spawn(move || {
                    let sink = Sink {
                        samples,
                        level,
                        stream,
                    };
                    if let Err(error) = capture(&stop, &sink, &ready) {
                        *failed.lock().unwrap_or_else(|p| p.into_inner()) = Some(error.clone());
                        let _ = ready.send(Err(error));
                    }
                })
                .map_err(|error| format!("could not start listening: {error}"))?
        };
        // The device opens (or refuses) before this returns, so a refusal is
        // said at the click rather than discovered at the end.
        match opened.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(())) => {}
            Ok(Err(error)) => return Err(error),
            Err(_) => {
                stop.store(true, Ordering::Relaxed);
                return Err("the microphone did not open in time".into());
            }
        }
        Ok(Self {
            samples,
            stop,
            level,
            failed,
            thread: Some(thread),
            began: Instant::now(),
        })
    }

    /// How loud it is right now, 0 to 1.
    pub(crate) fn level(&self) -> f32 {
        f32::from_bits(self.level.load(Ordering::Relaxed))
    }

    pub(crate) fn elapsed(&self) -> Duration {
        self.began.elapsed()
    }

    /// A failure while listening, once there is one.
    pub(crate) fn failure(&self) -> Option<String> {
        self.failed
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    /// Stop, and hand back what was heard.
    ///
    /// Called on the window's thread, so it never waits on the device for
    /// long: the capture loop notices `stop` within one 50 ms read, and a
    /// device that has stalled inside that read is left to finish on its own
    /// rather than freezing the window until the system offers to kill it.
    pub(crate) fn finish(mut self) -> Vec<i16> {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let waited = Instant::now();
            while !thread.is_finished() && waited.elapsed() < Duration::from_millis(400) {
                std::thread::sleep(Duration::from_millis(5));
            }
            if thread.is_finished() {
                let _ = thread.join();
            }
        }
        std::mem::take(&mut *self.samples.lock().unwrap_or_else(|p| p.into_inner()))
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Where captured sound goes: the samples, and the running level.
struct Sink {
    samples: Arc<Mutex<Vec<i16>>>,
    level: Arc<AtomicU32>,
    /// Where sound goes instead of being kept, when streaming.
    stream: Option<std::sync::mpsc::Sender<Vec<i16>>>,
}

impl Sink {
    fn take(&self, chunk: &[i16]) {
        if chunk.is_empty() {
            return;
        }
        self.level
            .store(loudness(chunk).to_bits(), Ordering::Relaxed);
        if let Some(stream) = &self.stream {
            let _ = stream.send(chunk.to_vec());
            return;
        }
        let mut samples = self.samples.lock().unwrap_or_else(|p| p.into_inner());
        if samples.len() < (RATE as usize) * LONGEST.as_secs() as usize {
            samples.extend_from_slice(chunk);
        }
    }
}

/// Root-mean-square loudness of a chunk, 0 to 1, shaped so speech at a
/// normal distance moves a meter well rather than hugging its floor.
pub(crate) fn loudness(chunk: &[i16]) -> f32 {
    if chunk.is_empty() {
        return 0.0;
    }
    let sum: f64 = chunk.iter().map(|&s| f64::from(s) * f64::from(s)).sum();
    let rms = (sum / chunk.len() as f64).sqrt() / 32768.0;
    (rms as f32 * 6.0).sqrt().clamp(0.0, 1.0)
}

/// Whether a recording holds a voice, not only a room.
///
/// Measured on 50 ms windows against the recording's own quiet: speech is a
/// handful of windows well above the noise floor, where a silent room stays
/// flat. A room with the mic open read 0.024 overall, and a transcriber
/// handed it invented an answer ("I'm not sure."), so a recording without a
/// voice is never sent.
pub(crate) fn voiced(samples: &[i16]) -> bool {
    let window = (RATE / 20) as usize;
    let mut levels: Vec<f32> = samples.chunks(window).map(loudness).collect();
    if levels.len() < 3 {
        return false;
    }
    levels.sort_by(f32::total_cmp);
    let floor = levels[levels.len() / 5];
    let loud = levels
        .iter()
        .filter(|&&level| level > 0.12 && level > floor * 2.5)
        .count();
    loud >= 3
}

/// Samples as a WAV file: 16 kHz, 16-bit, mono PCM.
pub(crate) fn wav(samples: &[i16]) -> Vec<u8> {
    let data = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes()); // fmt chunk size
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2).to_le_bytes()); // bytes per second
    out.extend_from_slice(&2u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for sample in samples {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    out
}

// ------------------------------------------------------------ the system's own

use kaos_core::native::{text as error_text, Library};

#[cfg(target_os = "linux")]
fn capture(
    stop: &AtomicBool,
    sink: &Sink,
    ready: &std::sync::mpsc::Sender<Result<(), String>>,
) -> Result<(), String> {
    type Open = unsafe extern "C" fn(*mut *mut c_void, *const c_char, c_int, c_int) -> c_int;
    type SetParams = unsafe extern "C" fn(*mut c_void, c_int, c_int, u32, u32, c_int, u32) -> c_int;
    type Read =
        unsafe extern "C" fn(*mut c_void, *mut c_void, std::ffi::c_ulong) -> std::ffi::c_long;
    type Recover = unsafe extern "C" fn(*mut c_void, c_int, c_int) -> c_int;
    type Close = unsafe extern "C" fn(*mut c_void) -> c_int;
    type Strerror = unsafe extern "C" fn(c_int) -> *const c_char;
    const CAPTURE: c_int = 1;
    const S16_LE: c_int = 2;
    const RW_INTERLEAVED: c_int = 3;

    let alsa = Library::open(&["libasound.so.2", "libasound.so"])
        .map_err(|error| format!("no ALSA library to listen with ({error})"))?;
    // SAFETY: the signatures are ALSA's own, from alsa/pcm.h.
    let (open, set_params, read, recover, close, strerror) = unsafe {
        (
            alsa.get::<Open>("snd_pcm_open")?,
            alsa.get::<SetParams>("snd_pcm_set_params")?,
            alsa.get::<Read>("snd_pcm_readi")?,
            alsa.get::<Recover>("snd_pcm_recover")?,
            alsa.get::<Close>("snd_pcm_close")?,
            alsa.get::<Strerror>("snd_strerror")?,
        )
    };
    let said = |code: c_int| unsafe { error_text(strerror(code)) };
    let mut pcm: *mut c_void = std::ptr::null_mut();
    let device = CString::new("default").unwrap_or_default();
    // SAFETY: pcm is written by snd_pcm_open on success.
    let code = unsafe { open(&mut pcm, device.as_ptr(), CAPTURE, 0) };
    if code < 0 {
        return Err(format!("the microphone would not open: {}", said(code)));
    }
    // One channel at 16 kHz, resampled by ALSA if the device runs otherwise;
    // half a second of latency is plenty for dictation.
    let code = unsafe { set_params(pcm, S16_LE, RW_INTERLEAVED, 1, RATE, 1, 500_000) };
    if code < 0 {
        unsafe { close(pcm) };
        return Err(format!(
            "the microphone would not take 16 kHz mono: {}",
            said(code)
        ));
    }
    let _ = ready.send(Ok(()));
    let mut chunk = vec![0i16; (RATE / 20) as usize]; // 50 ms
    while !stop.load(Ordering::Relaxed) {
        // SAFETY: chunk holds exactly the frames asked for (mono, 16-bit).
        let got = unsafe {
            read(
                pcm,
                chunk.as_mut_ptr().cast(),
                chunk.len() as std::ffi::c_ulong,
            )
        };
        if got < 0 {
            // An overrun or a suspend is recovered from; anything else ends it.
            if unsafe { recover(pcm, got as c_int, 1) } < 0 {
                let error = said(got as c_int);
                unsafe { close(pcm) };
                return Err(format!("the microphone stopped: {error}"));
            }
            continue;
        }
        sink.take(&chunk[..got as usize]);
    }
    unsafe { close(pcm) };
    Ok(())
}

#[cfg(target_os = "macos")]
fn capture(
    stop: &AtomicBool,
    sink: &Sink,
    ready: &std::sync::mpsc::Sender<Result<(), String>>,
) -> Result<(), String> {
    #[repr(C)]
    struct Description {
        sample_rate: f64,
        format_id: u32,
        format_flags: u32,
        bytes_per_packet: u32,
        frames_per_packet: u32,
        bytes_per_frame: u32,
        channels_per_frame: u32,
        bits_per_channel: u32,
        reserved: u32,
    }
    #[repr(C)]
    struct Buffer {
        capacity: u32,
        data: *mut c_void,
        size: u32,
        user: *mut c_void,
        packet_capacity: u32,
        packets: *mut c_void,
        packet_count: u32,
    }
    type Callback = unsafe extern "C" fn(
        *mut c_void,
        *mut c_void,
        *mut Buffer,
        *const c_void,
        u32,
        *const c_void,
    );
    type NewInput = unsafe extern "C" fn(
        *const Description,
        Callback,
        *mut c_void,
        *mut c_void,
        *mut c_void,
        u32,
        *mut *mut c_void,
    ) -> i32;
    type Allocate = unsafe extern "C" fn(*mut c_void, u32, *mut *mut Buffer) -> i32;
    type Enqueue = unsafe extern "C" fn(*mut c_void, *mut Buffer, u32, *const c_void) -> i32;
    type Start = unsafe extern "C" fn(*mut c_void, *const c_void) -> i32;
    type Stop = unsafe extern "C" fn(*mut c_void, u8) -> i32;
    type Dispose = unsafe extern "C" fn(*mut c_void, u8) -> i32;

    struct Context {
        sink: *const Sink,
        enqueue: Enqueue,
        stop: *const AtomicBool,
    }
    unsafe extern "C" fn heard(
        user: *mut c_void,
        queue: *mut c_void,
        buffer: *mut Buffer,
        _time: *const c_void,
        _packets: u32,
        _descriptions: *const c_void,
    ) {
        let context = &*(user as *const Context);
        let buffer_ref = &*buffer;
        let samples = std::slice::from_raw_parts(
            buffer_ref.data as *const i16,
            (buffer_ref.size / 2) as usize,
        );
        (*context.sink).take(samples);
        if !(*context.stop).load(Ordering::Relaxed) {
            (context.enqueue)(queue, buffer, 0, std::ptr::null());
        }
    }

    let toolbox =
        Library::open(&["/System/Library/Frameworks/AudioToolbox.framework/AudioToolbox"])
            .map_err(|error| format!("no AudioToolbox to listen with ({error})"))?;
    // SAFETY: the signatures are AudioToolbox's own, from AudioQueue.h.
    let (new_input, allocate, enqueue, start, halt, dispose) = unsafe {
        (
            toolbox.get::<NewInput>("AudioQueueNewInput")?,
            toolbox.get::<Allocate>("AudioQueueAllocateBuffer")?,
            toolbox.get::<Enqueue>("AudioQueueEnqueueBuffer")?,
            toolbox.get::<Start>("AudioQueueStart")?,
            toolbox.get::<Stop>("AudioQueueStop")?,
            toolbox.get::<Dispose>("AudioQueueDispose")?,
        )
    };
    let format = Description {
        sample_rate: f64::from(RATE),
        format_id: u32::from_be_bytes(*b"lpcm"),
        format_flags: 0x4 | 0x8, // signed integer, packed
        bytes_per_packet: 2,
        frames_per_packet: 1,
        bytes_per_frame: 2,
        channels_per_frame: 1,
        bits_per_channel: 16,
        reserved: 0,
    };
    let context = Box::new(Context {
        sink,
        enqueue,
        stop,
    });
    let mut queue: *mut c_void = std::ptr::null_mut();
    // A null run loop: the queue calls back on a thread of its own.
    let status = unsafe {
        new_input(
            &format,
            heard,
            (&*context as *const Context).cast_mut().cast(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
            &mut queue,
        )
    };
    if status != 0 {
        return Err(format!(
            "the microphone would not open (status {status}); allow Kaos, or the terminal it runs in, to use the microphone in System Settings › Privacy"
        ));
    }
    for _ in 0..3 {
        let mut buffer: *mut Buffer = std::ptr::null_mut();
        unsafe {
            allocate(queue, RATE / 10 * 2, &mut buffer);
            enqueue(queue, buffer, 0, std::ptr::null());
        }
    }
    let status = unsafe { start(queue, std::ptr::null()) };
    if status != 0 {
        unsafe { dispose(queue, 1) };
        return Err(format!("the microphone would not start (status {status})"));
    }
    let _ = ready.send(Ok(()));
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(20));
    }
    unsafe {
        halt(queue, 1);
        dispose(queue, 1);
    }
    drop(context);
    Ok(())
}

/// Play 16-bit mono sound through the system's default output, until it
/// ends or `stop` is set.
///
/// # Errors
///
/// When there is no output to play through.
#[cfg(target_os = "linux")]
pub(crate) fn play(samples: &[i16], rate: u32, stop: &AtomicBool) -> Result<(), String> {
    type Open = unsafe extern "C" fn(*mut *mut c_void, *const c_char, c_int, c_int) -> c_int;
    type SetParams = unsafe extern "C" fn(*mut c_void, c_int, c_int, u32, u32, c_int, u32) -> c_int;
    type Write =
        unsafe extern "C" fn(*mut c_void, *const c_void, std::ffi::c_ulong) -> std::ffi::c_long;
    type Recover = unsafe extern "C" fn(*mut c_void, c_int, c_int) -> c_int;
    type Finish = unsafe extern "C" fn(*mut c_void) -> c_int;
    const PLAYBACK: c_int = 0;
    let alsa = Library::open(&["libasound.so.2", "libasound.so"])
        .map_err(|error| format!("no ALSA library to speak with ({error})"))?;
    // SAFETY: ALSA's own signatures, from alsa/pcm.h.
    let (open, set_params, write, recover, drain, drop_pcm, close) = unsafe {
        (
            alsa.get::<Open>("snd_pcm_open")?,
            alsa.get::<SetParams>("snd_pcm_set_params")?,
            alsa.get::<Write>("snd_pcm_writei")?,
            alsa.get::<Recover>("snd_pcm_recover")?,
            alsa.get::<Finish>("snd_pcm_drain")?,
            alsa.get::<Finish>("snd_pcm_drop")?,
            alsa.get::<Finish>("snd_pcm_close")?,
        )
    };
    let mut pcm: *mut c_void = std::ptr::null_mut();
    let device = CString::new("default").unwrap_or_default();
    if unsafe { open(&mut pcm, device.as_ptr(), PLAYBACK, 0) } < 0 {
        return Err("the speakers would not open".into());
    }
    if unsafe { set_params(pcm, 2, 3, 1, rate, 1, 200_000) } < 0 {
        unsafe { close(pcm) };
        return Err("the speakers would not take the voice's format".into());
    }
    for chunk in samples.chunks((rate / 20) as usize) {
        if stop.load(Ordering::Relaxed) {
            unsafe {
                drop_pcm(pcm);
                close(pcm);
            }
            return Ok(());
        }
        let wrote = unsafe { write(pcm, chunk.as_ptr().cast(), chunk.len() as std::ffi::c_ulong) };
        if wrote < 0 {
            unsafe { recover(pcm, wrote as c_int, 1) };
        }
    }
    unsafe {
        drain(pcm);
        close(pcm);
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub(crate) fn play(samples: &[i16], rate: u32, stop: &AtomicBool) -> Result<(), String> {
    #[repr(C)]
    struct Description {
        sample_rate: f64,
        format_id: u32,
        format_flags: u32,
        bytes_per_packet: u32,
        frames_per_packet: u32,
        bytes_per_frame: u32,
        channels_per_frame: u32,
        bits_per_channel: u32,
        reserved: u32,
    }
    #[repr(C)]
    struct Buffer {
        capacity: u32,
        data: *mut c_void,
        size: u32,
        user: *mut c_void,
        packet_capacity: u32,
        packets: *mut c_void,
        packet_count: u32,
    }
    type Callback = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut Buffer);
    type NewOutput = unsafe extern "C" fn(
        *const Description,
        Callback,
        *mut c_void,
        *mut c_void,
        *mut c_void,
        u32,
        *mut *mut c_void,
    ) -> i32;
    type Allocate = unsafe extern "C" fn(*mut c_void, u32, *mut *mut Buffer) -> i32;
    type Enqueue = unsafe extern "C" fn(*mut c_void, *mut Buffer, u32, *const c_void) -> i32;
    type Start = unsafe extern "C" fn(*mut c_void, *const c_void) -> i32;
    type Halt = unsafe extern "C" fn(*mut c_void, u8) -> i32;
    struct Feed {
        samples: *const i16,
        len: usize,
        at: std::sync::atomic::AtomicUsize,
        enqueue: Enqueue,
    }
    unsafe extern "C" fn fill(user: *mut c_void, queue: *mut c_void, buffer: *mut Buffer) {
        let feed = &*(user as *const Feed);
        let buffer = &mut *buffer;
        let room = (buffer.capacity / 2) as usize;
        let at = feed.at.load(Ordering::Relaxed);
        let take = room.min(feed.len.saturating_sub(at));
        if take == 0 {
            return;
        }
        std::ptr::copy_nonoverlapping(feed.samples.add(at), buffer.data.cast::<i16>(), take);
        buffer.size = (take * 2) as u32;
        feed.at.store(at + take, Ordering::Relaxed);
        (feed.enqueue)(queue, buffer, 0, std::ptr::null());
    }
    let toolbox =
        Library::open(&["/System/Library/Frameworks/AudioToolbox.framework/AudioToolbox"])
            .map_err(|error| format!("no AudioToolbox to speak with ({error})"))?;
    // SAFETY: AudioToolbox's own signatures, from AudioQueue.h.
    let (new_output, allocate, enqueue, start, halt, dispose) = unsafe {
        (
            toolbox.get::<NewOutput>("AudioQueueNewOutput")?,
            toolbox.get::<Allocate>("AudioQueueAllocateBuffer")?,
            toolbox.get::<Enqueue>("AudioQueueEnqueueBuffer")?,
            toolbox.get::<Start>("AudioQueueStart")?,
            toolbox.get::<Halt>("AudioQueueStop")?,
            toolbox.get::<Halt>("AudioQueueDispose")?,
        )
    };
    let format = Description {
        sample_rate: f64::from(rate),
        format_id: u32::from_be_bytes(*b"lpcm"),
        format_flags: 0x4 | 0x8,
        bytes_per_packet: 2,
        frames_per_packet: 1,
        bytes_per_frame: 2,
        channels_per_frame: 1,
        bits_per_channel: 16,
        reserved: 0,
    };
    let feed = Box::new(Feed {
        samples: samples.as_ptr(),
        len: samples.len(),
        at: std::sync::atomic::AtomicUsize::new(0),
        enqueue,
    });
    let mut queue: *mut c_void = std::ptr::null_mut();
    let user = (&*feed as *const Feed).cast_mut().cast();
    if unsafe {
        new_output(
            &format,
            fill,
            user,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
            &mut queue,
        )
    } != 0
    {
        return Err("the speakers would not open".into());
    }
    for _ in 0..3 {
        let mut buffer: *mut Buffer = std::ptr::null_mut();
        unsafe {
            allocate(queue, rate / 10 * 2, &mut buffer);
            fill(user, queue, buffer);
        }
    }
    unsafe { start(queue, std::ptr::null()) };
    let length = Duration::from_secs_f64(samples.len() as f64 / f64::from(rate))
        + Duration::from_millis(300);
    let began = Instant::now();
    while began.elapsed() < length && !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(20));
    }
    unsafe {
        halt(queue, 1);
        dispose(queue, 1);
    }
    drop(feed);
    Ok(())
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(crate) fn play(_: &[i16], _: u32, _: &AtomicBool) -> Result<(), String> {
    Err("speaking is built for Linux and macOS so far".into())
}

/// An answer being read aloud.
pub(crate) struct Speaker {
    stop: Arc<AtomicBool>,
    done: Arc<AtomicBool>,
    failed: Arc<Mutex<Option<String>>>,
}

impl Speaker {
    /// Say `text` with the configured voice, off the frame.
    pub(crate) fn say(text: String) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let done = Arc::new(AtomicBool::new(false));
        let failed = Arc::new(Mutex::new(None));
        {
            let (stop, done, failed) = (stop.clone(), done.clone(), failed.clone());
            std::thread::spawn(move || {
                let result = kaos_agent::speaking::synthesize(&text)
                    .and_then(|speech| play(&speech.samples, speech.rate, &stop));
                if let Err(error) = result {
                    *failed.lock().unwrap_or_else(|p| p.into_inner()) = Some(error);
                }
                done.store(true, Ordering::Relaxed);
            });
        }
        Self { stop, done, failed }
    }

    /// Acknowledge the wake phrase immediately: a small local chime, then
    /// Abraxas's configured voice. This is one speaker so the listener stays
    /// held for the complete sequence and cannot mistake its own reply for a
    /// follow-up command.
    pub(crate) fn greet_wake() -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let done = Arc::new(AtomicBool::new(false));
        let failed = Arc::new(Mutex::new(None));
        {
            let (stop, done, failed) = (stop.clone(), done.clone(), failed.clone());
            std::thread::spawn(move || {
                let result = play(&wake_chime(), RATE, &stop).and_then(|()| {
                    if stop.load(Ordering::Relaxed) {
                        return Ok(());
                    }
                    kaos_agent::speaking::synthesize("Hey, what's up?")
                        .and_then(|speech| play(&speech.samples, speech.rate, &stop))
                });
                if let Err(error) = result {
                    *failed.lock().unwrap_or_else(|p| p.into_inner()) = Some(error);
                }
                done.store(true, Ordering::Relaxed);
            });
        }
        Self { stop, done, failed }
    }

    pub(crate) fn speaking(&self) -> bool {
        !self.done.load(Ordering::Relaxed)
    }

    pub(crate) fn failure(&self) -> Option<String> {
        self.failed.lock().unwrap_or_else(|p| p.into_inner()).take()
    }

    pub(crate) fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// A compact ascending acknowledgement made in-process, so waking Abraxas
/// gives instant audible feedback without a file, network call or extra model.
fn wake_chime() -> Vec<i16> {
    const LEVEL: f32 = 0.18;
    let mut samples = Vec::new();
    let tone = |samples: &mut Vec<i16>, frequency: f32, milliseconds: u32| {
        let length = (RATE * milliseconds / 1_000) as usize;
        let fade = (RATE / 100).max(1) as usize;
        for n in 0..length {
            let edge = n.min(length.saturating_sub(1).saturating_sub(n));
            let envelope = (edge as f32 / fade as f32).clamp(0.0, 1.0);
            let phase = std::f32::consts::TAU * frequency * n as f32 / RATE as f32;
            samples.push((phase.sin() * envelope * LEVEL * f32::from(i16::MAX)) as i16);
        }
    };
    tone(&mut samples, 659.25, 110);
    samples.resize(samples.len() + (RATE * 25 / 1_000) as usize, 0);
    tone(&mut samples, 987.77, 165);
    samples
}

impl Drop for Speaker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn capture(
    _stop: &AtomicBool,
    _sink: &Sink,
    _ready: &std::sync::mpsc::Sender<Result<(), String>>,
) -> Result<(), String> {
    Err("listening is built for Linux and macOS so far".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_microphone_sleeps_and_transcription_has_a_bounded_refresh_rate() {
        let ctx = crate::test_context();
        let mut editor = crate::Editor::new(kaos_core::visual::Mandala::new());
        let frame = |editor: &mut crate::Editor, time: f64| {
            ctx.run(
                egui::RawInput {
                    time: Some(time),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| editor.mic_button(ui));
                },
            )
            .viewport_output[&egui::ViewportId::ROOT]
                .repaint_delay
        };
        for n in 0..4 {
            frame(&mut editor, n as f64);
        }
        assert_eq!(
            frame(&mut editor, 4.0),
            Duration::MAX,
            "an idle microphone must not schedule redraws"
        );
        let (_send, receive) = std::sync::mpsc::channel();
        editor.ear.hearing = Some((receive, Instant::now()));
        for n in 5..9 {
            frame(&mut editor, n as f64);
        }
        let delay = frame(&mut editor, 9.0);
        assert!(
            delay >= Duration::from_millis(50) && delay <= Duration::from_millis(100),
            "transcription redraws must be bounded: {delay:?}"
        );
        editor.ear.hearing = None;
        for n in 10..14 {
            frame(&mut editor, n as f64);
        }
        assert_eq!(frame(&mut editor, 14.0), Duration::MAX);
    }

    #[test]
    fn samples_become_a_wav_file() {
        let wav = wav(&[0, 1000, -1000]);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..16], b"WAVEfmt ");
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), RATE);
        assert_eq!(&wav[36..40], b"data");
        assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), 6);
        assert_eq!(wav.len(), 44 + 6);
        assert_eq!(i16::from_le_bytes([wav[46], wav[47]]), 1000);
    }

    #[test]
    fn silence_is_quiet_and_speech_moves_the_meter() {
        assert_eq!(loudness(&[0; 800]), 0.0);
        let speech: Vec<i16> = (0..800)
            .map(|n| ((n as f32 * 0.1).sin() * 3000.0) as i16)
            .collect();
        let level = loudness(&speech);
        assert!(level > 0.3 && level <= 1.0, "{level}");
    }

    #[test]
    fn a_voice_is_told_from_a_quiet_room() {
        let room: Vec<i16> = (0..RATE as usize * 3)
            .map(|n| ((n * 7919) % 97) as i16 - 48)
            .collect();
        assert!(!voiced(&room), "a quiet room is not a voice");
        let mut speech = room.clone();
        for (n, sample) in speech
            .iter_mut()
            .enumerate()
            .skip(RATE as usize)
            .take(RATE as usize / 2)
        {
            *sample = ((n as f32 * 0.07).sin() * 6000.0) as i16;
        }
        assert!(voiced(&speech), "half a second of voice over the room is");
        assert!(!voiced(&[0; 100]), "too short to say anything");
    }

    #[test]
    fn the_wake_chime_is_short_audible_and_click_free() {
        let chime = wake_chime();
        assert_eq!(chime.len(), (RATE * 300 / 1_000) as usize);
        assert!(chime.iter().any(|sample| sample.unsigned_abs() > 1_000));
        assert_eq!(chime.first(), Some(&0));
        assert_eq!(chime.last(), Some(&0));
    }

    #[test]
    fn mute_disables_the_wake_listener_without_forgetting_its_setting() {
        assert!(voice_command_wanted(true, true, false));
        assert!(!voice_command_wanted(true, true, true));
        assert!(!voice_command_wanted(false, true, false));
        assert!(!voice_command_wanted(true, false, false));
    }

    #[test]
    fn manual_interrupt_handles_partial_frames_without_consuming_the_recording() {
        let window = (RATE / 20) as usize;
        let mut samples = vec![0; window * 3];
        samples.extend((0..window * 6).map(|n| ((n as f32 * 0.1).sin() * 6_000.0) as i16));
        samples.extend(vec![0; window * 8]);
        let recording = Recording {
            samples: Arc::default(),
            stop: Arc::default(),
            level: Arc::default(),
            failed: Arc::default(),
            thread: None,
            began: Instant::now(),
        };
        let mut interrupt = ManualInterrupt::new();
        let mut heard = Vec::new();
        for part in samples.chunks(137) {
            recording.samples.lock().unwrap().extend_from_slice(part);
            if let Some(said) = interrupt.take_utterance(&recording) {
                heard.push(said);
            }
        }
        assert_eq!(heard.len(), 1, "UI frames must not change speech timing");
        assert!(voiced(&heard[0]));
        assert_eq!(*recording.samples.lock().unwrap(), samples);
        assert_eq!(interrupt.seen, samples.len());
    }

    #[test]
    fn spoken_stop_cancels_the_current_chat_without_sending_another_turn() {
        crate::tests::scratch_session_store();
        let mut editor = crate::Editor::new(kaos_core::visual::Mandala::new());
        editor.actions = crate::actions::Desk::default();
        let mut chat = crate::ChatPane::default();
        let session = chat.session.id.clone();
        chat.input = "keep my draft".into();
        chat.queued.push("do this afterwards".into());
        editor.tabs.open("chat", crate::Pane::Chat(chat));
        let active = editor.actions.test_streaming(&session);
        let other = editor.actions.test_streaming("another-chat");
        editor.say_to_abraxas("STOP!".into());
        assert_eq!(
            editor.actions.tasks.len(),
            2,
            "stop was never submitted as a request"
        );
        assert_eq!(
            editor
                .actions
                .tasks
                .iter()
                .find(|t| t.id == active)
                .unwrap()
                .state,
            kaos_core::run_model::State::Cancelled
        );
        assert_eq!(
            editor
                .actions
                .tasks
                .iter()
                .find(|t| t.id == other)
                .unwrap()
                .state,
            kaos_core::run_model::State::Running
        );
        let crate::Pane::Chat(chat) = editor.tabs.active().unwrap() else {
            panic!("chat")
        };
        assert!(chat.queued.is_empty());
        assert_eq!(chat.input, "keep my draft");
        assert!(editor.confirmation.is_none());
    }

    #[test]
    fn spoken_stop_halts_playback_and_disarms_late_spoken_replies() {
        crate::tests::scratch_session_store();
        let mut editor = crate::Editor::new(kaos_core::visual::Mandala::new());
        let stopped = Arc::new(AtomicBool::new(false));
        editor.ear.speaker = Some(Speaker {
            stop: stopped.clone(),
            done: Arc::default(),
            failed: Arc::default(),
        });
        editor.ear.reply_after = Some(0);
        editor.say_to_abraxas("stop".into());
        assert!(stopped.load(Ordering::Relaxed));
        assert!(editor.ear.speaker.is_none());
        assert!(
            editor.ear.reply_after.is_none(),
            "a late answer must not start speaking again"
        );
        assert!(editor.confirmation.is_none());
    }

    /// Opens the real default output and plays half a second of silence.
    /// Run with `--ignored`.
    #[test]
    #[ignore]
    fn the_default_speakers_open() {
        let began = Instant::now();
        play(&vec![0; RATE as usize / 2], RATE, &AtomicBool::new(false))
            .expect("the speakers open");
        assert!(
            began.elapsed() >= Duration::from_millis(400),
            "it played for its length"
        );
    }

    /// Listens to the real default input for a second. Run with `--ignored`
    /// on a machine with a microphone.
    #[test]
    #[ignore]
    fn the_default_microphone_records() {
        let recording = Recording::start().expect("the microphone opens");
        std::thread::sleep(Duration::from_millis(1200));
        let samples = recording.finish();
        println!("heard {} samples", samples.len());
        assert!(
            samples.len() > RATE as usize / 2,
            "about a second: {}",
            samples.len()
        );
    }
}

// ------------------------------------------------------------- the top bar

/// Asking before listening: the microphone's permission, and whether to turn
/// on "Hey Abraxas" — then, if so, learning it.
// Only one consent dialog is active; keep its enrollment state owned inline.
#[allow(clippy::large_enum_variant)]
pub(crate) enum Consent {
    Ask {
        wake: bool,
    },
    Learn {
        enrollment: Option<crate::wake::Enrollment>,
        error: Option<String>,
    },
}

/// The microphone and the voice in the window.
#[derive(Default)]
pub(crate) struct Ear {
    recording: Option<Recording>,
    interruption: Option<ManualInterrupt>,
    hearing: Option<(std::sync::mpsc::Receiver<Result<String, String>>, Instant)>,
    pub(crate) consent: Option<Consent>,
    listener: Option<crate::wake::Listener>,
    /// The listener heard the phrase and is taking what follows.
    woken: bool,
    /// The listener is turning speech into words.
    transcribing: bool,
    speaker: Option<Speaker>,
    /// Abraxas's conversation length when something was said to it by voice:
    /// the next answer after it is read aloud.
    reply_after: Option<usize>,
    /// Progress paragraphs already narrated for the turn in flight: the next
    /// one after them is spoken when it lands, each exactly once.
    progress_said: usize,
    checked: Option<Instant>,
    /// The voice command could not start (no takes and learning declined, or
    /// the device refused): not retried until the setting changes.
    wake_blocked: bool,
    mute: Option<bool>,
}

/// The click-to-talk microphone also accepts stop before the person presses
/// Send. Its recording stays intact unless the command actually interrupts.
struct ManualInterrupt {
    seen: usize,
    detector: crate::wake::Detector,
    pending: Option<std::sync::mpsc::Receiver<bool>>,
}

impl ManualInterrupt {
    fn new() -> Self {
        Self {
            seen: 0,
            detector: crate::wake::Detector::new(Duration::from_millis(400)),
            pending: None,
        }
    }

    fn poll(&mut self, recording: &Recording) -> bool {
        if let Some(result) = self
            .pending
            .as_ref()
            .and_then(|pending| match pending.try_recv() {
                Ok(result) => Some(result),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(false),
            })
        {
            self.pending = None;
            if result {
                return true;
            }
        }
        if self.pending.is_some() {
            return false;
        }
        if let Some(said) = self.take_utterance(recording) {
            let (send, receive) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let heard = kaos_agent::hearing::transcribe(&wav(&said));
                let _ = send.send(heard.is_ok_and(|text| crate::wake::is_stop(&text)));
            });
            self.pending = Some(receive);
        }
        false
    }

    fn take_utterance(&mut self, recording: &Recording) -> Option<Vec<i16>> {
        let window = (RATE / 20) as usize;
        let fresh = {
            let samples = recording.samples.lock().unwrap_or_else(|p| p.into_inner());
            let from = self.seen.min(samples.len());
            self.seen = from;
            // The detector measures 50 ms windows. Leave a partial capture
            // for the next frame, regardless of the UI's polling frequency.
            let until = from + (samples.len() - from) / window * window;
            samples[from..until].to_vec()
        };
        for chunk in fresh.chunks_exact(window) {
            self.seen += chunk.len();
            if let crate::wake::Heard::Said(said) = self.detector.push(chunk) {
                return Some(said);
            }
        }
        None
    }
}

/// Less than this is a slip of the hand, not something said.
const SHORTEST: usize = (RATE as usize) * 3 / 10;

fn allowed() -> bool {
    kaos_core::config::enabled("KAOS_MIC_ALLOWED")
}

fn voice_command_wanted(wake_enabled: bool, microphone_allowed: bool, muted: bool) -> bool {
    wake_enabled && microphone_allowed && !muted
}

fn remember(key: &str, value: &str) {
    std::env::set_var(key, value);
    let _ = kaos_core::config::set_value(key, value);
}

impl crate::Editor {
    /// Set the same mute switch as the header control. Kept as one operation so
    /// the app API also stops an existing wake listener immediately.
    pub(crate) fn set_muted(&mut self, mute: bool) {
        remember("KAOS_VOICE_MUTE", if mute { "1" } else { "0" });
        self.apply_mute(mute);
    }

    fn apply_mute(&mut self, mute: bool) {
        self.ear.mute = Some(mute);
        if mute {
            if let Some(speaker) = &self.ear.speaker {
                speaker.stop();
            }
            self.ear.listener = None;
            self.ear.woken = false;
            self.ear.transcribing = false;
        } else {
            self.ear.checked = None;
        }
    }

    pub(crate) fn muted(&self) -> bool {
        self.ear
            .mute
            .unwrap_or_else(|| kaos_core::config::enabled("KAOS_VOICE_MUTE"))
    }

    /// The mute tickbox beside the microphone: answers shown, not spoken.
    pub(crate) fn mute_toggle(&mut self, ui: &mut egui::Ui) {
        let mut mute = *self
            .ear
            .mute
            .get_or_insert_with(|| kaos_core::config::enabled("KAOS_VOICE_MUTE"));
        if ui
            .checkbox(&mut mute, "Mute")
            .on_hover_text("Keep Abraxas silent and stop the “Hey Abraxas” listener while muted")
            .changed()
        {
            self.set_muted(mute);
        }
    }

    /// The microphone in the top bar: talk to Abraxas from anywhere.
    pub(crate) fn mic_button(&mut self, ui: &mut egui::Ui) {
        let k = self.ink;
        let shortcut =
            ui.input(|i| i.modifiers.command && i.modifiers.shift && i.key_pressed(egui::Key::M));
        let pill =
            |ui: &mut egui::Ui, fill: egui::Color32, edge: egui::Color32, sense: egui::Sense| {
                let (rect, response) = ui.allocate_exact_size(egui::vec2(132.0, 30.0), sense);
                ui.painter()
                    .rect(rect, 15.0, fill, egui::Stroke::new(1.0, edge));
                (rect, response)
            };
        let meter = |ui: &egui::Ui, rect: egui::Rect, level: f32, colour: egui::Color32| {
            for bar in 0..5 {
                let share = (level * 1.4 - bar as f32 * 0.18).clamp(0.12, 1.0);
                let x = rect.left() + 28.0 + bar as f32 * 5.0;
                ui.painter().rect_filled(
                    egui::Rect::from_center_size(
                        egui::pos2(x, rect.center().y),
                        egui::vec2(3.0, 4.0 + share * 14.0),
                    ),
                    1.5,
                    colour,
                );
            }
        };
        // A silent microphone is static. Its old unconditional timer redrew
        // every tab at ~16 fps, even with audio completely disabled. Keep the
        // short cadence only while polling audio or recognising voice commands.
        if self.ear.recording.is_some()
            || self.ear.hearing.is_some()
            || self.ear.listener.is_some()
            || self.ear.speaker.is_some()
            || self.ear.transcribing
        {
            ui.ctx().request_repaint_after(Duration::from_millis(80));
        }
        // Speaking: the pill says so, and a click stops it.
        if self.ear.speaker.as_ref().is_some_and(Speaker::speaking) {
            let (rect, response) = pill(
                ui,
                k.wash(crate::theme::State::Success),
                k.success(),
                egui::Sense::click(),
            );
            let t = ui.input(|i| i.time) as f32;
            meter(ui, rect, 0.4 + (t * 7.0).sin().abs() * 0.5, k.success());
            ui.painter().text(
                rect.right_center() - egui::vec2(12.0, 0.0),
                egui::Align2::RIGHT_CENTER,
                "Speaking",
                egui::FontId::proportional(12.5),
                k.ink,
            );
            if response
                .on_hover_text("Abraxas is answering aloud · say “stop” while the microphone is listening, or click to stop")
                .clicked()
            {
                if let Some(speaker) = &self.ear.speaker {
                    speaker.stop();
                }
            }
            return;
        }
        if self.ear.hearing.is_some() || self.ear.transcribing {
            let (rect, response) = pill(
                ui,
                k.wash(crate::theme::State::Info),
                k.control(),
                egui::Sense::hover(),
            );
            crate::kit::spinner_at(
                ui,
                egui::Rect::from_center_size(
                    rect.left_center() + egui::vec2(16.0, 0.0),
                    egui::vec2(14.0, 14.0),
                ),
            );
            ui.painter().text(
                rect.left_center() + egui::vec2(30.0, 0.0),
                egui::Align2::LEFT_CENTER,
                "Transcribing",
                egui::FontId::proportional(12.5),
                k.ink,
            );
            response.on_hover_text("Turning what you said into words");
            return;
        }
        if let Some(recording) = &self.ear.recording {
            let (rect, response) = pill(
                ui,
                k.wash(crate::theme::State::Accent),
                k.accent,
                egui::Sense::click(),
            );
            let t = ui.input(|i| i.time) as f32;
            ui.painter().circle_filled(
                rect.left_center() + egui::vec2(15.0, 0.0),
                4.0 + (t * 4.0).sin().abs() * 1.2,
                k.accent,
            );
            meter(ui, rect, recording.level(), k.accent);
            let secs = recording.elapsed().as_secs();
            ui.painter().text(
                rect.right_center() - egui::vec2(12.0, 0.0),
                egui::Align2::RIGHT_CENTER,
                format!("{}:{:02}", secs / 60, secs % 60),
                egui::FontId::monospace(12.0),
                k.ink,
            );
            let response = response
                .on_hover_text(
                    "Listening · click or Ctrl+Shift+M to send to Abraxas · Esc to discard",
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.ear.recording = None;
                self.notice = Some("Discarded what the microphone heard".into());
            } else if response.clicked() || shortcut {
                self.send_what_was_heard();
            }
            return;
        }
        // Woken, or in a conversation: listening without a click.
        if let Some(listener) = &self.ear.listener {
            let conversing = listener.conversing();
            if self.ear.woken || conversing {
                let (rect, response) = pill(
                    ui,
                    k.wash(crate::theme::State::Info),
                    k.focus(),
                    egui::Sense::click(),
                );
                ui.painter().circle_filled(
                    rect.left_center() + egui::vec2(15.0, 0.0),
                    4.0,
                    k.focus(),
                );
                meter(ui, rect, listener.level(), k.focus());
                ui.painter().text(
                    rect.right_center() - egui::vec2(12.0, 0.0),
                    egui::Align2::RIGHT_CENTER,
                    if self.ear.woken { "Yes?" } else { "Talking" },
                    egui::FontId::proportional(12.5),
                    k.ink,
                );
                if response
                    .on_hover_text("In conversation with Abraxas — just speak; say “that's all” or click to end")
                    .clicked()
                {
                    listener.end_conversation();
                    self.ear.woken = false;
                    self.notice = Some("Conversation ended".into());
                }
                return;
            }
        }
        let (rect, response) = ui.allocate_exact_size(egui::vec2(30.0, 30.0), egui::Sense::click());
        let hovered = response.hovered();
        ui.painter().rect(
            rect,
            15.0,
            if hovered {
                ui.visuals().widgets.hovered.weak_bg_fill
            } else {
                egui::Color32::TRANSPARENT
            },
            egui::Stroke::new(1.0, if hovered { k.ink } else { k.control() }),
        );
        crate::icons::paint(
            ui,
            crate::icons::Icon::Mic,
            egui::Rect::from_center_size(rect.center(), egui::vec2(16.0, 16.0)),
            if hovered { k.ink } else { k.mid },
        );
        let listening = self.ear.listener.is_some();
        if listening {
            // Listening for the phrase: a small blue light on the button.
            ui.painter()
                .circle_filled(rect.right_top() + egui::vec2(-5.0, 5.0), 3.0, k.focus());
        }
        let response = response
            .on_hover_text(if listening {
                "Listening for “Hey Abraxas” · click to speak now · Ctrl+Shift+M"
            } else {
                "Talk to Abraxas · Ctrl+Shift+M"
            })
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if response.clicked() || shortcut {
            if !allowed() {
                self.ear.consent = Some(Consent::Ask { wake: false });
                return;
            }
            self.start_recording();
        }
    }

    fn start_recording(&mut self) {
        match Recording::start() {
            Ok(recording) => self.ear.recording = Some(recording),
            Err(error) => self.notice = Some(format!("Microphone: {error}")),
        }
    }

    /// The window asking for the microphone, and learning "Hey Abraxas".
    pub(crate) fn ear_modal(&mut self, ctx: &egui::Context) {
        let Some(consent) = self.ear.consent.as_mut() else {
            return;
        };
        let k = self.ink;
        let _ = crate::modal_backdrop(ctx, egui::Id::new("ear-backdrop"), 110.0 / 255.0);
        let mut close = false;
        let mut then_record = false;
        let mut learnt = None;
        let mut learn = false;
        let listener_model = kaos_agent::hearing::default_model().unwrap_or_else(|| "free".into());
        egui::Window::new(match consent {
            Consent::Ask { .. } => "Use the microphone?",
            Consent::Learn { .. } => "Teach Kaos “Hey Abraxas”",
        })
        .id(egui::Id::new("ear-consent"))
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .default_width(460.0)
        .show(ctx, |ui| {
            ui.set_max_width(460.0);
            match consent {
                Consent::Ask { wake } => {
                    ui.label(egui::RichText::new("Speak to Abraxas from anywhere in Kaos. The microphone records only while its button is red, and what you say is turned into words and sent to Abraxas.").color(k.ink));
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(if listener_model == "free" {
                            "Words are recognised on this machine (free). Nothing leaves it.".to_string()
                        } else {
                            format!("Recordings are transcribed by {listener_model}; choose “free” in Settings › Microphone & voice to keep them on this machine.")
                        })
                        .size(12.5)
                        .color(k.mid),
                    );
                    ui.add_space(10.0);
                    ui.checkbox(wake, "Also turn on the “Hey Abraxas” voice command");
                    let wants_wake = *wake;
                    ui.label(
                        egui::RichText::new("The microphone then listens for the phrase, recognised on this machine from three takes of your voice. During a response it also transcribes speech to hear “stop”. After the wake phrase you can talk back and forth until you say “that's all”.")
                            .size(12.0)
                            .color(k.faint),
                    );
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if crate::kit::primary(ui, k, "Allow microphone").clicked() {
                            remember("KAOS_MIC_ALLOWED", "1");
                            if wants_wake {
                                learn = true;
                            } else {
                                close = true;
                                then_record = true;
                            }
                        }
                        if crate::kit::quiet(ui, k, "Not now").clicked() {
                            remember("KAOS_MIC_ALLOWED", "0");
                            close = true;
                        }
                    });
                }
                Consent::Learn { enrollment, error } => {
                    if enrollment.is_none() && error.is_none() {
                        match crate::wake::Enrollment::start() {
                            Ok(started) => *enrollment = Some(started),
                            Err(e) => *error = Some(e),
                        }
                    }
                    let takes = enrollment.as_ref().map_or(0, |e| e.takes.len());
                    ui.label(egui::RichText::new("Say “Hey Abraxas” three times, as you normally would, with a short pause after each.").color(k.ink));
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        for n in 0..crate::wake::TAKES {
                            let (rect, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
                            if n < takes {
                                ui.painter().circle_filled(rect.center(), 7.0, k.success());
                            } else {
                                ui.painter().circle_stroke(rect.center(), 7.0, egui::Stroke::new(1.5, k.control()));
                            }
                        }
                        ui.add_space(10.0);
                        if let Some(enrollment) = enrollment.as_ref() {
                            let (rect, _) = ui.allocate_exact_size(egui::vec2(160.0, 8.0), egui::Sense::hover());
                            ui.painter().rect_filled(rect, 4.0, k.rule);
                            ui.painter().rect_filled(
                                egui::Rect::from_min_size(rect.min, egui::vec2(rect.width() * enrollment.level(), rect.height())),
                                4.0,
                                k.focus(),
                            );
                        }
                    });
                    if let Some(enrollment) = enrollment.as_mut() {
                        match enrollment.poll() {
                            Some(Ok(voice)) => learnt = Some(voice),
                            Some(Err(e)) => *error = Some(e),
                            None => {}
                        }
                    }
                    if let Some(message) = error.clone() {
                        ui.add_space(6.0);
                        ui.colored_label(k.danger, message);
                    }
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if error.is_some() && crate::kit::primary(ui, k, "Try again").clicked() {
                            *enrollment = None;
                            *error = None;
                        }
                        if crate::kit::quiet(ui, k, "Cancel").clicked() {
                            close = true;
                            self.ear.wake_blocked = true;
                        }
                    });
                }
            }
        });
        ctx.request_repaint_after(Duration::from_millis(50));
        if learn {
            self.ear.consent = Some(Consent::Learn {
                enrollment: None,
                error: None,
            });
        }
        if let Some(voice) = learnt {
            match voice.save() {
                Ok(()) => {
                    remember("KAOS_WAKE", "1");
                    self.ear.wake_blocked = false;
                    self.ear.checked = None;
                    self.notice = Some("“Hey Abraxas” is on — say it any time".into());
                }
                Err(error) => self.notice = Some(error),
            }
            close = true;
        }
        if close {
            self.ear.consent = None;
        }
        if then_record {
            self.start_recording();
        }
    }

    /// Keep the microphone and the voice honest between frames.
    pub(crate) fn poll_ear(&mut self) {
        // Settings and the header control share one value. Apply changes
        // without writing back over a saved preference or launch override.
        let mute = kaos_core::config::enabled("KAOS_VOICE_MUTE");
        if self.ear.mute != Some(mute) {
            self.apply_mute(mute);
        }
        if let Some(recording) = &self.ear.recording {
            if let Some(error) = recording.failure() {
                self.ear.recording = None;
                self.notice = Some(format!("Microphone: {error}"));
            } else if recording.elapsed() >= LONGEST {
                self.send_what_was_heard();
            }
        }
        let responding = self.abraxas.as_deref().is_some_and(|a| a.abraxas_active())
            || self.ear.speaker.as_ref().is_some_and(Speaker::speaking)
            || self.tabs.active().is_some_and(|pane|
                matches!(pane, crate::Pane::Chat(chat) if self.actions.session_active(&chat.session.id)));
        if responding && self.ear.recording.is_some() {
            let recording = self.ear.recording.as_ref().unwrap();
            if self
                .ear
                .interruption
                .get_or_insert_with(ManualInterrupt::new)
                .poll(recording)
            {
                self.stop_voice_response();
            }
        } else {
            self.ear.interruption = None;
        }
        self.keep_the_voice_command();
        // Words back from a click-to-talk recording.
        if let Some(result) = self
            .ear
            .hearing
            .as_ref()
            .and_then(|(r, _)| r.try_recv().ok())
        {
            self.ear.hearing = None;
            match result {
                Ok(said) => self.say_to_abraxas(said),
                Err(error) => self.notice = Some(format!("Microphone: {error}")),
            }
        }
        // What the voice command heard.
        let events: Vec<crate::wake::Event> = self
            .ear
            .listener
            .as_ref()
            .map(|l| l.events.try_iter().collect())
            .unwrap_or_default();
        for event in events {
            match event {
                crate::wake::Event::Woken => {
                    self.ear.woken = true;
                    let muted = *self
                        .ear
                        .mute
                        .get_or_insert_with(|| kaos_core::config::enabled("KAOS_VOICE_MUTE"));
                    if !muted && kaos_agent::speaking::model() != "off" {
                        self.ear.speaker = Some(Speaker::greet_wake());
                    }
                }
                crate::wake::Event::Transcribing => self.ear.transcribing = true,
                crate::wake::Event::Said(said) => {
                    self.ear.woken = false;
                    self.ear.transcribing = false;
                    self.say_to_abraxas(said);
                }
                crate::wake::Event::Stop => {
                    self.stop_voice_response();
                    break;
                }
                crate::wake::Event::Ended(why) => {
                    self.ear.woken = false;
                    self.ear.transcribing = false;
                    self.notice = Some(format!("Conversation with Abraxas ended — {why}"));
                }
                crate::wake::Event::Failed(error) => {
                    self.ear.transcribing = false;
                    self.notice = Some(format!("Voice command: {error}"));
                }
            }
        }
        let active = self.abraxas.as_deref().is_some_and(|a| a.abraxas_active());
        let speaking = self.ear.speaker.as_ref().is_some_and(Speaker::speaking);
        let chat_active = self.tabs.active().is_some_and(|pane| {
            matches!(pane, crate::Pane::Chat(chat) if self.actions.session_active(&chat.session.id))
        });
        if let Some(listener) = &self.ear.listener {
            // Keep accepting stop during playback, but discard other speech
            // so the spoken response cannot become a follow-up request.
            if active {
                listener.keep_open();
            }
            listener.interrupt_only.store(
                speaking || ((active || chat_active) && !listener.conversing()),
                Ordering::Relaxed,
            );
            listener.held.store(
                self.ear.recording.is_some() || self.ear.consent.is_some(),
                Ordering::Relaxed,
            );
        }
        if let Some(error) = self.ear.speaker.as_ref().and_then(Speaker::failure) {
            self.notice = Some(format!("Voice: {error}"));
        }
        if !speaking && self.ear.speaker.is_some() {
            self.ear.speaker = None;
            // After speaking, the conversation's quiet counts from now.
            if let Some(listener) = &self.ear.listener {
                listener.keep_open();
            }
        }
        // Progress while the turn works, narrated as it lands. Only the turn
        // the voice asked for is narrated: a typed request keeps its progress
        // on screen, where it was always visible. The final answer is spoken
        // below, once the last paragraph has had its turn.
        if let Some(from) = self.ear.reply_after {
            let updates = self.abraxas.as_deref().map_or(0, |a| a.updates_count());
            let fresh = updates > self.ear.progress_said;
            // The turn is over and nothing more is owed: the answer was
            // already taken (or there was none), so stop watching progress.
            let settled = !fresh
                && !active
                && !speaking
                && self
                    .abraxas
                    .as_deref()
                    .and_then(|a| a.answer_after(from))
                    .is_none();
            if settled {
                self.ear.reply_after = None;
                self.ear.progress_said = 0;
            }
            if fresh && !speaking {
                if let Some(text) = self
                    .abraxas
                    .as_deref()
                    .and_then(|a| a.update_after(self.ear.progress_said))
                    .and_then(|line| crate::progress::narration(&line))
                {
                    self.ear.progress_said = updates;
                    let muted = *self
                        .ear
                        .mute
                        .get_or_insert_with(|| kaos_core::config::enabled("KAOS_VOICE_MUTE"));
                    if !muted && kaos_agent::speaking::model() != "off" {
                        let said = kaos_agent::speaking::speakable(&text);
                        if !said.is_empty() {
                            self.ear.speaker = Some(Speaker::say(said));
                        }
                    }
                } else {
                    // Unreadable or already-seen line: skip it for good.
                    self.ear.progress_said = updates;
                }
            }
        }
        // The answer to what was said, read aloud.
        if let (Some(from), false, false) = (self.ear.reply_after, active, speaking) {
            if let Some(answer) = self.abraxas.as_deref().and_then(|a| a.answer_after(from)) {
                self.ear.reply_after = None;
                let muted = *self
                    .ear
                    .mute
                    .get_or_insert_with(|| kaos_core::config::enabled("KAOS_VOICE_MUTE"));
                if !muted && kaos_agent::speaking::model() != "off" {
                    let text = kaos_agent::speaking::speakable(&answer);
                    if !text.is_empty() {
                        self.ear.speaker = Some(Speaker::say(text));
                    }
                }
            }
        }
    }

    /// The voice command follows its setting: on, with the phrase learnt,
    /// the listener runs; on without it, the phrase is asked for; off, it
    /// stops. Looked at every couple of seconds, so Settings can switch it.
    fn keep_the_voice_command(&mut self) {
        if self
            .ear
            .checked
            .is_some_and(|at| at.elapsed() < Duration::from_secs(2))
        {
            return;
        }
        self.ear.checked = Some(Instant::now());
        let muted = *self
            .ear
            .mute
            .get_or_insert_with(|| kaos_core::config::enabled("KAOS_VOICE_MUTE"));
        let wanted =
            voice_command_wanted(kaos_core::config::enabled("KAOS_WAKE"), allowed(), muted);
        if !wanted {
            self.ear.listener = None;
            self.ear.wake_blocked = false;
            self.ear.woken = false;
            return;
        }
        if self.ear.listener.is_some() || self.ear.consent.is_some() || self.ear.wake_blocked {
            return;
        }
        match crate::wake::Voice::load() {
            Some(voice) => match crate::wake::Listener::start(voice) {
                Ok(listener) => self.ear.listener = Some(listener),
                Err(error) => {
                    self.ear.wake_blocked = true;
                    self.notice = Some(format!("Voice command: {error}"));
                }
            },
            None => {
                self.ear.consent = Some(Consent::Learn {
                    enrollment: None,
                    error: None,
                })
            }
        }
    }

    /// Hand what was said to Abraxas, and wait to read its answer aloud.
    fn say_to_abraxas(&mut self, said: String) {
        if crate::wake::is_stop(&said) {
            self.stop_voice_response();
            return;
        }
        match self.abraxas.as_deref_mut() {
            Some(abraxas) => {
                self.ear.reply_after = Some(abraxas.said_count());
                self.ear.progress_said = 0;
                abraxas.hear(said.clone());
                let shown: String = said.chars().take(90).collect();
                let more = if shown.len() < said.len() { "…" } else { "" };
                self.notice = Some(format!("Heard “{shown}{more}” — Abraxas is answering"));
            }
            None => self.notice = Some(format!("Heard “{said}”, but Abraxas is not awake")),
        }
    }

    /// Spoken stop is an explicit interruption, not a chat turn or a request
    /// for another confirmation. The response being addressed is stopped
    /// completely — the voice reading it and the answer still being written —
    /// and a notice confirms the microphone is yours again. The stop is
    /// never answered aloud: once stopped, nothing starts speaking again.
    fn stop_voice_response(&mut self) {
        let voice_owned = self.ear.reply_after.is_some() || self.ear.speaker.is_some();
        let had_work = voice_owned
            || self.abraxas.as_deref().is_some_and(|a| a.abraxas_active())
            || self.tabs.active().is_some_and(|pane| {
                matches!(pane, crate::Pane::Chat(chat) if self.actions.session_active(&chat.session.id))
            });
        if let Some(speaker) = self.ear.speaker.take() {
            speaker.stop();
        }
        self.ear.reply_after = None;
        self.ear.progress_said = 0;
        self.ear.hearing = None;
        self.ear.recording = None;
        self.ear.interruption = None;
        self.ear.woken = false;
        self.ear.transcribing = false;
        let session = if !voice_owned {
            self.tabs.active().and_then(|pane| match pane {
                crate::Pane::Chat(chat) => Some(chat.session.id.clone()),
                _ => None,
            })
        } else {
            None
        };
        let stopped_chat = session.as_deref().is_some_and(|session| {
            let stopped = self.actions.cancel_session(session, &self.cwd);
            if let Some(chat) = self.chat_pane_mut(session) {
                chat.queued.clear();
            }
            stopped
        });
        if !stopped_chat {
            if let Some(abraxas) = self.abraxas.as_deref_mut().filter(|a| a.abraxas_active()) {
                abraxas.stop_abraxas();
            }
        }
        if let Some(listener) = &self.ear.listener {
            listener.interrupt_only.store(false, Ordering::Relaxed);
            listener.keep_open();
        }
        // The stop is acknowledged on screen only — never aloud. A stop that
        // silenced a response must not start speaking again, even to say so.
        self.notice = Some(if had_work {
            "Stopped the response. The microphone is still available.".into()
        } else {
            "Nothing was speaking. The microphone is still available.".into()
        });
    }

    /// Stop listening and turn what was heard into words, off the frame.
    fn send_what_was_heard(&mut self) {
        self.ear.interruption = None;
        let Some(recording) = self.ear.recording.take() else {
            return;
        };
        let samples = recording.finish();
        if samples.len() < SHORTEST || !voiced(&samples) {
            self.notice = Some("The microphone heard nothing to send".into());
            return;
        }
        let (send, receive) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = send.send(kaos_agent::hearing::transcribe(&wav(&samples)));
        });
        self.ear.hearing = Some((receive, Instant::now()));
    }
}

#[cfg(test)]
mod stress {
    use super::*;

    /// What the app does at once, many times over: the voice command's
    /// listener streaming, Abraxas's answers played, the microphone button
    /// recording, speech synthesised. Plays silence and keeps nothing it
    /// hears. Run with `--ignored`; a native fault kills the test process.
    #[test]
    #[ignore]
    fn the_audio_paths_run_together() {
        let (listener, heard) = Recording::stream().expect("the listener opens");
        let drain = std::thread::spawn(move || heard.iter().take(400).count());
        let players: Vec<_> = (0..3)
            .map(|_| {
                std::thread::spawn(|| {
                    for _ in 0..20 {
                        play(&vec![0; RATE as usize / 10], RATE, &AtomicBool::new(false))
                            .expect("the speakers open");
                    }
                })
            })
            .collect();
        let recorders: Vec<_> = (0..3)
            .map(|_| {
                std::thread::spawn(|| {
                    for _ in 0..20 {
                        let recording = Recording::start().expect("the microphone opens");
                        std::thread::sleep(Duration::from_millis(30));
                        drop(recording.finish());
                    }
                })
            })
            .collect();
        let voices: Vec<_> = (0..2)
            .map(|_| {
                std::thread::spawn(|| {
                    for _ in 0..10 {
                        let _ = kaos_agent::speaking::synthesize("testing one two three");
                    }
                })
            })
            .collect();
        for thread in players.into_iter().chain(recorders).chain(voices) {
            thread.join().expect("no audio thread panicked");
        }
        drop(listener);
        let _ = drain.join();
    }
}

#[cfg(test)]
mod live {
    /// Records the default input for KAOS_MIC_SECONDS and writes it to
    /// KAOS_MIC_OUT as WAV. Run with `--ignored`.
    #[test]
    #[ignore]
    fn record_to_a_file() {
        let seconds: u64 = std::env::var("KAOS_MIC_SECONDS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(5);
        let out = std::env::var("KAOS_MIC_OUT").expect("KAOS_MIC_OUT names a file");
        let recording = super::Recording::start().expect("the microphone opens");
        std::thread::sleep(std::time::Duration::from_secs(seconds));
        let samples = recording.finish();
        println!(
            "level {:.3} over {} samples",
            super::loudness(&samples),
            samples.len()
        );
        std::fs::write(out, super::wav(&samples)).unwrap();
    }
}

#[cfg(test)]
mod shots {
    use super::*;

    /// The top bar while listening and while transcribing, rendered when
    /// KAOS_SKY_SHOTS names a directory.
    #[test]
    fn microphone_shots() {
        let Some(dir) = std::env::var_os("KAOS_SKY_SHOTS") else {
            return;
        };
        let dir = std::path::PathBuf::from(dir).join("mic");
        std::fs::create_dir_all(&dir).unwrap();
        for (name, consent) in [
            ("ask", Consent::Ask { wake: true }),
            (
                "learn",
                Consent::Learn {
                    enrollment: None,
                    error: None,
                },
            ),
        ] {
            let ink = crate::Ink::in_mode(true);
            let ctx = crate::test_context();
            crate::theme::install_theme(&ctx, ink);
            crate::theme::install_fonts(&ctx);
            let mut editor = crate::Editor::new(kaos_core::visual::Mandala::new());
            editor.ink = ink;
            editor.ear.consent = Some(consent);
            let mut atlas = crate::multiverse::shot::Atlas::default();
            for n in 0..6 {
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1100.0, 700.0),
                        )),
                        time: Some(1.0 + n as f64 * 0.1),
                        ..Default::default()
                    },
                    |ctx| editor.frame(ctx),
                );
                atlas.absorb(&output);
                if n == 5 {
                    crate::multiverse::shot::rasterise(&ctx, output, ink, &atlas)
                        .save_png(dir.join(format!("{name}.png")))
                        .unwrap();
                }
            }
            editor.ear.consent = None;
        }
        for (name, listening) in [("listening", true), ("transcribing", false)] {
            let ink = crate::Ink::in_mode(true);
            let ctx = crate::test_context();
            crate::theme::install_theme(&ctx, ink);
            crate::theme::install_fonts(&ctx);
            let mut editor = crate::Editor::new(kaos_core::visual::Mandala::new());
            editor.ink = ink;
            if listening {
                editor.ear.recording = Some(Recording {
                    samples: Arc::default(),
                    stop: Arc::default(),
                    level: Arc::new(AtomicU32::new(0.7f32.to_bits())),
                    failed: Arc::default(),
                    thread: None,
                    began: Instant::now() - Duration::from_secs(7),
                });
            } else {
                let (_send, receive) = std::sync::mpsc::channel();
                std::mem::forget(_send);
                editor.ear.hearing = Some((receive, Instant::now()));
            }
            let mut atlas = crate::multiverse::shot::Atlas::default();
            for n in 0..4 {
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1440.0, 200.0),
                        )),
                        time: Some(1.0 + n as f64 * 0.1),
                        ..Default::default()
                    },
                    |ctx| editor.frame(ctx),
                );
                atlas.absorb(&output);
                if n == 3 {
                    crate::multiverse::shot::rasterise(&ctx, output, ink, &atlas)
                        .save_png(dir.join(format!("{name}.png")))
                        .unwrap();
                }
            }
            editor.ear.recording = None;
        }
    }
}
