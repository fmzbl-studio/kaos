//! Reading a chat completion as it is written.
//!
//! Hosted minds were asked with `"stream": false`, so a reply arrived whole or
//! not at all, and "not at all" looked the same as "still thinking" until a wall
//! clock said otherwise. Measured on the live store: 103 of the last 1,144 being
//! failures were `bad json: timed out reading response`, each costing up to 406
//! seconds and every tool action the turn had taken.
//!
//! Streaming separates the two cases. A healthy reply may take as long as its
//! budget allows, because something keeps arriving; a dead connection is known
//! after [`idle`] seconds of silence. The reply is assembled back into the shape
//! of a non-streaming response, so nothing above the wire changes.
//!
//! One [`agent`] is shared, so consecutive steps of a turn reuse a connection
//! instead of paying a new TLS handshake for each.
use std::io::BufRead;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

/// Whether hosted replies are streamed. `KAOS_STREAM=0` restores whole replies,
/// for a compatible server that streams badly.
#[must_use]
pub fn enabled() -> bool {
    kaos_core::config::setting("KAOS_STREAM").is_none_or(|value| {
        !matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "0" | "false" | "off" | "no"
        )
    })
}

/// How long a stream may be silent before the connection counts as dead.
#[must_use]
pub fn idle() -> Duration {
    Duration::from_secs(kaos_core::config::positive_number("KAOS_STREAM_IDLE_S").unwrap_or(180))
}

/// The agent every streamed request shares. Its read timeout is the silence
/// allowed between chunks, not the length of the whole reply.
pub fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(30))
            .timeout_write(Duration::from_secs(120))
            .timeout_read(idle())
            .build()
    })
}

/// Mark a request body as streamed, asking for usage in the last chunk.
pub fn prepare(body: &mut Value, who: &str) {
    body["stream"] = json!(true);
    if who == "openrouter" {
        body["usage"] = json!({"include": true});
    } else {
        body["stream_options"] = json!({"include_usage": true});
    }
}

/// Undo [`prepare`], for the whole-reply path.
pub fn plain(body: &mut Value) {
    if let Some(fields) = body.as_object_mut() {
        fields.remove("stream");
        fields.remove("usage");
        fields.remove("stream_options");
    }
}

/// The reply ceiling a low-credit refusal says the account can still afford.
///
/// OpenRouter's HTTP 402 reads "You requested up to 32768 tokens, but can only
/// afford 12000." Most replies need far less than the ceiling, so that refusal
/// is not yet a failure.
#[must_use]
pub fn affordable_tokens(detail: &str) -> Option<u64> {
    let (_, rest) = detail.split_once("can only afford ")?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok().filter(|tokens| *tokens > 0)
}

/// Read a response into the shape of a non-streaming completion.
///
/// A server that ignored the request to stream is read as the JSON it sent.
///
/// # Errors
///
/// A stream that stopped, went silent or passed `budget`, worded so that
/// [`crate::pause::retryable_model_error`] treats it as the transient it is; or
/// the error the provider sent inside the stream.
pub fn read(response: ureq::Response, who: &str, budget: Duration) -> Result<Value, String> {
    if !response.content_type().contains("event-stream") {
        return response
            .into_json::<Value>()
            .map_err(|error| format!("{who}: bad json: {error}"));
    }
    assemble(std::io::BufReader::new(response.into_reader()), who, budget)
}

#[derive(Default)]
struct Call {
    id: String,
    name: String,
    arguments: String,
}

fn assemble(mut reader: impl BufRead, who: &str, budget: Duration) -> Result<Value, String> {
    let began = Instant::now();
    let mut content = String::new();
    let mut reasoning = String::new();
    let mut details: Vec<Value> = Vec::new();
    let mut calls: Vec<Call> = Vec::new();
    let mut finish = Value::Null;
    let mut usage = Value::Null;
    let mut complete = false;
    let mut line = String::new();
    loop {
        if began.elapsed() > budget {
            return Err(format!(
                "{who}: timed out: the reply passed its {}s budget while streaming",
                budget.as_secs()
            ));
        }
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(error) => {
                return Err(format!("{who}: stream timed out or broke: {error}"));
            }
        }
        // Anything else on the wire, such as a keep-alive comment, only proves
        // the connection is alive.
        let Some(data) = line.trim().strip_prefix("data:") else {
            continue;
        };
        let data = data.trim();
        if data == "[DONE]" {
            complete = true;
            break;
        }
        let Ok(chunk) = serde_json::from_str::<Value>(data) else {
            continue;
        };
        if !chunk["error"].is_null() {
            let code = chunk["error"]["code"]
                .as_u64()
                .map_or_else(String::new, |c| format!("HTTP {c}: "));
            let detail = chunk["error"]["message"]
                .as_str()
                .unwrap_or("provider reported an error");
            return Err(format!("{who}: {code}{detail}"));
        }
        if !chunk["usage"].is_null() {
            usage = chunk["usage"].clone();
        }
        let choice = &chunk["choices"][0];
        if !choice["finish_reason"].is_null() {
            finish = choice["finish_reason"].clone();
            complete = true;
        }
        let delta = &choice["delta"];
        if let Some(text) = delta["content"].as_str() {
            content.push_str(text);
        }
        for field in ["reasoning", "reasoning_content", "thinking"] {
            if let Some(text) = delta[field].as_str() {
                reasoning.push_str(text);
            }
        }
        if let Some(parts) = delta["reasoning_details"].as_array() {
            details.extend(parts.iter().cloned());
        }
        for (position, part) in delta["tool_calls"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            let index = part["index"]
                .as_u64()
                .map_or(position, |index| index as usize);
            if calls.len() <= index {
                calls.resize_with(index + 1, Call::default);
            }
            let call = &mut calls[index];
            if let Some(id) = part["id"].as_str() {
                call.id = id.to_string();
            }
            if let Some(name) = part["function"]["name"].as_str() {
                call.name.push_str(name);
            }
            if let Some(arguments) = part["function"]["arguments"].as_str() {
                call.arguments.push_str(arguments);
            }
        }
    }
    if !complete {
        // Half a tool call must never run as though it were a whole one.
        return Err(format!(
            "{who}: connection closed before the reply finished"
        ));
    }
    let mut message = json!({"role": "assistant", "content": content});
    if !reasoning.is_empty() {
        message["reasoning"] = json!(reasoning);
    }
    if !details.is_empty() {
        message["reasoning_details"] = json!(details);
    }
    if !calls.is_empty() {
        message["tool_calls"] = calls
            .into_iter()
            .map(|call| {
                json!({
                    "id": call.id,
                    "type": "function",
                    "function": {"name": call.name, "arguments": call.arguments},
                })
            })
            .collect();
    }
    let mut response = json!({
        "choices": [{"message": message, "finish_reason": finish}],
    });
    if !usage.is_null() {
        response["usage"] = usage;
    }
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(body: &str) -> Result<Value, String> {
        assemble(body.as_bytes(), "test", Duration::from_secs(5))
    }

    #[test]
    fn a_stream_assembles_into_the_shape_of_a_whole_reply() {
        let reply = stream(concat!(
            ": OPENROUTER PROCESSING\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"Reading \"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"reasoning\":\"hm\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"it.\",\"tool_calls\":[{\"index\":0,\"id\":\"c1\",\"function\":{\"name\":\"bash\",\"arguments\":\"{\\\"cmd\\\"\"}}]}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\":\\\"ls\\\"}\"}}]}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}],\"usage\":{\"prompt_tokens\":9,\"completion_tokens\":3}}\n\n",
            "data: [DONE]\n\n",
        ))
        .unwrap();
        let message = &reply["choices"][0]["message"];
        assert_eq!(message["content"], "Reading it.");
        assert_eq!(message["reasoning"], "hm");
        assert_eq!(message["tool_calls"][0]["id"], "c1");
        assert_eq!(message["tool_calls"][0]["function"]["name"], "bash");
        assert_eq!(
            message["tool_calls"][0]["function"]["arguments"],
            "{\"cmd\":\"ls\"}"
        );
        assert_eq!(reply["usage"]["prompt_tokens"], 9);
        let parsed = crate::hand::parse_reply(message);
        assert_eq!(parsed.calls.len(), 1);
    }

    /// A cut stream must fail as a transient. Delivered as a reply, a tool call
    /// that lost its tail would run with half its arguments.
    #[test]
    fn a_stream_that_stops_early_is_a_transient_failure() {
        let error = stream(
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"c\",\"function\":{\"name\":\"bash\",\"arguments\":\"{\\\"cm\"}}]}}]}\n\n",
        )
        .unwrap_err();
        assert!(crate::pause::retryable_model_error(&error), "{error}");
    }

    #[test]
    fn an_error_inside_a_stream_carries_its_status() {
        let error =
            stream("data: {\"error\":{\"code\":429,\"message\":\"slow down\"}}\n\n").unwrap_err();
        assert_eq!(error, "test: HTTP 429: slow down");
        assert!(crate::pause::retryable_model_error(&error));
    }

    #[test]
    fn low_credit_names_a_ceiling_that_can_still_be_paid() {
        let detail = "This request requires more credits. You requested up to 32768 tokens, but can only afford 12000.";
        assert_eq!(affordable_tokens(detail), Some(12_000));
        assert_eq!(affordable_tokens("Insufficient credits. Add more."), None);
    }
}
