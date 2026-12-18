#![cfg(feature = "api")]
use kaos_agent::{
    conductor::Tool,
    hand::{render_messages_within, Msg, Role},
    working_evidence,
};

fn exchange(history: &mut Vec<Msg>, tool: Tool, text: String) {
    let id = format!("call{}", history.len());
    history.push(Msg::assistant("", vec![(id.clone(), tool)]));
    history.push(Msg::tool(id, text));
}

fn valid(history: &[Msg], messages: &serde_json::Value, budget: usize) {
    let mut pending = std::collections::BTreeSet::new();
    let mut cost = 0;
    for m in messages.as_array().unwrap() {
        if m["role"] != "system" && m["role"] != "user" {
            cost += m.to_string().len() + 1;
        }
        if m["role"] == "tool" {
            assert!(pending.remove(m["tool_call_id"].as_str().unwrap()));
        } else {
            assert!(pending.is_empty());
            for c in m["tool_calls"].as_array().into_iter().flatten() {
                assert!(pending.insert(c["id"].as_str().unwrap()));
            }
        }
    }
    assert!(pending.is_empty());
    assert!(cost <= budget, "{cost} > {budget}");
    let users: Vec<_> = history
        .iter()
        .filter(|m| m.role == Role::User)
        .map(|m| &m.content)
        .collect();
    let sent: Vec<_> = messages
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["role"] == "user")
        .map(|m| m["content"].as_str().unwrap())
        .collect();
    assert_eq!(users, sent);
}

#[test]
fn changed_file_dependencies_survive_irrelevant_recent_output() {
    let mut history = vec![Msg::user("Fix parser; preserve null semantics.")];
    exchange(
        &mut history,
        Tool::ReadFile {
            path: "parser.rs".into(),
        },
        "EXACT_ACTIVE_FUNCTION\n".repeat(120),
    );
    exchange(
        &mut history,
        Tool::EditFile {
            path: "parser.rs".into(),
            find: "old".into(),
            replace: "new".into(),
        },
        "edited parser.rs".into(),
    );
    for n in 0..15 {
        exchange(
            &mut history,
            Tool::ReadFile {
                path: format!("unrelated{n}.txt"),
            },
            format!("irrelevant {n}\n").repeat(300),
        );
    }
    let messages = render_messages_within("system", &history, 16384);
    valid(&history, &messages, 16384);
    assert!(messages.to_string().contains("EXACT_ACTIVE_FUNCTION"));
    let archive = working_evidence::native_store(&history);
    assert_eq!(archive.get("E3").unwrap().text, history[2].content);
    assert!(archive.recall("A4", 0, 16384).contains("edit_file"));
}

#[test]
fn huge_diagnostic_retains_middle_failure_and_exact_recall() {
    let mut history = vec![Msg::user("Repair failure without deleting tests.")];
    let output = format!(
        "{}\nAssertionError: expected 17, got 42\n{}\nexit=1",
        (0..1500).map(|i| format!("log {i}\n")).collect::<String>(),
        (0..1500).map(|i| format!("tail {i}\n")).collect::<String>()
    );
    exchange(
        &mut history,
        Tool::Bash {
            cmd: "pytest tests/parser.py".into(),
            timeout_s: None,
        },
        output.clone(),
    );
    let messages = render_messages_within("system", &history, 8192);
    valid(&history, &messages, 8192);
    assert!(messages
        .to_string()
        .contains("AssertionError: expected 17, got 42"));
    assert!(messages.to_string().contains("evidence:E3"));
    assert_eq!(
        working_evidence::native_store(&history)
            .get("E3")
            .unwrap()
            .text,
        output
    );
}

#[test]
fn mutations_invalidate_duplicate_source_references() {
    let mut history = vec![Msg::user("task")];
    exchange(
        &mut history,
        Tool::ReadFile { path: "f".into() },
        "same contents\n".repeat(100),
    );
    exchange(
        &mut history,
        Tool::WriteFile {
            path: "f".into(),
            contents: "new".into(),
        },
        "wrote f".into(),
    );
    exchange(
        &mut history,
        Tool::ReadFile { path: "f".into() },
        "same contents\n".repeat(100),
    );
    let archive = working_evidence::native_store(&history);
    assert_ne!(
        archive.get("E3").unwrap().generation,
        archive.get("E7").unwrap().generation
    );
    let fitting = render_messages_within("system", &history, 65536);
    assert!(!fitting.to_string().contains("Unchanged source"));
    assert_eq!(
        working_evidence::recall_request("evidence:E3:123"),
        Some(("E3", 123))
    );
    assert_eq!(
        working_evidence::recall_request("find evidence about parser"),
        None
    );
}

#[test]
fn text_dialect_source_and_mixed_turns_keep_repeated_code_exact() {
    let source = "side_effect();\n".repeat(100);
    let turns = vec![
        (
            "<act tool=\"read_file\"><arg name=\"path\">f.rs</arg></act>".into(),
            source.clone(),
        ),
        ("opaque multi-action transcript".into(), source.clone()),
    ];
    let store = working_evidence::transcript_store(&turns);
    for symbol in ["E1", "E2"] {
        let projected = store.get(symbol).unwrap().project(8192, "");
        assert_eq!(projected.split_once('\n').unwrap().1, source);
    }
}

#[test]
fn reused_tool_ids_do_not_alias_distinct_source_observations() {
    let mut history = vec![
        Msg::user("inspect file"),
        Msg::assistant("old narration ".repeat(1000), vec![]),
    ];
    for contents in [
        "OLD EXACT CONTENT\n".repeat(30),
        "NEW EXACT CONTENT\n".repeat(30),
    ] {
        history.push(Msg::assistant(
            "",
            vec![("reused-id".into(), Tool::ReadFile { path: "f".into() })],
        ));
        history.push(Msg::tool("reused-id", contents));
    }
    let messages = render_messages_within("system", &history, 8192);
    valid(&history, &messages, 8192);
    assert!(messages.to_string().contains("NEW EXACT CONTENT"));
    assert!(!messages.to_string().contains("Unchanged source"));
}

#[test]
fn middle_out_keeps_actions_small_results_and_recent_exchanges() {
    let mut history = vec![Msg::user(
        "Fix serializer without changing public behavior.",
    )];
    exchange(
        &mut history,
        Tool::Bash {
            cmd: "apply repair".into(),
            timeout_s: None,
        },
        "exit=0\npatched serializer.py\n".into(),
    );
    exchange(
        &mut history,
        Tool::Bash {
            cmd: "inspect old sources".into(),
            timeout_s: None,
        },
        (0..1800).map(|i| format!("old line {i}\n")).collect(),
    );
    exchange(
        &mut history,
        Tool::Bash {
            cmd: "inspect active serializer".into(),
            timeout_s: None,
        },
        "side_effect();\n".repeat(20),
    );
    exchange(
        &mut history,
        Tool::Bash {
            cmd: "test serializer".into(),
            timeout_s: None,
        },
        "exit=0\nRan 53 tests\nOK\n".into(),
    );
    let sent = working_evidence::project_middle_out(
        "system",
        &history,
        &working_evidence::native_store(&history),
        8192,
    )
    .unwrap();
    valid(&history, &sent, 8192);
    assert_eq!(
        sent.as_array().unwrap().len(),
        history.len() + 1,
        "No exchange is removed when in-place projection fits"
    );
    for (index, original) in history.iter().enumerate() {
        if index != 4 {
            assert_eq!(sent[index + 1]["content"], original.content);
        }
    }
    assert!(sent[5]["content"]
        .as_str()
        .unwrap()
        .contains("recall query=evidence:E5"));
    assert!(!sent[5]["content"]
        .as_str()
        .unwrap()
        .contains("previous line repeated"));
    let full = render_messages_within("system", &history, usize::MAX);
    for (original, projected) in full
        .as_array()
        .unwrap()
        .iter()
        .zip(sent.as_array().unwrap())
    {
        assert_eq!(original.get("tool_calls"), projected.get("tool_calls"));
    }
}

#[test]
fn middle_out_falls_back_when_action_spine_alone_exceeds_budget() {
    let mut history = vec![Msg::user("do the work")];
    for i in 0..12 {
        exchange(
            &mut history,
            Tool::WriteFile {
                path: format!("{i}.txt"),
                contents: "large requested action\n".repeat(200),
            },
            "written".into(),
        );
    }
    assert!(working_evidence::project_middle_out(
        "system",
        &history,
        &working_evidence::native_store(&history),
        8192
    )
    .is_none());
    let sent = render_messages_within("system", &history, 8192);
    valid(&history, &sent, 8192);
    assert!(sent.to_string().contains("evidence:"));
}
