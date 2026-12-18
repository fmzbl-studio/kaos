//! `(: level A)` — how hard a run is asked to think.
//!
//! The rung between the two thought wrappers. `>-<` closes deliberation and
//! `<->` asks for the model's own default; this asks for a stated amount of it.
//! It is the only one of the three that changes how much work is done rather
//! than only where the thinking is kept, and the two axes are orthogonal: an
//! effort survives an inner `<->` and a `<->` survives an inner effort.
//!
//! Shaped like `(/ selector body)` throughout, because it is the same kind of
//! form — a modality that holds over a subtree, that an inner one overrides,
//! and that is restored when the subtree closes.

mod support;

use rebis_lang::{
    format, orchestrate, parse, pretty_format, Attachment, Effort, EffortSelector, ExecutionScope,
    Expr, Oracle, Record, Thinking,
};
use std::cell::RefCell;
use support::empty_record;

// ── syntax ─────────────────────────────────────────────────────────────────

#[test]
fn a_colon_heads_a_form_and_is_an_ordinary_character_everywhere_else() {
    assert!(matches!(
        parse("(: max \"think hard\")").expect("parse"),
        Expr::Effort {
            level: EffortSelector::Said(Effort::Max),
            ..
        }
    ));
    // The rule that makes that safe is the one `/` already uses: the glyph
    // heads a form only where a form can start. A selector full of colons is
    // still one word, and so is a symbol that happens to contain one.
    assert!(matches!(
        parse("(/ claude:opus5 \"draft\")").expect("parse"),
        Expr::Model { .. }
    ));
    assert!(
        parse("(a:b \"x\")").is_ok(),
        "`a:b` is a call, not an effort"
    );
    assert!(parse("\"a:b\"").is_ok(), "and it is text inside a prompt");
}

#[test]
fn every_rung_parses_and_nothing_else_does() {
    for rung in ["low", "medium", "high", "max"] {
        assert!(
            parse(&format!("(: {rung} \"work\")")).is_ok(),
            "{rung} is a rung"
        );
    }
    // `off` and the model's own default are the two things people reach for
    // that are not rungs, and both already have a glyph of their own.
    for absent in ["off", "on", "true", "highest", "wombat", "MAX", "2"] {
        assert!(
            parse(&format!("(: {absent} \"work\")")).is_err(),
            "`{absent}` names no rung"
        );
    }
}

#[test]
fn it_needs_a_rung_and_something_to_think_about() {
    assert!(parse("(: )").is_err(), "no rung and no body");
    assert!(
        parse("(: max)").is_err(),
        "a rung and nothing to think about"
    );
    assert!(
        parse("(: \"max\" \"work\")").is_err(),
        "a rung is a bare word"
    );
}

/// Unlike a thought wrapper, and exactly like `/`, `=` and `+`: several body
/// forms are one body.
#[test]
fn several_body_forms_are_one_body() {
    let parsed = parse("(: high \"a\" \"b\" \"c\")").expect("parse");
    let Expr::Effort { body, .. } = parsed else {
        panic!("an effort form");
    };
    assert!(matches!(*body, Expr::Compose(ref items) if items.len() == 3));
}

#[test]
fn it_prints_as_written_and_reparses() {
    for source in [
        "(: max \"work\")",
        "(: low (>-< \"gate\"))",
        "(: max (<-> \"explain\"))",
        "(<-> (: medium \"explain\"))",
        "(: ,effort \"work\")",
        "(-> (: low \"cheap\") (: max \"dear\"))",
    ] {
        let parsed = parse(source).expect("parse");
        assert_eq!(format(&parsed), source);
        assert_eq!(parse(&format(&parsed)).expect("reparse"), parsed);
        assert_eq!(
            parse(&pretty_format(&parsed)).expect("reparse the indented form"),
            parsed
        );
    }
}

/// An effort has no orientation to exchange — it is a quantity of a modality,
/// not a direction anything flows — so like the thought wrappers it inverts its
/// body and stays itself.
#[test]
fn inversion_keeps_the_rung_and_dualizes_the_body() {
    let inverted = rebis_lang::invert_syntax(&parse("(: max (-> \"a\" \"b\"))").expect("parse"));
    assert_eq!(format(&inverted), "(: max (<- \"a\" \"b\"))");
}

// ── the modality reaches the host ──────────────────────────────────────────

/// An oracle that records the effort and the placement each prompt arrived
/// under. Both, because the point is that they are independent.
#[derive(Default)]
struct Watcher {
    seen: RefCell<Vec<(String, Thinking, Option<Effort>)>>,
}

impl Oracle for Watcher {
    fn fire(&self, prompt: &str) -> Option<String> {
        self.seen
            .borrow_mut()
            .push((prompt.to_string(), Thinking::Unsaid, None));
        Some("max".into())
    }

    fn try_fire_effort(
        &self,
        prompt: &str,
        _attached: &[Attachment],
        _model: Option<&str>,
        thinking: Thinking,
        effort: Option<Effort>,
        _scope: &ExecutionScope,
        _call: usize,
    ) -> Result<Option<String>, String> {
        self.seen
            .borrow_mut()
            .push((prompt.to_string(), thinking, effort));
        // A rung, so a test can bind one from a model's answer. Every other
        // test here counts calls and reads modalities, and neither cares.
        Ok(Some("max".into()))
    }
}

fn fired(source: &str) -> Vec<(String, Thinking, Option<Effort>)> {
    let oracle = Watcher::default();
    let mut record: Record = empty_record();
    let _ = orchestrate(&parse(source).expect("parse"), &mut record, &oracle);
    oracle.seen.into_inner()
}

fn efforts(source: &str) -> Vec<Option<Effort>> {
    fired(source).into_iter().map(|(_, _, e)| e).collect()
}

#[test]
fn an_effort_holds_over_its_whole_subtree() {
    assert_eq!(
        efforts(r#"(: high (-> "first" "second"))"#),
        vec![Some(Effort::High), Some(Effort::High)]
    );
}

#[test]
fn an_inner_effort_overrides_and_the_outer_is_restored() {
    assert_eq!(
        efforts(r#"(: max ("before" (: low "cheap") "after"))"#),
        vec![Some(Effort::Max), Some(Effort::Low), Some(Effort::Max)]
    );
}

#[test]
fn nothing_outside_an_effort_is_touched() {
    assert_eq!(
        efforts(r#"("plain" (: max "hard") "plain again")"#),
        vec![None, Some(Effort::Max), None],
        "a program that says nothing leaves the host its default"
    );
}

/// The whole reason this is not a fifth rung on `Thinking`: the two axes are
/// orthogonal, and an inner wrapper must not silently discard the effort.
#[test]
fn effort_and_placement_compose_in_either_order() {
    let seen = fired(r#"(: max (<-> "explain"))"#);
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].1, Thinking::Kept, "the wrapper still placed it");
    assert_eq!(seen[0].2, Some(Effort::Max), "and the effort survived it");

    let seen = fired(r#"(<-> (: low "explain"))"#);
    assert_eq!(seen[0].1, Thinking::Kept);
    assert_eq!(seen[0].2, Some(Effort::Low));
}

// ── a rung a run decides ───────────────────────────────────────────────────

/// The two readings layer rather than compete, exactly as routing's do: at
/// expansion `,name` is a macro parameter, and whatever survives expansion is a
/// name the run looks up.
#[test]
fn a_macro_can_take_the_rung_it_thinks_at() {
    assert_eq!(
        efforts(r#"((~ at (e w) '(: ,e ,w)) (-> (at low "cheap") (at max "dear")))"#),
        vec![Some(Effort::Low), Some(Effort::Max)],
        "the rung came from the caller"
    );
}

#[test]
fn a_run_can_choose_its_own_rung() {
    // The bound value is a model's answer, so this is a run deciding how hard
    // to think about what comes next.
    let oracle = Watcher {
        seen: RefCell::new(Vec::new()),
    };
    let mut record: Record = empty_record();
    let _ = orchestrate(
        &parse(r#"(= level ("how hard is this?") (: ,level "work"))"#).expect("parse"),
        &mut record,
        &oracle,
    );
    let seen = oracle.seen.into_inner();
    assert_eq!(
        seen.last().expect("the body fired").2,
        Some(Effort::Max),
        "the rung is whatever the name stood for when the form ran: {seen:?}"
    );
}

/// Declined rather than fatal, and — unlike a refused route — the body still
/// runs, at whatever effort was already in scope. A route has no safe fallback
/// because guessing a backend spends someone's money; a rung does, because the
/// ambient effort is exactly what the subtree would have had without the form.
#[test]
fn a_chosen_rung_that_names_nothing_declines_and_the_body_still_runs() {
    // Nothing is bound to `nope` at all, which is the same decline.
    let seen = efforts(r#"(: ,nope "work")"#);
    assert_eq!(seen.len(), 1, "the body ran");
    assert_eq!(seen[0], None, "under no effort, not under a made-up one");

    let seen = efforts(r#"(: high (: ,nope "work"))"#);
    assert_eq!(
        seen,
        vec![Some(Effort::High)],
        "and an enclosing effort still holds"
    );
}

// ── what it costs ──────────────────────────────────────────────────────────

/// It changes how hard the host is asked to think, and nothing else: the same
/// calls, in the same order, on the same prompts. The runtime authors no text.
#[test]
fn an_effort_fires_exactly_what_its_body_fires() {
    let bare = fired(r#"(-> "a" "b")"#);
    let raised = fired(r#"(: max (-> "a" "b"))"#);
    assert_eq!(bare.len(), 2);
    assert_eq!(raised.len(), bare.len());
    let text = |v: &[(String, Thinking, Option<Effort>)]| {
        v.iter().map(|(p, _, _)| p.clone()).collect::<Vec<_>>()
    };
    assert_eq!(text(&raised), text(&bare));
}

/// A host that has never heard of the form runs the program unchanged — which
/// is what makes this a wrapper rather than a store. `Watcher::fire` is the
/// bottom of the ladder and takes no effort at all.
#[test]
fn a_host_that_ignores_the_ladder_still_runs_the_program() {
    struct Deaf;
    impl Oracle for Deaf {
        fn fire(&self, _prompt: &str) -> Option<String> {
            Some("answer".into())
        }
    }
    let mut record: Record = empty_record();
    let run = orchestrate(
        &parse(r#"(: max (-> "a" "b"))"#).expect("parse"),
        &mut record,
        &Deaf,
    );
    assert_eq!(run.firings.len(), 2, "both stages fired");
}

// ── which prompts are the runtime asking for source ────────────────────────

/// `><` is the one form whose answer is a program, and a host has to be able to
/// tell it apart: a generator works FROM the program's source, while a prose
/// node handed the same source is reading repetition it never asked for. The
/// language already has `<>` for a node that wants it, and using it is the
/// program's decision.
#[test]
fn only_a_generation_request_announces_itself_as_one() {
    struct Seen(RefCell<Vec<(String, bool)>>);
    impl Oracle for Seen {
        fn fire(&self, prompt: &str) -> Option<String> {
            self.try_fire(prompt).ok().flatten()
        }

        fn try_fire(&self, prompt: &str) -> Result<Option<String>, String> {
            self.0
                .borrow_mut()
                .push((prompt.to_string(), rebis_lang::generates_source(prompt)));
            // Parseable, so `><` has something to run and the walk continues.
            Ok(Some("\"generated\"".into()))
        }
    }
    let oracle = Seen(RefCell::new(Vec::new()));
    let mut record: Record = empty_record();
    let _ = orchestrate(
        &parse(r#"(-> "an ordinary prompt" (>< "write me a program"))"#).expect("parse"),
        &mut record,
        &oracle,
    );
    let seen = oracle.0.into_inner();
    let generating: Vec<bool> = seen.iter().map(|(_, is)| *is).collect();
    assert!(
        generating.contains(&true) && generating.contains(&false),
        "the fixture must fire both kinds: {seen:?}"
    );
    for (prompt, is_generation) in &seen {
        assert_eq!(
            *is_generation,
            prompt.contains("You are generating executable Rebis source"),
            "misclassified: {prompt:.60}"
        );
    }
}

#[test]
fn a_programs_own_words_are_never_mistaken_for_a_generation_request() {
    // A prompt that merely talks about Rebis is still prose. Only the mark the
    // runtime writes ahead of a `><` request counts.
    for prompt in [
        "",
        "write me some Rebis",
        "You are generating a report about Rebis source.",
        "REQUEST:\nanything",
    ] {
        assert!(!rebis_lang::generates_source(prompt), "{prompt:?}");
    }
}
