//! Hint shots through the real loop: offered only when granted, spent, refused
//! when gone, and returned by steps — on the parsed wire a scripted mind speaks.

use std::cell::RefCell;
use std::sync::{Arc, Mutex};

use kaos_agent::conductor::{Chat, Conductor, Tool};
use kaos_agent::hint::{Hints, ORACLE_ROLE};

/// A mind that replays a script and remembers the system prompt it was given.
struct Mind {
    replies: Vec<&'static str>,
    turn: RefCell<usize>,
    system: RefCell<String>,
}

impl Chat for Mind {
    fn respond(&self, system: &str, _transcript: &str) -> Result<String, String> {
        *self.system.borrow_mut() = system.to_string();
        let mut turn = self.turn.borrow_mut();
        *turn += 1;
        self.replies
            .get(*turn - 1)
            .map(|reply| (*reply).to_string())
            .ok_or_else(|| "script exhausted".into())
    }
    fn label(&self) -> String {
        "mind".into()
    }
}

struct Oracle(Mutex<Vec<String>>);

impl Chat for Oracle {
    fn respond(&self, system: &str, transcript: &str) -> Result<String, String> {
        assert_eq!(system, ORACLE_ROLE);
        self.0.lock().unwrap().push(transcript.to_string());
        Ok("Check the boundary case before the general one.".into())
    }
    fn label(&self) -> String {
        "oracle".into()
    }
}

fn mind(replies: Vec<&'static str>) -> Mind {
    Mind {
        replies,
        turn: RefCell::new(0),
        system: RefCell::new(String::new()),
    }
}

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("kaos-hint-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_run_spends_its_shot_is_refused_and_earns_one_three_steps_later() {
    let oracle = Arc::new(Oracle(Mutex::new(Vec::new())));
    let mut conductor = Conductor::new(scratch("loop"));
    conductor.max_steps = 10;
    conductor.hints = Hints::new(1, 3, oracle.clone());
    let mind = mind(vec![
        r#"<act tool="hint"><arg name="ask">which case first?</arg></act>"#,
        r#"<act tool="hint"><arg name="ask">and now?</arg></act>"#,
        r#"<act tool="bash"><arg name="cmd">echo working</arg></act>"#,
        r#"<act tool="finish"><arg name="message">solved</arg></act>"#,
    ]);
    let session = conductor.run("solve the puzzle", &mind, |_| {});
    assert!(session.finished, "{session:?}");
    assert!(
        mind.system
            .borrow()
            .contains("HINTS: you hold 1 hint shot."),
        "the allowance is in the rules the mind reads"
    );

    let observations: Vec<&str> = session
        .steps
        .iter()
        .map(|s| s.observation.as_str())
        .collect();
    assert!(matches!(session.steps[0].tool, Tool::Hint { .. }));
    assert!(
        observations[0].starts_with("\u{2727} HINT\nCheck the boundary case"),
        "{}",
        observations[0]
    );
    assert!(observations[0].contains("0/1 hint shots left; the next is earned in 3 steps"));
    assert!(observations[1].starts_with("error: no hint shots left"));
    assert!(
        observations[1].contains("earned in 2 steps"),
        "{}",
        observations[1]
    );
    assert!(
        observations[2].contains("working")
            && observations[2].ends_with("\u{2727} a hint shot recharged (1/1)"),
        "the step that refills says so: {}",
        observations[2]
    );

    let asked = oracle.0.lock().unwrap();
    assert_eq!(asked.len(), 1, "a refused shot asks nobody");
    assert!(asked[0].contains("TASK\nsolve the puzzle"));
    assert!(asked[0].ends_with("ITS QUESTION\nwhich case first?"));
}

#[test]
fn a_run_without_shots_is_never_told_about_hints() {
    let conductor = Conductor::new(scratch("none"));
    let mind = mind(vec![
        r#"<act tool="hint"><arg name="ask">help</arg></act>"#,
        r#"<act tool="finish"><arg name="message">fine</arg></act>"#,
    ]);
    let session = conductor.run("anything", &mind, |_| {});
    assert!(!mind.system.borrow().contains("HINTS:"));
    assert_eq!(
        session.steps[0].observation,
        "error: this run holds no hint shots"
    );
}

#[cfg(feature = "api")]
#[test]
fn the_native_wire_offers_hint_only_to_a_run_that_holds_shots() {
    let names = |schemas: serde_json::Value| -> Vec<String> {
        schemas
            .as_array()
            .unwrap()
            .iter()
            .map(|schema| schema["function"]["name"].as_str().unwrap().to_string())
            .collect()
    };
    assert!(!names(kaos_agent::hand::tool_schemas_for(false)).contains(&"hint".to_string()));
    assert!(names(kaos_agent::hand::tool_schemas_for(true)).contains(&"hint".to_string()));
    assert_eq!(
        kaos_agent::hand::parse_call("hint", &serde_json::json!({"ask": "stuck"})),
        Some(Tool::Hint {
            ask: "stuck".into()
        }),
        "both wires read the one table"
    );
}

#[test]
fn the_first_failed_command_is_handed_a_free_hint_and_ordinary_work_is_not() {
    let oracle = Arc::new(Oracle(Mutex::new(Vec::new())));
    let mut conductor = Conductor::new(scratch("grace"));
    conductor.max_steps = 10;
    conductor.hints = Hints::new(2, 10, oracle.clone());
    let mind = mind(vec![
        r#"<act tool="bash"><arg name="cmd">echo fine</arg></act>"#,
        r#"<act tool="bash"><arg name="cmd">echo broken; exit 3</arg></act>"#,
        r#"<act tool="finish"><arg name="message">done</arg></act>"#,
    ]);
    let session = conductor.run("anything", &mind, |_| {});
    assert!(
        !session.steps[0].observation.contains("HINT"),
        "{}",
        session.steps[0].observation
    );
    let failed = &session.steps[1].observation;
    assert!(
        failed.contains("broken")
            && failed.contains("\u{2727} HINT \u{2014} this one is free.")
            && failed.contains("Check the boundary case before the general one."),
        "{failed}"
    );
    assert!(
        failed.contains("2/2 hint shots left"),
        "the gift costs no shot: {failed}"
    );
    let asked = oracle.0.lock().unwrap();
    assert_eq!(asked.len(), 1);
    assert!(asked[0].contains("echo broken; exit 3") && asked[0].contains("IT DID NOT ASK"));
    assert!(
        !mind.system.borrow().contains("stuck"),
        "the rule describes the mechanic; it does not argue against using it"
    );
}
