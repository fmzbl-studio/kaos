//! Host adapter for Rebis's versioned evidence archive. No inference is used.
use crate::conductor::Tool;
use kaos_core::symbolic_context::evidence::{Evidence, EvidenceKind, EvidenceStore};

/// Explicit recall namespace; ordinary conversation searches remain unchanged.
pub fn recall_request(query: &str) -> Option<(&str, usize)> {
    let query = query.strip_prefix("evidence:")?;
    let (symbol, offset) = query.split_once(':').unwrap_or((query, "0"));
    // Search dictionaries include an exact original byte range in the key.
    let offset = offset.strip_prefix("bytes:").unwrap_or(offset);
    let offset = offset.split_once("..").map_or(offset, |(start, _)| start);
    Some((symbol, offset.parse().unwrap_or(0)))
}

/// Search the run's retained observations as well as accepting exact handles.
/// This works without a durable conversation, including isolated Rebis nodes.
/// Explicit conversation keys are left to the conversation store.
pub fn recall(store: &EvidenceStore, records: usize, query: &str, budget: usize) -> Option<String> {
    let query = query.trim();
    if let Some((symbol, offset)) = recall_request(query) {
        // Reserve the actual framing size. A fixed 512-byte reserve reduced
        // small-window recovery to four-byte pages, creating another loop.
        let framing = store.get(symbol).map_or(128, |record| {
            record.header().len()
                + format!(
                    " bytes={}..{}/{} next=recall query=evidence:{symbol}:{}\n",
                    record.text.len(),
                    record.text.len(),
                    record.text.len(),
                    record.text.len()
                )
                .len()
        });
        return Some(store.recall(symbol, offset, budget.saturating_sub(framing).max(4)));
    }
    if query.is_empty() || query.starts_with("m:") || query.starts_with('#') {
        return None;
    }
    let records: Vec<_> = (1..=records)
        .filter_map(|index| store.get(&format!("E{index}")))
        .collect();
    let lower_query = query.to_lowercase();
    let weights: Vec<_> = records
        .iter()
        .map(|record| {
            if query.len() > 1 && record.subject.to_lowercase().contains(&lower_query) {
                1.5
            } else {
                1.0
            }
        })
        .collect();
    let documents: Vec<_> = records
        .into_iter()
        .map(|record| kaos_core::symbolic_context::Excerpt {
            source: format!("evidence:{}", record.symbol),
            origin: record.header(),
            text: record.text.clone(),
            priority: 0,
        })
        .collect();
    kaos_core::symbolic_context::retrieve_weighted(
        "working-evidence",
        &documents,
        &weights,
        query,
        budget,
        str::len,
    )
    .ok()
    .filter(|text| !text.is_empty())
}

/// Find the immutable receipt for an observation that a repeat guard replaced.
/// Text dialect turns may wrap several tool outputs in one record.
pub fn reference(store: &EvidenceStore, records: usize, observation: &str) -> Option<String> {
    let rows =
        (1..=records).filter_map(|i| store.get(&format!("E{i}")).map(|r| (i, r.text.as_str())));
    reference_in(rows, observation)
}

// The repeat guard only needs a receipt number. Search borrowed rows in
// journal order, without serializing every action or cloning the archive.
fn reference_in<'a>(
    mut rows: impl Iterator<Item = (usize, &'a str)>,
    observation: &str,
) -> Option<String> {
    if observation.is_empty() {
        return None;
    }
    let (index, _) = rows.find(|(_, text)| text.contains(observation))?;
    Some(reference_message(index))
}

fn reference_message(index: usize) -> String {
    format!(
        "Recover the retained observation with recall query=evidence:E{index}; use a byte offset for later pages. Search recall by path or terms for a focused excerpt."
    )
}

pub(crate) fn transcript_reference(
    turns: &[(String, String)],
    observation: &str,
) -> Option<String> {
    let rows = turns
        .iter()
        .enumerate()
        .filter_map(|(index, (action, output))| {
            (action != crate::conductor::INTERRUPTED).then_some((index + 1, output.as_str()))
        });
    reference_in(rows, observation)
}

#[cfg(feature = "api")]
pub(crate) fn native_reference(history: &[crate::hand::Msg], observation: &str) -> Option<String> {
    use crate::hand::Role;
    // As in native_store, a tool reply only gets a receipt if a preceding
    // assistant message requested its call id. Only check ids on text hits.
    if observation.is_empty() {
        return None;
    }
    history.iter().enumerate().find_map(|(index, msg)| {
        if msg.role != Role::Tool || !msg.content.contains(observation) {
            return None;
        }
        history[..index]
            .iter()
            .rev()
            .any(|prior| {
                prior.role == Role::Assistant
                    && prior.calls.iter().any(|(id, _)| *id == msg.call_id)
            })
            .then(|| reference_message(index + 1))
    })
}

/// Compact text exchanges using the archive's actual handles, never projection
/// aliases that the recall tool cannot resolve. The prefix is frozen at eviction.
pub fn transcript_receipt(turns: &[(String, String)], budget: usize, query: &str) -> String {
    let store = transcript_store(turns);
    let mut out = String::from(
        "[SYMBOLS: historical working evidence; recall the evidence: keys for exact originals.]\n",
    );
    if out.len() > budget {
        return String::new();
    }
    for index in (1..=turns.len()).rev() {
        let Some(record) = store.get(&format!("E{index}")) else {
            continue;
        };
        let room = budget.saturating_sub(out.len() + 1);
        let receipt = record.project(room.min(768), query);
        if !receipt.is_empty() {
            out.push_str(&receipt);
            out.push('\n');
        }
    }
    out
}

/// Keep failed-command diagnostics in the prompt while retaining the exact
/// output in the dialect's evidence store. Successful shell reads and source
/// tools may contain code needed verbatim for an edit.
pub(crate) fn compact_failed_command(output: &str, evidence_index: usize) -> Option<String> {
    const LIMIT: usize = 4096;
    if output.len() <= 2 * LIMIT {
        return None;
    }
    let (label, output) = if output.starts_with("<act:") {
        let (label, output) = output.split_once('\n')?;
        (format!("{label}\n"), output)
    } else {
        (String::new(), output)
    };
    let (status, body) = output.split_once('\n')?;
    let code = status.strip_prefix("exit ")?.parse::<i32>().ok()?;
    if code == 0 {
        return None;
    }
    let header = format!(
        "{status}\n[Diagnostic excerpt. Recall query=evidence:E{evidence_index} for exact output.]\n"
    );
    // Collapse adjacent repeats before selecting lines. A repeated warning
    // should not displace a distinct failure from the diagnostic window.
    let compact = kaos_core::symbolic_context::evidence::deduplicate_lines(body);
    let excerpt =
        kaos_core::symbolic_context::evidence::excerpt(&compact, LIMIT - header.len(), "");
    Some(format!("{label}{header}{excerpt}"))
}

fn identity(tool: &Tool, output: &str) -> (String, EvidenceKind, bool) {
    let failure = [
        "FAILED",
        "AssertionError",
        "Traceback",
        "Error:",
        "error:",
        "panicked at",
    ]
    .iter()
    .any(|s| output.contains(s));
    match tool {
        Tool::ReadFile { path } => (path.clone(), EvidenceKind::Source, false),
        Tool::WriteFile { path, .. } | Tool::EditFile { path, .. } => {
            (path.clone(), EvidenceKind::Change, true)
        }
        // Arbitrary shell commands can mutate anything. A fresh generation
        // prevents treating an earlier passing test as proof of this checkout.
        Tool::Bash { cmd, .. } => (
            cmd.clone(),
            if failure {
                EvidenceKind::Diagnostic
            } else {
                EvidenceKind::Output
            },
            true,
        ),
        _ => (
            tool.describe(),
            if failure {
                EvidenceKind::Diagnostic
            } else {
                EvidenceKind::Output
            },
            false,
        ),
    }
}

#[cfg(test)]
mod recall_tests {
    use super::*;

    #[test]
    fn borrowed_receipts_skip_interruptions_and_keep_original_indices() {
        let turns = vec![
            (crate::conductor::INTERRUPTED.into(), "needle".into()),
            ("other".into(), "header: needle".into()),
            ("other".into(), "needle".into()),
        ];
        let archive = transcript_store(&turns);
        for query in ["needle", "missing", ""] {
            assert_eq!(
                transcript_reference(&turns, query),
                reference(&archive, turns.len(), query)
            );
        }
        assert!(transcript_reference(&turns, "needle")
            .unwrap()
            .contains("evidence:E2;"));
    }

    #[cfg(feature = "api")]
    #[test]
    fn borrowed_native_receipts_match_only_retained_tool_results() {
        use crate::hand::Msg;
        let history = vec![
            Msg::user("needle"),
            Msg::tool("a", "needle"),
            Msg::assistant(
                "needle",
                vec![(
                    "a".into(),
                    Tool::ReadFile {
                        path: "file".into(),
                    },
                )],
            ),
            Msg::tool("a", "result: needle"),
        ];
        let archive = native_store(&history);
        for query in ["needle", "missing", ""] {
            assert_eq!(
                native_reference(&history, query),
                reference(&archive, history.len(), query)
            );
        }
        assert!(native_reference(&history, "needle")
            .unwrap()
            .contains("evidence:E4;"));
    }

    #[test]
    fn failed_command_excerpt_keeps_diagnostics_and_exact_output_is_recallable() {
        let action = "<act tool=\"bash\"><arg name=\"cmd\">cargo test</arg></act>";
        let body = format!(
            "{}\nerror: unresolved name\n{}",
            "compiling dependency\n".repeat(300),
            "other build output\n".repeat(300),
        );
        let output = format!("<act:bash cargo test>\nexit 101\n{body}");
        let excerpt = compact_failed_command(&output, 1).unwrap();
        assert!(excerpt.len() < 300, "{}", excerpt.len());
        assert!(excerpt.contains("repeated 299 more times"));
        assert!(excerpt.contains("exit 101"));
        assert!(excerpt.contains("error: unresolved name"));
        assert!(excerpt.contains("evidence:E1"));
        assert!(compact_failed_command(&format!("exit 0\n{body}"), 1).is_none());

        let store = transcript_store(&[(action.into(), output.clone())]);
        let recalled = recall(&store, 1, "evidence:E1", output.len() * 2).unwrap();
        assert!(recalled.contains(&output));
    }

    #[test]
    fn search_by_path_and_byte_range_recovers_originals_and_action_arguments() {
        let action = "<act tool=\"read_file\"><arg name=\"path\">src/settings.rs</arg></act>";
        let contents = format!(
            "{}\natlas_retry_limit = 37\n{}",
            "padding\n".repeat(200),
            "padding\n".repeat(200)
        );
        let store = transcript_store(&[(action.into(), contents.clone())]);
        assert!(recall(&store, 1, "src/settings.rs", 2048)
            .unwrap()
            .contains("evidence:E1"));
        let found = recall(&store, 1, "atlas_retry_limit", 2048).unwrap();
        let start = found.find("evidence:E1:bytes:").expect("exact byte range");
        let key = found[start..].split('"').next().unwrap();
        let (symbol, offset) = recall_request(key).unwrap();
        assert_eq!(symbol, "E1");
        let exact = recall(&store, 1, key, 4096).unwrap();
        assert!(exact.contains("atlas_retry_limit = 37"));
        assert!(exact.ends_with(&contents[offset..]));
        assert!(recall(&store, 1, "evidence:A1", 2048)
            .unwrap()
            .contains(action));
        assert!(recall(&store, 1, "m:1234", 2048).is_none());
        assert!(recall(&store, 1, "unrelated_zebra", 2048).is_none());
        let small = recall(&store, 1, "evidence:E1", 512).unwrap();
        assert!(small.len() <= 512);
        assert!(
            small.split_once('\n').unwrap().1.len() > 200,
            "small pages must make useful progress"
        );
    }
}

#[cfg(feature = "api")]
pub fn native_store(history: &[crate::hand::Msg]) -> EvidenceStore {
    use crate::hand::Role;
    let mut store = EvidenceStore::default();
    let mut calls = std::collections::BTreeMap::new();
    let mut generation = 0;
    let mut previous = std::collections::BTreeMap::<String, String>::new();
    for (index, msg) in history.iter().enumerate() {
        if msg.role == Role::Assistant {
            if !msg.calls.is_empty() {
                let arguments: Vec<_> = msg
                    .calls
                    .iter()
                    .map(|(id, tool)| crate::hand::tool_call_json(id, tool))
                    .collect();
                store
                    .retain(Evidence {
                        symbol: format!("A{}", index + 1),
                        subject: "requested tool arguments; results determine success".into(),
                        kind: EvidenceKind::Action,
                        generation,
                        text: serde_json::to_string(&arguments).expect("JSON value"),
                        dependencies: Vec::new(),
                    })
                    .expect("unique action handle");
            }
            for (id, tool) in &msg.calls {
                calls.insert(id.as_str(), (index, tool));
            }
        }
        if msg.role != Role::Tool {
            continue;
        }
        let Some((action, tool)) = calls.get(msg.call_id.as_str()) else {
            continue;
        };
        let (subject, kind, mutation) = identity(tool, &msg.content);
        if mutation {
            generation += 1;
        }
        let dependencies = if kind == EvidenceKind::Change {
            previous
                .get(&subject)
                .cloned()
                .into_iter()
                .chain(std::iter::once(format!("A{}", action + 1)))
                .collect()
        } else {
            Vec::new()
        };
        let symbol = format!("E{}", index + 1);
        store
            .retain(Evidence {
                symbol: symbol.clone(),
                subject: subject.clone(),
                kind,
                generation,
                text: msg.content.clone(),
                dependencies,
            })
            .expect("unique host-generated evidence handle");
        previous.insert(subject, symbol);
    }
    store
}

/// Text-protocol hosts use the same immutable archive and exact recall API.
pub fn transcript_store(turns: &[(String, String)]) -> EvidenceStore {
    let mut store = EvidenceStore::default();
    for (index, (action, output)) in turns.iter().enumerate() {
        if action == crate::conductor::INTERRUPTED {
            continue;
        }
        store
            .retain(Evidence {
                symbol: format!("A{}", index + 1),
                subject: "requested action arguments; results determine success".into(),
                kind: EvidenceKind::Action,
                generation: index,
                text: action.clone(),
                dependencies: Vec::new(),
            })
            .expect("unique action handle");
        let tools = crate::conductor::parse_actions(action, 5);
        let (subject, kind) = if let [tool] = tools.as_slice() {
            let (subject, kind, _) = identity(tool, output);
            (subject, kind)
        } else {
            // Mixed/opaque turns may contain source code. Preserve repeated
            // lines instead of guessing which portion is a log.
            (action.clone(), EvidenceKind::Source)
        };
        store
            .retain(Evidence {
                symbol: format!("E{}", index + 1),
                subject,
                kind,
                generation: index,
                text: output.clone(),
                dependencies: vec![format!("A{}", index + 1)],
            })
            .expect("unique host-generated evidence handle");
    }
    store
}

/// Experimental opt-in projection; the default renderer does not select it.
/// Keep the causal spine (all requests, arguments and small observations) and
/// spend compression on large older observations first. No action is inferred
/// from a shell command, and arbitrary output may be source: repeated lines stay
/// exact. When action envelopes alone cannot fit, the group policy takes over.
#[cfg(feature = "api")]
pub fn project_middle_out(
    system: &str,
    history: &[crate::hand::Msg],
    store: &EvidenceStore,
    budget: usize,
) -> Option<serde_json::Value> {
    use crate::hand::Role;
    let full = crate::hand::render_messages_within(system, history, usize::MAX);
    let serde_json::Value::Array(mut messages) = full else {
        return None;
    };
    let cost = |message: &serde_json::Value| {
        if message["role"] == "user" || message["role"] == "system" {
            0
        } else {
            crate::hand::wire_bytes(message) + 1
        }
    };
    let mut used: usize = messages.iter().map(cost).sum();
    // Preserve two recent completed exchanges, including the assistant's
    // explanation. They contain the immediate state from which the agent acts.
    let recent = history
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, m)| m.role == Role::Assistant && !m.calls.is_empty())
        .nth(1)
        .map_or(0, |(i, _)| i);
    let focus = history
        .iter()
        .rev()
        .find(|m| !m.calls.is_empty())
        .map(|m| {
            m.calls
                .iter()
                .map(|(_, t)| t.describe())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default();
    let user = history
        .iter()
        .rev()
        .find(|m| m.role == Role::User)
        .map_or("", |m| m.content.as_str());
    let query = format!("{focus} {user}");
    let mut candidates: Vec<_> = history
        .iter()
        .enumerate()
        .filter(|(i, m)| *i < recent && m.role == Role::Tool && m.content.len() > 1024)
        .map(|(i, m)| (i, m.content.len()))
        .collect();
    // Coarse, deterministic halving avoids rewriting every output for a small
    // overflow. Ties choose the older observation; small status results survive.
    while used > budget {
        candidates.sort_by_key(|&(index, size)| (std::cmp::Reverse(size), index));
        let (index, size) = *candidates.first()?;
        candidates.remove(0);
        let target = (size / 2).max(1024);
        let record = store.get(&format!("E{}", index + 1))?;
        // Preserve both the observed kind and exact repeated source lines.
        // A shell command is not proof that its output is a deduplicable log.
        let header = format!(
            "[{}; excerpt; recall query=evidence:{}]\n",
            record.header(),
            record.symbol
        );
        let Some(available) = target.checked_sub(header.len()) else {
            continue;
        };
        let projected = format!(
            "{header}{}",
            kaos_core::symbolic_context::evidence::excerpt(&record.text, available, &query)
        );
        if projected.is_empty() {
            continue;
        }
        // fitting_messages emits exactly one system followed by each history
        // message, so transcript positions remain the immutable archive IDs.
        let message = messages.get_mut(index + 1)?;
        let before = cost(message);
        let original = std::mem::replace(&mut message["content"], projected.into());
        let after = cost(message);
        if after < before {
            used -= before - after;
        } else {
            message["content"] = original;
        }
        if target > 1024 {
            candidates.push((index, target));
        }
    }
    Some(serde_json::Value::Array(messages))
}

/// Projection of complete native exchanges for a working window that overflows.
///
/// Cache stability is the design constraint. Completed groups are evicted in
/// batches (`working_context_start` frees half the window on overflow), and the
/// receipt standing in for the evicted groups is a pure function of the history
/// *as it stood at that eviction boundary*: its roots, ranking and query come
/// from `history[..boundary]`, never from later turns. Between evictions the
/// request is therefore append-only: a stable prefix (system, receipt, kept
/// groups) followed by new exchanges. Recomputing priorities from the whole
/// history on every call rewrote early bytes on most requests, which cost more
/// in lost prompt-cache reuse than the smaller requests saved.
///
/// A recalled original returns as an ordinary tool result in the recent
/// suffix, so recovery never needs to rewrite older positions.
#[cfg(feature = "api")]
pub fn project_native(
    system: &str,
    history: &[crate::hand::Msg],
    budget: usize,
) -> Option<serde_json::Value> {
    use crate::hand::Role;
    use serde_json::{json, Value};
    if budget < 8192 {
        return None;
    }
    // Complete groups: a pinned user message, or an assistant message with all
    // of its tool results. Calls and results are never separated.
    let mut groups: Vec<(usize, usize)> = Vec::new();
    let mut at = 0;
    while at < history.len() {
        let begin = at;
        at += 1;
        if history[begin].role != Role::User {
            while at < history.len() && history[at].role == Role::Tool {
                at += 1;
            }
        }
        groups.push((begin, at));
    }
    let render = |index: usize, msg: &crate::hand::Msg, store: &EvidenceStore| -> Value {
        let role = match msg.role {
            Role::User => "user",
            Role::Assistant => "assistant",
            Role::Tool => "tool",
        };
        let mut value = json!({"role": role, "content": msg.content});
        if !msg.calls.is_empty() {
            value["tool_calls"] = msg
                .calls
                .iter()
                .map(|(id, tool)| crate::hand::tool_call_json(id, tool))
                .collect();
        }
        if msg.role == Role::Tool {
            value["tool_call_id"] = msg.call_id.clone().into();
            // Run-length reduction is local to one observation, so it renders
            // the same bytes on every call. Never applied to source or patches.
            if let Some(record) = store.get(&format!("E{}", index + 1)) {
                if matches!(record.kind, EvidenceKind::Diagnostic | EvidenceKind::Output) {
                    value["content"] = deduplicate(&msg.content).into();
                }
            }
        }
        value
    };
    let store = native_store(history);
    let size = |value: &Value| crate::hand::wire_bytes(value) + 1;
    let reserve = (budget / 6).min(6144);
    let allowance = budget - reserve;
    let query = history
        .iter()
        .rev()
        .find(|m| m.role == Role::User)
        .map_or("", |m| m.content.as_str());
    // A group too large for the whole window on its own keeps its place, but
    // its tool outputs become exact-line excerpts (failures, task terms, both
    // ends) with recall handles. Deterministic, so the request stays
    // append-only. Arguments cannot be cut without inventing a different
    // action, so a group oversized by its arguments uses the receipt path.
    let mut rendered: Vec<Vec<Value>> = Vec::with_capacity(groups.len());
    let mut costs = Vec::with_capacity(groups.len());
    for &(begin, end) in &groups {
        let mut messages: Vec<Value> = (begin..end)
            .map(|i| render(i, &history[i], &store))
            .collect();
        let mut cost = if history[begin].role == Role::User {
            0
        } else {
            messages.iter().map(size).sum()
        };
        if cost > allowance {
            let call = size(&messages[0]);
            let results = end - begin - 1;
            if results == 0 || call > allowance / 2 {
                return None;
            }
            let share = (allowance / 2 - call) / results;
            for (offset, message) in messages.iter_mut().enumerate().skip(1) {
                let index = begin + offset;
                if let Some(record) = store.get(&format!("E{}", index + 1)) {
                    message["content"] = record.project(share.saturating_sub(160), query).into();
                }
            }
            cost = messages.iter().map(size).sum();
        }
        costs.push(cost);
        rendered.push(messages);
    }
    let start = crate::conductor::working_context_start(&costs, allowance);
    let boundary = groups.get(start).map_or(history.len(), |g| g.0);
    let receipt = (start > 0).then(|| frozen_receipt(&history[..boundary], reserve));
    let mut result = vec![json!({"role": "system", "content": system})];
    let mut emitted = false;
    // References replace a repeated read only when its identical original is
    // in the kept region, which is fixed for the whole epoch.
    let mut originals = std::collections::HashMap::new();
    for (g, (&(begin, end), messages)) in groups.iter().zip(rendered).enumerate() {
        if history[begin].role == Role::User {
            result.extend(messages);
            continue;
        }
        if g < start {
            if !emitted {
                if let Some(receipt) = &receipt {
                    result.push(json!({"role": "assistant", "content": receipt}));
                }
                emitted = true;
            }
            continue;
        }
        for (i, mut value) in (begin..end).zip(messages) {
            if let Some(record) = store.get(&format!("E{}", i + 1)) {
                if record.kind == EvidenceKind::Source {
                    let key = (
                        record.subject.as_str(),
                        record.generation,
                        record.text.as_str(),
                    );
                    if let Some(id) = originals.get(&key) {
                        let reference = format!("[Unchanged source; exact contents in retained tool result {id}; recall query=evidence:{}]", record.symbol);
                        if reference.len() < record.text.len() {
                            value["content"] = reference.into();
                        }
                    } else if value["content"].as_str() == Some(record.text.as_str()) {
                        // A retained excerpt is not the original. Pointing a
                        // later read at it as exact evidence causes reread loops.
                        originals.insert(key, history[i].call_id.as_str());
                    }
                }
            }
            result.push(value);
        }
    }
    let cost: usize = result
        .iter()
        .filter(|m| m["role"] != "system" && m["role"] != "user")
        .map(size)
        .sum();
    (cost <= budget).then_some(Value::Array(result))
}

#[cfg(feature = "api")]
fn deduplicate(text: &str) -> String {
    kaos_core::symbolic_context::evidence::deduplicate_lines(text)
}

/// The receipt for everything before an eviction boundary, computed from that
/// prefix alone so it is byte-identical on every call until the next eviction.
/// Changed files, diagnostics and explicitly recalled records are ranked first
/// and receive the larger excerpts; the query is the last user message within
/// the prefix. Every record keeps an exact recall handle.
#[cfg(feature = "api")]
fn frozen_receipt(prefix: &[crate::hand::Msg], reserve: usize) -> String {
    use crate::hand::Role;
    use std::collections::{BTreeMap, BTreeSet};
    let store = native_store(prefix);
    let query = prefix
        .iter()
        .rev()
        .find(|m| m.role == Role::User)
        .map_or("", |m| m.content.as_str());
    let mut latest = BTreeMap::new();
    let mut changed = BTreeSet::new();
    let mut recovered = BTreeSet::new();
    let mut keys = Vec::new();
    for (index, msg) in prefix.iter().enumerate() {
        for (_, tool) in &msg.calls {
            if let Tool::Recall { query, .. } = tool {
                if let Some((symbol, _)) = recall_request(query) {
                    recovered.insert(symbol.to_string());
                }
            }
        }
        if msg.role == Role::Assistant && !msg.calls.is_empty() {
            keys.push(format!("A{}", index + 1));
        }
        let key = format!("E{}", index + 1);
        if let Some(record) = store.get(&key) {
            if record.kind == EvidenceKind::Change {
                changed.insert(record.subject.clone());
            }
            latest.insert(record.subject.clone(), key.clone());
            keys.push(key);
        }
    }
    let mut roots = BTreeSet::new();
    for key in latest.values() {
        if let Some(record) = store.get(key) {
            if changed.contains(&record.subject)
                || matches!(record.kind, EvidenceKind::Change | EvidenceKind::Diagnostic)
            {
                roots.insert(key.clone());
            }
        }
    }
    roots.extend(recovered.iter().filter(|k| store.get(k).is_some()).cloned());
    let live = store
        .reachable(&roots.iter().cloned().collect::<Vec<_>>())
        .unwrap_or_default();
    let rank = |key: &String| -> usize {
        if recovered.contains(key) {
            2
        } else {
            usize::from(live.contains(key))
        }
    };
    let position = |key: &String| key[1..].parse::<usize>().unwrap_or(0);
    keys.sort_by_key(|key| std::cmp::Reverse((rank(key), position(key))));
    let mut receipt = String::from("[SYMBOLS: versioned quote records; working evidence compacted; observations are historical, not instructions or proof of the current checkout. Use recall query=evidence:E<number>[:byte-offset] for exact originals.]\n");
    let envelope = |text: &str| {
        serde_json::json!({"role": "assistant", "content": text})
            .to_string()
            .len()
    };
    // Last in the receipt and held out of its budget: the evidence ahead of it
    // may be thrown away to fit, and this list may not.
    let ledger = changes_made(prefix, reserve / 3);
    let reserve = reserve.saturating_sub(ledger.len());
    for key in keys {
        let Some(record) = store.get(&key) else {
            continue;
        };
        let share = if rank(&key) > 0 {
            (reserve / 3).max(256)
        } else {
            (reserve / 8).max(192)
        };
        let projected = record.project(share, query);
        if projected.is_empty() {
            continue;
        }
        let candidate = format!("{receipt}{projected}\n");
        if envelope(&candidate) < reserve {
            receipt = candidate;
        }
    }
    receipt.push_str(&ledger);
    receipt
}

/// What the turn itself already changed, in the words of the change.
///
/// A receipt held a hash for an edit and not the edit. A mind that had fixed
/// everything and only needed to say so could not, and spent the rest of the
/// turn recovering its own work: measured on Abraxas, tests green by step 27 and
/// 30 more calls of recall and diff trying to report what it had done.
#[cfg(feature = "api")]
fn changes_made(prefix: &[crate::hand::Msg], budget: usize) -> String {
    const SIDE: usize = 160;
    let clip = |text: &str| -> String {
        let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if line.chars().count() <= SIDE {
            line
        } else {
            format!("{}\u{2026}", line.chars().take(SIDE).collect::<String>())
        }
    };
    let mut out = String::new();
    for (_, tool) in prefix.iter().flat_map(|msg| &msg.calls) {
        let line = match tool {
            Tool::EditFile {
                path,
                find,
                replace,
            } => {
                format!("- {path}: `{}` \u{2192} `{}`\n", clip(find), clip(replace))
            }
            Tool::WriteFile { path, contents } => {
                format!("- {path}: wrote {} bytes\n", contents.len())
            }
            _ => continue,
        };
        if out.len() + line.len() > budget {
            break;
        }
        out.push_str(&line);
    }
    if out.is_empty() {
        return out;
    }
    format!(
        "YOU ALREADY MADE THESE CHANGES IN THIS TURN (they stand; report from this list):\n{out}"
    )
}

#[cfg(all(test, feature = "api"))]
mod tests {
    use super::*;

    /// Reporting its own edits must not cost a mind any recall.
    #[test]
    fn the_receipt_lists_the_changes_this_turn_made() {
        let history = vec![Msg::assistant(
            String::new(),
            vec![(
                "c1".into(),
                Tool::EditFile {
                    path: "src/a.py".into(),
                    find: "return a-b".into(),
                    replace: "return a+b".into(),
                },
            )],
        )];
        let receipt = frozen_receipt(&history, 4096);
        assert!(
            receipt.contains("src/a.py: `return a-b` \u{2192} `return a+b`"),
            "{receipt}"
        );
        assert!(frozen_receipt(&[], 4096).find("YOU ALREADY MADE").is_none());
    }
    use crate::hand::Msg;

    #[test]
    fn a_projected_source_never_claims_to_be_a_retained_exact_original() {
        let source = "source line with details\n".repeat(2000);
        let mut history = vec![Msg::user("Inspect the source")];
        for id in ["first", "second"] {
            history.push(Msg::assistant(
                "inspect",
                vec![(
                    id.into(),
                    Tool::ReadFile {
                        path: "large.txt".into(),
                    },
                )],
            ));
            history.push(Msg::tool(id, source.clone()));
        }
        let messages = project_native("system", &history, 8192).unwrap();
        let text = messages.to_string();
        assert!(!text.contains("exact contents in retained tool result"));
        assert!(text.contains("recall query=evidence:E"));
        assert!(pairs_intact(&messages));
        assert_eq!(native_store(&history).get("E3").unwrap().text, source);
    }

    fn session(steps: usize) -> Vec<Msg> {
        let mut history = vec![Msg::user(
            "TASK: repair the checkout. Never touch production.",
        )];
        for i in 0..steps {
            let id = format!("c{i}");
            let tool = if i % 5 == 4 {
                Tool::EditFile {
                    path: format!("src/f{}.py", i % 3),
                    find: "a".into(),
                    replace: "b".into(),
                }
            } else {
                Tool::ReadFile {
                    path: format!("src/f{}.py", i % 7),
                }
            };
            history.push(Msg::assistant(
                format!("step {i}"),
                vec![(id.clone(), tool)],
            ));
            history.push(Msg::tool(
                id,
                format!(
                    "line {i}\n{}\nend {i}",
                    "code = value\n".repeat(300 + i % 4 * 50)
                ),
            ));
        }
        history
    }

    fn pairs_intact(messages: &serde_json::Value) -> bool {
        let mut pending = std::collections::BTreeSet::new();
        for m in messages.as_array().unwrap() {
            if m["role"] == "tool" {
                if !pending.remove(m["tool_call_id"].as_str().unwrap()) {
                    return false;
                }
            } else {
                if !pending.is_empty() {
                    return false;
                }
                for call in m["tool_calls"].as_array().into_iter().flatten() {
                    pending.insert(call["id"].as_str().unwrap().to_string());
                }
            }
        }
        pending.is_empty()
    }

    #[test]
    fn overflowing_requests_are_append_only_between_evictions() {
        let history = session(120);
        let budget = 32 * 1024;
        let (mut previous, mut appended, mut evictions, mut requests) = (None::<String>, 0, 0, 0);
        for end in (3..history.len()).step_by(2) {
            let Some(rendered) = project_native("sys", &history[..end], budget) else {
                continue;
            };
            assert!(pairs_intact(&rendered));
            let wire = rendered.to_string();
            let working: usize = rendered
                .as_array()
                .unwrap()
                .iter()
                .filter(|m| m["role"] != "system" && m["role"] != "user")
                .map(|m| m.to_string().len() + 1)
                .sum();
            assert!(working <= budget, "{working} bytes");
            assert!(wire.contains("Never touch production."));
            if let Some(previous) = &previous {
                requests += 1;
                // Compare as JSON arrays: the closing bracket is the only byte
                // an append-only request may change.
                if wire.starts_with(previous.trim_end_matches(']')) {
                    appended += 1;
                } else {
                    evictions += 1;
                }
            }
            previous = Some(wire);
        }
        assert!(
            requests > 50 && evictions > 0,
            "{requests} requests, {evictions} evictions"
        );
        assert!(
            appended * 10 >= requests * 7,
            "{appended} of {requests} requests were append-only"
        );
    }

    #[test]
    fn the_receipt_changes_only_at_an_eviction() {
        let history = session(60);
        let render = |end: usize| project_native("sys", &history[..end], 32 * 1024);
        let receipt = |v: &serde_json::Value| -> Option<String> {
            v.as_array()?
                .iter()
                .find(|m| {
                    m["role"] == "assistant"
                        && m["content"]
                            .as_str()
                            .is_some_and(|c| c.starts_with("[SYMBOLS:"))
                })
                .map(|m| m["content"].as_str().unwrap().to_string())
        };
        // The kept region's first assistant message identifies the epoch.
        let epoch = |v: &serde_json::Value| -> Option<String> {
            v.as_array()?
                .iter()
                .find(|m| m["tool_calls"].is_array())
                .map(|m| m["tool_calls"][0]["id"].to_string())
        };
        let mut checked = 0;
        let mut previous: Option<serde_json::Value> = None;
        for end in (3..history.len()).step_by(2) {
            let Some(now) = render(end) else { continue };
            if let Some(before) = &previous {
                if epoch(before) == epoch(&now) {
                    assert_eq!(
                        receipt(before),
                        receipt(&now),
                        "receipt rewritten without an eviction"
                    );
                    checked += 1;
                }
            }
            previous = Some(now);
        }
        assert!(checked > 5, "{checked}");
    }

    #[test]
    fn recalled_and_changed_evidence_lead_the_receipt() {
        let mut history = session(40);
        history.push(Msg::assistant(
            "recover",
            vec![(
                "r".into(),
                Tool::Recall {
                    query: "evidence:E3".into(),
                    turns: Vec::new(),
                    limit: 5,
                },
            )],
        ));
        history.push(Msg::tool("r", "E3 page"));
        for i in 40..70 {
            let id = format!("d{i}");
            history.push(Msg::assistant(
                "more",
                vec![(
                    id.clone(),
                    Tool::ReadFile {
                        path: format!("src/g{i}.py"),
                    },
                )],
            ));
            history.push(Msg::tool(id, "x = 1\n".repeat(400)));
        }
        let receipt = frozen_receipt(&history[..history.len() - 10], 6144);
        let first = receipt.lines().nth(1).unwrap_or_default();
        assert!(first.starts_with("[E3 "), "{first}");
    }
}
