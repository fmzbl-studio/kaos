//! Elements that make up a system graph.
//!
//! Every element here is a **shape that already works**, not a primitive.
//! `Panel` is not "a square with three branches and a mediator" — it is the
//! thing you reach for when one opinion is not enough, and it happens to
//! compile to that square. `Escalate` is not "a conditional wrapping a
//! product" — it is the thing you reach for when most turns are fine and a
//! few are not.
//!
//! That distinction is the whole design. A node graph hands you `->`, `%`
//! and `[]` and lets you assemble; you spend your day wiring, and the wiring
//! is where the mistakes are. The standard library already contains the
//! compositions worth having — `std/harness`, `std/assurance`, `std/loops`,
//! `std/spread` — and several of them have been *measured*. So the palette
//! offers those, and keeps primitives to the few that have no higher form:
//! a source, a sink, memory, and a router.
//!
//! Anything an element does, it does by compiling to Rebis. Nothing here
//! interprets, prices or executes on its own — see [`crate::spec::compile`]
//! and [`crate::spec::cost`].

use serde::{Deserialize, Serialize};

/// The kinds of thing that flow between elements.
///
/// Deliberately few and deliberately vague: this is not the type system.
/// Rebis does the real checking on the compiled program, and these exist so
/// the canvas can dim a system that could not work *before* you make it —
/// a filter, not a diagnostic.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Flow {
    /// The request, as it arrived.
    Ask,
    /// Something being worked on: a draft, a patch, a plan.
    Work,
    /// A judgment: settled, or not.
    Verdict,
    /// The finished answer.
    Answer,
    /// Fits anything. Memory and wrappers are like this.
    Any,
}

impl Flow {
    /// Whether something producing `self` may feed something consuming
    /// `other`. `Any` is the identity here, which is why memory and
    /// wrappers can sit anywhere in a system.
    #[must_use]
    pub fn feeds(self, other: Flow) -> bool {
        self == other || self == Flow::Any || other == Flow::Any
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Flow::Ask => "ask",
            Flow::Work => "work",
            Flow::Verdict => "verdict",
            Flow::Answer => "answer",
            Flow::Any => "any",
        }
    }
}

/// How hard each call inside something is asked to think.
///
/// The language's own effort ladder. It changes what a call *costs*, never
/// how many run — which is why it shows up in the weighted figure and not
/// in the call count.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Effort {
    Low,
    Medium,
    High,
    Max,
}

impl Effort {
    pub const ALL: [Effort; 4] = [Effort::Low, Effort::Medium, Effort::High, Effort::Max];

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Effort::Low => "low",
            Effort::Medium => "med",
            Effort::High => "high",
            Effort::Max => "max",
        }
    }

    /// The multiplier the language charges for this rung.
    #[must_use]
    pub fn weight(self) -> u32 {
        match self {
            Effort::Low => 1,
            Effort::Medium => 2,
            Effort::High => 4,
            Effort::Max => 8,
        }
    }

    /// What the rung is written as in source.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Effort::Low => "low",
            Effort::Medium => "medium",
            Effort::High => "high",
            Effort::Max => "max",
        }
    }

    #[must_use]
    pub fn from_index(i: usize) -> Effort {
        Effort::ALL[i.min(3)]
    }

    #[must_use]
    pub fn index(self) -> usize {
        Effort::ALL.iter().position(|e| *e == self).unwrap_or(0)
    }
}

/// Which group an element belongs to, for the palette and library.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    /// Where work enters and leaves.
    Ends,
    /// Makes something that did not exist.
    Agents,
    /// A composition worth having, already measured.
    Shapes,
    /// Remembers, or deliberately forgets.
    Memory,
    /// Changes how the work runs without changing what runs.
    Policies,
}

/// The system elements themselves.
///
/// Each variant carries only what a person actually sets. Everything else —
/// ports, price, source — is derived, so nothing stored here can go stale
/// against what the system really does.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Element {
    // ── ends ────────────────────────────────────────────────────────
    /// The request, spoken or typed. Not work, so it fires nothing.
    Source { text: String },
    /// Where the finished answer goes.
    Out,

    // ── voices ──────────────────────────────────────────────────────
    /// One agent doing one thing. The floor's workhorse, and the only
    /// element that is genuinely a primitive — because there is no
    /// smaller thing a model call can be.
    Agent { brief: String, effort: Effort },

    /// An agent that writes its own program and runs it.
    ///
    /// `scope` limits which forms it may reach for, the way a filter limits
    /// which harmonics a waveform may have: narrow, it writes plain chains;
    /// open, it may reach for products, choices and loops.
    Author { brief: String, scope: u8 },

    // ── shapes: the reason this is not a node graph ─────────────────
    /// Independent takes on the same request, converged by a judge.
    ///
    /// `std/harness`'s `std-attempt`, which takes DIFFERENT approaches
    /// rather than resampling one — measured, because resampling the same
    /// framing k times cancels draw noise and nothing else. When a model is
    /// systematically wrong it is wrong the same way three times, and the
    /// vote elects the mistake with more confidence than one attempt had.
    Panel {
        brief: String,
        /// How many independent voices attempt the request before the
        /// judge converges them. Named `voices` and not `takes` because a
        /// [`crate::takes::Take`] is a kept run, and one word for two
        /// things is how a framework teaches its own users wrong.
        voices: u8,
        effort: Effort,
    },

    /// One take, a cheap check of it, and a second look ONLY where the
    /// check doubts the first.
    ///
    /// A coproduct: it pays for the second opinion on the turns that want
    /// one and not on the turns that do not. This is what kaos's chat runs
    /// by default, and what took a twenty-problem arithmetic suite from
    /// 11/20 to 19/20.
    Escalate { brief: String, effort: Effort },

    /// Do it, check the result against the request, take the correction.
    ///
    /// `std/assurance`'s shape. The check is what makes it different from
    /// appending a verifier: a verification nobody branches on is a
    /// paragraph, not a check.
    Verify { brief: String, effort: Effort },

    /// Refine until refining stops changing the answer.
    ///
    /// A bounded form of `std/loops`'s `std-stabilize`: one draft and up to
    /// the configured number of lazy settle/refine rounds. The bound is
    /// explicit because a visual system must never hide runaway spend.
    Refine {
        brief: String,
        until: String,
        /// Maximum refinement rounds after the first draft. A hard bound is
        /// part of the system, not a global runtime accident.
        #[serde(default = "default_rounds")]
        rounds: u8,
    },

    /// Send the work one way or the other.
    ///
    /// The one control-flow primitive in the palette, because there is no
    /// higher form of "it depends" that does not hide the decision.
    Router {
        question: String,
        /// 0 prefers outlet A, 1 is neutral, 2 prefers outlet B when both
        /// routes fit. It changes the routing instruction, never the price.
        #[serde(default = "default_lean")]
        lean: u8,
    },

    // ── memory ──────────────────────────────────────────────────────
    /// Put back what earlier work established. Free.
    Recall { topic: String },
    /// Mark an answer to survive past this run. Free.
    Keep,
    /// Work that happens and leaves no trace in the record.
    Private,

    /// Captures what passes through it, as takes you can replay.
    ///
    /// The element that makes this a tool rather than a sketchpad. A
    /// take is an input and the answer the system gave for it, kept. Later
    /// you can run the system against that same input again and see whether
    /// it still does — which is a regression test for a system whose parts
    /// are not deterministic and therefore cannot be tested any other way.
    ///
    /// Recording is not making: it fires nothing.
    Recorder { armed: bool },

    // ── policy ──────────────────────────────────────────────────────
    /// How the work runs, without changing what runs.
    ///
    /// Three of the four settings are free; only effort costs, and it
    /// multiplies what each call spends without changing how many run.
    Policy(Policy),

    /// A finished system, folded into one element of another.
    ///
    /// This is the framework extending itself: a component is a macro, and
    /// a macro is a value, so anything you build becomes something you can
    /// place. It carries the source it was published with — a component is
    /// a *release*, not a live link, so a system that depends on one cannot
    /// change under it — and no price, because a stored price is a price
    /// that can go stale against the source beside it.
    Component {
        /// Stable identity in the component library.
        id: String,
        /// What it is called where it is placed.
        name: String,
        /// The exact Rebis published under that id.
        source: String,
    },
}

/// How the work runs, without changing what runs.
///
/// Every field maps to something the compiler already emits: `context`
/// becomes a Rebis space wrapper, `gate` a gate wrapper, `effort` a drive
/// wrapper, and `limit` the host's declared answer-length guard. No field
/// is a decorative framework-only knob — see [`crate::spec::compile`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Policy {
    /// Framing every call inside this scope is given.
    #[serde(default)]
    pub context: Option<String>,
    /// A rule the work must satisfy.
    #[serde(default)]
    pub gate: Option<String>,
    /// Deliberation, applied to every call inside the scope.
    #[serde(default)]
    pub effort: Option<Effort>,
    /// The longest answer the host will accept, in characters.
    #[serde(default)]
    pub limit: Option<u32>,
}

impl Policy {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.context.is_none()
            && self.gate.is_none()
            && self.effort.is_none()
            && self.limit.is_none()
    }
}

impl Element {
    #[must_use]
    /// The one word this element is called, everywhere.
    ///
    /// The vocabulary a builder is given, the word its edits are parsed
    /// from, the label on an unnamed node and the shelf's cross-reference
    /// all read this. One name in one place is what keeps a prompt from
    /// offering something the parser refuses; the old gear words are still
    /// *accepted* by [`crate::spec::edit::element_named`], but they are no
    /// longer what anything is called.
    pub fn kind(&self) -> &'static str {
        match self {
            Element::Source { .. } => "source",
            Element::Out => "out",
            Element::Agent { .. } => "agent",
            Element::Author { .. } => "author",
            Element::Panel { .. } => "panel",
            Element::Escalate { .. } => "escalate",
            Element::Verify { .. } => "verify",
            Element::Refine { .. } => "refine",
            Element::Router { .. } => "router",
            Element::Recall { .. } => "recall",
            Element::Keep => "keep",
            Element::Private => "private",
            Element::Recorder { .. } => "recorder",
            Element::Policy(_) => "policy",
            Element::Component { .. } => "component",
        }
    }

    /// The name shown on the plate, when the person has not set one.
    #[must_use]
    pub fn default_label(&self) -> String {
        match self {
            Element::Component { name, .. } => name.clone(),
            other => other.kind().to_string(),
        }
    }

    #[must_use]
    pub fn family(&self) -> Family {
        match self {
            Element::Source { .. } | Element::Out => Family::Ends,
            Element::Agent { .. } | Element::Author { .. } => Family::Agents,
            Element::Panel { .. }
            | Element::Escalate { .. }
            | Element::Verify { .. }
            | Element::Refine { .. }
            | Element::Router { .. }
            | Element::Component { .. } => Family::Shapes,
            Element::Recall { .. }
            | Element::Keep
            | Element::Private
            | Element::Recorder { .. } => Family::Memory,
            Element::Policy(_) => Family::Policies,
        }
    }

    /// How many things may feed this one.
    #[must_use]
    pub fn inlets(&self) -> usize {
        match self {
            Element::Source { .. } | Element::Recall { .. } => 0,
            Element::Router { .. } => 1,
            _ => 1,
        }
    }

    /// How many ways work leaves. A router is the one element with two,
    /// because that is what "it depends" means.
    #[must_use]
    pub fn outlets(&self) -> usize {
        match self {
            Element::Out => 0,
            Element::Router { .. } => 2,
            _ => 1,
        }
    }

    #[must_use]
    pub fn gives(&self) -> Flow {
        match self {
            Element::Source { .. } => Flow::Ask,
            Element::Out => Flow::Answer,
            Element::Panel { .. }
            | Element::Escalate { .. }
            | Element::Verify { .. }
            | Element::Refine { .. }
            | Element::Agent { .. }
            | Element::Author { .. }
            | Element::Component { .. } => Flow::Work,
            Element::Router { .. } => Flow::Work,
            Element::Recall { .. }
            | Element::Keep
            | Element::Private
            | Element::Recorder { .. }
            | Element::Policy(_) => Flow::Any,
        }
    }

    #[must_use]
    pub fn accepts(&self) -> Flow {
        match self {
            Element::Source { .. } | Element::Recall { .. } => Flow::Any,
            Element::Out => Flow::Any,
            _ => Flow::Any,
        }
    }

    /// One line, in the person's language rather than the language's.
    #[must_use]
    pub fn blurb(&self) -> &'static str {
        match self {
            Element::Source { .. } => "the request, spoken or typed",
            Element::Out => "where the answer goes",
            Element::Agent { .. } => "one agent, one pass",
            Element::Author { .. } => "writes its own program, then runs it",
            Element::Panel { .. } => "several independent takes, judged",
            Element::Escalate { .. } => "checks itself, pays again only if it doubts",
            Element::Verify { .. } => "do it, check it, take the correction",
            Element::Refine { .. } => "refine until it stops changing",
            Element::Router { .. } => "send it one way or the other",
            Element::Recall { .. } => "put back what was established",
            Element::Keep => "keep this past the run",
            Element::Private => "run it, remember nothing",
            Element::Recorder { .. } => "keeps takes you can replay",
            Element::Policy(_) => "four settings, three of them free",
            Element::Component { .. } => "a system you published",
        }
    }

    /// The argument for reaching for this one, and what it costs you.
    #[must_use]
    pub fn note(&self) -> &'static str {
        match self {
            Element::Source { .. } => {
                "What is being worked on rather than work itself, so it fires nothing."
            }
            Element::Out => "Where the finished answer leaves the system.",
            Element::Agent { .. } => {
                "One prompt, one call — the smallest thing that talks to a model, and the only \
                 true primitive among the voices. Reach for a shape instead when the work \
                 deserves a second opinion; reach for this when it does not."
            }
            Element::Author { .. } => {
                "Writes a small program for the request and runs what it wrote. One call to \
                 write; what it writes does not exist yet to be counted, so the floor stops \
                 there and says 'unbounded above' rather than guessing."
            }
            Element::Panel { .. } => {
                "Independent takes on the same request, converged by a judge. The takes differ \
                 by APPROACH rather than by sampling — measured: resampling one framing three \
                 times cancels draw noise and nothing else, and elects a systematic mistake \
                 with more confidence than one attempt had. It pays for every take on every \
                 turn, which is the trade."
            }
            Element::Escalate { .. } => {
                "One take, a cheap check, and a second look only where the check doubts. Cheaper \
                 than a panel on the turns that were never in doubt and dearer on the ones that \
                 were. This is what a chat turn runs by default."
            }
            Element::Verify { .. } => {
                "Do it, test the result AGAINST THE REQUEST rather than against its own \
                 reasoning, and take the correction if there is one. The branch is what makes \
                 it a check: a verification nobody acts on is a paragraph."
            }
            Element::Refine { .. } => {
                "Refines until the stop judge says the answer has settled, with an explicit \
                 maximum number of rounds. The bound is visible and editable on the pedal, so \
                 a stubborn loop cannot consume a hidden global budget."
            }
            Element::Router { .. } => {
                "Sends the work one way or the other. Exactly one path runs, so the floor pays \
                 the question plus the CHEAPER side — that is what every run is guaranteed to \
                 spend."
            }
            Element::Recall { .. } => {
                "Puts back what earlier work established. Reading the record fires nothing, so \
                 it is free — and free is the whole reason to reach for it before reaching for \
                 a voice."
            }
            Element::Keep => {
                "Marks an answer to survive past this run. Marking is not making: it fires \
                 nothing."
            }
            Element::Private => {
                "Work that happens and leaves no trace in the record. It costs what it contains; \
                 this adds nothing of its own."
            }
            Element::Recorder { .. } => {
                "Captures what passes through it as TAKES: an input, and the answer the patch \
                 gave for it. Replay a take later and you find out whether the system still \
                 does what it did — which is the only kind of regression test available for a \
                 system whose parts are not deterministic. Recording is not making: it fires \
                 nothing."
            }
            Element::Policy(_) => {
                "Wrappers. SPACE carries one framing into every call beneath it, GATE holds a \
                 rule across every stage, LIMIT caps how long an answer may be — all three free. \
                 Only DRIVE costs, and it multiplies what each call spends without changing how \
                 many run."
            }
            Element::Component { .. } => {
                "A system you built and published, folded into one element. Components nest, which is \
                 how a floor stops being a drawing and becomes a library."
            }
        }
    }

    /// Everything the palette offers, in the order it offers it: ends first,
    /// then the shapes worth reaching for, with the bare voices after them
    /// — because the point of this floor is that you rarely need one.
    #[must_use]
    pub fn palette() -> Vec<Element> {
        vec![
            Element::Source {
                text: String::new(),
            },
            Element::Escalate {
                brief: "Do the work and give the result.".into(),
                effort: Effort::Low,
            },
            Element::Panel {
                brief: "Do the work and give the result.".into(),
                voices: 3,
                effort: Effort::Low,
            },
            Element::Verify {
                brief: "Do the work and give the result.".into(),
                effort: Effort::Low,
            },
            Element::Refine {
                brief: "Tighten this without losing anything.".into(),
                until: "Has this stopped changing?".into(),
                rounds: default_rounds(),
            },
            Element::Router {
                question: "Which way does this need to go?".into(),
                lean: default_lean(),
            },
            Element::Agent {
                brief: "Do the work and give the result.".into(),
                effort: Effort::Low,
            },
            Element::Author {
                brief: "Write a program that answers this.".into(),
                scope: 1,
            },
            Element::Recall {
                topic: "what was established before".into(),
            },
            Element::Keep,
            Element::Recorder { armed: true },
            Element::Private,
            Element::Policy(Policy {
                context: Some("Keep to the house style.".into()),
                ..Policy::default()
            }),
            Element::Out,
        ]
    }
}

fn default_rounds() -> u8 {
    2
}

fn default_lean() -> u8 {
    1
}
