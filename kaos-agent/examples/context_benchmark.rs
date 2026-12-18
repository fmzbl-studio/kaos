//! JSON-lines bridge to the production Kaos chat context renderers.
//! Build with `cargo build -p kaos-agent --example context_benchmark --features api`.

#[cfg(feature = "api")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use kaos_core::sessions::{Role, Turn};
    use serde_json::{json, Value};
    use std::io::{BufRead, Write};

    for line in std::io::stdin().lock().lines() {
        let request: Value = serde_json::from_str(&line?)?;
        let turns: Vec<Turn> = request["turns"]
            .as_array()
            .ok_or("missing turns")?
            .iter()
            .map(|turn| Turn {
                role: if turn["role"] == "user" {
                    Role::User
                } else {
                    Role::Model
                },
                text: turn["text"].as_str().unwrap_or_default().into(),
                trace: turn["trace"].as_str().unwrap_or_default().into(),
                at: turn["at"].as_u64().unwrap_or(1_700_000_000),
                took: 0,
            })
            .collect();
        let question = request["question"].as_str().ok_or("missing question")?;
        let budget = request["budget"].as_u64().unwrap_or(32_768) as usize;
        let started = std::time::Instant::now();
        let prompt = match request["arm"].as_str().unwrap_or("tiered") {
            "full" => {
                let history: String = turns
                    .iter()
                    .enumerate()
                    .map(|(index, turn)| {
                        let role = if turn.role == Role::User {
                            "USER"
                        } else {
                            "ASSISTANT"
                        };
                        format!(
                            "#{index} {role} at={} {}\n{}\n\n",
                            turn.at,
                            kaos_core::recall::timestamp(turn.at),
                            turn.text
                        )
                    })
                    .collect();
                format!("KAOS_CHAT_DATA\nMODE=direct\nHISTORY_BYTES={}\n{history}\nQUESTION_BYTES={}\n{question}\n", history.len(), question.len())
            }
            "window" => kaos_core::chat::DEFAULT_CONTEXT.render_chat(
                &kaos_core::recall::window(&turns, budget).render(),
                question,
            ),
            // Retrieval without time windows (the pre-October behaviour) at
            // the same clock, so both arms frame time identically.
            "tiered_lexical" => kaos_core::tiers::tiered_with(
                kaos_core::sessions::Store::default_store().dir(),
                "",
                &turns,
                question,
                question,
                "direct",
                budget,
                request["now"].as_u64().ok_or("tiered_lexical needs now")?,
                false,
            )
            .joined(),
            "tiered" => match request["now"].as_u64() {
                // The clock the question was asked at, when the caller knows it.
                Some(now) => kaos_core::tiers::tiered_at(
                    kaos_core::sessions::Store::default_store().dir(),
                    "",
                    &turns,
                    question,
                    question,
                    "direct",
                    budget,
                    now,
                )
                .joined(),
                None => {
                    kaos_core::tiers::tiered_within("", &turns, question, "direct", budget).joined()
                }
            },
            other => return Err(format!("unknown arm: {other}").into()),
        };
        println!(
            "{}",
            json!({"prompt":prompt,"bytes":prompt.len(),"render_ms":started.elapsed().as_secs_f64()*1000.0})
        );
        std::io::stdout().flush()?;
    }
    Ok(())
}

#[cfg(not(feature = "api"))]
fn main() {
    eprintln!("Build this benchmark bridge with --features api");
    std::process::exit(2);
}
