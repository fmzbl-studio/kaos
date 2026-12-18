//! `<->` and `>-<` — where a run's thinking goes.
//!
//! Two wrappers over the same pair of glyphs the arrows and `<>` / `><` are
//! built from, so the language gained a feature and no token. `<->` opens:
//! deliberate, and keep the deliberation in its own context rather than in the
//! record. `>-<` closes: answer without deliberating at all.
//!
//! Both are modalities over a subtree, exactly as `/` is for routing — the
//! wrapper says how, the body says what, and closing the body restores whatever
//! held before it.

mod support;

use rebis_lang::{
    format, orchestrate, parse, Attachment, ExecutionScope, Expr, Oracle, Record, Thinking,
};
use std::cell::RefCell;
use support::empty_record;

// ── syntax ─────────────────────────────────────────────────────────────────

/// Three characters, and the first two are an arrow. A lexer that took the
/// arrow first would read `<->` as `<-` and a stray `>`.
#[test]
fn the_glyphs_are_read_whole_and_not_as_arrows() {
    assert!(matches!(
        parse("(<-> \"think about it\")").expect("parse"),
        Expr::Thought(_)
    ));
    assert!(matches!(
        parse("(>-< \"just answer\")").expect("parse"),
        Expr::Unthought(_)
    ));
    // The arrows they are built from still parse as themselves.
    assert!(matches!(
        parse("(-> \"a\" \"b\")").expect("parse"),
        Expr::Forward(_, _)
    ));
    assert!(matches!(
        parse("(<- \"b\" \"a\")").expect("parse"),
        Expr::Backflow(_, _)
    ));
}

#[test]
fn each_wraps_exactly_one_expression() {
    assert!(parse("(<-> )").is_err(), "nothing to wrap");
    assert!(parse("(<-> \"a\" \"b\")").is_err(), "group them with ( )");
    assert!(parse("(<-> (\"a\" \"b\"))").is_ok(), "grouped is one");
}

#[test]
fn they_print_as_written_and_reparse() {
    for source in [
        "(<-> \"work\")",
        "(>-< \"work\")",
        "(<-> (>-< \"work\"))",
        "(-> (>-< \"decide\") (<-> \"explain\"))",
    ] {
        let parsed = parse(source).expect("parse");
        assert_eq!(format(&parsed), source);
        assert_eq!(parse(&format(&parsed)).expect("reparse"), parsed);
    }
}

/// The bug the guard exists for.
///
/// `>-<` is a token; `>-` is not. Making a word break on the pair meant a word
/// STARTING with `>-x` broke at its own first character, scanned nothing, and
/// the tokenizer sat on a zero-length token forever. It is a hang rather than a
/// parse error, which is the worst way for a lexer to be wrong — nothing is
/// reported and the process simply stops. Every one of these must return.
#[test]
fn a_partial_glyph_does_not_hang_the_lexer() {
    for source in [
        "(>-x)",
        "(a >- b)",
        "\">-\"",
        "(>-)",
        "(<-x)",
        "(x->y)",
        "(>-< \"a\")",
        "(<-> \"a\")",
    ] {
        // Reaching the assertion at all is the test: a hang never gets here.
        let _ = rebis_lang::tokens(source);
    }
}

// ── the modality reaches the host ──────────────────────────────────────────

/// An oracle that records the modality each prompt arrived under.
#[derive(Default)]
struct Watcher {
    seen: RefCell<Vec<(String, Thinking)>>,
}

impl Oracle for Watcher {
    fn fire(&self, prompt: &str) -> Option<String> {
        self.seen
            .borrow_mut()
            .push((prompt.to_string(), Thinking::Unsaid));
        Some("answer".into())
    }

    fn try_fire_thinking(
        &self,
        prompt: &str,
        _attached: &[Attachment],
        _model: Option<&str>,
        thinking: Thinking,
        _scope: &ExecutionScope,
        _call: usize,
    ) -> Result<Option<String>, String> {
        self.seen.borrow_mut().push((prompt.to_string(), thinking));
        Ok(Some("answer".into()))
    }
}

fn modalities(source: &str) -> Vec<(String, Thinking)> {
    let oracle = Watcher::default();
    let mut record: Record = empty_record();
    let _ = orchestrate(&parse(source).expect("parse"), &mut record, &oracle);
    oracle.seen.into_inner()
}

#[test]
fn a_wrapper_holds_over_its_whole_subtree() {
    let seen = modalities(r#"(<-> (-> "first" "second"))"#);
    assert_eq!(seen.len(), 2);
    assert!(
        seen.iter().all(|(_, t)| *t == Thinking::Kept),
        "both stages are inside the wrapper: {seen:?}"
    );
}

#[test]
fn an_inner_wrapper_overrides_and_the_outer_is_restored() {
    let seen = modalities(r#"(<-> ("before" (>-< "gate") "after"))"#);
    let modes: Vec<Thinking> = seen.iter().map(|(_, t)| *t).collect();
    assert_eq!(
        modes,
        vec![Thinking::Kept, Thinking::Closed, Thinking::Kept],
        "the inner wrapper governs only its own body: {seen:?}"
    );
}

#[test]
fn nothing_outside_a_wrapper_is_touched() {
    let seen = modalities(r#"("plain" (>-< "closed") "plain again")"#);
    let modes: Vec<Thinking> = seen.iter().map(|(_, t)| *t).collect();
    assert_eq!(
        modes,
        vec![Thinking::Unsaid, Thinking::Closed, Thinking::Unsaid],
        "a program that says nothing leaves the host its default"
    );
}

// ── what they cost, and what they do not change ────────────────────────────

/// A wrapper, like a dream and an imaginary space: it changes where thinking is
/// kept, never how much work is done.
#[test]
fn a_wrapper_costs_exactly_what_its_body_costs() {
    let bare = modalities(r#"(-> "a" "b")"#);
    let wrapped = modalities(r#"(<-> (-> "a" "b"))"#);
    let closed = modalities(r#"(>-< (-> "a" "b"))"#);
    assert_eq!(bare.len(), 2);
    assert_eq!(wrapped.len(), bare.len());
    assert_eq!(closed.len(), bare.len());
    // And the prompts themselves are untouched — the runtime authors no text.
    let text = |v: &[(String, Thinking)]| v.iter().map(|(p, _)| p.clone()).collect::<Vec<_>>();
    assert_eq!(text(&wrapped), text(&bare));
    assert_eq!(text(&closed), text(&bare));
}

/// A host that has never heard of reasoning still runs the program, and it
/// means the same thing. That is what makes this a wrapper and not a store.
#[test]
fn a_host_that_ignores_the_modality_is_unaffected() {
    struct Plain;
    impl Oracle for Plain {
        fn fire(&self, _prompt: &str) -> Option<String> {
            Some("answer".into())
        }
    }
    let mut record: Record = empty_record();
    let run = orchestrate(
        &parse(r#"(<-> (>-< "work"))"#).expect("parse"),
        &mut record,
        &Plain,
    );
    assert_eq!(run.output.as_deref(), Some("answer"));
    assert!(run.diagnostics.is_empty(), "{:?}", run.diagnostics);
}
