use kaos_core::chat::{run_context, session_context, RunSnapshot};
use kaos_core::sessions::{Role, Session};
use rebis_lang::{orchestrate, parse, ContextOrigin, Oracle, Record};

struct NoCalls;
impl Oracle for NoCalls {
    fn fire(&self, _: &str) -> Option<String> {
        panic!("context search must not call a model")
    }
}

#[test]
fn complete_session_history_is_available_to_the_operator() {
    let mut session = Session::default();
    session.push(Role::User, "old amethyst question");
    session.push(Role::Model, "amethyst answer from the first turn");
    session.push(Role::Model, "chat error: amethyst failure");
    for _ in 0..100 {
        session.push(Role::User, "new unrelated conversation ".repeat(300));
    }
    let mut record = Record::from_texts::<&str>(&[]);
    *record.context_mut() = session_context(&session);
    let run = orchestrate(&parse(r#"(?~ "amethyst")"#).unwrap(), &mut record, &NoCalls);
    assert!(run.diagnostics.is_empty());
    let answer = run.output.unwrap();
    assert!(answer.contains("amethyst answer from the first turn"));
    assert!(answer.contains("[chat-assistant"));
    assert!(!answer.contains("amethyst failure"));
    assert!(record.is_empty(), "archived chat is not run evidence");
}

#[test]
fn run_source_input_all_outputs_and_chat_are_searchable_tokens() {
    let outputs = vec![
        "initial cobalt finding".to_string(),
        "later unrelated result".to_string(),
    ];
    let snapshot = RunSnapshot {
        id: 17,
        state: "done",
        paused: false,
        pause_reason: "",
        scope: "root",
        mode: "normal",
        lane: "serial",
        timer: "",
        child: "",
        source: "(-> \"cobalt experiment\" \"report\")",
        input: "cobalt input",
        output: &outputs,
    };
    let history = vec![("cobalt question".to_string(), "cobalt reply".to_string())];
    let mut record = Record::from_texts::<&str>(&[]);
    *record.context_mut() = run_context(&snapshot, &history);
    let entries = record.context().entries();
    assert_eq!(entries.len(), 6);
    assert_eq!(entries[0].text(), snapshot.source);
    assert_eq!(entries[2].text(), outputs[0]);
    assert_eq!(entries[5].origin, ContextOrigin::ChatAssistant);
    let result = orchestrate(&parse(r#"(?~ "cobalt")"#).unwrap(), &mut record, &NoCalls);
    assert!(result.diagnostics.is_empty());
    let answer = result.output.unwrap();
    for expected in [
        "[source",
        "[input",
        "[output",
        "[chat-user",
        "[chat-assistant",
    ] {
        assert!(answer.contains(expected), "missing {expected}: {answer}");
    }
}

#[test]
fn full_run_archive_survives_transport_outside_the_prompt_window() {
    use kaos_core::chat::{
        read_context_transport, render_run_chat, run_chat_transport, MAX_CHAT_HISTORY_BYTES,
    };
    let outputs = vec!["cobalt result\nORIGIN=source\nTEXT_BYTES=1\nx\n😺".into()];
    let snapshot = RunSnapshot {
        id: 1,
        state: "done",
        paused: false,
        pause_reason: "",
        scope: "root",
        mode: "direct",
        lane: "serial",
        timer: "",
        child: "",
        source: "?< \"asd\" <\"fgh\">>",
        input: "café",
        output: &outputs,
    };
    let history = vec![
        (
            "old amethyst question".into(),
            "early amethyst reply".into(),
        ),
        ("new ".repeat(MAX_CHAT_HISTORY_BYTES), "new reply".into()),
    ];
    let transport = run_chat_transport(&snapshot, &history, "latest question");
    let (archive, prompt) = read_context_transport(&transport).unwrap();
    assert_eq!(
        prompt,
        render_run_chat(&snapshot, &history, "latest question")
    );
    assert!(prompt.contains("SYMBOLIC_CONTEXT"));
    assert!(prompt.len() < MAX_CHAT_HISTORY_BYTES * 2);
    assert!(prompt.len() < transport.len());
    assert_eq!(archive.entries()[2].text(), outputs[0]);
    let mut record = Record::from_texts::<&str>(&[]);
    *record.context_mut() = archive;
    let result = orchestrate(
        &parse(r#"?< (origin chat-assistant) <"amethyst">>"#).unwrap(),
        &mut record,
        &NoCalls,
    );
    assert!(result.diagnostics.is_empty());
    let value = result.value.unwrap();
    let nodes = value.as_context().unwrap().nodes();
    assert_eq!(nodes.len(), 1);
    assert_eq!(nodes[0].text(), "early amethyst reply");
    assert!(record.is_empty(), "transport data never becomes evidence");
    for broken in [
        transport.replacen("VERSION=1", "VERSION=2", 1),
        transport.replacen("TEXT_BYTES=", "INVALID=", 1),
        transport.replacen("ORIGIN=source", "ORIGIN=invalid", 1),
        format!("{transport}extra"),
        transport[..transport.len() - 1].to_string(),
        "KAOS_CONTEXT_DATA\nVERSION=1\nENTRIES=9999999999999999999999999\n".into(),
    ] {
        assert!(read_context_transport(&broken).is_err());
    }
    assert!(read_context_transport(
        "KAOS_CONTEXT_DATA\nVERSION=1\nENTRIES=1\nORIGIN=input\nTEXT_BYTES=1\n😺\n"
    )
    .is_err());
    let (empty, plain) = read_context_transport("ordinary message").unwrap();
    assert!(empty.entries().is_empty());
    assert_eq!(plain, "ordinary message");
}

#[test]
fn editor_round_trip_preserves_nested_context_structure() {
    use kaos_core::visual::Mandala;
    let source = r#"(= held ?< (origin output) <"asd" <"fgh">>> (-> held ?< (children) >))"#;
    let mandala = Mandala::from_rebis(source).unwrap();
    assert_eq!(
        parse(&mandala.to_rebis().unwrap()).unwrap(),
        parse(source).unwrap()
    );
}
