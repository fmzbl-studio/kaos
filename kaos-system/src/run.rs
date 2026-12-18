//! Running a system, for real.
//!
//! A framework that compiles a program and stops is a drawing tool. This is
//! the part that spends money, so it is also the part that has to be most
//! careful about saying what it is going to spend before it does.
//!
//! # One door
//!
//! There is exactly one way from a [`System`] to a running program, and it
//! goes through [`System::ready`]: validate the envelope, compile the
//! source, typecheck it, then enforce the system's own [`Profile`]. A run
//! started from a button, from a command line, from a build script and from
//! a builder agent's `/run` all arrive here, so none of them can be given a
//! guarantee the others do not have.
//!
//! # Why the host runs it and not this crate
//!
//! `rebis_lang::orchestrate` needs an `Oracle` — something that turns a
//! prompt into an answer — and everything about being a good one belongs to
//! Kaos: credentials, model selection, tool authority, retries, sessions,
//! the record. Re-implementing any of that here would be a second thing to
//! keep correct and the first thing to fall behind. So the framework hands
//! the whole program to `kaos rebis run`, which is the same path a program
//! written by hand takes.
//!
//! # What is checked before anything fires
//!
//! The envelope is coherent; the program parses; the type checker finds
//! nothing wrong — a system whose stages do not compose is refused before it
//! costs anything; and the proven call floor is within the system's ceiling.
//!
//! The last is the one worth arguing for. A ceiling is checked against a
//! *floor*, which can only ever under-count, so a refusal here is never a
//! false alarm: the system really does spend at least that much.

use crate::spec::{Built, Graph, Price, Profile, System};
use std::io::Write as _;
use std::process::Command;

/// What happened, or why nothing did.
#[derive(Clone, Debug)]
pub enum Outcome {
    /// It ran. The answer, and what the language proved it would cost.
    Answered { answer: String, price: Price },
    /// A gate refused it, in words a person can act on.
    Refused { why: String },
}

impl Outcome {
    #[must_use]
    pub fn answer(&self) -> Option<&str> {
        match self {
            Outcome::Answered { answer, .. } => Some(answer),
            Outcome::Refused { .. } => None,
        }
    }
}

/// Check a system and run it through the host.
///
/// The only door. Everything else in this module is either a gate it goes
/// through or the handoff at the end of it.
#[must_use]
pub fn system(system: &System, cwd: &std::path::Path) -> Outcome {
    let built = match system.ready() {
        Ok(built) => built,
        Err(why) => {
            return Outcome::Refused {
                why: refusal(&why.to_string()),
            }
        }
    };
    hand_over(system, &built, cwd)
}

/// Run a system that has already been through [`System::ready`].
///
/// For a caller that needs the compiled artifact before deciding to run —
/// showing a price, staging a diff, attaching provenance to a record. The
/// gates have already been passed; this does not re-run them, and it is
/// the caller's job not to hand it something it did not check.
#[must_use]
pub fn built(system: &System, built: &Built, cwd: &std::path::Path) -> Outcome {
    hand_over(system, built, cwd)
}

/// Run a bare graph under an ad-hoc ceiling.
///
/// A convenience for callers that hold a graph and no envelope. It builds a
/// system around it rather than reimplementing the gates, so the guarantees
/// are the same ones — `ceiling == 0` means no ceiling.
#[must_use]
pub fn graph(graph: &Graph, ceiling: u32, cwd: &std::path::Path) -> Outcome {
    let mut spec = System::from_graph(graph.clone());
    spec.profile = Profile {
        call_ceiling: (ceiling > 0).then_some(ceiling),
        ..Profile::default()
    };
    system(&spec, cwd)
}

fn hand_over(spec: &System, built: &Built, cwd: &std::path::Path) -> Outcome {
    match hand_to_host(&built.source, cwd) {
        Ok(answer) => {
            if let Some(limit) = spec.answer_limit() {
                let chars = answer.chars().count() as u32;
                if chars > limit {
                    return Outcome::Refused {
                        why: format!(
                            "the answer is {chars} characters, over the declared limit of \
                             {limit}; nothing was recorded"
                        ),
                    };
                }
            }
            Outcome::Answered {
                answer,
                price: built.price,
            }
        }
        Err(why) => Outcome::Refused { why },
    }
}

/// The checker's messages carry a hint and a doc reference, which is right
/// in a terminal and too long for a line in a chat.
fn refusal(message: &str) -> String {
    message
        .split(" — hint:")
        .next()
        .unwrap_or(message)
        .to_string()
}

/// Give the program to `kaos rebis run`.
///
/// Written to a file rather than passed as an argument: a system is easily
/// several kilobytes of prompts, and an argument list is not the place for
/// that on any platform.
fn hand_to_host(source: &str, cwd: &std::path::Path) -> Result<String, String> {
    let mut path = std::env::temp_dir();
    path.push(format!("kaos-system-{}.rebis", std::process::id()));
    let mut file =
        std::fs::File::create(&path).map_err(|e| format!("could not stage the program: {e}"))?;
    file.write_all(source.as_bytes())
        .map_err(|e| format!("could not stage the program: {e}"))?;
    drop(file);

    let out = Command::new("kaos")
        .arg("rebis")
        .arg("run")
        .arg(&path)
        .current_dir(cwd)
        .output();
    let _ = std::fs::remove_file(&path);

    match out {
        Ok(out) if out.status.success() => {
            Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
        }
        Ok(out) => {
            let said = String::from_utf8_lossy(&out.stderr);
            let said = said.trim();
            Err(if said.is_empty() {
                "the host refused the program and said nothing".to_string()
            } else {
                said.to_string()
            })
        }
        Err(e) => Err(format!(
            "could not reach kaos: {e}. Systems run through the host; install kaos, or keep \
             building — everything except running works without it."
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::{cost, Effort, Element};

    fn reviewer() -> Graph {
        let mut p = Graph::new();
        let s = p.place(
            Element::Source {
                text: "review this".into(),
            },
            0.0,
            0.0,
        );
        let e = p.place(
            Element::Escalate {
                brief: "Review it.".into(),
                effort: Effort::Low,
            },
            0.0,
            0.0,
        );
        let o = p.place(Element::Out, 0.0, 0.0);
        p.connect(s, 0, e, 0);
        p.connect(e, 0, o, 0);
        p
    }

    /// A ceiling refuses before anything fires, and says why in a way that
    /// makes the guarantee legible.
    ///
    /// The message has to carry the argument, not just the numbers: a
    /// person who does not know a floor cannot over-count has no reason to
    /// trust a refusal, and will raise the ceiling reflexively.
    #[test]
    fn a_ceiling_refuses_before_it_spends_and_explains_itself() {
        match graph(&reviewer(), 1, std::path::Path::new(".")) {
            Outcome::Refused { why } => {
                assert!(why.contains("floor"), "{why}");
                assert!(why.contains("ceiling"), "{why}");
            }
            Outcome::Answered { .. } => panic!("a ceiling of 1 must refuse a floor of 2"),
        }
    }

    /// Check the ceiling at the preparation boundary. Invoking the host here
    /// would turn an offline unit test into a real model run on installed hosts.
    #[test]
    fn a_ceiling_it_fits_under_does_not_refuse() {
        let mut system = System::from_graph(reviewer());
        system.profile.call_ceiling = Some(8);
        assert!(system.ready().is_ok(), "a floor of 2 fits under 8");
    }

    /// A system whose stages do not compose is refused by the type checker
    /// before it costs anything.
    #[test]
    fn a_system_that_does_not_typecheck_never_fires() {
        let mut p = Graph::new();
        let a = p.place(Element::Source { text: "one".into() }, 0.0, 0.0);
        let b = p.place(Element::Source { text: "two".into() }, 0.0, 0.0);
        let e = p.place(
            Element::Escalate {
                brief: "work".into(),
                effort: Effort::Low,
            },
            0.0,
            0.0,
        );
        p.connect(a, 0, e, 0);
        p.connect(b, 0, e, 1);
        // Whatever the checker makes of it, the contract is the same: if it
        // has something to say, nothing fires.
        if !cost::diagnostics(&p).is_empty() {
            match graph(&p, 0, std::path::Path::new(".")) {
                Outcome::Refused { .. } => {}
                Outcome::Answered { .. } => panic!("an ill-typed system must not fire"),
            }
        }
    }

    /// An empty system is not an error, and is not a run either.
    #[test]
    fn an_empty_system_compiles_to_something_harmless() {
        let p = Graph::new();
        assert_eq!(cost::of_graph(&p).fires, 0);
        assert!(rebis_lang::parse(&crate::spec::compile::graph(&p)).is_ok());
    }
}
