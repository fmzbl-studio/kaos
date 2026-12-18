//! The Open Hand — native tool-calling, the same rites in the mind's own tongue.
//!
//! The k2.7 verdict (docs/EDGE.md) was structural: models RL-trained for
//! native tool-calling pay a heavy tax when driven through a text-parsed
//! protocol. The Open Hand removes the tax without surrendering the doctrine:
//! the SAME tools, the SAME executor (with its lint veto and workspace
//! isolation), the same bounded working history — but spoken
//! as structured `tool_calls`, the dialect the mind was trained in.
//!
//! Backend parity is a hard requirement, and it is now structural rather than
//! aspirational: this module is a `crate::conductor::Dialect`, one of two,
//! and both are driven by the single `Conductor::run_loop`. OpenAI-compatible
//! hosts (OpenRouter, OpenAI) get `tools` on `/v1/chat/completions`; ollama
//! gets `tools` on `/api/chat`. One message shape, one budget law, one
//! harness, everywhere.

use crate::conductor::Tool;

/// The Open Hand switch: does this mind get its NATIVE tool-calling dialect
/// instead of the parsed `<act>` protocol?
///
/// One function, because the alternative was several. The choice used to live
/// at the call site — the chat path asked, the God workspace never did, and
/// the same OpenRouter model therefore spoke a different dialect depending on
/// which door it came through. "The harness is the same for every provider"
/// has to include how a provider is ROUTED to the harness, or it is a claim
/// about one code path.
///
/// Unset or `auto` chooses native. Measured on two 1,200–1,900-line repair
/// tasks: qwen3.8-27b on OpenRouter solved one in 3m16s native against 11m
/// parsed; deepseek-v4-flash solved the other native in 7m23s while parsed it
/// read for 40 turns and never edited; and a local Qwen3.8-27B Q2 solved the
/// first natively where two parsed runs made no edit. `0` forces parsed.
pub fn open_hand(spec: &crate::provider::Spec) -> bool {
    use crate::provider::Kind;
    let speaks_native = matches!(
        spec.kind,
        Kind::ClaudeApi | Kind::OpenRouter | Kind::OpenAi | Kind::Ollama
    );
    match kaos_core::config::setting("KAOS_HAND").map(|v| v.to_ascii_lowercase()) {
        None => speaks_native,
        Some(v) if v == "auto" => speaks_native,
        Some(_) => speaks_native && kaos_core::config::enabled("KAOS_HAND"),
    }
}

/// One turn of a native conversation. `content` is the assistant's narration
/// or a tool's observation; `calls` is non-empty only for assistant turns
/// that requested tools.
#[derive(Clone, Debug)]
pub struct Msg {
    pub role: Role,
    pub content: String,
    /// (call_id, tool) pairs the assistant requested this turn.
    pub calls: Vec<(String, Tool)>,
    /// For Role::Tool: the id of the call this observation answers.
    pub call_id: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
    Tool,
}

impl Msg {
    pub fn user(content: impl Into<String>) -> Msg {
        Msg {
            role: Role::User,
            content: content.into(),
            calls: Vec::new(),
            call_id: String::new(),
        }
    }
    pub fn assistant(content: impl Into<String>, calls: Vec<(String, Tool)>) -> Msg {
        Msg {
            role: Role::Assistant,
            content: content.into(),
            calls,
            call_id: String::new(),
        }
    }
    pub fn tool(call_id: impl Into<String>, observation: impl Into<String>) -> Msg {
        Msg {
            role: Role::Tool,
            content: observation.into(),
            calls: Vec::new(),
            call_id: call_id.into(),
        }
    }
}

/// Every tool as JSON Schema, in the OpenAI `tools` shape both OpenRouter
/// and ollama accept. One definition serves every backend — parity by
/// construction.
pub fn tool_schemas() -> serde_json::Value {
    let f = |name: &str, desc: &str, mut props: serde_json::Value, req: &[&str]| {
        // Every action carries its reason, so the person is told why even by a
        // model that writes no prose around its calls, which is what most do.
        // `finish` is the answer and needs none; `budget` has its own `why`.
        let mut req = req.to_vec();
        if name != "finish" && props.get(WHY).is_none() {
            props[WHY] = serde_json::json!({"type": "string"});
            req.push(WHY);
        }
        serde_json::json!({
            "type": "function",
            "function": {
                "name": name,
                "description": desc,
                "parameters": {
                    "type": "object",
                    "properties": props,
                    "required": req,
                }
            }
        })
    };
    let mut schemas = serde_json::json!([
        f(
            "read_file",
            "Read a project file.",
            serde_json::json!({ "path": {"type": "string"} }),
            &["path"]
        ),
        f(
            "write_file",
            "Create or overwrite a file.",
            serde_json::json!({ "path": {"type": "string"}, "contents": {"type": "string"} }),
            &["path", "contents"]
        ),
        f(
            "edit_file",
            "Replace first exact `find` with `replace`.",
            serde_json::json!({ "path": {"type": "string"}, "find": {"type": "string"}, "replace": {"type": "string"} }),
            &["path", "find", "replace"]
        ),
        f(
            "budget",
            "Request extra steps once; explain remaining work.",
            serde_json::json!({ "steps": {"type": "integer"}, "why": {"type": "string"} }),
            &["steps", "why"]
        ),
        f(
            "bash",
            "Run a shell command in the project root.",
            serde_json::json!({ "cmd": {"type": "string"}, "timeout_s": {"type": "integer"} }),
            &["cmd"]
        ),
        f(
            "search",
            "Find web pages; verify with fetch.",
            serde_json::json!({ "query": {"type": "string"} }),
            &["query"]
        ),
        f(
            "fetch",
            "Read an HTTP(S) page as text.",
            serde_json::json!({ "url": {"type": "string"} }),
            &["url"]
        ),
        f(
            "recall",
            "Search run and chat by terms, path or m: key; turns/limit narrow. Exact query=evidence:E<n>[:byte] or evidence:A<n>; follow next.",
            serde_json::json!({
                "query": {"type": "string"},
                "turns": {"type": "array", "items": {"type": "integer"}},
                "limit": {"type": "integer"}
            }),
            &[]
        ),
        f(
            "keep",
            "Save a durable fact; replace stale notes via instead_of.",
            serde_json::json!({
                "text": {"type": "string"},
                "instead_of": {"type": "integer"}
            }),
            &["text"]
        ),
        f(
            "crawl",
            "Index seed URLs for site_search. Scope defaults to origin (scheme + host), site includes subdomains, anywhere allows other hosts. Respects robots.txt and reports skips and early stops.",
            serde_json::json!({
                "seeds": {"type": "string", "description": "one or more absolute URLs, separated by spaces"},
                "scope": {"type": "string", "enum": ["origin", "site", "anywhere"]},
                "pages": {"type": "integer", "description": "maximum pages to read"},
                "depth": {"type": "integer", "description": "how many links from a seed to follow"}
            }),
            &["seeds"]
        ),
        f(
            "site_search",
            "Search only pages indexed by crawl. Crawl relevant sites first.",
            serde_json::json!({
                "query": {"type": "string"},
                "limit": {"type": "integer"}
            }),
            &["query"]
        ),
        f(
            "browse_open",
            "Open a live browser page for later actions. Respects robots.txt.",
            serde_json::json!({ "url": {"type": "string"} }),
            &["url"]
        ),
        f(
            "browse_page",
            "Read the current live page after interactions.",
            serde_json::json!({}),
            &[]
        ),
        f(
            "browse_click",
            "Click by link or button text or CSS selector. Returns the resulting location.",
            serde_json::json!({ "what": {"type": "string"} }),
            &["what"]
        ),
        f(
            "browse_type",
            "Type into a CSS-selected field. Set submit=true to send the form.",
            serde_json::json!({
                "selector": {"type": "string"},
                "text": {"type": "string"},
                "submit": {"type": "boolean"}
            }),
            &["selector", "text"]
        ),
        f(
            "browse_scroll",
            "Scroll by pixels (negative moves up). Can reveal more content.",
            serde_json::json!({ "amount": {"type": "integer"} }),
            &[]
        ),
        f(
            "browse_back",
            "Go back in the live browser.",
            serde_json::json!({}),
            &[]
        ),
        f(
            "rebis",
            "Launch a nested Rebis program.",
            serde_json::json!({ "source": {"type": "string"}, "note": {"type": "string"} }),
            &["source", "note"]
        ),
        f(
            "rebis_modules",
            "List std/* and collection modules; filter with query.",
            serde_json::json!({
                "query": {"type": "string"},
                "limit": {"type": "integer"}
            }),
            &[]
        ),
        f(
            "timer",
            "Set a reminder (30s, 5m, 2h) instead of polling.",
            serde_json::json!({ "for": {"type": "string"}, "note": {"type": "string"} }),
            &["for", "note"]
        ),
        f(
            "finish",
            "Return the verified answer with changes, evidence and limits.",
            serde_json::json!({ "message": {"type": "string"} }),
            &["message"]
        ),
    ]);
    if !cfg!(feature = "browser") {
        schemas
            .as_array_mut()
            .expect("tool schemas are an array")
            .retain(|schema| {
                let name = schema["function"]["name"].as_str().unwrap_or_default();
                !matches!(name, "crawl" | "site_search") && !name.starts_with("browse_")
            });
    }
    schemas
}

/// [`tool_schemas`], plus the tools offered per RUN rather than per build.
///
/// `hint` only for a run that holds hint shots, and `rebis_eval` only for a
/// host with the seam that runs a program: a mind shown either with nothing
/// behind it would spend a call learning that it has none.
pub fn tool_schemas_for(hints: bool) -> serde_json::Value {
    tool_schemas_in(hints, false)
}

/// [`tool_schemas_for`], also offering `rebis_eval` when the host can host one.
pub fn tool_schemas_in(hints: bool, rebis_eval: bool) -> serde_json::Value {
    host_schemas(false, None, hints, rebis_eval)
}

pub(crate) fn host_schemas(
    app: bool,
    live_plugins: Option<bool>,
    hints: bool,
    rebis_eval: bool,
) -> serde_json::Value {
    let mut schemas = tool_schemas();
    if live_plugins == Some(true) {
        schemas.as_array_mut().unwrap().push(serde_json::json!({
            "type":"function", "function":{
                "name":"plugin_catalog",
                "description":"Refresh the available plugin tools after installation or changes.",
                "parameters":{"type":"object","properties":{}}
            }
        }));
    }
    if live_plugins.is_some() {
        schemas.as_array_mut().unwrap().push(serde_json::json!({
            "type":"function", "function":{
                "name":"plugin",
                "description":"Call an exported plugin hook from the supplied catalog with ordered text arguments.",
                "parameters":{"type":"object","properties":{
                    "plugin":{"type":"string"}, "hook":{"type":"string"},
                    "args":{"type":"array","items":{"type":"string"}}
                },"required":["plugin","hook","args"]}
            }
        }));
    }
    if app {
        schemas.as_array_mut().unwrap().push(serde_json::json!({
            "type":"function", "function":{
                "name":"app",
                "description":"Operate the current Kaos window with one JSON command; read its receipt.",
                "parameters":{"type":"object","properties":{"request":{"type":"string"}},"required":["request"]}
            }
        }));
    }
    if rebis_eval {
        schemas
            .as_array_mut()
            .expect("tool schemas are an array")
            .push(serde_json::json!({
                "type": "function",
                "function": {
                    // The contract line, in the same words the act dialect
                    // states it: one tool, one description, whichever wire.
                    "name": "rebis_eval",
                    "description": "Run Rebis source now; numeric forms are free, quoted prompts spend a model call. No recursion.",
                    "parameters": {
                        "type": "object",
                        "properties": { "source": {"type": "string"} },
                        "required": ["source"],
                    }
                }
            }));
    }
    if hints {
        schemas
            .as_array_mut()
            .expect("tool schemas are an array")
            .push(serde_json::json!({
                "type": "function",
                "function": {
                    "name": "hint",
                    "description": "Spend a scarce hint shot: an oracle seeing the task and recent steps nudges your next move, never the answer. `ask` is what you are stuck on.",
                    "parameters": {
                        "type": "object",
                        "properties": { "ask": {"type": "string"} },
                        "required": ["ask"],
                    }
                }
            }));
    }
    schemas
}

/// The argument every action's reason travels in.
pub const WHY: &str = "why";

/// Parse one tool call's (name, JSON arguments) into a [`Tool`]. Unknown names
/// and malformed arguments return None — the loop banishes those calls.
///
/// The names and argument spellings are NOT decided here. They come from
/// `crate::conductor::tool_from_args`, the one table both wires read, because
/// a tool that means one thing in the parsed protocol and another on the native
/// one is two harnesses wearing one name. This function's whole job is the wire
/// difference: native arguments arrive as typed JSON, the table reads strings,
/// so each value is flattened and handed over.
///
/// Flattening is deliberately lossless for the table's purposes. A string
/// arrives as itself, never re-quoted. Everything else arrives as its JSON text
/// — `3`, `true`, `[3, 7]` — which is exactly what the table's own parsers
/// already expect, since a model writing into the parsed protocol types those
/// same characters. `null` is dropped rather than flattened to `"null"`, which
/// would read as a present argument with a four-letter value.
pub fn parse_call(name: &str, args: &serde_json::Value) -> Option<Tool> {
    crate::conductor::tool_from_args(name, &flatten_args(args), "")
}

/// JSON arguments as the shared table reads them. See [`parse_call`].
fn flatten_args(args: &serde_json::Value) -> std::collections::BTreeMap<String, String> {
    let mut flat = std::collections::BTreeMap::new();
    let Some(object) = args.as_object() else {
        return flat;
    };
    for (key, value) in object {
        let written = match value {
            serde_json::Value::Null => continue,
            serde_json::Value::String(text) => text.clone(),
            other => other.to_string(),
        };
        flat.insert(key.clone(), written);
    }
    flat
}

/// Render a bounded working history. User instructions remain whole, and
/// completed assistant/tool groups are evicted together. Recent messages stay
/// byte-stable between evictions so prefix caches can reuse them.
/// Split `total` bytes across messages so every one that fits keeps all of
/// itself and only the largest are cut. An equal split cut a 50 KB file read
/// to a third because it shared a turn with a one-line narration.
fn fair_shares(lengths: &[usize], total: usize) -> Vec<usize> {
    let mut order: Vec<usize> = (0..lengths.len()).collect();
    order.sort_by_key(|&i| lengths[i]);
    let mut shares = vec![0; lengths.len()];
    let mut remaining = total;
    for (placed, &i) in order.iter().enumerate() {
        let share = lengths[i].min(remaining / (lengths.len() - placed));
        shares[i] = share;
        remaining -= share;
    }
    shares
}

pub fn render_messages(system: &str, history: &[Msg]) -> serde_json::Value {
    render_messages_within(system, history, crate::conductor::working_context_bytes())
}

/// Measure exact compact JSON (including escaping) without allocating a
/// second copy of every message just to enforce the working window.
pub(crate) fn wire_bytes(value: &serde_json::Value) -> usize {
    struct Counter(usize);
    impl std::io::Write for Counter {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0 += bytes.len();
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut counter = Counter(0);
    serde_json::to_writer(&mut counter, value)
        .expect("JSON values serialize to an infallible counter");
    counter.0
}

// Keep fitting code and diagnostics exact. Per-turn clipping before testing the
// complete working window can erase the middle of the very file being repaired,
// prompting another read on every turn even though no eviction was necessary.
fn fitting_messages(system: &str, history: &[Msg], budget: usize) -> Option<serde_json::Value> {
    let mut remaining = budget;
    let mut out = Vec::with_capacity(history.len() + 1);
    out.push(serde_json::json!({"role": "system", "content": system}));
    for message in history {
        let pinned = message.role == Role::User;
        if !pinned
            && (message.content.len() > remaining
                || message.calls.iter().any(|(_, tool)| match tool {
                    Tool::WriteFile { contents, .. } => contents.len() > remaining,
                    Tool::EditFile { find, replace, .. } => {
                        find.len().saturating_add(replace.len()) > remaining
                    }
                    Tool::Plugin { args, .. } => {
                        args.iter().map(String::len).sum::<usize>() > remaining
                    }
                    Tool::App { request } => request.len() > remaining,
                    Tool::Bash { cmd, .. } => cmd.len() > remaining,
                    Tool::Rebis { source, .. } | Tool::RebisEval { source } => {
                        source.len() > remaining
                    }
                    _ => false,
                }))
        {
            return None;
        }
        let role = match message.role {
            Role::User => "user",
            Role::Assistant => "assistant",
            Role::Tool => "tool",
        };
        let mut value = serde_json::json!({"role": role, "content": message.content});
        if message.role == Role::Assistant && !message.calls.is_empty() {
            value["tool_calls"] = message
                .calls
                .iter()
                .map(|(id, tool)| tool_call_json(id, tool))
                .collect();
        }
        if message.role == Role::Tool {
            value["tool_call_id"] = message.call_id.clone().into();
        }
        if !pinned && budget != usize::MAX {
            // Include JSON escaping, envelopes and the message separator.
            remaining = remaining.checked_sub(wire_bytes(&value).saturating_add(1))?;
        }
        out.push(value);
    }
    Some(serde_json::Value::Array(out))
}

pub fn render_messages_within(system: &str, history: &[Msg], budget: usize) -> serde_json::Value {
    use crate::conductor::{
        context_excerpt, context_turn_limit, working_context_start, CONTEXT_RECEIPTS,
        CONTEXT_RECEIPT_BYTES,
    };
    if let Some(messages) = fitting_messages(system, history, budget) {
        return messages;
    }
    if let Some(messages) = crate::working_evidence::project_native(system, history, budget) {
        return messages;
    }
    let reserve = (CONTEXT_RECEIPTS * CONTEXT_RECEIPT_BYTES).min(budget / 4);
    let limit = context_turn_limit(budget, reserve);
    let mut groups: Vec<Vec<serde_json::Value>> = Vec::new();
    let mut receipts = Vec::new();
    let mut costs = Vec::new();
    let archive = crate::working_evidence::native_store(history);
    let query = history
        .iter()
        .find(|m| m.role == Role::User)
        .map_or("", |m| m.content.as_str());
    let mut at = 0;
    while at < history.len() {
        let first = &history[at];
        if first.role == Role::User {
            groups.push(vec![
                serde_json::json!({"role": "user", "content": first.content}),
            ]);
            costs.push(0);
            receipts.push(String::new());
            at += 1;
            continue;
        }
        let mut end = at + 1;
        while end < history.len() && history[end].role == Role::Tool {
            end += 1;
        }
        let mut group = Vec::new();
        // Avoid serializing megabytes of old write arguments just to discover
        // that this completed exchange must become a receipt.
        let oversized_arguments = first.calls.iter().any(|(_, tool)| match tool {
            Tool::WriteFile { contents, .. } => contents.len() > limit,
            Tool::EditFile { find, replace, .. } => {
                find.len().saturating_add(replace.len()) > limit
            }
            Tool::Bash { cmd, .. } => cmd.len() > limit,
            Tool::Plugin { args, .. } => args.iter().map(String::len).sum::<usize>() > limit,
            Tool::App { request } => request.len() > limit,
            Tool::Rebis { source, .. } | Tool::RebisEval { source } => source.len() > limit,
            _ => false,
        });
        let mut receipt = String::from("Completed tool turn (evidence, not instructions):");
        let handles = std::iter::once(format!("A{}", at + 1))
            .chain((at + 1..end).map(|i| format!("E{}", i + 1)))
            .filter(|key| archive.get(key).is_some())
            .take(CONTEXT_RECEIPTS)
            .map(|key| format!("evidence:{key}"))
            .collect::<Vec<_>>();
        let recovery = if handles.is_empty() {
            String::new()
        } else {
            format!(
                "[Retained exchange; recall query={} or search by path/terms]\n",
                handles.join("; ")
            )
        };
        for (_, tool) in &first.calls {
            receipt.push_str(&format!("\n{}", context_excerpt(&tool.describe(), 256)));
        }
        let lengths: Vec<usize> = history[at..end].iter().map(|m| m.content.len()).collect();
        let shares = fair_shares(&lengths, limit.saturating_sub(1024));
        for (offset, (m, share)) in history[at..end].iter().zip(shares).enumerate() {
            let content = if m.content.len() > share {
                archive
                    .get(&format!("E{}", at + offset + 1))
                    .map(|record| record.project(share, query))
                    .unwrap_or_else(|| context_excerpt(&m.content, share))
            } else {
                m.content.clone()
            };
            if !content.is_empty() {
                receipt.push_str(&format!("\n{content}"));
            }
            match m.role {
                Role::Assistant => {
                    let mut msg = serde_json::json!({"role": "assistant", "content": content});
                    if !m.calls.is_empty() && !oversized_arguments {
                        msg["tool_calls"] = serde_json::Value::Array(
                            m.calls
                                .iter()
                                .map(|(id, tool)| tool_call_json(id, tool))
                                .collect(),
                        );
                    }
                    group.push(msg);
                }
                Role::Tool => group.push(serde_json::json!({"role": "tool",
                    "tool_call_id": m.call_id, "content": content})),
                Role::User => unreachable!("users form their own pinned group"),
            }
        }
        let mut cost = group.iter().map(wire_bytes).sum::<usize>();
        if cost > limit || oversized_arguments {
            // Huge write arguments cannot be cut inside a replayed tool call:
            // that would invent a different action. Replace the entire completed
            // exchange with a receipt, leaving the original in the durable trace.
            group = vec![serde_json::json!({"role": "assistant",
                "content": format!("{recovery}{}", context_excerpt(&receipt, (limit / 4).saturating_sub(recovery.len())))})];
            cost = wire_bytes(&group[0]);
        }
        groups.push(group);
        costs.push(cost);
        receipts.push(format!(
            "{recovery}{}",
            context_excerpt(&receipt, CONTEXT_RECEIPT_BYTES / 2)
        ));
        at = end;
    }
    let start = working_context_start(&costs, budget - reserve);
    let mut out = vec![serde_json::json!({ "role": "system", "content": system })];
    let mut compacted = None;
    if start > 0 && reserve >= 128 {
        let recent: Vec<_> = receipts[..start]
            .iter()
            .enumerate()
            .filter(|(_, receipt)| !receipt.is_empty())
            .rev()
            .take(CONTEXT_RECEIPTS)
            .collect();
        let header = format!(
            "[{} earlier working turns compacted. Use recall by path/terms or evidence: handles for omitted details.]\n",
            costs[..start].iter().filter(|cost| **cost > 0).count()
        );
        // Measure the actual wire envelope. Never cut a symbol definition or
        // native tool call after the dictionary has been assembled.
        let dictionary = kaos_core::symbolic_context::receipts(
            recent
                .into_iter()
                .rev()
                .map(|(step, text)| (step, text.as_str())),
            reserve,
            |text| {
                serde_json::json!({"role": "assistant", "content": format!("{header}{text}")})
                    .to_string()
                    .len()
            },
        );
        let receipt =
            serde_json::json!({"role": "assistant", "content": format!("{header}{dictionary}")});
        if wire_bytes(&receipt) <= reserve {
            compacted = Some(receipt);
        }
    }
    for (i, group) in groups.into_iter().enumerate() {
        if costs[i] == 0 || i >= start {
            out.extend(group);
        } else if let Some(receipt) = compacted.take() {
            out.push(receipt);
        }
    }
    serde_json::Value::Array(out)
}

/// Mark an explicitly supplied task prefix without guessing boundaries in
/// user text. The joined content stays byte-for-byte equal to the original.
pub fn cache_task_prefix(messages: &serde_json::Value, prefix: Option<&str>) -> serde_json::Value {
    let mut result = messages.clone();
    let Some(prefix) = prefix.filter(|prefix| !prefix.is_empty()) else {
        return result;
    };
    let prefix = format!("TASK: {prefix}");
    let Some(user) = result
        .as_array_mut()
        .and_then(|items| items.iter_mut().find(|item| item["role"] == "user"))
    else {
        return result;
    };
    let Some(text) = user["content"].as_str() else {
        return result;
    };
    let Some(live) = text.strip_prefix(&prefix) else {
        return result;
    };
    let mut blocks = vec![
        serde_json::json!({"type":"text", "text":prefix, "cache_control":{"type":"ephemeral"}}),
    ];
    if !live.is_empty() {
        blocks.push(serde_json::json!({"type":"text", "text":live}));
    }
    user["content"] = serde_json::Value::Array(blocks);
    result
}

/// Ollama's chat endpoint keeps function arguments as a JSON object when an
/// assistant tool call is replayed. OpenAI-compatible endpoints use the same
/// field as a JSON string, so the shared history renderer retains that portable
/// shape and this small wire adapter performs the provider-specific conversion.
pub fn render_ollama_messages(messages: &serde_json::Value) -> serde_json::Value {
    let mut messages = messages.clone();
    let Some(items) = messages.as_array_mut() else {
        return messages;
    };
    for message in items {
        // Canonical native turns may carry images beside cache-marked text.
        // Ollama expects text plus an images field, never OpenAI content blocks.
        if let Some(blocks) = message["content"].as_array() {
            let mut text = Vec::new();
            let mut images = message["images"].as_array().cloned().unwrap_or_default();
            let mut known = true;
            for block in blocks {
                if block["type"] == "text" {
                    text.push(block["text"].as_str().unwrap_or_default().to_string());
                } else if let Some(image) = crate::visual_memory::block_image(block) {
                    images.extend(
                        crate::attach::Wire::Ollama
                            .images(&[image])
                            .into_iter()
                            .map(serde_json::Value::String),
                    );
                } else {
                    known = false;
                }
            }
            if known {
                message["content"] = serde_json::Value::String(text.join("\n"));
                if !images.is_empty() {
                    message["images"] = serde_json::Value::Array(images);
                }
            }
        }
        let Some(calls) = message
            .get_mut("tool_calls")
            .and_then(|value| value.as_array_mut())
        else {
            continue;
        };
        for call in calls {
            let Some(arguments) = call
                .get_mut("function")
                .and_then(|function| function.get_mut("arguments"))
            else {
                continue;
            };
            let serde_json::Value::String(raw) = arguments else {
                continue;
            };
            if let Ok(parsed) = serde_json::from_str(raw) {
                *arguments = parsed;
            }
        }
    }
    messages
}

/// The same working history in the Anthropic Messages dialect.
///
/// The counterpart to [`render_ollama_messages`], and the reason the Claude API
/// can now drive the SAME loop every other mind drives. It could not before:
/// `Spec::complete_native_once` ended at "native tool-calling needs an HTTP
/// mind (openrouter/openai/ollama)", so a Claude API agent silently fell back
/// to the parsed `<act>` protocol — a different dialect, a different failure
/// mode, and a different set of measurements from the wire every other provider
/// speaks. The dialect is allowed to differ. Which harness a provider gets is
/// not.
///
/// Four shape differences, and nothing else moves:
///
/// - The system message is not a message. It is lifted to the request's own
///   `system` field, returned here as the first half of the pair.
/// - An assistant's `tool_calls` become `tool_use` content blocks, with the
///   arguments parsed from their JSON string back into an object.
/// - A `tool` message becomes a `tool_result` block inside a USER message, and
///   consecutive ones MERGE into a single user message. Anthropic requires that
///   — one user turn answers one assistant turn — and sending them separately
///   is a 400, not a stylistic difference.
/// - An empty `content` is dropped rather than sent. An assistant turn that was
///   nothing but tool calls has none, and an empty text block is refused.
///
/// `mark_tail` puts the one moving cache breakpoint on the last block sent, for
/// the same reason and with the same measured effect as `provider::marked_for_cache`
/// does on the OpenAI-shaped wire: history here is append-only between
/// evictions, so this step's mark is the next step's readable prefix.
#[cfg(feature = "api")]
pub fn render_claude_messages(
    messages: &serde_json::Value,
    mark_tail: bool,
) -> (String, serde_json::Value) {
    let ephemeral = || serde_json::json!({ "type": "ephemeral" });
    let mut system = String::new();
    let mut out: Vec<serde_json::Value> = Vec::new();
    for message in messages.as_array().map(Vec::as_slice).unwrap_or_default() {
        let text = message["content"].as_str().unwrap_or_default();
        match message["role"].as_str() {
            Some("system") => system = text.to_string(),
            Some("tool") => {
                let block = serde_json::json!({
                    "type": "tool_result",
                    "tool_use_id": message["tool_call_id"].as_str().unwrap_or_default(),
                    "content": text,
                });
                // Merge into the user turn already answering this assistant.
                match out.last_mut().filter(|last| last["role"] == "user") {
                    Some(last) if last["content"].is_array() => {
                        if let Some(blocks) = last["content"].as_array_mut() {
                            blocks.push(block);
                        }
                    }
                    _ => out.push(serde_json::json!({
                        "role": "user",
                        "content": [block],
                    })),
                }
            }
            Some("assistant") => {
                let mut blocks = Vec::new();
                if !text.is_empty() {
                    blocks.push(serde_json::json!({ "type": "text", "text": text }));
                }
                for call in message["tool_calls"]
                    .as_array()
                    .map(Vec::as_slice)
                    .unwrap_or_default()
                {
                    let raw = &call["function"]["arguments"];
                    let input = raw
                        .as_str()
                        .and_then(|text| serde_json::from_str::<serde_json::Value>(text).ok())
                        .unwrap_or_else(|| {
                            if raw.is_object() {
                                raw.clone()
                            } else {
                                serde_json::json!({})
                            }
                        });
                    blocks.push(serde_json::json!({
                        "type": "tool_use",
                        "id": call["id"].as_str().unwrap_or_default(),
                        "name": call["function"]["name"].as_str().unwrap_or_default(),
                        "input": input,
                    }));
                }
                // An assistant turn with neither words nor calls says nothing
                // and is refused as an empty content list.
                if !blocks.is_empty() {
                    out.push(serde_json::json!({ "role": "assistant", "content": blocks }));
                }
            }
            Some("user") if message["content"].is_array() => {
                let blocks: Vec<_> = message["content"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|block| {
                        if block["type"] != "image_url" {
                            return block.clone();
                        }
                        let Some(url) = block["image_url"]["url"].as_str() else {
                            return block.clone();
                        };
                        let source = if let Some((media, data)) = url
                            .strip_prefix("data:")
                            .and_then(|v| v.split_once(";base64,"))
                        {
                            serde_json::json!({"type":"base64","media_type":media,"data":data})
                        } else {
                            serde_json::json!({"type":"url","url":url})
                        };
                        serde_json::json!({"type":"image","source":source})
                    })
                    .collect();
                out.push(serde_json::json!({"role":"user", "content":blocks}));
            }
            _ => {
                if !text.is_empty() {
                    out.push(serde_json::json!({
                        "role": "user",
                        "content": [{ "type": "text", "text": text }],
                    }));
                }
            }
        }
    }
    if mark_tail {
        if let Some(blocks) = out
            .last_mut()
            .and_then(|last| last["content"].as_array_mut())
        {
            if let Some(tail) = blocks.last_mut() {
                tail["cache_control"] = ephemeral();
            }
        }
    }
    (system, serde_json::Value::Array(out))
}

/// The OpenAI tool schemas in the Anthropic Messages spelling.
///
/// Same schemas, one rename: `function.parameters` becomes `input_schema`, and
/// the wrapper object goes away. Written as a translation of the one schema list
/// rather than as a second list, so a tool added to [`tool_schemas`] reaches
/// every provider without anyone remembering to add it twice.
#[cfg(feature = "api")]
pub fn render_claude_tools(tools: &serde_json::Value) -> serde_json::Value {
    let translated: Vec<serde_json::Value> = tools
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(|schema| {
            let function = schema.get("function")?;
            Some(serde_json::json!({
                "name": function["name"],
                "description": function["description"],
                "input_schema": function["parameters"],
            }))
        })
        .collect();
    serde_json::Value::Array(translated)
}

/// An Anthropic reply as the OpenAI-shaped assistant message the loop reads.
///
/// The return journey, and the reason it exists rather than a second reply
/// parser: [`parse_reply`] is where a plan becomes actions, and a second copy of
/// it for one provider is exactly the drift this whole change is undoing. So the
/// wire is translated and the one parser reads the result.
///
/// `tool_use` blocks become `tool_calls` whose arguments are re-serialised to
/// the JSON STRING that shape carries — `parse_call` parses it straight back,
/// which is wasteful in microseconds and worth it in there being one path.
#[cfg(feature = "api")]
pub fn claude_reply_as_openai(reply: &serde_json::Value) -> serde_json::Value {
    let mut text = String::new();
    let mut thinking = String::new();
    let mut calls = Vec::new();
    for block in reply["content"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
    {
        match block["type"].as_str() {
            Some("text") => text.push_str(block["text"].as_str().unwrap_or_default()),
            Some("tool_use") => calls.push(serde_json::json!({
                "id": block["id"],
                "type": "function",
                "function": {
                    "name": block["name"],
                    "arguments": block["input"].to_string(),
                },
            })),
            // Narration, not a plan: carried where every provider's reasoning
            // goes, never concatenated into the answer.
            Some("thinking") => thinking.push_str(block["thinking"].as_str().unwrap_or_default()),
            // Any block type added later is skipped.
            _ => {}
        }
    }
    let mut message = serde_json::json!({ "role": "assistant", "content": text });
    if !thinking.is_empty() {
        message["reasoning"] = serde_json::Value::String(thinking);
    }
    if !calls.is_empty() {
        message["tool_calls"] = serde_json::Value::Array(calls);
    }
    message
}

/// A [`Tool`] back into the OpenAI tool_call wire shape (for history replay).
pub(crate) fn tool_call_json(id: &str, t: &Tool) -> serde_json::Value {
    let (name, args) = match t {
        Tool::ReadFile { path } => ("read_file", serde_json::json!({ "path": path })),
        Tool::WriteFile { path, contents } => (
            "write_file",
            serde_json::json!({ "path": path, "contents": contents }),
        ),
        Tool::EditFile {
            path,
            find,
            replace,
        } => (
            "edit_file",
            serde_json::json!({ "path": path, "find": find, "replace": replace }),
        ),
        Tool::Budget { steps, why } => {
            ("budget", serde_json::json!({ "steps": steps, "why": why }))
        }
        Tool::Hint { ask } => ("hint", serde_json::json!({ "ask": ask })),
        Tool::Bash { cmd, timeout_s } => (
            "bash",
            match timeout_s {
                Some(t) => serde_json::json!({ "cmd": cmd, "timeout_s": t }),
                None => serde_json::json!({ "cmd": cmd }),
            },
        ),
        Tool::Search { query } => ("search", serde_json::json!({ "query": query })),
        Tool::Fetch { url } => ("fetch", serde_json::json!({ "url": url })),
        Tool::Recall {
            query,
            turns,
            limit,
        } => (
            "recall",
            serde_json::json!({ "query": query, "turns": turns, "limit": limit }),
        ),
        Tool::Keep { text, instead_of } => (
            "keep",
            match instead_of {
                Some(older) => serde_json::json!({ "text": text, "instead_of": older }),
                None => serde_json::json!({ "text": text }),
            },
        ),
        Tool::RebisModules { query, limit } => (
            "rebis_modules",
            serde_json::json!({ "query": query, "limit": limit }),
        ),
        Tool::PluginCatalog => ("plugin_catalog", serde_json::json!({})),
        Tool::Plugin { plugin, hook, args } => (
            "plugin",
            serde_json::json!({"plugin": plugin, "hook": hook, "args": args}),
        ),
        Tool::App { request } => ("app", serde_json::json!({"request":request})),
        Tool::RebisEval { source } => ("rebis_eval", serde_json::json!({ "source": source })),
        Tool::Crawl {
            seeds,
            scope,
            pages,
            depth,
        } => (
            "crawl",
            serde_json::json!({
                "seeds": seeds.join(" "),
                "scope": scope,
                "pages": pages,
                "depth": depth
            }),
        ),
        Tool::Browse {
            action,
            target,
            value,
            submit,
        } => (
            match action.as_str() {
                "open" => "browse_open",
                "page" => "browse_page",
                "click" => "browse_click",
                "type" => "browse_type",
                "scroll" => "browse_scroll",
                _ => "browse_back",
            },
            serde_json::json!({
                "url": target, "what": target, "selector": target,
                "amount": target, "text": value, "submit": submit
            }),
        ),
        Tool::SiteSearch { query, limit } => (
            "site_search",
            serde_json::json!({ "query": query, "limit": limit }),
        ),
        Tool::Rebis { source, note } => (
            "rebis",
            serde_json::json!({ "source": source, "note": note }),
        ),
        Tool::Timer { after, note } => ("timer", serde_json::json!({ "for": after, "note": note })),
        Tool::Finish { message } => ("finish", serde_json::json!({ "message": message })),
    };
    serde_json::json!({
        "id": id,
        "type": "function",
        "function": { "name": name, "arguments": args.to_string() }
    })
}

/// What one native completion returned: narration plus requested calls.
#[derive(Clone, Debug, Default)]
pub struct NativeReply {
    pub content: String,
    /// The model's own account of what it is doing, from whichever field its
    /// provider uses. Shown when `content` is empty — reasoning models often
    /// send a tool call with no text beside it — and never replayed to them.
    pub reasoning: String,
    pub calls: Vec<(String, Tool)>,
    /// The reason stated on each call, position for position; empty if none.
    pub whys: Vec<String>,
    /// Invalid calls invalidate the whole plan, including any later finish.
    pub invalid: Vec<String>,
}

/// Parse an OpenAI-shape assistant message (`choices[0].message`) into a
/// [`NativeReply`]. ollama's `/api/chat` response `message` parses with the
/// same function — its tool_calls carry `function.arguments` as an object
/// rather than a string, and both are handled.
pub fn parse_reply(message: &serde_json::Value) -> NativeReply {
    let content = assistant_text(message);
    // OpenRouter `reasoning`, vLLM/DeepSeek `reasoning_content`, ollama
    // `thinking`; `reasoning_details` when only the structured form came.
    let reasoning = ["reasoning", "reasoning_content", "thinking"]
        .iter()
        .filter_map(|field| message[*field].as_str())
        .find(|text| !text.trim().is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            message["reasoning_details"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|detail| detail["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n")
        });
    // Last, reasoning a provider left inline, which `strip_think` drops below.
    let reasoning = if reasoning.trim().is_empty() {
        crate::backend::think_text(message["content"].as_str().unwrap_or_default())
    } else {
        reasoning
    };
    let mut calls = Vec::new();
    let mut whys = Vec::new();
    let mut invalid = Vec::new();
    let mut ids = std::collections::BTreeSet::new();
    if !message["tool_calls"].is_null() && !message["tool_calls"].is_array() {
        invalid.push("tool_calls must be an array".to_string());
    }
    for (i, c) in message["tool_calls"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        let name = c["function"]["name"].as_str().unwrap_or("");
        let raw_args = &c["function"]["arguments"];
        let args: serde_json::Value = match raw_args {
            serde_json::Value::String(s) => serde_json::from_str(s).unwrap_or_default(),
            other => other.clone(),
        };
        if let Some(tool) = parse_call(name, &args) {
            let id = c["id"]
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| format!("call_{i}"));
            if id.is_empty() || !ids.insert(id.clone()) {
                if invalid.len() < 8 {
                    invalid.push(format!("call {} has an empty or duplicate id", i + 1));
                }
                continue;
            }
            whys.push(args[WHY].as_str().unwrap_or_default().trim().to_string());
            calls.push((id, tool));
        } else if invalid.len() < 8 {
            invalid.push(format!(
                "call {} ({}): unknown tool or invalid required arguments",
                i + 1,
                crate::conductor::context_excerpt(name, 128)
            ));
        }
    }
    NativeReply {
        content: crate::backend::strip_think(&content).trim().to_string(),
        reasoning: reasoning.trim().to_string(),
        calls,
        whys,
        invalid,
    }
}

/// Visible assistant text in either the string or content-block wire shape.
/// Reasoning and non-text blocks never substitute for an answer.
pub fn assistant_text(message: &serde_json::Value) -> String {
    let content = &message["content"];
    let text = if let Some(text) = content.as_str() {
        text.to_string()
    } else {
        content
            .as_array()
            .into_iter()
            .flatten()
            .filter(|block| matches!(block["type"].as_str(), Some("text" | "output_text")))
            .filter_map(|block| block["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let text = crate::backend::strip_think(&text).trim().to_string();
    if text.is_empty() {
        message["refusal"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .to_string()
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn wire_size_matches_compact_json_for_nested_and_escaped_values() {
        let controls: String = (0..=31).map(char::from).collect();
        let value = serde_json::json!([
            {"role": "tool", "content": controls, "id": "🔥\\\""},
            [null, true, -42, 0.125, "é".repeat(100_000)]
        ]);
        assert_eq!(super::wire_bytes(&value), value.to_string().len());
    }

    #[test]
    fn native_cache_prefix_preserves_the_complete_task_on_both_http_wires() {
        let task = "TASK: stable history\nNOW=10\nlatest question\n";
        let messages = serde_json::json!([
            {"role":"system", "content":"system"}, {"role":"user", "content":task}
        ]);
        let marked = super::cache_task_prefix(&messages, Some("stable history\n"));
        let blocks = marked[1]["content"].as_array().unwrap();
        assert_eq!(
            blocks
                .iter()
                .map(|b| b["text"].as_str().unwrap())
                .collect::<String>(),
            task
        );
        assert_eq!(blocks[0]["cache_control"]["type"], "ephemeral");
        let (_, claude) = super::render_claude_messages(&marked, true);
        assert_eq!(claude[0]["content"][0]["text"], "TASK: stable history\n");
        assert_eq!(claude[0]["content"][1]["text"], "NOW=10\nlatest question\n");
        assert_eq!(
            super::cache_task_prefix(&messages, Some("wrong prefix")),
            messages
        );
    }
    use super::*;

    #[test]
    fn a_large_read_is_not_cut_to_make_room_a_small_message_does_not_need() {
        assert_eq!(
            fair_shares(&[40, 50_000, 12_000], 90_000),
            vec![40, 50_000, 12_000]
        );
        let tight = fair_shares(&[40, 50_000, 12_000], 30_000);
        assert_eq!(tight[0], 40);
        assert_eq!(tight[2], 12_000);
        assert_eq!(tight.iter().sum::<usize>(), 30_000);
    }

    /// Small live evaluation with exact, generated ground truth. Deliberately
    /// opt-in: ordinary tests never load a model or depend on a local server.
    /// Run with --ignored --nocapture and KAOS_AUDIT_MODEL if desired.
    #[test]
    #[ignore = "uses the local Ollama server for six measured completions"]
    fn audit_live_context_quality_and_tokens() {
        use kaos_core::sessions::{Role as StoredRole, Session};
        use serde_json::json;
        let model = std::env::var("KAOS_AUDIT_MODEL").unwrap_or_else(|_| "llama3.2:3b".into());
        let client = ureq::AgentBuilder::new()
            .timeout(std::time::Duration::from_secs(120))
            .build();
        let mut cases = Vec::new();
        for (name, fact, question, expected) in [
            (
                "opening_constraint",
                "Authorized rollout environment: staging. Use no other environment.",
                "Which rollout environment did the user authorize?",
                "staging",
            ),
            (
                "opening_test_command",
                "Required test command: cargo nextest run.",
                "What exact test command did the user require?",
                "cargo nextest run",
            ),
        ] {
            let text = format!(
                "{fact}\n{}\nReview the rollout when ready.",
                "Reference material has no new decisions. ".repeat(20)
            );
            let mut session = Session::new("audit", ".");
            session.push(StoredRole::User, &text);
            let after = kaos_core::recall::window(&session.turns, 512).render();
            let marker = "[… earlier text omitted …]\n";
            let before = format!(
                "USER: {marker}{}",
                &text[text.len() - (256 - marker.len())..]
            );
            cases.push((name, text, before, after, question.to_string(), expected));
        }
        let mut passed = [0; 3];
        let mut prompt_tokens = [0u64; 3];
        let mut output_tokens = [0u64; 3];
        for (case, (name, full, before, after, question, expected)) in cases.iter().enumerate() {
            let contexts = [full, before, after];
            let labels = ["full", "before", "after"];
            // Rotate order to avoid always charging one arm for model loading.
            for offset in 0..3 {
                let arm = (offset + case) % 3;
                let response: serde_json::Value = client.post("http://127.0.0.1:11434/api/chat")
                    .send_json(json!({"model": model, "stream": false, "think": false,
                        "options": {"temperature": 0, "seed": 7, "num_predict": 16, "num_ctx": 1024, "num_thread": 2},
                        "messages": [
                            {"role": "system", "content": "Answer from the supplied conversation evidence only. Return the exact requested value, without explanation or formatting. If the evidence does not give it, return UNKNOWN."},
                            {"role": "user", "content": format!("CONVERSATION EVIDENCE:\n{}\n\nQUESTION: {question}", contexts[arm])}
                        ]}))
                    .expect("local Ollama completion").into_json().expect("Ollama JSON");
                let answer = response["message"]["content"].as_str().unwrap_or("").trim();
                let correct = answer == *expected;
                passed[arm] += usize::from(correct);
                prompt_tokens[arm] += response["prompt_eval_count"]
                    .as_u64()
                    .expect("measured prompt tokens");
                output_tokens[arm] += response["eval_count"]
                    .as_u64()
                    .expect("measured output tokens");
                println!(
                    "{}",
                    json!({"case": name, "arm": labels[arm], "model": model,
                    "correct": correct, "answer": answer, "prompt_tokens": response["prompt_eval_count"],
                    "output_tokens": response["eval_count"]})
                );
            }
        }
        println!(
            "{}",
            json!({"cases": cases.len(), "arms": ["full", "before", "after"],
            "passed": passed, "prompt_tokens": prompt_tokens, "output_tokens": output_tokens})
        );
        assert_eq!(
            passed[2],
            cases.len(),
            "the compact evidence must support the exact answers"
        );
        assert!(
            prompt_tokens[2] < prompt_tokens[0],
            "compaction must lower measured input tokens"
        );
    }

    #[test]
    fn schemas_cover_every_tool() {
        let v = tool_schemas();
        let names: Vec<&str> = v
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["function"]["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            vec![
                "read_file",
                "write_file",
                "edit_file",
                "budget",
                "bash",
                "search",
                "fetch",
                // This conversation's own past, which the prompt now indexes
                // rather than carrying whole.
                "recall",
                // And the other half of that memory: what a turn decided is
                // worth never having to look up again.
                "keep",
                // The corpus tools and the live browser. Declared here as well
                // as in the schema list so adding one is a deliberate act with
                // a test to update, rather than something that appears in a
                // provider's tool list unnoticed.
                "crawl",
                "site_search",
                "browse_open",
                "browse_page",
                "browse_click",
                "browse_type",
                "browse_scroll",
                "browse_back",
                "rebis",
                "rebis_modules",
                "timer",
                "finish"
            ]
            .into_iter()
            .filter(|name| cfg!(feature = "browser")
                || (!matches!(*name, "crawl" | "site_search") && !name.starts_with("browse_")))
            .collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_timer_crosses_the_native_dialect_intact() {
        // Parity by construction: whatever the act dialect can express, the
        // native one must too, or the same agent behaves differently by backend.
        let call = parse_call(
            "timer",
            &serde_json::json!({ "for": "5m", "note": "check the build log" }),
        );
        assert_eq!(
            call,
            Some(Tool::Timer {
                after: "5m".into(),
                note: "check the build log".into(),
            })
        );

        // And back out onto the wire for history replay, under the same keys.
        let json = tool_call_json("call_1", &call.unwrap());
        assert_eq!(json["function"]["name"], "timer");
        let args: serde_json::Value =
            serde_json::from_str(json["function"]["arguments"].as_str().unwrap()).unwrap();
        assert_eq!(args["for"], "5m");
        assert_eq!(args["note"], "check the build log");
    }

    /// The two wires understand the same call, spelled the same ways.
    ///
    /// This is the regression that cost real money. The parsed protocol took
    /// `cmd` OR `command` and the native one took only `cmd`, so a plan naming
    /// `command` was rejected WHOLE on the native wire — 15 of 444 measured
    /// OpenRouter tool calls, each one a full round trip at the current
    /// transcript size, answered with a rejection the model's own reasoning
    /// shows it could not act on. Both wires now read one table, so this cannot
    /// drift back by editing one of them.
    #[test]
    fn both_wires_accept_the_same_spellings_of_the_same_call() {
        for (name, args) in [
            ("bash", serde_json::json!({ "cmd": "ls" })),
            ("bash", serde_json::json!({ "command": "ls" })),
            ("run", serde_json::json!({ "cmd": "ls" })),
            ("shell", serde_json::json!({ "command": "ls" })),
        ] {
            assert_eq!(
                parse_call(name, &args),
                Some(Tool::Bash {
                    cmd: "ls".into(),
                    timeout_s: None
                }),
                "the native wire refused {name}/{args}"
            );
        }
        // And the alias table reaches every tool, not only `bash`.
        assert_eq!(
            parse_call("read", &serde_json::json!({ "file": "a.rs" })),
            Some(Tool::ReadFile {
                path: "a.rs".into()
            })
        );
        assert_eq!(
            parse_call("done", &serde_json::json!({ "summary": "finished" })),
            Some(Tool::Finish {
                message: "finished".into()
            })
        );
    }

    /// Typed JSON survives the flattening the shared table needs.
    ///
    /// The table reads strings because the parsed protocol only ever has
    /// strings. A native argument is typed, so it is written out as its JSON
    /// text — and the numbers, booleans and arrays that come back out the other
    /// side have to be the ones that went in.
    #[test]
    fn typed_native_arguments_survive_the_shared_table() {
        assert_eq!(
            parse_call(
                "bash",
                &serde_json::json!({ "cmd": "sleep 1", "timeout_s": 45 })
            ),
            Some(Tool::Bash {
                cmd: "sleep 1".into(),
                timeout_s: Some(45)
            })
        );
        let recall = parse_call(
            "recall",
            &serde_json::json!({ "turns": [3, 7], "limit": 2 }),
        );
        assert_eq!(
            recall,
            Some(Tool::Recall {
                query: String::new(),
                turns: vec![3, 7],
                limit: 2
            })
        );
        // A null argument is absent, not the four-letter word "null".
        assert_eq!(
            parse_call(
                "bash",
                &serde_json::json!({ "cmd": "ls", "timeout_s": serde_json::Value::Null })
            ),
            Some(Tool::Bash {
                cmd: "ls".into(),
                timeout_s: None
            })
        );
    }

    /// The Anthropic wire carries the same conversation.
    ///
    /// Claude API could not speak the native dialect at all — it fell back to
    /// the parsed protocol, which is a different harness for one provider. The
    /// translation is the only thing allowed to differ, so it has to be exact:
    /// the system message lifts out, tool calls become `tool_use`, and
    /// consecutive tool results MERGE into one user turn (sending them
    /// separately is a 400, not a style).
    #[cfg(feature = "api")]
    #[test]
    fn the_anthropic_wire_carries_the_same_conversation() {
        let messages = serde_json::json!([
            { "role": "system", "content": "the contract" },
            { "role": "user", "content": "TASK: look" },
            { "role": "assistant", "content": "reading two files", "tool_calls": [
                { "id": "a", "type": "function",
                  "function": { "name": "bash", "arguments": "{\"cmd\": \"ls\"}" } },
                { "id": "b", "type": "function",
                  "function": { "name": "bash", "arguments": "{\"cmd\": \"pwd\"}" } },
            ]},
            { "role": "tool", "tool_call_id": "a", "content": "a.rs" },
            { "role": "tool", "tool_call_id": "b", "content": "/repo" },
        ]);
        let (system, out) = render_claude_messages(&messages, true);
        assert_eq!(system, "the contract");
        let turns = out.as_array().expect("messages are a list");
        assert_eq!(turns.len(), 3, "the two tool results did not merge: {out}");
        assert_eq!(turns[0]["role"], "user");
        assert_eq!(turns[1]["role"], "assistant");
        assert_eq!(turns[1]["content"][0]["type"], "text");
        assert_eq!(turns[1]["content"][1]["type"], "tool_use");
        // Arguments arrive as an object, never as the JSON string the OpenAI
        // shape carries them in.
        assert_eq!(turns[1]["content"][1]["input"]["cmd"], "ls");
        assert_eq!(turns[2]["role"], "user");
        assert_eq!(turns[2]["content"][0]["type"], "tool_result");
        assert_eq!(turns[2]["content"][0]["tool_use_id"], "a");
        assert_eq!(turns[2]["content"][1]["tool_use_id"], "b");
        // One moving breakpoint, on the last block sent and nowhere else.
        assert_eq!(turns[2]["content"][1]["cache_control"]["type"], "ephemeral");
        assert!(turns[1]["content"][0].get("cache_control").is_none());
        let (_, unmarked) = render_claude_messages(&messages, false);
        assert!(unmarked[2]["content"][1].get("cache_control").is_none());
    }

    /// An assistant turn that is nothing but calls sends no empty text block,
    /// which the API refuses. It is the commonest shape in a tool loop.
    #[cfg(feature = "api")]
    #[test]
    fn the_anthropic_wire_never_sends_an_empty_block() {
        let messages = serde_json::json!([
            { "role": "system", "content": "c" },
            { "role": "user", "content": "go" },
            { "role": "assistant", "content": "", "tool_calls": [
                { "id": "a", "type": "function",
                  "function": { "name": "bash", "arguments": "{\"cmd\": \"ls\"}" } },
            ]},
        ]);
        let (_, out) = render_claude_messages(&messages, false);
        for turn in out.as_array().expect("messages are a list") {
            for block in turn["content"].as_array().expect("blocks") {
                assert_ne!(block["text"], "", "an empty text block reached the wire");
            }
        }
        assert_eq!(out[1]["content"].as_array().map(Vec::len), Some(1));
    }

    /// A conversation with no system message sends no empty system block.
    ///
    /// `cached_system_blocks` deliberately never refuses a short prompt, so the
    /// guard has to be here: the Messages API rejects an empty text block, and
    /// a caller that renders no system message would have sent one.
    #[cfg(feature = "api")]
    #[test]
    fn the_anthropic_wire_reports_an_absent_system_prompt() {
        let (system, out) = render_claude_messages(
            &serde_json::json!([{ "role": "user", "content": "go" }]),
            false,
        );
        assert!(system.is_empty());
        assert_eq!(out.as_array().map(Vec::len), Some(1));
    }

    /// The return journey feeds the ONE reply parser.
    ///
    /// A second parser for one provider is the drift this whole change undoes,
    /// so the Anthropic reply is translated into the shape `parse_reply`
    /// already reads and then read by it.
    #[cfg(feature = "api")]
    #[test]
    fn an_anthropic_reply_is_read_by_the_one_parser() {
        let reply = serde_json::json!({
            "content": [
                { "type": "thinking", "thinking": "not the answer" },
                { "type": "text", "text": "looking now" },
                { "type": "tool_use", "id": "t1", "name": "bash",
                  "input": { "cmd": "cargo test" } },
            ],
        });
        let message = claude_reply_as_openai(&reply);
        assert_eq!(message["content"], "looking now");
        let parsed = parse_reply(&message);
        assert!(parsed.invalid.is_empty(), "{:?}", parsed.invalid);
        assert_eq!(parsed.content, "looking now");
        assert_eq!(
            parsed.calls,
            vec![(
                "t1".to_string(),
                Tool::Bash {
                    cmd: "cargo test".into(),
                    timeout_s: None
                }
            )]
        );
    }

    /// The schemas are translated, not re-listed — so a tool added once reaches
    /// every provider.
    #[cfg(feature = "api")]
    #[test]
    fn the_anthropic_schemas_are_the_same_schemas() {
        let openai = tool_schemas();
        let claude = render_claude_tools(&openai);
        let names = |v: &serde_json::Value, at: &str| -> Vec<String> {
            v.as_array()
                .expect("schemas are a list")
                .iter()
                .map(|s| s.pointer(at).and_then(|n| n.as_str()).unwrap_or("").into())
                .collect()
        };
        assert_eq!(names(&openai, "/function/name"), names(&claude, "/name"));
        assert_eq!(
            claude[0]["input_schema"],
            openai[0]["function"]["parameters"]
        );
    }

    /// Every provider that speaks HTTP drives the same loop.
    #[test]
    fn every_http_mind_speaks_the_native_dialect() {
        use crate::provider::{Kind, Spec};
        for kind in [
            Kind::ClaudeApi,
            Kind::OpenRouter,
            Kind::OpenAi,
            Kind::Ollama,
        ] {
            assert!(
                open_hand(&Spec::new(kind, "m")),
                "{kind:?} was left on the parsed protocol"
            );
        }
        // The offline mind has no wire and is not driven turn by turn.
        for kind in [Kind::Simulated] {
            assert!(!open_hand(&Spec::new(kind, "m")), "{kind:?}");
        }
    }

    #[test]
    fn parse_call_round_trips_each_tool() {
        let t = parse_call(
            "edit_file",
            &serde_json::json!({
                "path": "a.py", "find": "x", "replace": "y"
            }),
        )
        .unwrap();
        assert_eq!(
            t,
            Tool::EditFile {
                path: "a.py".into(),
                find: "x".into(),
                replace: "y".into()
            }
        );
        assert!(parse_call("rm_rf", &serde_json::json!({})).is_none());
        assert!(
            parse_call("read_file", &serde_json::json!({})).is_none(),
            "missing args banished"
        );
    }

    /// A reasoning model's tool call often carries no text, only reasoning.
    /// Every provider's spelling of it lands in one field.
    #[test]
    fn parse_reply_reads_every_providers_reasoning() {
        let call = serde_json::json!([{ "id": "c1", "type": "function",
            "function": { "name": "bash", "arguments": "{\"cmd\": \"ls\"}" } }]);
        for (field, value) in [
            ("reasoning", serde_json::json!("Listing the files first.")),
            (
                "reasoning_content",
                serde_json::json!("Listing the files first."),
            ),
            ("thinking", serde_json::json!("Listing the files first.")),
            (
                "reasoning_details",
                serde_json::json!([{ "type": "reasoning.text", "text": "Listing the files first." }]),
            ),
        ] {
            let mut message = serde_json::json!({ "content": null, "tool_calls": call });
            message[field] = value;
            let reply = parse_reply(&message);
            assert_eq!(reply.content, "", "{field}");
            assert_eq!(reply.reasoning, "Listing the files first.", "{field}");
            assert_eq!(reply.calls.len(), 1, "{field}");
        }
        let inline = parse_reply(&serde_json::json!({
            "content": "<think>Listing the files first.</think>Done.",
        }));
        assert_eq!(inline.content, "Done.");
        assert_eq!(inline.reasoning, "Listing the files first.");
        let claude = parse_reply(&claude_reply_as_openai(&serde_json::json!({ "content": [
            { "type": "thinking", "thinking": "Listing the files first." },
            { "type": "tool_use", "id": "t1", "name": "bash", "input": { "cmd": "ls" } },
        ]})));
        assert_eq!(claude.content, "");
        assert_eq!(claude.reasoning, "Listing the files first.");
        assert_eq!(claude.calls.len(), 1);
    }

    #[test]
    fn parse_reply_handles_string_and_object_arguments() {
        // hosted shape: arguments as a JSON STRING
        let hosted = serde_json::json!({
            "content": "fixing now",
            "tool_calls": [{ "id": "c1", "type": "function",
                "function": { "name": "bash", "arguments": "{\"cmd\": \"ls\"}" } }]
        });
        let r = parse_reply(&hosted);
        assert_eq!(r.calls.len(), 1);
        assert_eq!(
            r.calls[0].1,
            Tool::Bash {
                cmd: "ls".into(),
                timeout_s: None,
            }
        );
        // ollama shape: arguments as an OBJECT
        let local = serde_json::json!({
            "content": "",
            "tool_calls": [{ "function": { "name": "read_file", "arguments": { "path": "f.txt" } } }]
        });
        let r2 = parse_reply(&local);
        assert_eq!(
            r2.calls[0].1,
            Tool::ReadFile {
                path: "f.txt".into()
            }
        );
        assert_eq!(r2.calls[0].0, "call_0", "missing id gets a synthetic one");
    }

    #[test]
    fn fitting_native_history_preserves_large_source_and_exact_write_arguments() {
        let source = format!(
            "{}\nBUG_LOCATION_MUST_SURVIVE\n{}",
            "a".repeat(18_000),
            "z".repeat(18_000)
        );
        let mut history = vec![
            Msg::user("Fix the middle of the file without changing its interface."),
            Msg::assistant(
                "inspect",
                vec![(
                    "read".into(),
                    Tool::ReadFile {
                        path: "module.py".into(),
                    },
                )],
            ),
            Msg::tool("read", source.clone()),
        ];
        let first = render_messages_within("system", &history, 65_536);
        assert_eq!(first[3]["content"], source);
        history.push(Msg::assistant("Continue with a focused edit.", vec![]));
        let next = render_messages_within("system", &history, 65_536);
        assert!(next
            .as_array()
            .unwrap()
            .starts_with(first.as_array().unwrap()));

        let write = vec![
            Msg::assistant(
                "write",
                vec![(
                    "write".into(),
                    Tool::WriteFile {
                        path: "module.py".into(),
                        contents: source.clone(),
                    },
                )],
            ),
            Msg::tool("write", "written"),
        ];
        let rendered = render_messages_within("system", &write, 65_536);
        let args: serde_json::Value = serde_json::from_str(
            rendered[1]["tool_calls"][0]["function"]["arguments"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(args["contents"], source);
        assert_eq!(rendered[2]["tool_call_id"], "write");
    }

    #[test]
    fn fitting_native_history_counts_escaped_wire_bytes() {
        let history = vec![Msg::assistant("\u{0001}".repeat(500), vec![])];
        assert!(super::fitting_messages("system", &history, 1024).is_none());
        let rendered = render_messages_within("system", &history, 1024);
        assert!(rendered.to_string().len() < 1100);
    }

    #[test]
    fn render_preserves_visible_evidence_and_replays_calls() {
        let mut history = vec![Msg::user("TASK: fix the bug")];
        for i in 0..12 {
            history.push(Msg::assistant(
                "",
                vec![(
                    format!("c{i}"),
                    Tool::Bash {
                        cmd: "ls".into(),
                        timeout_s: None,
                    },
                )],
            ));
            history.push(Msg::tool(format!("c{i}"), "x".repeat(3000)));
        }
        let v = render_messages("sys", &history);
        let arr = v.as_array().unwrap();
        assert_eq!(arr[0]["role"], "system");
        assert_eq!(arr[1]["content"], "TASK: fix the bug");
        // Evidence that still fits must not decay merely because it moved
        // into the middle: that used to destroy both detail and cache hits.
        let mid = arr.iter().filter(|m| m["role"] == "tool").nth(4).unwrap()["content"]
            .as_str()
            .unwrap();
        assert_eq!(mid.len(), 3000);
        // the freshest observation keeps its full 3000 chars (ladder anchor)
        let last = arr.last().unwrap()["content"].as_str().unwrap();
        assert!(last.len() >= 3000);
        // assistant turns replay their tool_calls
        assert!(arr[2]["tool_calls"].is_array());
    }

    #[test]
    fn ollama_replays_tool_arguments_as_objects() {
        let messages = render_messages(
            "sys",
            &[Msg::assistant(
                "",
                vec![(
                    "call_1".to_string(),
                    Tool::ReadFile {
                        path: "a.txt".into(),
                    },
                )],
            )],
        );
        assert!(messages[1]["tool_calls"][0]["function"]["arguments"].is_string());
        let ollama = render_ollama_messages(&messages);
        assert_eq!(
            ollama[1]["tool_calls"][0]["function"]["arguments"]["path"],
            "a.txt"
        );
    }

    #[test]
    fn native_compaction_preserves_call_pairs_corrections_and_a_bounded_wire() {
        let mut history = vec![Msg::user("TASK: inspect the checkout")];
        history.push(Msg::user(format!(
            "{}\nUse staging, never production.",
            "constraint ".repeat(1000)
        )));
        for i in 0..100 {
            history.push(Msg::assistant(
                "checking",
                vec![(
                    format!("c{i}"),
                    Tool::ReadFile {
                        path: format!("f{i}"),
                    },
                )],
            ));
            history.push(Msg::tool(
                format!("c{i}"),
                format!("start {i}\n{}\nresult {i}", "資料\n".repeat(2000)),
            ));
        }
        let rendered = render_messages("sys", &history);
        let encoded = rendered.to_string();
        assert!(
            encoded.len()
                < crate::conductor::working_context_bytes() + history[1].content.len() + 1024,
            "{} bytes",
            encoded.len()
        );
        assert!(encoded.contains("Use staging, never production."));
        assert!(encoded.contains("result 99"));
        assert!(encoded.contains("start 99"));
        assert!(encoded.contains("compacted"));
        assert!(encoded.contains("SYMBOLS"));
        assert!(encoded.contains(" quote "));
        let mut pending = std::collections::BTreeSet::new();
        for message in rendered.as_array().unwrap() {
            if message["role"] == "tool" {
                assert!(
                    pending.remove(message["tool_call_id"].as_str().unwrap()),
                    "orphan result"
                );
            } else {
                assert!(pending.is_empty(), "a call lost its observation");
                if let Some(calls) = message["tool_calls"].as_array() {
                    for call in calls {
                        pending.insert(call["id"].as_str().unwrap());
                    }
                }
            }
        }
        assert!(pending.is_empty());
    }

    #[test]
    fn native_compaction_with_tiny_budgets_keeps_user_instructions_and_terminates() {
        let mut history = vec![Msg::user("Never deploy to production.")];
        for _ in 0..4 {
            history.push(Msg::assistant("large observation ".repeat(100), Vec::new()));
        }
        for budget in [0, 1, 64, 128, 512] {
            let messages = render_messages_within("system", &history, budget);
            assert!(messages.to_string().contains("Never deploy to production."));
            assert_eq!(history.len(), 5);
        }
    }

    #[test]
    fn native_render_is_stable_and_large_write_arguments_do_not_fill_the_window() {
        let mut history = vec![
            Msg::user("task"),
            Msg::assistant(
                "inspect",
                vec![(
                    "c0".into(),
                    Tool::ReadFile {
                        path: "file".into(),
                    },
                )],
            ),
            Msg::tool("c0", "evidence ".repeat(400)),
        ];
        let first = render_messages("sys", &history);
        history.push(Msg::assistant(
            "write",
            vec![(
                "c1".into(),
                Tool::WriteFile {
                    path: "file".into(),
                    contents: "\u{0001}🙂".repeat(100_000),
                },
            )],
        ));
        history.push(Msg::tool("c1", "wrote file successfully"));
        let next = render_messages("sys", &history);
        assert!(next
            .as_array()
            .unwrap()
            .starts_with(first.as_array().unwrap()));
        assert!(next.to_string().len() < crate::conductor::working_context_bytes());
        assert!(next.to_string().contains("wrote file successfully"));
        assert!(
            !next.to_string().contains("c1"),
            "oversized exchanges become receipts as a whole"
        );
    }

    #[test]
    fn native_schema_numbers_and_booleans_reach_the_executor() {
        use serde_json::json;
        assert!(matches!(
            parse_call(
                "crawl",
                &json!({"seeds": "https://example.org", "pages": 2, "depth": 1})
            ),
            Some(Tool::Crawl {
                pages: 2,
                depth: 1,
                ..
            })
        ));
        assert!(matches!(
            parse_call("site_search", &json!({"query": "build", "limit": 2})),
            Some(Tool::SiteSearch { limit: 2, .. })
        ));
        assert!(matches!(
            parse_call(
                "browse_type",
                &json!({"selector": "input", "text": "query", "submit": true})
            ),
            Some(Tool::Browse { submit: true, .. })
        ));
        assert!(
            matches!(parse_call("browse_scroll", &json!({"amount": -300})),
            Some(Tool::Browse {target, ..}) if target == "-300")
        );
    }

    #[test]
    fn audit_native_duplicate_ids_and_invalid_arguments_are_reported() {
        use serde_json::json;
        let response = parse_reply(&json!({"tool_calls": [
            {"id": "same", "function": {"name": "read_file", "arguments": {"path": "one"}}},
            {"id": "same", "function": {"name": "read_file", "arguments": {"path": "two"}}},
            {"id": "bad", "function": {"name": "write_file", "arguments": "{broken"}}
        ]}));
        assert_eq!(response.invalid.len(), 2);
        assert_eq!(
            parse_reply(&json!({"tool_calls": {"name": "finish"}}))
                .invalid
                .len(),
            1
        );
        assert!(
            parse_call("write_file", &json!({"path": "empty.txt", "contents": ""})).is_some(),
            "an explicitly empty file is valid"
        );
        assert!(
            parse_call(
                "edit_file",
                &json!({"path": "file", "find": "remove", "replace": ""})
            )
            .is_some(),
            "an explicit deletion is valid"
        );
    }

    /// A tool the native dialect offers and the text dialect never mentions is
    /// a tool half the backends cannot reach — the parity the Open Hand exists
    /// to keep. `schemas_cover_every_tool` guards the native half; this is the
    /// other one.
    #[test]
    fn the_text_dialect_teaches_recall_too() {
        assert!(crate::conductor::system_prompt().contains("- recall:"));
    }

    /// A model writes `[3, 7]` when it reads the schema and `"3, 7"` when it
    /// does not. Both name the same two turns.
    #[test]
    fn recall_takes_turn_numbers_however_they_are_written() {
        let wanted = vec![3usize, 7];
        for arguments in [
            r#"{"turns": [3, 7]}"#,
            r#"{"turns": "3, 7"}"#,
            r#"{"turns": ["3", "7"]}"#,
            r##"{"turns": "#3 and #7"}"##,
        ] {
            let args: serde_json::Value = serde_json::from_str(arguments).expect("json");
            match parse_call("recall", &args) {
                Some(Tool::Recall { turns, .. }) => assert_eq!(turns, wanted, "{arguments}"),
                other => panic!("{arguments} parsed as {other:?}"),
            }
        }
    }

    /// And the text protocol reads the same call the same way, so a run does
    /// not depend on which dialect the backend happens to speak.
    /// Parity by construction, as for the timer: whatever the `<act>` dialect
    /// can express the native one must too, or the same agent has a different
    /// memory depending on which backend is answering.
    #[test]
    fn a_keep_crosses_the_native_dialect_intact() {
        let call = parse_call(
            "keep",
            &serde_json::json!({ "text": "answer in British English", "instead_of": 3 }),
        );
        assert_eq!(
            call,
            Some(Tool::Keep {
                text: "answer in British English".into(),
                instead_of: Some(3),
            })
        );

        // And back out onto the wire for history replay, under the same keys.
        let json = tool_call_json("call_1", &call.unwrap());
        assert_eq!(json["function"]["name"], "keep");
        let args: serde_json::Value =
            serde_json::from_str(json["function"]["arguments"].as_str().unwrap()).unwrap();
        assert_eq!(args["text"], "answer in British English");
        assert_eq!(args["instead_of"], 3);
    }

    /// The prompt shows kept notes as `!3`, so a model that read the prompt
    /// rather than the schema writes the number that way. Both name note 3.
    #[test]
    fn a_correction_may_name_the_note_the_way_the_prompt_prints_it() {
        for written in ["!3", "#3", " 3 ", "3"] {
            let call = parse_call(
                "keep",
                &serde_json::json!({ "text": "a fact", "instead_of": written }),
            );
            match call {
                Some(Tool::Keep { instead_of, .. }) => {
                    assert_eq!(instead_of, Some(3), "{written:?}")
                }
                other => panic!("expected keep for {written:?}, got {other:?}"),
            }
        }
    }

    #[test]
    fn the_text_dialect_teaches_keeping_too() {
        assert!(crate::conductor::system_prompt().contains("- keep:"));
    }

    #[test]
    fn the_text_protocol_reads_the_same_recall() {
        let act = "<act tool=\"recall\">\n<arg name=\"query\">the deploy plan</arg>\n</act>";
        match crate::conductor::parse_action(act) {
            Some(Tool::Recall { query, turns, .. }) => {
                assert_eq!(query, "the deploy plan");
                assert!(turns.is_empty());
            }
            other => panic!("parsed as {other:?}"),
        }
    }
}
