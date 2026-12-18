//! Concurrent square-branch evaluation: determinism, isolation, and budgets.
//!
//! Square branches are semantically unordered and mutually isolated, so
//! `orchestrate_parallel` may evaluate them concurrently. These tests pin the
//! contract: source-order structure regardless of completion order,
//! byte-identical traces at `max_concurrency: 1`, branch-scoped definitions,
//! an untouched lazy `%` conditional, and one shared model-call budget.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use rebis_lang::{
    in_concurrent_branch, orchestrate_parallel, orchestrate_with_limits, parse, ExecutionEvent,
    ExecutionScope, ModuleName, ModuleResolver, Oracle, Orchestration, Record, RuntimeLimits,
};

/// Thread-safe scripted oracle: answers keyed by prompt head, with an
/// optional per-prompt delay schedule so completion order can be forced to
/// differ from source order.
struct KeyedOracle {
    answers: BTreeMap<&'static str, &'static str>,
    delays: BTreeMap<&'static str, u64>,
    calls: AtomicUsize,
    live: AtomicUsize,
    peak: AtomicUsize,
    prompts: Mutex<Vec<String>>,
}

impl KeyedOracle {
    fn new(answers: &[(&'static str, &'static str)]) -> Self {
        Self {
            answers: answers.iter().copied().collect(),
            delays: BTreeMap::new(),
            calls: AtomicUsize::new(0),
            live: AtomicUsize::new(0),
            peak: AtomicUsize::new(0),
            prompts: Mutex::new(Vec::new()),
        }
    }

    fn with_delays(mut self, delays: &[(&'static str, u64)]) -> Self {
        self.delays = delays.iter().copied().collect();
        self
    }

    fn lookup(&self, prompt: &str) -> Option<&'static str> {
        let head = prompt.lines().next().unwrap_or_default();
        self.answers.get(head).copied()
    }
}

impl Oracle for KeyedOracle {
    fn fire(&self, prompt: &str) -> Option<String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let live = self.live.fetch_add(1, Ordering::SeqCst) + 1;
        self.peak.fetch_max(live, Ordering::SeqCst);
        self.prompts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(prompt.to_string());
        let head = prompt.lines().next().unwrap_or_default();
        if let Some(ms) = self.delays.get(head) {
            std::thread::sleep(Duration::from_millis(*ms));
        }
        let answer = self.lookup(prompt).map(str::to_string);
        self.live.fetch_sub(1, Ordering::SeqCst);
        answer
    }
}

struct NoModules;

impl ModuleResolver for NoModules {
    fn resolve(&self, _module: &ModuleName) -> Result<Option<String>, String> {
        Ok(None)
    }
}

fn shape(run: &Orchestration) -> (Vec<String>, Vec<String>, Option<String>) {
    let firings = run
        .firings
        .iter()
        .map(|firing| {
            format!(
                "{} =] {}",
                firing.prompt.replace('\n', "\\n"),
                firing.answer.as_deref().unwrap_or("-")
            )
        })
        .collect();
    let events = run
        .events
        .iter()
        .map(|event| budget_agnostic(&format!("{event:?}")))
        .collect();
    (firings, events, run.output.clone())
}

/// One rendered event, with the shared expansion budget's remaining count
/// masked out.
///
/// `MacroExpanded` carries how much of the expansion budget was left when
/// that macro was expanded. The budget is one counter shared by every
/// branch, so under real concurrency the VALUE each expansion happens to
/// observe depends on which branch claimed first — three sibling branches
/// legitimately read 253, 254, 252 on one run and 254, 253, 252 on the
/// next. The order of the events, their kinds, the macros named, the
/// prompts sent and the answers returned are all deterministic and are all
/// still compared; only this one field is not, and it is not what "reads
/// the same at any concurrency" means. Comparing it made this test fail
/// intermittently on a difference no reader could act on.
fn budget_agnostic(event: &str) -> String {
    let Some(start) = event.find("remaining: ") else {
        return event.to_string();
    };
    let digits = start + "remaining: ".len();
    let end = digits
        + event[digits..]
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(0);
    format!("{}remaining: _{}", &event[..digits], &event[end..])
}

const SQUARE: &str = r#"(["judge"] "alpha" "beta" "gamma")"#;

fn square_oracle() -> KeyedOracle {
    KeyedOracle::new(&[
        ("alpha", "answer-a"),
        ("beta", "answer-b"),
        ("gamma", "answer-c"),
        ("judge", "verdict"),
    ])
}

#[test]
fn parallel_square_matches_sequential_structure_exactly() {
    let expr = parse(SQUARE).expect("parse");
    let limits = RuntimeLimits::standard();

    let sequential = {
        let oracle = square_oracle();
        let mut record = Record::from_texts::<&str>(&[]);
        orchestrate_with_limits(&expr, &mut record, &oracle, &NoModules, limits, &mut |_| {})
    };
    // Delays reverse the completion order: gamma finishes first, alpha last.
    let oracle = square_oracle().with_delays(&[("alpha", 60), ("beta", 30), ("gamma", 1)]);
    let mut record = Record::from_texts::<&str>(&[]);
    let parallel =
        orchestrate_parallel(&expr, &mut record, &oracle, &NoModules, limits, &mut |_| {});

    assert_eq!(shape(&parallel), shape(&sequential));
    // The judge must see RESULT 1..3 in source order, not completion order.
    let judge = parallel
        .firings
        .iter()
        .find(|firing| firing.prompt.starts_with("judge"))
        .expect("judge fired");
    let expected =
        "judge\n\nINPUT:\nRESULT 1:\nanswer-a\n\nRESULT 2:\nanswer-b\n\nRESULT 3:\nanswer-c";
    assert_eq!(judge.prompt, expected);
}

#[test]
fn branches_actually_overlap_and_respect_the_concurrency_bound() {
    let expr = parse(SQUARE).expect("parse");
    let oracle = square_oracle().with_delays(&[("alpha", 40), ("beta", 40), ("gamma", 40)]);
    let mut record = Record::from_texts::<&str>(&[]);
    let limits = RuntimeLimits::standard().with_max_concurrency(2);
    let run = orchestrate_parallel(&expr, &mut record, &oracle, &NoModules, limits, &mut |_| {});
    assert_eq!(run.diagnostics, vec![]);
    let peak = oracle.peak.load(Ordering::SeqCst);
    assert!(peak >= 2, "expected overlapping branch calls, peak {peak}");
    assert!(peak <= 2, "bound exceeded: peak {peak}");
}

#[test]
fn max_concurrency_one_is_byte_identical_to_sequential() {
    let expr = parse(SQUARE).expect("parse");
    let limits = RuntimeLimits::standard().with_max_concurrency(1);
    let sequential = {
        let oracle = square_oracle();
        let mut record = Record::from_texts::<&str>(&[]);
        orchestrate_with_limits(
            &expr,
            &mut record,
            &oracle,
            &NoModules,
            RuntimeLimits::standard(),
            &mut |_| {},
        )
    };
    let oracle = square_oracle();
    let mut record = Record::from_texts::<&str>(&[]);
    let parallel =
        orchestrate_parallel(&expr, &mut record, &oracle, &NoModules, limits, &mut |_| {});
    assert_eq!(shape(&parallel), shape(&sequential));
}

#[test]
fn definitions_are_scoped_to_their_branch() {
    // Branch 1 defines a macro; branch 2 calls it. Under branch isolation the
    // second branch must not see the first branch's definition, regardless of
    // scheduling. The failed call surfaces as an UndefinedMacro diagnostic.
    let source = r#"(["judge"]
      ((~ local (x) (-> ,x "refine")) "alpha")
      (local "beta"))"#;
    let expr = parse(source).expect("parse");
    let oracle = KeyedOracle::new(&[("alpha", "answer-a"), ("judge", "verdict")]);
    let mut record = Record::from_texts::<&str>(&[]);
    let run = orchestrate_parallel(
        &expr,
        &mut record,
        &oracle,
        &NoModules,
        RuntimeLimits::standard(),
        &mut |_| {},
    );
    assert!(
        run.diagnostics
            .iter()
            .any(|d| format!("{d:?}").contains("UndefinedMacro")),
        "expected UndefinedMacro, got {:?}",
        run.diagnostics
    );
}

#[test]
fn percent_conditionals_stay_lazy_and_sequential() {
    // The explicit `%` gate evaluates the condition first and only the
    // selected branch — no concurrent expansion of the untaken branch.
    let source = r#"(
      (~ check (v) (-> v "condition"))
      (% (check "seed") "kept" "dropped"))"#;
    let expr = parse(source).expect("parse");
    let oracle = KeyedOracle::new(&[
        ("seed", "seed-out"),
        ("condition", "0"),
        ("kept", "kept-out"),
        ("dropped", "dropped-out"),
    ]);
    let mut record = Record::from_texts::<&str>(&[]);
    let run = orchestrate_parallel(
        &expr,
        &mut record,
        &oracle,
        &NoModules,
        RuntimeLimits::standard(),
        &mut |_| {},
    );
    let fired: Vec<&str> = run
        .firings
        .iter()
        .map(|firing| firing.prompt.lines().next().unwrap_or_default())
        .collect();
    assert!(fired.contains(&"dropped"), "no-branch selected: {fired:?}");
    assert!(
        !fired.contains(&"kept"),
        "unselected branch fired: {fired:?}"
    );
}

#[test]
fn model_call_budget_is_shared_across_branches() {
    let expr = parse(SQUARE).expect("parse");
    let oracle = square_oracle();
    let mut record = Record::from_texts::<&str>(&[]);
    let limits = RuntimeLimits::standard().with_model_calls(2);
    let run = orchestrate_parallel(&expr, &mut record, &oracle, &NoModules, limits, &mut |_| {});
    assert_eq!(oracle.calls.load(Ordering::SeqCst), 2, "budget exceeded");
    assert!(
        run.diagnostics
            .iter()
            .any(|d| format!("{d:?}").contains("ModelCallLimit")),
        "expected ModelCallLimit, got {:?}",
        run.diagnostics
    );
}

#[test]
fn observer_receives_branch_events_in_source_order() {
    let expr = parse(SQUARE).expect("parse");
    let oracle = square_oracle().with_delays(&[("alpha", 50), ("gamma", 1)]);
    let mut record = Record::from_texts::<&str>(&[]);
    let mut seen: Vec<String> = Vec::new();
    let run = orchestrate_parallel(
        &expr,
        &mut record,
        &oracle,
        &NoModules,
        RuntimeLimits::standard(),
        &mut |event: &ExecutionEvent| {
            if let ExecutionEvent::PromptStarted { prompt, .. } = event {
                seen.push(prompt.lines().next().unwrap_or_default().to_string());
            }
        },
    );
    assert_eq!(run.diagnostics, vec![]);
    let interesting: Vec<&str> = seen
        .iter()
        .map(String::as_str)
        .filter(|p| ["alpha", "beta", "gamma"].contains(p))
        .collect();
    assert_eq!(interesting, vec!["alpha", "beta", "gamma"]);
}

struct ScopedOracle {
    lifecycle: Mutex<Vec<String>>,
}

impl ScopedOracle {
    fn answer(prompt: &str) -> Option<String> {
        match prompt.lines().next().unwrap_or_default() {
            "alpha" => Some("a".to_string()),
            "beta" => Some("b".to_string()),
            "judge" => Some("joined".to_string()),
            _ => None,
        }
    }
}

impl Oracle for ScopedOracle {
    fn fire(&self, prompt: &str) -> Option<String> {
        Self::answer(prompt)
    }

    fn try_fire_scoped(
        &self,
        prompt: &str,
        scope: &ExecutionScope,
        call: usize,
    ) -> Result<Option<String>, String> {
        self.lifecycle
            .lock()
            .unwrap()
            .push(format!("fire {scope} {call}"));
        Ok(Self::answer(prompt))
    }

    fn begin_parallel(
        &self,
        parent: &ExecutionScope,
        children: &[ExecutionScope],
    ) -> Result<bool, String> {
        self.lifecycle.lock().unwrap().push(format!(
            "begin {parent} {}",
            children
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(",")
        ));
        Ok(true)
    }

    fn finish_parallel(
        &self,
        parent: &ExecutionScope,
        children: &[ExecutionScope],
    ) -> Result<(), String> {
        self.lifecycle
            .lock()
            .unwrap()
            .push(format!("finish {parent} {}", children.len()));
        Ok(())
    }
}

#[test]
fn host_lifecycle_wraps_scoped_branches_before_the_mediator() {
    let expr = parse(r#"(["judge"] "alpha" "beta")"#).unwrap();
    let oracle = ScopedOracle {
        lifecycle: Mutex::new(Vec::new()),
    };
    let mut record = Record::from_texts::<&str>(&[]);
    let run = orchestrate_parallel(
        &expr,
        &mut record,
        &oracle,
        &NoModules,
        RuntimeLimits::standard(),
        &mut |_| {},
    );
    assert_eq!(run.output.as_deref(), Some("joined"));
    let lifecycle = oracle.lifecycle.lock().unwrap();
    assert_eq!(lifecycle[0], "begin root s0:b0,s0:b1");
    assert!(lifecycle.contains(&"fire s0:b0 0".to_string()));
    assert!(lifecycle.contains(&"fire s0:b1 0".to_string()));
    let finish = lifecycle
        .iter()
        .position(|event| event == "finish root 2")
        .unwrap();
    let mediator = lifecycle
        .iter()
        .position(|event| event == "fire root 0")
        .unwrap();
    assert!(
        finish < mediator,
        "host join must precede mediator: {lifecycle:?}"
    );
}

struct DecliningOracle(KeyedOracle);

impl Oracle for DecliningOracle {
    fn fire(&self, prompt: &str) -> Option<String> {
        self.0.fire(prompt)
    }

    fn begin_parallel(
        &self,
        _parent: &ExecutionScope,
        _children: &[ExecutionScope],
    ) -> Result<bool, String> {
        Ok(false)
    }
}

#[test]
fn host_can_decline_parallel_resources_and_fall_back_cleanly() {
    let expr = parse(SQUARE).unwrap();
    let oracle = DecliningOracle(square_oracle());
    let mut record = Record::from_texts::<&str>(&[]);
    let run = orchestrate_parallel(
        &expr,
        &mut record,
        &oracle,
        &NoModules,
        RuntimeLimits::standard(),
        &mut |_| {},
    );
    assert_eq!(run.diagnostics, vec![]);
    assert_eq!(oracle.0.peak.load(Ordering::SeqCst), 1);
    assert_eq!(run.output.as_deref(), Some("verdict"));
}

#[test]
fn a_dream_inside_a_branch_survives_the_join() {
    // Branches evaluate on their own threads against their own records, and
    // their answers are replayed into the shared one afterwards. What a branch
    // decided to KEEP has to come back the same way, or `!` would silently mean
    // nothing inside the one form the language runs in parallel.
    let expr = parse(r#"(["judge"] (! "alpha") (! "beta"))"#).expect("the fixture parses");
    let oracle = KeyedOracle::new(&[("alpha", "left"), ("beta", "right"), ("judge", "decided")])
        .with_delays(&[("alpha", 40), ("beta", 1)]);
    let mut record = Record::from_texts::<&str>(&[]);
    let run = orchestrate_parallel(
        &expr,
        &mut record,
        &oracle,
        &NoModules,
        RuntimeLimits::standard(),
        &mut |_| {},
    );

    assert_eq!(
        run.kept,
        vec!["left".to_string(), "right".to_string()],
        "kept answers must come back in source order, not completion order"
    );
    // The mediator did not dream, so its answer is not kept — only what was
    // marked is.
    assert!(!run.kept.contains(&"decided".to_string()));
}

// ── std/parallel ──────────────────────────────────────────────────
//
// The module is vocabulary for the contract above: every macro expands to
// squares and arrows, so every macro inherits the guarantee this file pins.
// If one of them ever stopped being deterministic under concurrency, the
// module would be describing a language other than this one.

fn vocabulary_oracle() -> KeyedOracle {
    KeyedOracle::new(&[
        ("alpha", "answer-a"),
        ("beta", "answer-b"),
        ("gamma", "answer-c"),
        ("delta", "answer-d"),
        ("judge", "verdict"),
        ("reduce", "the-note"),
    ])
}

#[test]
fn every_parallel_macro_reads_the_same_at_any_concurrency() {
    const SHAPES: &[&str] = &[
        r#"((# std/parallel) (~ once (x) ',x)
            (std-paired "judge" once "alpha" once "beta"))"#,
        r#"((# std/parallel)
            (std-in-stages "judge" "alpha" "beta" "gamma" "delta"))"#,
        r#"((# std/parallel) (~ once (x) ',x)
            (std-reconvened "judge" once "alpha" "beta"))"#,
        r#"((# std/parallel) (~ once (x) ',x)
            (std-reconvened-three "judge" once "alpha" "beta" "gamma"))"#,
        r#"((# std/parallel) (~ once (x) ',x)
            (std-reduced "reduce" once "alpha" "beta" "gamma"))"#,
    ];
    for source in SHAPES {
        let expr = parse(source).unwrap_or_else(|error| panic!("{source}: {error}"));
        let limits = RuntimeLimits::standard();

        let sequential = {
            let oracle = vocabulary_oracle();
            let mut record = Record::from_texts::<&str>(&[]);
            orchestrate_with_limits(&expr, &mut record, &oracle, &NoModules, limits, &mut |_| {})
        };
        assert!(
            sequential.diagnostics.is_empty(),
            "{source}: {:?}",
            sequential.diagnostics
        );

        // Delays reverse completion order inside every fan: the branch written
        // first finishes last.
        let oracle = vocabulary_oracle().with_delays(&[("alpha", 40), ("beta", 20), ("gamma", 1)]);
        let mut record = Record::from_texts::<&str>(&[]);
        let parallel =
            orchestrate_parallel(&expr, &mut record, &oracle, &NoModules, limits, &mut |_| {});

        assert_eq!(shape(&parallel), shape(&sequential), "{source}");
    }
}

#[test]
fn the_parallel_vocabulary_actually_overlaps_when_the_host_allows_it() {
    // The claim the module makes about itself: these are squares, so a host
    // that runs branches concurrently really does run them concurrently.
    let source = r#"((# std/parallel) (~ once (x) ',x)
        (std-paired "judge" once "alpha" once "beta"))"#;
    let expr = parse(source).expect("parse");
    let oracle = vocabulary_oracle().with_delays(&[("alpha", 40), ("beta", 40)]);
    let mut record = Record::from_texts::<&str>(&[]);
    let limits = RuntimeLimits::standard().with_max_concurrency(2);
    let run = orchestrate_parallel(&expr, &mut record, &oracle, &NoModules, limits, &mut |_| {});
    assert_eq!(run.diagnostics, vec![]);
    assert!(
        oracle.peak.load(Ordering::SeqCst) >= 2,
        "std-paired did not overlap its two workers"
    );
}

/// Marks whether each fire happened on a thread `in_concurrent_branch()`
/// reported true for — the signal a host chat backend must consult before
/// pinning a call to one persisted external session (see
/// `rebis_lang::in_concurrent_branch`'s doc comment for why: two branches
/// racing to CREATE the same session id is exactly the failure this flag
/// lets a host avoid).
struct BranchAwareOracle {
    flags: Mutex<Vec<bool>>,
}

impl Oracle for BranchAwareOracle {
    fn fire(&self, prompt: &str) -> Option<String> {
        self.flags
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(in_concurrent_branch());
        let head = prompt.lines().next().unwrap_or_default();
        Some(format!("answer-for-{head}"))
    }
}

#[test]
fn branch_threads_report_in_concurrent_branch_but_the_calling_thread_does_not() {
    assert!(!in_concurrent_branch());
    let expr = parse(SQUARE).expect("parse");
    let oracle = BranchAwareOracle {
        flags: Mutex::new(Vec::new()),
    };
    let mut record = Record::from_texts::<&str>(&[]);
    let limits = RuntimeLimits::standard();
    let _ = orchestrate_parallel(&expr, &mut record, &oracle, &NoModules, limits, &mut |_| {});
    let flags = oracle
        .flags
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // Three branches, each on its own spawned thread, plus the mediator,
    // fired afterward on the calling thread once the branches have rejoined.
    assert_eq!(flags.len(), 4, "{flags:?}");
    assert_eq!(
        flags.iter().filter(|&&flag| flag).count(),
        3,
        "expected exactly the 3 branch calls to report in_concurrent_branch(), got {flags:?}"
    );
    assert!(!in_concurrent_branch());
}
