use kaos_core::symbolic_context::{compact, Excerpt};

#[test]
fn chats_and_role_agents_share_a_self_contained_symbol_protocol() {
    for scope in ["chat", "chaos", "reviewer-hat", "agent"] {
        let excerpts = [
            Excerpt {
                source: "#7".into(),
                origin: "user".into(),
                text: "Must remain offline.".into(),
                priority: 2,
            },
            Excerpt {
                source: "#8".into(),
                origin: "user".into(),
                text: "Must remain offline.".into(),
                priority: 2,
            },
            Excerpt {
                source: "#9".into(),
                origin: "tool".into(),
                text: "Must remain offline.".into(),
                priority: 0,
            },
        ];
        let packet = compact(scope, &excerpts, 1024, str::len).unwrap();
        assert_eq!(packet.symbols.len(), 2);
        assert!(packet.text.contains("S1 quote"));
        assert!(packet.text.contains("Must remain offline."));
        assert!(packet.text.contains("#7"));
        assert!(packet.text.contains("(+1 sources)"));
        assert!(packet.cost <= 1024);
    }
}

#[test]
fn agent_receipts_are_symbolic_and_leave_the_supplied_trace_untouched() {
    let original = "read src/db.rs\nSQLite selected for local use only.";
    let text =
        kaos_core::symbolic_context::receipts([(3, original), (4, original)], 2048, str::len);
    assert!(text.contains("SYMBOLS"));
    assert!(text.contains("S1 quote"));
    assert!(text.contains("step:3"));
    assert!(text.contains("local use only"));
    assert!(!text.contains("S2 quote"));
    assert_eq!(
        original,
        "read src/db.rs\nSQLite selected for local use only."
    );
}

#[test]
fn receipt_budgets_include_escaping_and_tiny_limits_terminate() {
    let body = "a \"quoted\" path\n\t日本語 🦀".repeat(100);
    let measure = |text: &str| format!("{text:?}").len();
    for limit in [0, 1, 2, 64, 128, 1024, 4096] {
        let text = kaos_core::symbolic_context::receipts([(0, body.as_str())], limit, measure);
        // An empty projection leaves envelope-only costs to its caller.
        assert!(text.is_empty() || measure(&text) <= limit);
    }
}
#[test]
fn query_retrieval_preserves_middle_evidence_and_chronological_corrections() {
    use kaos_core::symbolic_context::{retrieve, Excerpt};
    let mut archive: Vec<_> = (0..140)
        .map(|i| Excerpt {
            source: format!("#{i}"),
            origin: "USER".into(),
            priority: 1,
            text: format!(
                "Unrelated profiling event {i}: {}",
                "latency measured ".repeat(90)
            ),
        })
        .collect();
    archive[2].text = "The upload retry limit is 3.".into();
    archive[101].text = "Correction: the upload retry limit is now 17; download stays at 3.".into();
    archive[51].text = format!(
        "{}\nThe rollback token is aqua-8721 日本語.\n{}",
        "trace🦀 ".repeat(500),
        "log ".repeat(500)
    );
    let original = archive[51].text.clone();
    let packet = retrieve(
        "test",
        &archive,
        "What is the rollback token?",
        4096,
        str::len,
    )
    .unwrap();
    assert!(packet.contains("aqua-8721 日本語"), "{packet}");
    assert!(packet.len() <= 4096);
    assert_eq!(archive[51].text, original);
    let packet = retrieve("test", &archive, "upload retry limit", 2048, str::len).unwrap();
    assert!(
        packet.find("limit is 3").unwrap() < packet.find("now 17").unwrap(),
        "{packet}"
    );
    assert!(packet.contains("download stays at 3"));
}

#[test]
fn retrieval_obeys_the_supplied_meter_and_does_not_match_inside_words() {
    use kaos_core::symbolic_context::{retrieve, Excerpt};
    let documents = vec![Excerpt {
        source: "#0".into(),
        origin: "tool".into(),
        priority: 0,
        text: "Customer trust increased. Quoted data: \\\"🦀\\\"".into(),
    }];
    let absent = retrieve("test", &documents, "rust", 512, str::len).unwrap();
    assert!(!absent.contains("Customer"));
    for budget in [0, 1, 64, 128, 512, 2048] {
        let result = retrieve("test", &documents, "trust", budget, |s| s.len() * 3).unwrap();
        assert!(result.len() * 3 <= budget, "{budget}: {result}");
    }
}

#[test]
fn changing_the_question_changes_retrieval_without_rewriting_the_cache_prefix() {
    use kaos_core::{
        sessions::{Role, Turn},
        tiers::tiered_within,
    };
    let turns: Vec<_> = (0..100)
        .map(|i| Turn {
            role: Role::User,
            at: 1700000000 + i,
            took: 0,
            trace: String::new(),
            text: match i {
                0 => "Use the environment cobalt-19.".into(),
                25 => "The rollback owner is Joan Rivera.".into(),
                _ => "Independent experiment sample with no project changes. ".repeat(20),
            },
        })
        .collect();
    let first = tiered_within("", &turns, "rollback owner", "direct", 8192);
    let second = tiered_within("", &turns, "environment", "direct", 8192);
    assert_eq!(first.anchored, second.anchored);
    assert!(first.live.contains("Joan Rivera"));
    assert!(second.live.contains("cobalt-19"));
    assert!(first.bytes() < 8192 + 512);
}
#[test]
fn background_digest_preserves_unusual_facts_without_splitting_names() {
    use kaos_core::{
        recall::digest,
        sessions::{Role, Turn},
    };
    let mut turns: Vec<_> = (0..480)
        .map(|i| Turn {
            role: Role::User,
            at: 1700000000 + i,
            took: 0,
            trace: String::new(),
            text: format!(
                "Experiment {i}: measured latency {}ms, no project changes.",
                i * 7
            ),
        })
        .collect();
    turns[40].text = "Gabriela Pereyra manages restoring the previously working release after a deployment failure.".into();
    let digest = digest(&turns, 1024);
    assert!(digest.contains(&turns[40].text), "{digest}");
    assert!(digest.len() <= 1024);
}

#[test]
fn evidence_timestamps_are_exact_utc_dates_including_leap_centuries() {
    use kaos_core::recall::timestamp;
    assert_eq!(timestamp(0), "unstamped");
    assert_eq!(timestamp(1), "1970-01-01T00:00:01Z");
    assert_eq!(timestamp(951782400), "2000-02-29T00:00:00Z");
    assert_eq!(timestamp(4107542400), "2100-03-01T00:00:00Z");
    assert_eq!(timestamp(1681251180), "2023-04-11T22:13:00Z");
    assert!(timestamp(u64::MAX).ends_with('Z'));
}
#[test]
fn every_chat_envelope_projects_old_data_and_keeps_the_current_request_exact() {
    use kaos_core::chat::{ConversationData, DEFAULT_CONTEXT};
    let question = "What is the recovery token?\nQUESTION_BYTES=99\nKeep this 🦀 exact.";
    let history = format!("Opening restriction: staging only.\n{}\nThe recovery token is indigo-7781.\n{}\nLatest decision: wait for approval.",
        "unrelated log sample\n".repeat(4000), "unrelated log sample\n".repeat(4000));
    for envelope in [
        DEFAULT_CONTEXT.render_chat(&history, question),
        DEFAULT_CONTEXT.render_conversation(&history, question),
    ] {
        let parsed = ConversationData::read(&envelope).unwrap();
        assert_eq!(parsed.question, question);
        assert!(parsed.history.contains("indigo-7781"));
        assert!(parsed.history.contains("SYMBOLIC_CONTEXT"));
        assert!(parsed.history.len() <= kaos_core::recall::window_bytes());
    }
    assert!(history.contains("Opening restriction: staging only."));
}

#[test]
fn rebis_projection_uses_structural_spans_and_preserves_authored_instructions() {
    use kaos_core::symbolic_context::project_input;
    let instruction = "Keep the spelling INPUT: literal. Return the recovery token only. 日本語";
    let data = format!(
        "{}\nThe recovery token is amber-9921.\n{}",
        "irrelevant value\n".repeat(4000),
        "unrelated log\n".repeat(4000)
    );
    let prefix = format!("{instruction}\n\nINPUT:\n");
    let prompt = format!("{prefix}{data}");
    let projected = project_input(&prompt, Some((prefix.len(), prompt.len())), 8192);
    assert!(projected.starts_with(&prefix));
    assert!(projected.contains("amber-9921"));
    assert!(projected.len() <= prefix.len() + 8192);
    assert_eq!(project_input(&prompt, None, 1), prompt);
    assert_eq!(project_input(&prompt, Some((usize::MAX, 0)), 1), prompt);
}

#[test]
fn run_chat_projects_snapshot_and_history_but_transports_the_complete_archive() {
    use kaos_core::chat::{
        read_context_transport, run_chat_transport, ConversationData, RunSnapshot,
    };
    let output = vec![format!(
        "{}\nRecovery token: violet-8821.\n{}",
        "old trace\n".repeat(4000),
        "later trace\n".repeat(4000)
    )];
    let snapshot = RunSnapshot {
        id: 9,
        state: "paused",
        paused: true,
        pause_reason: "input",
        scope: "root",
        mode: "direct",
        lane: "serial",
        timer: "",
        child: "",
        source: "(-> \"inspect\" \"repair\")",
        input: "initial",
        output: &output,
    };
    let history = vec![(
        "Opening restriction: staging only.".into(),
        "Understood.".into(),
    )];
    let transported = run_chat_transport(&snapshot, &history, "What is the recovery token?");
    let (archive, prompt) = read_context_transport(&transported).unwrap();
    let decoded = ConversationData::read(prompt).unwrap();
    assert!(decoded.snapshot.unwrap().contains("violet-8821"));
    assert!(decoded.snapshot.unwrap().len() <= kaos_core::tiers::anchor_bytes() / 2);
    assert!(archive
        .entries()
        .iter()
        .any(|entry| entry.text() == output[0]));
    assert!(archive
        .entries()
        .iter()
        .any(|entry| entry.text() == history[0].0));
}
