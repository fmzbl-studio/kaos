//! Binary mode, end to end: the module's macros, the orchestrator, and the
//! host's parser, checked against each other.
//!
//! The unit tests in `kaos_core::binary` state the encoding on one side and the
//! module's text on the other. Only running a program can show that a `door`
//! written in Rebis arrives at a host as the fork that Rebis meant — which is
//! the whole seam, since the two halves are declared in different languages.

use std::cell::RefCell;

use kaos_core::binary;
use rebis_lang::{
    orchestrate_with_inlet, parse, ExecutionEvent, Inlet, ModuleName, ModuleResolver, Oracle,
    Received, Record, RuntimeLimits,
};

/// Serves only the embedded vocabulary, exactly as the workspace resolver does
/// before it consults the library.
struct Vocabulary;

impl ModuleResolver for Vocabulary {
    fn resolve(&self, module: &ModuleName) -> Result<Option<String>, String> {
        Ok(binary::resolve_module(module.as_str()).map(str::to_string))
    }
}

/// Answers every prompt with its own text, so a branch that ran is visible in
/// the output as the work it was.
struct Echo;

impl Oracle for Echo {
    fn fire(&self, prompt: &str) -> Option<String> {
        Some(format!("ran<{prompt}>"))
    }
}

/// A person at the keyboard, scripted. Records every door it was shown.
struct Hand {
    doors: RefCell<Vec<binary::Fork>>,
    picks: RefCell<Vec<bool>>,
    files: RefCell<Vec<String>>,
}

impl Inlet for Hand {
    fn ask(&self, _label: Option<&str>) -> Option<Received> {
        None
    }

    fn load(&self, source: &str) -> Option<Received> {
        // Exactly the host's own branch: a fork never reaches the filesystem.
        let Some(fork) = binary::parse(source) else {
            self.files.borrow_mut().push(source.to_string());
            return None;
        };
        self.doors.borrow_mut().push(fork);
        let mut picks = self.picks.borrow_mut();
        let left = if picks.is_empty() {
            true
        } else {
            picks.remove(0)
        };
        Some(Received {
            text: binary::Fork::token(left).to_string(),
            attachments: vec![],
        })
    }
}

struct Run {
    doors: Vec<binary::Fork>,
    files: Vec<String>,
    output: Option<String>,
    diagnostics: Vec<String>,
    branches: Vec<bool>,
}

fn play(source: &str, picks: Vec<bool>) -> Run {
    let hand = Hand {
        doors: RefCell::new(vec![]),
        picks: RefCell::new(picks),
        files: RefCell::new(vec![]),
    };
    let mut record = Record::from_texts::<&str>(&[]);
    let mut branches = Vec::new();
    let out = orchestrate_with_inlet(
        &parse(source).expect("the program parses"),
        &mut record,
        &Echo,
        &Vocabulary,
        &hand,
        RuntimeLimits::default(),
        &mut |event: &ExecutionEvent| {
            if let ExecutionEvent::BranchSelected { decision } = event {
                branches.push(*decision);
            }
        },
    );
    Run {
        doors: hand.doors.into_inner(),
        files: hand.files.into_inner(),
        output: out.output,
        diagnostics: out
            .diagnostics
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        branches,
    }
}

/// The captions a program wrote are the captions a host is asked to show.
#[test]
fn a_door_arrives_at_the_host_as_the_fork_it_was_written_as() {
    let run = play(
        r#"((# kaos/binary)
            (door "cautious" ("check everything")
                  "fast"     ("ship it")))"#,
        vec![true],
    );
    assert!(run.diagnostics.is_empty(), "{:?}", run.diagnostics);
    assert_eq!(run.doors.len(), 1, "one fork was reached");
    assert_eq!(run.doors[0].left, "cautious");
    assert_eq!(run.doors[0].right, "fast");
    // Picking the left door runs `%`'s when-one branch and nothing else.
    assert_eq!(run.branches, vec![true]);
    assert_eq!(run.output.as_deref(), Some("ran<check everything>"));
}

/// The right door runs the other branch, and only it.
#[test]
fn the_right_door_opens_the_when_zero_branch() {
    let run = play(
        r#"((# kaos/binary)
            (door "cautious" ("check everything")
                  "fast"     ("ship it")))"#,
        vec![false],
    );
    assert!(run.diagnostics.is_empty(), "{:?}", run.diagnostics);
    assert_eq!(run.branches, vec![false]);
    assert_eq!(run.output.as_deref(), Some("ran<ship it>"));
}

/// The claim binary mode is built on: a tree costs its DEPTH, because `%` never
/// expands the branch that was not taken.
///
/// Three nested forks is three questions and three firings — not seven, which
/// is what a mediator square over the same tree would have cost.
#[test]
fn a_fork_tree_costs_its_depth_and_not_its_width() {
    let run = play(
        r#"((# kaos/binary)
            (door "a" ("work a")
                  "b" (door "c" ("work c")
                             "d" (door "e" ("work e")
                                        "f" ("work f")))))"#,
        vec![false, false, true],
    );
    assert!(run.diagnostics.is_empty(), "{:?}", run.diagnostics);
    // One question per level actually entered, and each carries its own signs.
    let captions: Vec<(String, String)> = run
        .doors
        .iter()
        .map(|fork| (fork.left.clone(), fork.right.clone()))
        .collect();
    assert_eq!(
        captions,
        vec![
            ("a".to_string(), "b".to_string()),
            ("c".to_string(), "d".to_string()),
            ("e".to_string(), "f".to_string()),
        ]
    );
    assert_eq!(run.branches, vec![false, false, true]);
    assert_eq!(run.output.as_deref(), Some("ran<work e>"));
}

/// A fork must never become a file read. This is the security half of the
/// scheme: `&:` is the operator that names something outside the program, and
/// binary mode rides it.
#[test]
fn a_fork_never_reaches_the_filesystem() {
    let run = play(
        r#"((# kaos/binary)
            (door "../../.ssh/id_rsa" ("left")
                  "/etc/passwd"       ("right")))"#,
        vec![true],
    );
    assert!(
        run.files.is_empty(),
        "a door asked for a file: {:?}",
        run.files
    );
    assert_eq!(run.doors.len(), 1);
    // The captions are text on a sign, not paths, and nothing tried to open
    // them.
    assert_eq!(run.doors[0].left, "../../.ssh/id_rsa");
    assert_eq!(run.output.as_deref(), Some("ran<left>"));
}

/// The one-sided shape still reaches the host as an ordinary two-door fork,
/// so a frontend needs no second case for it.
#[test]
fn the_one_sided_shape_is_still_two_doors() {
    let run = play(
        r#"((# kaos/binary)
            (fork-or "refactor first" ("refactor") ("carry on")))"#,
        vec![false],
    );
    assert!(run.diagnostics.is_empty(), "{:?}", run.diagnostics);
    assert_eq!(run.doors.len(), 1);
    assert_eq!(run.doors[0].left, "refactor first");
    assert_eq!(run.doors[0].right, "skip");
    assert_eq!(run.output.as_deref(), Some("ran<carry on>"));
}
