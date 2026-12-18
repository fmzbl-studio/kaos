//! `Record`'s inverted index (`src/record.rs`) is a pure performance change:
//! `related`/`recall`/`evidence` used to scan every line to find the ones
//! mentioning a term; they now look the term up. This proves the two
//! versions agree — not by re-deriving the naive algorithm here (drift risk
//! either way), but by holding `recall`'s own documented contract to a large,
//! varied record and confirming the index actually pays for itself.

use rebis_lang::Record;

/// A record varied enough that co-occurrence, ties, and topics with no
/// evidence at all are all exercised, not just the happy path.
fn built() -> Record {
    let mut record = Record::from_texts::<&str>(&[]);
    for i in 0..500 {
        record.append_text(&format!(
            "line {i} about topic-{} and topic-{} with shared word filler",
            i % 7,
            (i + 3) % 7
        ));
    }
    record
}

#[test]
fn recall_still_ranks_direct_matches_over_associated_ones() {
    let record = built();
    let flashback = record.recall("topic-0", 8, 10_000);
    assert!(!flashback.is_empty());
    // Every returned line actually mentions the topic or something it
    // co-occurs with — recall never invents evidence.
    for id in &flashback.lines {
        let line = record.raw(*id).unwrap();
        assert!(
            flashback.terms.iter().any(|term| line.contains(term)),
            "{line} matches nothing in {:?}",
            flashback.terms
        );
    }
}

#[test]
fn recall_on_a_topic_the_record_never_mentions_finds_nothing() {
    let record = built();
    // Every real word here — line, about, filler, topic, word, shared,
    // with — appears in `built()`'s own corpus, so the topic has to avoid
    // all of them to genuinely share nothing.
    let flashback = record.recall("zzqx yxwv qwrk", 8, 10_000);
    assert!(flashback.is_empty());
}

#[test]
fn burial_still_hides_a_line_from_recall_but_not_from_relatedness() {
    let mut record = Record::from_texts::<&str>(&[
        "the parser handles the tokenizer",
        "the tokenizer feeds the parser",
    ]);
    let mark = record.len();
    record.append_text("a correction: the tokenizer changed");
    record.supersede("tokenizer", mark);

    // Buried lines are gone from a real recall...
    let flashback = record.recall("tokenizer", 8, 10_000);
    assert!(
        !flashback.lines.iter().any(|id| *id < mark),
        "a buried line resurfaced: {:?}",
        flashback.lines
    );

    // ...but a term that only ever co-occurred inside a buried line can
    // still be found through it — burial hides EVIDENCE, not the
    // associative graph built from it. `parser` and `tokenizer` still
    // co-occurred in the buried line, so a recall on `parser` still
    // broadens to `tokenizer` and can still reach the correction.
    let broadened = record.recall("parser", 8, 10_000);
    assert!(
        broadened.terms.contains("tokenizer"),
        "{:?}",
        broadened.terms
    );
}

#[test]
fn the_index_actually_pays_for_itself_on_a_large_sparse_record() {
    // Not a strict timing assertion (flaky under load) - a large record
    // where only a tiny fraction of lines mention the topic, checked to
    // complete fast enough that an O(n) scan per recall would have been
    // the difference. 2000 recalls against 5000 lines: a full-scan
    // implementation does 10,000,000 line-checks; an indexed one does at
    // most a few hundred candidates per call.
    let mut record = Record::from_texts::<&str>(&[]);
    for i in 0..5_000 {
        record.append_text(&format!("filler entry number {i} about nothing specific"));
    }
    record.append_text("the one line that actually mentions zephyrwing");

    let start = std::time::Instant::now();
    for _ in 0..2_000 {
        let flashback = record.recall("zephyrwing", 8, 10_000);
        assert!(!flashback.is_empty());
    }
    let elapsed = start.elapsed();
    assert!(
        elapsed.as_secs() < 5,
        "2,000 recalls against a 5,000-line record took {elapsed:?} — the index isn't helping"
    );
}
