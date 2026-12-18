//! Offline JSON-lines bridge: production native/chat/visual projection only.
//! The Python harness owns inference, spending limits, and hidden references.
#[cfg(feature = "api")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use serde_json::{json, Value};
    use std::io::{BufRead, Write};
    for line in std::io::stdin().lock().lines() {
        let request: Value = serde_json::from_str(&line?)?;
        let started = std::time::Instant::now();
        let mode = request["mode"].as_str().unwrap_or("chat");
        let budget = request["budget"].as_u64().unwrap_or(32768) as usize;
        let output = match mode {
            "amnesia" => {
                use kaos_core::amnesia::{Amnesia, Forget, Memory};
                let mut store = Amnesia::default();
                for (index, entry) in request["entries"]
                    .as_array()
                    .ok_or("entries required")?
                    .iter()
                    .enumerate()
                {
                    store
                        .remember(Memory {
                            id: entry["id"].as_str().ok_or("id required")?.into(),
                            content: entry["content"].as_str().ok_or("content required")?.into(),
                            tags: Vec::new(),
                            generation: index as u64,
                            pinned: entry["pinned"].as_bool().unwrap_or(false),
                        })
                        .map_err(|error| format!("invalid memory: {error:?}"))?;
                }
                let report = store.forget(Forget::KeepNewest(
                    request["keep"].as_u64().ok_or("keep required")? as usize,
                ));
                json!({"kept_ids":store.visible().iter().map(|entry| &entry.id).collect::<Vec<_>>(),
                    "removed_ids":report.removed_ids,"removed_bytes":report.removed_bytes})
            }
            "observer" => json!({"system":kaos_agent::visual_memory::OBSERVER_SYSTEM}),
            "native" | "native_middle" | "native_recall" => {
                use kaos_agent::hand::{Msg, Role};
                let items = request["messages"].as_array().ok_or("messages required")?;
                let system = items
                    .iter()
                    .find(|v| v["role"] == "system")
                    .and_then(|v| v["content"].as_str())
                    .unwrap_or_default();
                let mut history = Vec::new();
                for item in items.iter().filter(|v| v["role"] != "system") {
                    let role = match item["role"].as_str() {
                        Some("user") => Role::User,
                        Some("assistant") => Role::Assistant,
                        Some("tool") => Role::Tool,
                        _ => return Err("unsupported role".into()),
                    };
                    let mut calls = Vec::new();
                    if let Some(values) = item["tool_calls"].as_array() {
                        for call in values {
                            let function = &call["function"];
                            let args: Value = match function["arguments"].as_str() {
                                Some(text) => serde_json::from_str(text)?,
                                None => function["arguments"].clone(),
                            };
                            let tool = kaos_agent::hand::parse_call(
                                function["name"].as_str().ok_or("tool name")?,
                                &args,
                            )
                            .ok_or("unsupported tool")?;
                            calls.push((call["id"].as_str().ok_or("call id")?.into(), tool));
                        }
                    }
                    history.push(Msg {
                        role,
                        content: item["content"].as_str().unwrap_or_default().into(),
                        calls,
                        call_id: item["tool_call_id"].as_str().unwrap_or_default().into(),
                    });
                }
                if mode == "native_recall" {
                    let query = request["query"].as_str().ok_or("query required")?;
                    let (symbol, offset) = kaos_agent::working_evidence::recall_request(query)
                        .ok_or("evidence query required")?;
                    json!({"text":kaos_agent::working_evidence::native_store(&history).recall(symbol, offset, 16384)})
                } else if mode == "native_middle" {
                    let store = kaos_agent::working_evidence::native_store(&history);
                    let messages = kaos_agent::working_evidence::project_middle_out(
                        system, &history, &store, budget,
                    )
                    .unwrap_or_else(|| {
                        kaos_agent::hand::render_messages_within(system, &history, budget)
                    });
                    json!({"messages":messages})
                } else {
                    json!({"messages":kaos_agent::hand::render_messages_within(system, &history, budget)})
                }
            }
            "visual" => {
                let store = kaos_agent::visual_memory::Store::new(
                    request["store"].as_str().ok_or("store required")?,
                );
                let file = rebis_lang::Attachment {
                    name: request["name"].as_str().unwrap_or("benchmark.png").into(),
                    media_type: "image/png".into(),
                    bytes: std::fs::read(request["path"].as_str().ok_or("path required")?)?,
                };
                let observer = request["observer"].as_str().unwrap_or("benchmark");
                let key = store.retain(&file)?;
                if let Some(text) = request["observation"].as_str() {
                    store.remember(
                        &key,
                        observer,
                        &kaos_agent::visual_memory::Observation::parse(text)?,
                    )?;
                }
                let projected =
                    store.prepare(std::slice::from_ref(&file), observer, budget, |_| {
                        Err("offline bridge: observer not provided".into())
                    });
                json!({"key":key,"active":projected.active(),"packet":projected.packet(),
                    "system":projected.system(request["system"].as_str().unwrap_or_default()),
                    "user":projected.user(request["user"].as_str().unwrap_or_default()),
                    "omitted_image_bytes":projected.omitted_image_bytes,
                    "recall":request["answer"].as_str().is_some_and(|s| projected.requests_originals(s))})
            }
            "chat" => {
                use kaos_core::sessions::{Role, Turn};
                let turns: Vec<_> = request["turns"]
                    .as_array()
                    .ok_or("turns required")?
                    .iter()
                    .map(|v| Turn {
                        role: if v["role"] == "user" {
                            Role::User
                        } else {
                            Role::Model
                        },
                        text: v["text"].as_str().unwrap_or_default().into(),
                        trace: String::new(),
                        at: 1700000000,
                        took: 0,
                    })
                    .collect();
                let question = request["question"].as_str().ok_or("question required")?;
                json!({"prompt":kaos_core::tiers::tiered_within("", &turns, question, "direct", budget).joined()})
            }
            _ => return Err("unknown mode".into()),
        };
        println!(
            "{}",
            json!({"result":output,"render_ms":started.elapsed().as_secs_f64()*1000.0})
        );
        std::io::stdout().flush()?;
    }
    Ok(())
}
#[cfg(not(feature = "api"))]
fn main() {
    eprintln!("Build with --features api");
    std::process::exit(2);
}
