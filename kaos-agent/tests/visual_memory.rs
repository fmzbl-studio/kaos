#![cfg(feature = "api")]

use kaos_agent::visual_memory::{image_key, Observation, Store};
use rebis_lang::Attachment;
use std::sync::atomic::{AtomicU64, Ordering};

struct Fixture(std::path::PathBuf);
impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "kaos-visual-memory-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn store(&self) -> Store {
        Store::new(&self.0)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn image() -> Attachment {
    Attachment {
        media_type: "image/png".into(),
        name: "chart.png".into(),
        bytes: vec![42; 16384],
    }
}
fn note() -> Observation {
    Observation {
        description: "Two bars: São Paulo exceeds Lima.".into(),
        ocr: vec!["São Paulo: 42%".into(), "Lima: 17%".into()],
        uncertainties: vec!["Small footnote unreadable.".into()],
    }
}

/// The first sighting of an image only records it: pixels go to the model and
/// no description is paid for. Every test that needs an observation first
/// shows the image once.
fn sight(store: &Store, files: &[Attachment], observer: &str) {
    let first = store.prepare(files, observer, 8192, |_| {
        panic!("no extraction on first sight")
    });
    assert!(!first.active());
    assert_eq!(first.extraction_attempts, 0);
    assert_eq!(first.files(files), files.to_vec());
}

#[test]
fn a_single_view_never_pays_for_a_description() {
    let fixture = Fixture::new();
    let store = fixture.store();
    let file = image();
    sight(&store, std::slice::from_ref(&file), "vision-model");
    assert_eq!(store.original(&image_key(&file)).unwrap(), file);
}

#[test]
fn first_view_keeps_pixels_then_reuses_a_persistent_bounded_dictionary() {
    let fixture = Fixture::new();
    let store = fixture.store();
    let file = image();
    sight(&store, std::slice::from_ref(&file), "vision-model");
    // The second sighting extracts once and the observation serves it at once:
    // the model already had the pixels on the first call.
    let second = store.prepare(std::slice::from_ref(&file), "vision-model", 8192, |_| {
        Ok(note())
    });
    assert_eq!(second.extraction_attempts, 1);
    assert!(second.active());
    assert!(second.files(std::slice::from_ref(&file)).is_empty());
    let reopened = fixture.store();
    let next = reopened.prepare(std::slice::from_ref(&file), "vision-model", 8192, |_| {
        panic!("cached")
    });
    assert!(next.active());
    assert!(next.files(std::slice::from_ref(&file)).is_empty());
    assert!(next.packet().contains("derived-vision"));
    assert!(next.packet().contains("São Paulo"));
    assert!(next.packet().contains("unreadable"));
    assert!(next.packet().len() <= 8192);
    assert_eq!(reopened.original(&image_key(&file)).unwrap(), file);
}

#[test]
fn identity_uses_content_and_observations_are_isolated_by_observer() {
    let fixture = Fixture::new();
    let store = fixture.store();
    let file = image();
    sight(&store, std::slice::from_ref(&file), "a");
    store.prepare(std::slice::from_ref(&file), "a", 8192, |_| Ok(note()));
    let mut renamed = file.clone();
    renamed.name = "new-name.png".into();
    assert_eq!(image_key(&file), image_key(&renamed));
    assert!(store
        .prepare(&[renamed], "a", 8192, |_| panic!("same image"))
        .active());
    assert!(!store
        .prepare(std::slice::from_ref(&file), "b", 8192, |_| Err(
            "unavailable".into()
        ))
        .active());
    let mut changed = file;
    changed.bytes[0] = 43;
    assert!(!store
        .prepare(&[changed], "a", 8192, |_| Ok(note()))
        .active());
}

#[test]
fn failed_oversized_or_unstorable_observations_keep_originals() {
    let fixture = Fixture::new();
    let store = fixture.store();
    let file = image();
    assert!(Observation::parse(
        r#"{"description":"made up","ocr":[],"uncertainties":[],"extra":true}"#
    )
    .is_err());
    assert!(Observation::parse(r#"{"description":"","ocr":[],"uncertainties":[]}"#).is_err());
    sight(&store, std::slice::from_ref(&file), "bad");
    let first = store.prepare(std::slice::from_ref(&file), "bad", 8192, |_| {
        Err("broken JSON".into())
    });
    assert!(!first.active());
    let retry = store.prepare(std::slice::from_ref(&file), "bad", 8192, |_| {
        panic!("cooldown")
    });
    assert!(!retry.active());
    let obstructed = fixture.0.join("not-a-directory");
    std::fs::write(&obstructed, "x").unwrap();
    assert!(!Store::new(obstructed)
        .prepare(&[file], "a", 8192, |_| panic!("must archive first"))
        .active());
}

#[test]
fn whole_definitions_fit_or_their_images_stay_attached() {
    let fixture = Fixture::new();
    let store = fixture.store();
    let first = image();
    let mut second = image();
    second.bytes[1] = 9;
    let files = [first, second];
    sight(&store, &files, "a");
    store.prepare(&files, "a", 8192, |_| Ok(note()));
    let full = store.prepare(&files, "a", 8192, |_| panic!("cached"));
    let one = full.replacements[0].as_ref().unwrap().len();
    let limited = store.prepare(&files, "a", one, |_| panic!("cached"));
    assert_eq!(limited.keys.len(), 1);
    assert_eq!(limited.files(&files), vec![files[1].clone()]);
    assert!(limited.packet().len() <= one);
    assert!(!store.prepare(&files, "a", 0, |_| panic!("cached")).active());
}

#[test]
fn recall_is_scoped_and_originals_are_integrity_checked() {
    let fixture = Fixture::new();
    let store = fixture.store();
    let file = image();
    sight(&store, std::slice::from_ref(&file), "a");
    store.prepare(std::slice::from_ref(&file), "a", 8192, |_| Ok(note()));
    let view = store.prepare(std::slice::from_ref(&file), "a", 8192, |_| panic!("cached"));
    assert!(
        view.requests_originals(&serde_json::json!({"kaos_visual_recall":view.keys}).to_string())
    );
    assert!(!view.requests_originals(r#"{"kaos_visual_recall":["image:someone-else"]}"#));
    assert!(!view.requests_originals("normal answer"));
    assert!(store.original("image:../../secret").is_err());
    std::fs::write(
        fixture.0.join(&image_key(&file)[6..]).join("original"),
        b"corrupt",
    )
    .unwrap();
    assert!(store.original(&image_key(&file)).is_err());
}

#[test]
fn native_images_survive_provider_translation_and_tool_pairing() {
    use kaos_agent::{attach, hand, provider::Kind};
    let messages = serde_json::json!([
        {"role":"system","content":"contract"}, {"role":"user","content":"task"},
        {"role":"assistant","tool_calls":[{"id":"a","type":"function","function":{"name":"bash","arguments":"{\"cmd\":\"pwd\"}"}}]},
        {"role":"tool","tool_call_id":"a","content":"/workspace"}
    ]);
    let attached = attach::task_files(&messages, &[image()], Kind::OpenAi);
    assert_eq!(attached[2], messages[2]);
    assert_eq!(attached[3], messages[3]);
    let ollama = hand::render_ollama_messages(&attached);
    assert_eq!(ollama[1]["content"], "task");
    assert_eq!(ollama[1]["images"].as_array().unwrap().len(), 1);
    let (_, anthropic) = hand::render_claude_messages(&attached, false);
    assert_eq!(anthropic[0]["content"][0]["type"], "image");
    assert_eq!(anthropic[0]["content"][0]["source"]["type"], "base64");
    assert_eq!(anthropic[2]["content"][0]["tool_use_id"], "a");
}

#[test]
fn real_provider_boundary_extracts_on_reuse_then_honors_pixel_recall() {
    use std::io::{Read, Write};
    use std::time::Duration;
    let fixture = Fixture::new();
    let file = image();
    let key = image_key(&file);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let handle = std::thread::spawn(move || {
        let mut requests = Vec::new();
        for index in 0..5 {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            let mut bytes = Vec::new();
            let mut byte = [0; 1];
            while !bytes.ends_with(b"\r\n\r\n") {
                stream.read_exact(&mut byte).unwrap();
                bytes.push(byte[0]);
            }
            let header = String::from_utf8(bytes).unwrap();
            let length: usize = header
                .lines()
                .find_map(|line| {
                    line.to_lowercase()
                        .strip_prefix("content-length:")
                        .map(|s| s.trim().parse().unwrap())
                })
                .unwrap();
            let mut body = vec![0; length];
            stream.read_exact(&mut body).unwrap();
            requests.push(serde_json::from_slice::<serde_json::Value>(&body).unwrap());
            // 0: first answer with pixels (no extraction on first sight);
            // 1: the extraction on reuse; 2: an answer from the observation
            // asks for pixels; 3: the retry with pixels; 4: a native turn
            // that reuses the stored observation.
            let answer = match index { 1 => serde_json::json!({"description":"bar chart","ocr":["42%"],"uncertainties":["small footnote"]}).to_string(),
                2 => serde_json::json!({"kaos_visual_recall":[key]}).to_string(), _ => "pixels read".into() };
            let message = if index == 4 {
                serde_json::json!({"role":"assistant","content":"checking", "tool_calls":[{"id":"next","type":"function","function":{"name":"bash","arguments":"{\"cmd\":\"pwd\"}"}}]})
            } else {
                serde_json::json!({"content":answer})
            };
            let body =
                serde_json::json!({"choices":[{"message":message,"finish_reason":"stop"}],"usage":{
                    "prompt_tokens":100 + index * 10,"completion_tokens":20 + index,
                    "prompt_tokens_details":{"cached_tokens":30,"cache_write_tokens":5},
                    "completion_tokens_details":{"reasoning_tokens":7}
                }})
                .to_string();
            write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",body.len(),body).unwrap();
        }
        requests
    });
    // This integration test binary has only one provider/env test.
    let settings = [
        ("OPENAI_BASE_URL", endpoint),
        ("OPENAI_API_KEY", "local-test".into()),
        ("KAOS_VISUAL_MEMORY", "auto".into()),
        ("KAOS_VISUAL_MEMORY_DIR", fixture.0.to_string_lossy().into()),
        ("KAOS_MODEL_CONTEXT_TOKENS", "131072".into()),
    ];
    let previous: Vec<_> = settings
        .iter()
        .map(|(key, _)| std::env::var_os(key))
        .collect();
    for (key, value) in &settings {
        std::env::set_var(key, value);
    }
    let spec =
        kaos_agent::provider::Spec::new(kaos_agent::provider::Kind::OpenAi, "local-vision-test");
    let mut ledger = kaos_core::run_model::TokenLedger::default();
    let before = kaos_core::tokens::snapshot();
    for index in 0..2 {
        let (answer, refused) = spec.complete_attached(
            "system stays intact",
            "read the small footnote",
            std::slice::from_ref(&file),
            Duration::from_secs(30),
            None,
        );
        assert!(refused.is_empty());
        assert_eq!(answer.unwrap(), "pixels read");
        let usage = kaos_core::tokens::snapshot().since(before);
        assert_eq!(usage.prompt, if index == 0 { 100 } else { 460 });
        assert_eq!(usage.output, if index == 0 { 20 } else { 86 });
        assert_eq!(usage.calls, if index == 0 { 1 } else { 4 });
        ledger.observe(&kaos_core::tokens::checkpoint_line());
    }
    let native = kaos_agent::attach::task_files(
        &serde_json::json!([
            {"role":"system","content":"native contract"}, {"role":"user","content":"task"},
            {"role":"assistant","tool_calls":[{"id":"previous","type":"function","function":{"name":"bash","arguments":"{\"cmd\":\"ls\"}"}}]},
            {"role":"tool","tool_call_id":"previous","content":"files"}
        ]),
        &[file],
        kaos_agent::provider::Kind::OpenAi,
    );
    let reply = spec
        .complete_native(
            &native,
            &serde_json::json!([]),
            Duration::from_secs(30),
            None,
        )
        .unwrap();
    assert_eq!(reply["tool_calls"][0]["id"], "next");
    let usage = kaos_core::tokens::snapshot().since(before);
    assert_eq!(
        usage,
        kaos_core::tokens::Usage {
            prompt: 600,
            output: 110,
            cached: 150,
            written: 25,
            calls: 5,
        }
    );
    // The UI consumes duplicate node/turn totals without counting them twice.
    ledger.observe(&kaos_core::tokens::checkpoint_line());
    ledger.observe(&kaos_core::tokens::checkpoint_line());
    assert_eq!(ledger.total().since(before), usage);
    for ((key, _), value) in settings.iter().zip(previous) {
        if let Some(v) = value {
            std::env::set_var(key, v);
        } else {
            std::env::remove_var(key);
        }
    }
    let requests = handle.join().unwrap();
    assert_eq!(requests[1]["max_tokens"], 1536);
    assert_ne!(requests[0]["max_tokens"], 1536);
    for index in [0, 1, 3] {
        assert_eq!(
            requests[index]["messages"][1]["content"][0]["type"],
            "image_url"
        );
    }
    assert!(requests[2]["messages"][1]["content"]
        .as_str()
        .unwrap()
        .contains("derived-vision"));
    assert_eq!(requests[3]["messages"][0]["content"], "system stays intact");
    assert_eq!(
        requests[3]["messages"][1]["content"][1]["text"],
        "read the small footnote"
    );
    assert!(requests[4]["messages"][1]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("derived-vision"));
    assert_eq!(requests[4]["messages"][2], native[2]);
    assert_eq!(requests[4]["messages"][3], native[3]);
}
