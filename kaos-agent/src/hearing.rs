//! Speech into words: what the microphone heard, as the text Abraxas reads.
//!
//! One call, over the HTTP client Kaos already has. `KAOS_STT_MODEL` picks
//! who listens, as a provider selector:
//!
//! - `openrouter:<model>` — any OpenRouter model that takes audio, sent the
//!   recording as an `input_audio` part and asked for the words alone
//!   (Gemini Flash by default: cheap, fast and good at dictation);
//! - `openai:<model>` — OpenAI's transcription endpoint (`whisper-1`,
//!   `gpt-4o-mini-transcribe`).
//!
//! - `free` — on this machine, with no key and no cost: CMU PocketSphinx,
//!   the system's own speech recogniser, opened while running (less
//!   accurate than the hosted models, and English only).
//!
//! `auto` (or unset) is OpenRouter's default when that key is present, else
//! OpenAI's `whisper-1` when that one is, else `free`.

use std::time::Duration;

/// Who listens when nothing says otherwise, given the keys at hand.
#[must_use]
pub fn default_model() -> Option<String> {
    kaos_core::config::setting("KAOS_STT_MODEL")
        .filter(|model| model != "auto")
        .or_else(|| {
            Some(if std::env::var("OPENROUTER_API_KEY").is_ok() {
                "openrouter:google/gemini-2.5-flash".into()
            } else if std::env::var("OPENAI_API_KEY").is_ok() {
                "openai:whisper-1".into()
            } else {
                "free".into()
            })
        })
}

/// What was said in `wav` (16 kHz mono PCM), as text.
///
/// # Errors
///
/// When no listener is configured or reachable, or it answers with nothing.
pub fn transcribe(wav: &[u8]) -> Result<String, String> {
    let model = default_model().ok_or(
        "nothing to transcribe with: set OPENROUTER_API_KEY or OPENAI_API_KEY, or KAOS_STT_MODEL",
    )?;
    if model == "free" {
        let text = clean(&local::transcribe(wav)?);
        return if text.is_empty() {
            Err("nothing was heard".into())
        } else {
            Ok(text)
        };
    }
    let (provider, name) = model
        .split_once(':')
        .ok_or_else(|| format!("KAOS_STT_MODEL wants provider:model, not {model:?}"))?;
    let timeout = Duration::from_secs(120);
    let text = match provider {
        "openrouter" => openrouter(name, wav, timeout)?,
        "openai" => openai(name, wav, timeout)?,
        other => return Err(format!("no transcription through {other:?} yet")),
    };
    let text = clean(&text);
    if text.is_empty() {
        Err("nothing was heard".into())
    } else {
        Ok(text)
    }
}

/// What the listener said, without the wrapping a chat model likes to add.
fn clean(text: &str) -> String {
    let text = text.trim();
    let text = text
        .strip_prefix("Transcript:")
        .or_else(|| text.strip_prefix("Transcription:"))
        .unwrap_or(text)
        .trim();
    text.trim_matches(|c| c == '"' || c == '\u{201c}' || c == '\u{201d}')
        .trim()
        .to_string()
}

#[cfg(feature = "api")]
fn openrouter(model: &str, wav: &[u8], timeout: Duration) -> Result<String, String> {
    use base64::Engine;
    let key = std::env::var("OPENROUTER_API_KEY")
        .map_err(|_| "OPENROUTER_API_KEY is not set".to_string())?;
    let base = kaos_core::config::setting("OPENROUTER_BASE_URL")
        .unwrap_or_else(|| "https://openrouter.ai/api".into());
    let audio = base64::engine::general_purpose::STANDARD.encode(wav);
    let body = serde_json::json!({
        "model": model,
        "messages": [{
            "role": "user",
            "content": [
                // Measured: the plain ask transcribes verbatim; a longer
                // instruction about format made Gemini drop or rewrite words.
                {"type": "text", "text": "Transcribe this audio."},
                {"type": "input_audio", "input_audio": {"data": audio, "format": "wav"}},
            ],
        }],
        "temperature": 0,
    });
    let response = ureq::post(&format!(
        "{}/v1/chat/completions",
        base.trim_end_matches('/')
    ))
    .timeout(timeout)
    .set("Authorization", &format!("Bearer {key}"))
    .set("Content-Type", "application/json")
    .send_json(body)
    .map_err(describe)?;
    let value: serde_json::Value = response.into_json().map_err(|e| e.to_string())?;
    // The listener is billed like any other call: same reader as the chat
    // wires, so the prompt, the reply and any prefix-cache discount land in
    // the counter instead of vanishing into an unmeasured side channel.
    crate::provider::record_openai_usage(&value);
    if value["choices"][0]["message"].is_object() {
        // A null content is the listener hearing nothing.
        Ok(value["choices"][0]["message"]["content"]
            .as_str()
            .unwrap_or_default()
            .to_string())
    } else {
        Err(format!("the listener answered oddly: {value}"))
    }
}

#[cfg(feature = "api")]
fn openai(model: &str, wav: &[u8], timeout: Duration) -> Result<String, String> {
    let key =
        std::env::var("OPENAI_API_KEY").map_err(|_| "OPENAI_API_KEY is not set".to_string())?;
    let base = kaos_core::config::setting("OPENAI_BASE_URL")
        .unwrap_or_else(|| "https://api.openai.com".into());
    // A multipart form, by hand: three fields, one of them the file.
    let boundary = format!("kaos-{}", std::process::id());
    let mut body = Vec::with_capacity(wav.len() + 512);
    for (name, value) in [("model", model), ("response_format", "text")] {
        body.extend_from_slice(
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n")
                .as_bytes(),
        );
    }
    body.extend_from_slice(
        format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"speech.wav\"\r\nContent-Type: audio/wav\r\n\r\n")
            .as_bytes(),
    );
    body.extend_from_slice(wav);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let response = ureq::post(&format!(
        "{}/v1/audio/transcriptions",
        base.trim_end_matches('/')
    ))
    .timeout(timeout)
    .set("Authorization", &format!("Bearer {key}"))
    .set(
        "Content-Type",
        &format!("multipart/form-data; boundary={boundary}"),
    )
    .send_bytes(&body)
    .map_err(describe)?;
    response.into_string().map_err(|e| e.to_string())
}

#[cfg(feature = "api")]
fn describe(error: ureq::Error) -> String {
    match error {
        ureq::Error::Status(code, response) => {
            let body = response.into_string().unwrap_or_default();
            format!(
                "the listener refused ({code}): {}",
                body.chars().take(300).collect::<String>()
            )
        }
        other => format!("could not reach the listener: {other}"),
    }
}

#[cfg(not(feature = "api"))]
fn openrouter(_: &str, _: &[u8], _: Duration) -> Result<String, String> {
    Err("built without the `api` feature: no transcription".into())
}

#[cfg(not(feature = "api"))]
fn openai(_: &str, _: &[u8], _: Duration) -> Result<String, String> {
    Err("built without the `api` feature: no transcription".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chat_models_wrapping_is_taken_off() {
        assert_eq!(clean("  \"Open the runs tab.\"\n"), "Open the runs tab.");
        assert_eq!(clean("Transcript: hello there"), "hello there");
        assert_eq!(clean("   "), "");
    }
}

#[cfg(test)]
mod free {
    /// Recognises the WAV named by KAOS_STT_SAMPLE (16 kHz mono) on this
    /// machine. Run with `--ignored --nocapture`.
    #[test]
    #[ignore]
    fn a_recording_becomes_words_for_free() {
        let path = std::env::var("KAOS_STT_SAMPLE").expect("KAOS_STT_SAMPLE names a WAV");
        let said = super::local::transcribe(&std::fs::read(path).unwrap()).expect("recognised");
        println!("heard: {said}");
        assert!(!said.is_empty());
    }
}

#[cfg(all(test, feature = "api"))]
mod live {
    /// Transcribes the WAV named by KAOS_STT_SAMPLE with the configured
    /// listener. Run with `--ignored --nocapture`; it spends a fraction of a
    /// cent.
    #[test]
    #[ignore]
    fn a_recording_becomes_words() {
        let path = std::env::var("KAOS_STT_SAMPLE").expect("KAOS_STT_SAMPLE names a WAV");
        let wav = std::fs::read(path).unwrap();
        let said = super::transcribe(&wav).expect("transcribed");
        println!("heard: {said}");
        assert!(said.to_lowercase().contains("run"), "{said}");
    }
}

/// Free, on this machine: CMU PocketSphinx, opened while running.
mod local {
    use kaos_core::native::{text, Library};
    use std::ffi::{c_char, c_int, c_void, CString};
    use std::sync::{Mutex, OnceLock};

    /// Where the English model is kept by the system's packages.
    const MODELS: &[&str] = &[
        "/usr/share/pocketsphinx/model/en-us",
        "/usr/local/share/pocketsphinx/model/en-us",
        "/opt/homebrew/share/pocketsphinx/model/en-us",
    ];

    struct Decoder {
        decoder: *mut c_void,
        start: unsafe extern "C" fn(*mut c_void) -> c_int,
        process: unsafe extern "C" fn(*mut c_void, *const i16, usize, c_int, c_int) -> c_int,
        end: unsafe extern "C" fn(*mut c_void) -> c_int,
        hypothesis: unsafe extern "C" fn(*mut c_void, *mut i32) -> *const c_char,
        _libraries: (Library, Library),
    }

    // Used only under the mutex below.
    unsafe impl Send for Decoder {}

    /// The decoder, made once: loading its language model takes a second.
    fn decoder() -> Result<&'static Mutex<Decoder>, String> {
        static DECODER: OnceLock<Result<Mutex<Decoder>, String>> = OnceLock::new();
        DECODER
            .get_or_init(|| open().map(Mutex::new))
            .as_ref()
            .map_err(Clone::clone)
    }

    fn open() -> Result<Decoder, String> {
        let base = Library::open(&[
            "libsphinxbase.so.3",
            "libsphinxbase.so",
            "libsphinxbase.3.dylib",
            "libsphinxbase.dylib",
        ])
        .map_err(|e| format!("free transcription needs PocketSphinx (sphinxbase: {e})"))?;
        let sphinx = Library::open(&[
            "libpocketsphinx.so.3",
            "libpocketsphinx.so",
            "libpocketsphinx.3.dylib",
            "libpocketsphinx.dylib",
        ])
        .map_err(|e| format!("free transcription needs PocketSphinx ({e})"))?;
        let model = MODELS
            .iter()
            .map(std::path::Path::new)
            .find(|dir| dir.join("en-us").is_dir())
            .ok_or("free transcription needs PocketSphinx's English model (pocketsphinx-en-us)")?;
        type Args = unsafe extern "C" fn() -> *const c_void;
        type Parse = unsafe extern "C" fn(
            *mut c_void,
            *const c_void,
            i32,
            *mut *mut c_char,
            i32,
        ) -> *mut c_void;
        type Init = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
        // SAFETY: PocketSphinx 5's own signatures (pocketsphinx.h, cmd_ln.h).
        let (args, parse, init) = unsafe {
            (
                sphinx.get::<Args>("ps_args")?,
                base.get::<Parse>("cmd_ln_parse_r")?,
                sphinx.get::<Init>("ps_init")?,
            )
        };
        let arguments = [
            "-hmm".to_string(),
            model.join("en-us").display().to_string(),
            "-lm".into(),
            model.join("en-us.lm.bin").display().to_string(),
            "-dict".into(),
            model.join("cmudict-en-us.dict").display().to_string(),
            "-logfn".into(),
            "/dev/null".into(),
        ];
        let owned: Vec<CString> = arguments
            .iter()
            .map(|a| CString::new(a.as_str()).unwrap_or_default())
            .collect();
        let mut argv: Vec<*mut c_char> = owned.iter().map(|a| a.as_ptr().cast_mut()).collect();
        let config = unsafe {
            parse(
                std::ptr::null_mut(),
                args(),
                argv.len() as i32,
                argv.as_mut_ptr(),
                1,
            )
        };
        if config.is_null() {
            return Err("PocketSphinx would not take its model".into());
        }
        let decoder = unsafe { init(config) };
        if decoder.is_null() {
            return Err("PocketSphinx would not start".into());
        }
        unsafe {
            Ok(Decoder {
                decoder,
                start: sphinx.get("ps_start_utt")?,
                process: sphinx.get("ps_process_raw")?,
                end: sphinx.get("ps_end_utt")?,
                hypothesis: sphinx.get("ps_get_hyp")?,
                _libraries: (base, sphinx),
            })
        }
    }

    /// What was said in a 16 kHz mono WAV, recognised here.
    pub(super) fn transcribe(wav: &[u8]) -> Result<String, String> {
        let samples: Vec<i16> = wav
            .get(44..)
            .unwrap_or_default()
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
            .collect();
        let decoder = decoder()?.lock().unwrap_or_else(|p| p.into_inner());
        let mut score = 0;
        // SAFETY: the decoder is only used under its lock; the samples live
        // across the call.
        unsafe {
            if (decoder.start)(decoder.decoder) < 0 {
                return Err("PocketSphinx would not listen".into());
            }
            (decoder.process)(decoder.decoder, samples.as_ptr(), samples.len(), 0, 1);
            (decoder.end)(decoder.decoder);
            Ok(text((decoder.hypothesis)(decoder.decoder, &mut score)))
        }
    }
}
