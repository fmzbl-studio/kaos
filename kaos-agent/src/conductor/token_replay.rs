//! Offline replay through the native conductor. No provider or credentials.
use super::*;
use serde_json::json;

#[test]
#[ignore = "prints synthetic requests for offline token counting"]
fn replay_input_tokens() {
    let dir = std::env::temp_dir().join(format!("kaos-token-replay-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let source: String = (0..200)
        .map(|n| format!("pub const ITEM_{n}: usize = {n};\n"))
        .collect();
    let log: String = (0..300)
        .map(|n| format!("test suite::case_{n} ... ok\n"))
        .collect();
    std::fs::write(dir.join("data.rs"), source).unwrap();
    std::fs::write(
        dir.join("tests.log"),
        format!("running 300 tests\n{log}\ntest result: ok. 300 passed; 0 failed\n"),
    )
    .unwrap();
    let mut conductor = Conductor::new(&dir);
    conductor.memory = None;
    conductor.context_bytes = Some(128 * 1024);
    let mut commands = [
        "sed -n '1,160p' data.rs",
        "sed -n '10,175p' data.rs",
        "sed -n '25,180p' data.rs",
        "cat tests.log",
        "wc -l data.rs",
    ]
    .into_iter()
    .enumerate();
    let session = conductor.run_native_loop(
        "Inspect data.rs and tests.log, then report the total number of lines in data.rs.",
        |messages, tools| {
            println!("REPLAY {}", json!({"messages":messages,"tools":tools}));
            let Some((n, cmd)) = commands.next() else {
                return Ok(json!({"tool_calls":[{"id":"end","function":{"name":"finish","arguments":{"message":"200 lines."}}}]}));
            };
            Ok(json!({"tool_calls":[{"id":format!("c{n}"),"function":{"name":"bash","arguments":{"cmd":cmd}}}]}))
        },
        |_, _| panic!("unexpected report"),
        |_| {}, |_, _| {}, |_| {}, |_| {},
    );
    assert!(session.finished);
    assert_eq!(session.steps.len(), 6); // Five commands and finish.
    assert!(session.steps[3].observation.contains("case_150"));
    std::fs::remove_dir_all(dir).unwrap();
}

/// Paired arms use the same history and the same production native renderer.
/// The control retains arrival-time compression and standard window eviction.
#[test]
#[ignore = "prints the paired long-run fixture for bench/long_agent_tokens.py"]
fn replay_long_agent() {
    use crate::hand::{render_messages_within, Msg};
    const BUDGET: usize = 64 * 1024;
    let task = "Find atlas_retry_limit in the service reports. Preserve staging.";
    let system = native_system_prompt();
    let tools = crate::hand::tool_schemas();
    for mode in ["control", "fold"] {
        let mut views = if mode == "fold" {
            PromptViews::for_task(task, BUDGET)
        } else {
            PromptViews::default()
        };
        let mut history = vec![Msg::user(task)];
        for n in 0..48 {
            views.fold(|i| &history[i].content);
            let id = format!("c{n}");
            let tool = Tool::Bash {
                cmd: format!("cat reports/{n}.txt"),
                timeout_s: None,
            };
            let mut body = String::from("exit 0\n");
            for i in 0..100 {
                if i == 46 {
                    body.push_str(&format!("atlas_retry_limit = {}\n", 500 + n));
                }
                body.push_str(&format!(
                    "service-{n:02} worker-{i:03} completed job {} in {}ms\n",
                    1000 * n + i,
                    7 * i + n
                ));
            }
            history.push(Msg::assistant(
                "Inspect report",
                vec![(id.clone(), tool.clone())],
            ));
            views.record(history.len(), &tool, &body, |i| &history[i].content);
            history.push(Msg::tool(id, body.clone()));
                let messages = views.render(
                &mut history,
                |m| &mut m.content,
                |rows| render_messages_within(&system, rows, BUDGET),
            );
            assert_eq!(
                messages.as_array().unwrap().last().unwrap()["content"],
                body
            );
            assert!(messages[1]["content"]
                .as_str()
                .unwrap()
                .contains("Preserve staging"));
            for message in messages.as_array().unwrap() {
                if message["role"] == "tool" {
                    let index = message["tool_call_id"].as_str().unwrap()[1..]
                        .parse::<usize>()
                        .unwrap();
                    assert!(
                        message["content"]
                            .as_str()
                            .unwrap()
                            .contains(&format!("atlas_retry_limit = {}", 500 + index)),
                        "lost value for report {index}"
                    );
                }
            }
            println!(
                "LONG {}",
                json!({"arm":mode,"step":n,"request":{"messages":messages,"tools":tools}})
            );
        }
        let store = crate::working_evidence::native_store(&history);
        for n in 0..48 {
            assert_eq!(
                store.get(&format!("E{}", 3 + 2 * n)).unwrap().text,
                history[2 + 2 * n].content
            );
        }
    }
}

/// Measures the production Rebis-backed folder over real recorded Multiverse
/// worker traces, offline and with no model cost. Prints `REAL {json}` lines
/// for bench/rebis_multiverse_compression.py.
#[test]
#[ignore = "benchmarks Rebis folding on recorded real Multiverse worker traces"]
fn replay_real_multiverse_compression() {
    use crate::hand::Msg;
    let root = std::path::Path::new("/home/facu/.kaos/sessions/god/6e29a6b0b45b24e8/headless");
    let mut traces = Vec::new();
    for name in ["0.trace", "1.trace", "2.trace", "4.trace"] {
        if let Ok(text) = std::fs::read_to_string(root.join(name)) {
            if !text.trim().is_empty() {
                traces.push((name.to_string(), text));
            }
        }
    }
    if traces.is_empty() {
        eprintln!("REAL skipped: no recorded traces at {}", root.display());
        return;
    }
    let task = "Inspect the Pleroma state, the comparison report and the verifier findings.";
    let mut history = vec![Msg::user(task)];
    let mut views = PromptViews::for_task(task, 64 * 1024);
    let mut original = Vec::new();
    let mut names = Vec::new();
    for (n, (name, body)) in traces.iter().enumerate() {
        views.fold(|i| &history[i].content);
        let id = format!("c{n}");
        let tool = Tool::ReadFile {
            path: format!("worker-trace/{name}"),
        };
        let raw = body.clone();
        history.push(Msg::assistant("Inspect trace", vec![(id.clone(), tool.clone())]));
        views.record(history.len(), &tool, &raw, |i| &history[i].content);
        history.push(Msg::tool(id, raw.clone()));
        original.push(raw);
        names.push(name.clone());
    }
    views.fold(|i| &history[i].content);
    let rendered = views.render(
        &mut history,
        |m| &mut m.content,
        |rows| {
            rows.iter()
                .filter(|m| m.role == crate::hand::Role::Tool)
                .map(|m| m.content.clone())
                .collect::<Vec<_>>()
        },
    );
    let receipt = views.receipt().unwrap_or_default();
    println!(
        "REAL {}",
        json!({
            "files": names,
            "original": original.join("\n"),
            "rendered": rendered.join("\n"),
            "receipt": receipt,
        })
    );
}
