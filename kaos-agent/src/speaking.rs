//! Words into speech: Abraxas's answers, read aloud.
//!
//! `KAOS_TTS_MODEL` picks the voice:
//!
//! - `free` (the default) — espeak-ng, the system's own speech synthesiser,
//!   opened while running: no key, no cost, nothing leaves the machine;
//! - `openai:<model>` — OpenAI's speech endpoint (`tts-1`,
//!   `gpt-4o-mini-tts`), a far more natural voice, with an OpenAI key;
//! - `off` — say nothing.
//!
//! What comes back is 16-bit mono PCM and its rate, for the app to play.

use std::ffi::{c_char, c_int, c_uint, c_void, CString};
use std::sync::Mutex;

/// Speech: its samples and the rate they play at.
pub struct Speech {
    pub samples: Vec<i16>,
    pub rate: u32,
}

/// The voice in use.
#[must_use]
pub fn model() -> String {
    kaos_core::config::setting("KAOS_TTS_MODEL").unwrap_or_else(|| "free".into())
}

/// `text`, spoken.
///
/// # Errors
///
/// When speech is off, or the voice cannot be reached.
pub fn synthesize(text: &str) -> Result<Speech, String> {
    let model = model();
    match model.split_once(':') {
        _ if model == "off" => Err("speech is off".into()),
        _ if model == "free" => espeak(text),
        Some(("openai", name)) => openai(name, text),
        _ => Err(format!("no voice {model:?}; try free, openai:tts-1 or off")),
    }
}

/// espeak-ng speaks one thing at a time, and hands its sound back through a
/// callback with nowhere to put it but here.
static HEARD: Mutex<Vec<i16>> = Mutex::new(Vec::new());
static ESPEAK: Mutex<Option<Result<Espeak, String>>> = Mutex::new(None);

struct Espeak {
    rate: u32,
    synth: unsafe extern "C" fn(
        *const c_void,
        usize,
        c_uint,
        c_int,
        c_uint,
        c_uint,
        *mut c_uint,
        *mut c_void,
    ) -> c_int,
    _library: kaos_core::native::Library,
}

unsafe extern "C" fn collect(wav: *mut i16, count: c_int, _events: *mut c_void) -> c_int {
    if !wav.is_null() && count > 0 {
        let samples = std::slice::from_raw_parts(wav, count as usize);
        HEARD
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .extend_from_slice(samples);
    }
    0
}

fn open_espeak() -> Result<Espeak, String> {
    let library = kaos_core::native::Library::open(&[
        "libespeak-ng.so.1",
        "libespeak-ng.so",
        "libespeak-ng.1.dylib",
        "libespeak-ng.dylib",
        "/opt/homebrew/lib/libespeak-ng.dylib",
    ])
    .map_err(|e| format!("the free voice needs espeak-ng ({e})"))?;
    type Initialize = unsafe extern "C" fn(c_int, c_int, *const c_char, c_int) -> c_int;
    type Callback = unsafe extern "C" fn(*mut i16, c_int, *mut c_void) -> c_int;
    type SetCallback = unsafe extern "C" fn(Callback);
    type SetVoice = unsafe extern "C" fn(*const c_char) -> c_int;
    type SetParameter = unsafe extern "C" fn(c_int, c_int, c_int) -> c_int;
    // SAFETY: espeak-ng's own signatures (speak_lib.h).
    unsafe {
        let initialize = library.get::<Initialize>("espeak_Initialize")?;
        const SYNCHRONOUS: c_int = 2;
        let rate = initialize(SYNCHRONOUS, 0, std::ptr::null(), 0);
        if rate <= 0 {
            return Err("espeak-ng would not start".into());
        }
        library.get::<SetCallback>("espeak_SetSynthCallback")?(collect);
        let voice = CString::new("en-us").unwrap_or_default();
        library.get::<SetVoice>("espeak_SetVoiceByName")?(voice.as_ptr());
        const RATE: c_int = 1;
        library.get::<SetParameter>("espeak_SetParameter")?(RATE, 172, 0);
        Ok(Espeak {
            rate: rate as u32,
            synth: library.get("espeak_Synth")?,
            _library: library,
        })
    }
}

fn espeak(text: &str) -> Result<Speech, String> {
    let mut engine = ESPEAK.lock().unwrap_or_else(|p| p.into_inner());
    let engine = engine.get_or_insert_with(open_espeak);
    let engine = engine.as_ref().map_err(Clone::clone)?;
    HEARD.lock().unwrap_or_else(|p| p.into_inner()).clear();
    let words = CString::new(text.replace('\0', " ")).unwrap_or_default();
    const CHARACTER: c_int = 1;
    const UTF8: c_uint = 1;
    // SAFETY: synchronous mode: the call returns once all sound has been
    // handed to `collect`, under the engine lock held above.
    let code = unsafe {
        (engine.synth)(
            words.as_ptr().cast(),
            words.as_bytes_with_nul().len(),
            0,
            CHARACTER,
            0,
            UTF8,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if code != 0 {
        return Err(format!("espeak-ng could not speak it (error {code})"));
    }
    Ok(Speech {
        samples: std::mem::take(&mut *HEARD.lock().unwrap_or_else(|p| p.into_inner())),
        rate: engine.rate,
    })
}

#[cfg(feature = "api")]
fn openai(model: &str, text: &str) -> Result<Speech, String> {
    let key =
        std::env::var("OPENAI_API_KEY").map_err(|_| "OPENAI_API_KEY is not set".to_string())?;
    let base = kaos_core::config::setting("OPENAI_BASE_URL")
        .unwrap_or_else(|| "https://api.openai.com".into());
    let response = ureq::post(&format!("{}/v1/audio/speech", base.trim_end_matches('/')))
        .timeout(std::time::Duration::from_secs(60))
        .set("Authorization", &format!("Bearer {key}"))
        .send_json(serde_json::json!({
            "model": model, "input": text, "voice": "alloy", "response_format": "pcm",
        }))
        .map_err(|error| format!("the voice could not be reached: {error}"))?;
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut response.into_reader(), &mut bytes)
        .map_err(|e| e.to_string())?;
    Ok(Speech {
        samples: bytes
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
            .collect(),
        // OpenAI's raw PCM is 24 kHz, 16-bit, mono.
        rate: 24_000,
    })
}

#[cfg(not(feature = "api"))]
fn openai(_: &str, _: &str) -> Result<Speech, String> {
    Err("built without the `api` feature: only the free voice".into())
}

/// An answer as it should sound: the prose read, the pictures and code
/// mentioned rather than spelled out, and short enough to listen to.
#[must_use]
pub fn speakable(answer: &str) -> String {
    let mut said = Vec::new();
    let mut fence: Option<String> = None;
    let mut mentioned_table = false;
    for line in answer.lines() {
        let line = line.trim();
        if let Some(lang) = line.strip_prefix("```") {
            match fence.take() {
                Some(kind) => {
                    said.push(match kind.as_str() {
                        "chart" | "bar" | "line" => "I've drawn a chart.".to_string(),
                        "flow" | "graph" | "mermaid" => "I've drawn a diagram.".to_string(),
                        "tree" => "There's an outline on screen.".to_string(),
                        "progress" => "Progress is on screen.".to_string(),
                        "rebis" => "The ritual is on screen for you to review.".to_string(),
                        _ => "The code is on screen.".to_string(),
                    });
                }
                None => fence = Some(lang.trim().to_lowercase()),
            }
            continue;
        }
        if fence.is_some() || line.is_empty() || matches!(line, "---" | "***") {
            continue;
        }
        if line.starts_with('|') {
            if !mentioned_table {
                said.push("There's a table on screen.".into());
                mentioned_table = true;
            }
            continue;
        }
        let line = line
            .trim_start_matches('#')
            .trim_start_matches(['-', '*', '>', '+'])
            .trim_start()
            .trim_start_matches("[!NOTE]")
            .trim_start_matches("[!WARNING]")
            .trim_start_matches("[ ] ")
            .trim_start_matches("[x] ")
            .trim();
        let mut plain = String::new();
        let mut rest = line;
        while let Some(start) = rest.find('[') {
            match rest[start..].find("](").and_then(|mid| {
                rest[start + mid..]
                    .find(')')
                    .map(|end| (mid, start + mid + end))
            }) {
                Some((mid, end)) => {
                    plain.push_str(&rest[..start]);
                    plain.push_str(&rest[start + 1..start + mid]);
                    rest = &rest[end + 1..];
                }
                None => break,
            }
        }
        plain.push_str(rest);
        let plain: String = plain.chars().filter(|c| !"*_`~".contains(*c)).collect();
        if !plain.trim().is_empty() {
            said.push(plain.trim().to_string());
        }
    }
    // A minute of listening, at most, ending at a sentence.
    let mut out = String::new();
    for part in said {
        if out.len() + part.len() > 700 {
            if out.is_empty() {
                let cut: String = part.chars().take(700).collect();
                let end = cut.rfind(". ").map_or(cut.len(), |i| i + 1);
                out.push_str(&cut[..end]);
            }
            out.push_str(" The rest is on screen.");
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&part);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_read_as_speech() {
        let answer = "## Spend\n\nOrigin spent **most** — see [the docs](https://x.y).\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n```chart\nA: 1\n```\n\n- [x] done\n\n```rust\nfn x() {}\n```";
        assert_eq!(
            speakable(answer),
            "Spend Origin spent most — see the docs. There's a table on screen. I've drawn a chart. done The code is on screen."
        );
    }

    /// Speaks with the free voice. Run with `--ignored`.
    #[test]
    #[ignore]
    fn the_free_voice_speaks() {
        let speech = espeak("Hello, I am Abraxas.").expect("spoken");
        println!("{} samples at {} Hz", speech.samples.len(), speech.rate);
        assert!(speech.samples.len() > speech.rate as usize / 2);
    }
}
