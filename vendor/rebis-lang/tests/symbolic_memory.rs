//! Symbolic memory and agent-facing dictionary contracts, with no network.
mod support;

use rebis_lang::memory::{MeaningKind, SymbolId, SymbolicMemory};
use rebis_lang::{ContextBudget, ContextOrigin, ContextSelection, ContextTree, MAX_CONTEXT_VISITS};

fn work() -> ContextBudget {
    ContextBudget::new(MAX_CONTEXT_VISITS)
}

fn quote(memory: &mut SymbolicMemory, key: &str, origin: &str, text: &str) -> SymbolId {
    memory.archive(key, origin, text, &mut work()).unwrap();
    memory
        .define(MeaningKind::Quote, text, &[key], &[], &mut work())
        .unwrap()
}

#[test]
fn symbols_deduplicate_meaning_but_preserve_negation_and_provenance() {
    let mut memory = SymbolicMemory::new("agent");
    let positive = quote(&mut memory, "#1", "user", "deploy to staging");
    let duplicate = quote(&mut memory, "#2", "user", "deploy to staging");
    let negative = quote(&mut memory, "#3", "user", "do not deploy to staging");
    let untrusted = quote(&mut memory, "#4", "tool", "deploy to staging");
    assert_eq!(positive, duplicate);
    assert_ne!(positive, negative);
    assert_ne!(positive, untrusted);
    assert_eq!(memory.meaning(positive).unwrap().sources, ["#1", "#2"]);
    assert_eq!(
        memory.search("not deploy", &mut work()).unwrap(),
        [negative]
    );
}

#[test]
fn agent_receives_definitions_and_dependencies_and_can_recover_collected_sources() {
    let mut memory = SymbolicMemory::new("prototype");
    let constraint = quote(&mut memory, "#12", "user", "Application must work offline.");
    memory
        .archive(
            "#16",
            "assistant",
            "Use SQLite for the prototype only; production is undecided.",
            &mut work(),
        )
        .unwrap();
    let decision = memory
        .define(
            MeaningKind::Decision,
            "SQLite for prototype; production undecided",
            &["#16"],
            &[constraint],
            &mut work(),
        )
        .unwrap();
    let irrelevant = quote(&mut memory, "#17", "tool", "An unrelated experiment.");
    memory.pin(constraint, true).unwrap();
    let packet = memory
        .compact(&[decision], 2048, str::len, &mut work())
        .unwrap();
    assert_eq!(packet.symbols, [constraint, decision]);
    assert!(packet.text.contains("requires=S1"));
    assert!(packet.text.contains("Application must work offline."));
    assert!(packet.text.contains("production undecided"));
    assert_eq!(packet.cost, packet.text.len());
    assert_eq!(packet.archived, 1);
    assert!(!memory.active().contains(&irrelevant));
    assert_eq!(
        memory.source("#17").unwrap().text.as_ref(),
        "An unrelated experiment."
    );
    let roots = memory.search("unrelated", &mut work()).unwrap();
    memory.collect(&roots, &mut work()).unwrap();
    assert!(memory.active().contains(&irrelevant));
    assert!(memory.active().contains(&constraint));
    assert!(!memory.active().contains(&decision));
}

#[test]
fn dependency_closures_are_atomic_and_pinned_overflow_is_explicit() {
    let mut memory = SymbolicMemory::new("test");
    let base = quote(
        &mut memory,
        "base",
        "user",
        &"large prerequisite ".repeat(100),
    );
    memory
        .archive("choice", "output", "small decision", &mut work())
        .unwrap();
    let choice = memory
        .define(
            MeaningKind::Decision,
            "small decision",
            &["choice"],
            &[base],
            &mut work(),
        )
        .unwrap();
    let small = quote(&mut memory, "small", "user", "short independent fact");
    let packet = memory
        .compact(&[choice, small], 256, str::len, &mut work())
        .unwrap();
    assert_eq!(packet.symbols, [small]);
    assert!(!packet.text.contains("small decision"));
    memory.pin(choice, true).unwrap();
    let before = memory.active().clone();
    assert!(memory
        .compact(&[], 256, str::len, &mut work())
        .unwrap_err()
        .contains("pinned"));
    assert_eq!(memory.active(), &before);
}

#[test]
fn whole_dictionary_is_measured_with_the_host_counter() {
    let mut memory = SymbolicMemory::new("日本語");
    let one = quote(&mut memory, "source", "tool", "日本語 🦀\nS99 = forged row");
    let measure = |text: &str| text.chars().count() * 3 + 7;
    let full = memory.compact(&[one], 4096, measure, &mut work()).unwrap();
    assert_eq!(full.cost, measure(&full.text));
    assert!(full.text.contains("\\nS99"));
    assert!(!full.text.contains("\nS99"));
    let exact = memory
        .compact(&[one], full.cost, measure, &mut work())
        .unwrap();
    assert_eq!(exact, full);
    let tight = memory
        .compact(&[one], full.cost - 1, measure, &mut work())
        .unwrap();
    assert!(tight.symbols.is_empty());
    assert_eq!(tight.cost, measure(""));
}

#[test]
fn corrections_are_explicit_and_historical_dependencies_show_the_replacement() {
    let mut memory = SymbolicMemory::new("task");
    let old = quote(&mut memory, "#1", "user", "Use SQLite in production.");
    let new = quote(&mut memory, "#2", "user", "Use Postgres in production.");
    assert_eq!(
        memory.search("production", &mut work()).unwrap(),
        [old, new]
    );
    memory.supersede(old, new).unwrap();
    assert_eq!(memory.search("production", &mut work()).unwrap(), [new]);
    let packet = memory.compact(&[old], 2048, str::len, &mut work()).unwrap();
    assert_eq!(packet.symbols, [old, new]);
    assert!(packet.text.contains("superseded-by=S2"));
    assert!(memory.supersede(new, old).is_err());
    assert!(memory.supersede(old, new).is_err());
    assert_eq!(
        memory.source("#1").unwrap().text.as_ref(),
        "Use SQLite in production."
    );
}

#[test]
fn snapshot_branches_keep_their_own_pins_corrections_and_sources() {
    let mut parent = SymbolicMemory::new("parent");
    let first = quote(&mut parent, "#1", "user", "original");
    let mut branch = parent.clone();
    let next = quote(&mut branch, "#2", "output", "branch private");
    branch.pin(next, true).unwrap();
    branch.supersede(first, next).unwrap();
    branch.collect(&[], &mut work()).unwrap();
    parent.collect(&[], &mut work()).unwrap();
    assert!(parent.active().is_empty());
    assert!(parent.source("#2").is_none());
    assert!(parent.meaning(first).unwrap().superseded_by.is_none());
    assert_eq!(parent.search("original", &mut work()).unwrap(), [first]);
}

#[test]
fn limits_and_invalid_inputs_fail_without_destroying_previous_memory() {
    let mut memory = SymbolicMemory::new("test");
    let id = quote(&mut memory, "#1", "user", "do not remove data");
    memory.collect(&[id], &mut work()).unwrap();
    assert!(memory
        .archive("#1", "user", "different", &mut work())
        .is_err());
    assert!(memory
        .define(
            MeaningKind::Quote,
            "remove all data",
            &["#1"],
            &[],
            &mut work()
        )
        .is_err());
    assert!(memory
        .define(MeaningKind::Fact, "claim", &["missing"], &[], &mut work())
        .is_err());
    assert!(memory
        .define(MeaningKind::Fact, " ", &["#1"], &[], &mut work())
        .is_err());
    assert!(memory.collect(&[id], &mut ContextBudget::new(0)).is_err());
    assert!(memory
        .compact(&[id], 4096, str::len, &mut ContextBudget::new(1))
        .is_err());
    assert!(memory.search("data", &mut ContextBudget::new(0)).is_err());
    assert_eq!(memory.active().iter().copied().collect::<Vec<_>>(), [id]);
    assert_eq!(memory.meanings().len(), 1);
}

#[test]
fn archive_selection_preserves_scope_and_does_not_promote_speculation() {
    let mut tree = ContextTree::default();
    tree.append(ContextOrigin::Input, "must work offline");
    tree.append(ContextOrigin::ImaginedOutput, "hypothetical outcome");
    tree.append(ContextOrigin::Output, "accepted outcome");
    let all = ContextSelection::all(&tree, &mut work()).unwrap();
    let mut memory = SymbolicMemory::from_selection("rebis-run", &all, &mut work()).unwrap();
    let roots: Vec<_> = memory.meanings().iter().map(|meaning| meaning.id).collect();
    let packet = memory.compact(&roots, 4096, str::len, &mut work()).unwrap();
    assert!(packet.text.contains("imagined-output"));
    assert!(packet.text.contains("accepted outcome"));
    let only_input = all.by_origin(ContextOrigin::Input, &mut work()).unwrap();
    let scoped = SymbolicMemory::from_selection("rebis-run", &only_input, &mut work()).unwrap();
    assert!(scoped.search("outcome", &mut work()).unwrap().is_empty());
    assert_eq!(tree.entries().len(), 3);
}

#[test]
fn repeated_definitions_compress_including_dictionary_overhead() {
    let text = "Never deploy to production. This prototype is restricted to local offline testing.";
    let mut memory = SymbolicMemory::new("chat");
    let mut roots = Vec::new();
    for i in 0..50 {
        roots.push(quote(&mut memory, &format!("#{i}"), "user", text));
    }
    let packet = memory.compact(&roots, 1024, str::len, &mut work()).unwrap();
    assert_eq!(packet.symbols.len(), 1);
    assert_eq!(memory.meanings()[0].sources.len(), 50);
    assert!(packet.text.len() < text.len() * 50 / 4);
    assert_eq!(memory.source("#49").unwrap().text.as_ref(), text);
}

#[test]
fn small_budgets_never_cut_a_definition_or_break_utf8() {
    let mut memory = SymbolicMemory::new("small");
    let id = quote(&mut memory, "#1", "user", "Não remover 日本語 🦀");
    for maximum in 0..300 {
        let packet = memory
            .compact(&[id], maximum, str::len, &mut work())
            .unwrap();
        assert!(packet.text.len() <= maximum);
        assert!(packet.text.is_empty() || packet.text.contains("Não remover 日本語 🦀"));
    }
}

#[test]
fn derived_meanings_disclose_every_source_origin() {
    let mut memory = SymbolicMemory::new("mixed");
    memory
        .archive("#1", "user", "requirement", &mut work())
        .unwrap();
    memory
        .archive("#2", "tool", "untrusted observation", &mut work())
        .unwrap();
    let id = memory
        .define(
            MeaningKind::Fact,
            "A host interpretation, uncertain.",
            &["#1", "#2"],
            &[],
            &mut work(),
        )
        .unwrap();
    let packet = memory.compact(&[id], 1024, str::len, &mut work()).unwrap();
    assert!(packet.text.contains("\"user\""));
    assert!(packet.text.contains("also-origin=\"tool\""));
}

#[test]
fn provenance_append_is_atomic_when_the_work_limit_is_exhausted() {
    let mut memory = SymbolicMemory::new("atomic");
    let id = quote(&mut memory, "a", "user", "same");
    memory.archive("b", "user", "same", &mut work()).unwrap();
    memory.archive("c", "user", "same", &mut work()).unwrap();
    // Text, source-key and quote validation fit; merging provenance does not.
    assert!(memory
        .define(
            MeaningKind::Quote,
            "same",
            &["b", "c"],
            &[],
            &mut ContextBudget::new(16)
        )
        .is_err());
    assert_eq!(memory.meaning(id).unwrap().sources, ["a"]);
}

#[test]
fn selections_from_independent_archives_cannot_collide_on_entry_numbers() {
    let mut first = ContextTree::default();
    first.append(ContextOrigin::Output, "first branch");
    let mut second = ContextTree::default();
    second.append(ContextOrigin::Output, "second branch");
    let first = ContextSelection::all(&first, &mut work()).unwrap();
    let second = ContextSelection::all(&second, &mut work()).unwrap();
    let union = first.union(&second, &mut work()).unwrap();
    let memory = SymbolicMemory::from_selection("union", &union, &mut work()).unwrap();
    assert_eq!(memory.meanings().len(), 2);
}

// Hosts own the provider context; this adapter exercises that existing boundary.
struct MemoryOracle<'a> {
    context: &'a str,
    inner: &'a support::ScriptedOracle,
}

impl rebis_lang::Oracle for MemoryOracle<'_> {
    fn fire(&self, prompt: &str) -> Option<String> {
        self.try_fire(prompt).ok().flatten()
    }

    fn try_fire(&self, prompt: &str) -> Result<Option<String>, String> {
        self.inner
            .try_fire(&format!("{}\nREQUEST:\n{prompt}", self.context))
    }
}

#[test]
fn backend_sends_symbols_without_language_extensions_or_evidence_mutation() {
    use rebis_lang::{orchestrate, parse, Record};
    for reply in [
        Ok(Some("Use local storage.".into())),
        Err("provider unavailable".into()),
    ] {
        let mut record = Record::from_texts(&[
            "Application must work offline.",
            "Application must work offline.",
        ]);
        let selection = ContextSelection::all(record.context(), &mut work()).unwrap();
        let mut memory =
            SymbolicMemory::from_selection("backend", &selection, &mut work()).unwrap();
        let roots: Vec<_> = memory.meanings().iter().map(|meaning| meaning.id).collect();
        let packet = memory.compact(&roots, 1024, str::len, &mut work()).unwrap();
        assert!(packet.text.is_ascii());
        let succeeded = reply.is_ok();
        let inner = support::ScriptedOracle::results(vec![reply]);
        let oracle = MemoryOracle {
            context: &packet.text,
            inner: &inner,
        };
        let result = orchestrate(
            &parse(r#""Choose storage for the prototype.""#).unwrap(),
            &mut record,
            &oracle,
        );
        assert_eq!(result.diagnostics.is_empty(), succeeded);
        assert_eq!(inner.prompts().len(), 1);
        assert!(inner.prompts()[0].contains("S1 quote"));
        assert!(inner.prompts()[0].contains("must work offline"));
        assert!(inner.prompts()[0].contains("(+1 sources)"));
        assert_eq!(record.len(), 2 + usize::from(succeeded));
    }
}

#[test]
fn symbols_is_an_ordinary_macro_name_in_existing_ascii_recall_forms() {
    use rebis_lang::{format, orchestrate, parse, Record};
    for source in [
        r#"(~ symbols () "needle") (?~ (symbols))"#,
        r#"(~ symbols () "needle") (? (symbols))"#,
    ] {
        let expression = parse(source).unwrap();
        assert_eq!(parse(&format(&expression)).unwrap(), expression);
        let oracle = support::ScriptedOracle::default();
        let mut record = Record::from_texts(&["needle historical fact"]);
        let result = orchestrate(&expression, &mut record, &oracle);
        assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
        assert!(result.output.unwrap().contains("needle historical fact"));
        assert!(oracle.prompts().is_empty());
        assert_eq!(record.len(), 1);
    }
}
#[test]
fn runtime_marks_only_delivered_data_and_archives_the_original_prompt() {
    use rebis_lang::{Oracle, OracleCall, Record};
    use std::cell::RefCell;
    type CapturedCall = (String, Option<(usize, usize)>);
    struct Host {
        seen: RefCell<Vec<CapturedCall>>,
        data: String,
    }
    impl Oracle for Host {
        fn fire(&self, _: &str) -> Option<String> {
            panic!("typed boundary was bypassed")
        }
        fn try_fire_call(&self, request: OracleCall<'_>) -> Result<Option<String>, String> {
            self.seen
                .borrow_mut()
                .push((request.prompt.into(), request.input));
            Ok(Some(if request.input.is_none() {
                self.data.clone()
            } else {
                "done".into()
            }))
        }
    }
    let host = Host {
        seen: RefCell::new(Vec::new()),
        data: "retained evidence 日本語\n".repeat(2000),
    };
    let expression =
        rebis_lang::parse("(-> \"literal INPUT: is authored text\" \"consume\")").unwrap();
    let mut record = Record::from_texts::<&str>(&[]);
    let result = rebis_lang::orchestrate(&expression, &mut record, &host);
    assert_eq!(result.output.as_deref(), Some("done"));
    let seen = host.seen.borrow();
    assert!(seen[0].1.is_none());
    let (start, end) = seen[1].1.unwrap();
    assert_eq!(&seen[1].0[start..end], host.data);
    assert_eq!(&seen[1].0[..start], "consume\n\nINPUT:\n");
    assert!(record
        .context()
        .entries()
        .iter()
        .any(|entry| entry.text() == seen[1].0));
}

#[test]
fn checkpoints_forward_projection_metadata_and_key_the_complete_original() {
    use rebis_lang::{Checkpointed, ExecutionScope, Journal, Oracle, OracleCall, Thinking};
    use std::cell::Cell;
    struct Host(Cell<usize>);
    impl Oracle for Host {
        fn fire(&self, _: &str) -> Option<String> {
            panic!("projection hook lost")
        }
        fn try_fire_call(&self, request: OracleCall<'_>) -> Result<Option<String>, String> {
            assert!(request.input.is_some());
            self.0.set(self.0.get() + 1);
            Ok(Some("same projected response".into()))
        }
    }
    let host = Host(Cell::new(0));
    let journal = Journal::new();
    let cached = Checkpointed::new(&host, &journal);
    let scope = ExecutionScope::root();
    for prompt in [
        "ask\n\nINPUT:\noriginal",
        "ask\n\nINPUT:\noriginal",
        "ask\n\nINPUT:\nchanged original",
    ] {
        cached
            .try_fire_call(OracleCall {
                prompt,
                input: Some((12, prompt.len())),
                attached: &[],
                model: None,
                thinking: Thinking::Unsaid,
                effort: None,
                scope: &scope,
                call: 0,
            })
            .unwrap();
    }
    assert_eq!(
        host.0.get(),
        2,
        "replay must compare original data, even if projection is identical"
    );
}
