//! The closed vocabulary a system is changed through.
//!
//! Everything that changes a system — a pointer on the canvas, a line an
//! agent wrote, a call from a build script — becomes one [`Edit`]. There is
//! no second path, which is what makes the guarantees below hold for all
//! three of them rather than for whichever one was tested last.
//!
//! # Why a closed vocabulary rather than free-form edits
//!
//! An agent that emitted a whole system each turn would silently discard
//! what you had already arranged, and an agent that emitted code would put
//! you back in the position this framework exists to get you out of. A
//! small, closed set of edits is what makes the agent's output reviewable:
//! every edit is one thing, applied in order, and each names what it
//! touched, so a person reads a diff rather than a rewrite.
//!
//! # Why nodes are addressed two ways
//!
//! A program holds [`NodeId`]s. A model holds names, because it is quoting
//! a person who said "make the reviewer think harder". [`Target`] carries
//! either and resolves at apply time, so both callers use the same edits
//! and neither needs a translation layer that could drift from the other.
//!
//! # Why it is checked before it is applied
//!
//! An edit is not trusted. It validates its own target first, and a batch
//! applied through [`System::apply_all`] is transactional — it lands whole
//! or not at all. The result is then compiled, typechecked and priced
//! exactly as if a person had drawn it, so a system an agent built is under
//! precisely the same discipline as one you built by hand.

use super::element::{Effort, Element, Policy};
use super::graph::{Graph, NodeId};
use super::system::{Expectation, Field, Manifest, Program, System};
use serde::{Deserialize, Serialize};
use std::error::Error;
use std::fmt;

/// Which node an edit is about.
///
/// [`Target::Named`] matches the label a person set, or failing that the
/// element's kind, case-insensitively — because an agent is quoting a
/// person and people do not capitalise carefully.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Target {
    Id(NodeId),
    Named(String),
}

impl Target {
    #[must_use]
    pub fn named(name: impl Into<String>) -> Self {
        Target::Named(name.into())
    }

    fn resolve(&self, graph: &Graph) -> Result<NodeId, EditError> {
        match self {
            Target::Id(id) if graph.node(*id).is_some() => Ok(*id),
            Target::Named(name) => graph.find(name).ok_or_else(|| EditError::MissingNode {
                which: self.clone(),
            }),
            _ => Err(EditError::MissingNode {
                which: self.clone(),
            }),
        }
    }
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Target::Id(id) => write!(f, "#{id}"),
            Target::Named(name) => write!(f, "`{name}`"),
        }
    }
}

impl From<NodeId> for Target {
    fn from(id: NodeId) -> Self {
        Target::Id(id)
    }
}

impl From<&str> for Target {
    fn from(name: &str) -> Self {
        Target::Named(name.to_string())
    }
}

/// A place on the canvas.
///
/// Optional on [`Edit::Add`]: a program that is drawing knows where it
/// wants the node, and a model does not — asking one to invent coordinates
/// produces piles, so when it is absent the graph lays the node out itself.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Position {
    pub x: f32,
    pub y: f32,
}

impl Position {
    #[must_use]
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

/// One end of a wire: a node and which of its ports.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Endpoint {
    pub node: Target,
    pub port: usize,
}

impl Endpoint {
    #[must_use]
    pub fn new(node: impl Into<Target>, port: usize) -> Self {
        Self {
            node: node.into(),
            port,
        }
    }

    /// The common case: a node's only outlet.
    #[must_use]
    pub fn of(node: impl Into<Target>) -> Self {
        Self::new(node, 0)
    }
}

/// One change to a system.
///
/// The first group edits the graph; the second edits the envelope the
/// graph runs inside. Both are here because a builder that can wire a
/// system but cannot say what it is for produces a diagram, not a system.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Edit {
    // ── the graph ───────────────────────────────────────────────────
    /// Put an element in. `at` is optional; see [`Position`].
    Add {
        element: Element,
        #[serde(default)]
        at: Option<Position>,
        #[serde(default)]
        label: Option<String>,
    },
    /// Wire one outlet into another element. The inlet is chosen as the
    /// first free one, because an agent counting inlets is an agent
    /// spending a turn on bookkeeping.
    Connect { from: Endpoint, to: Target },
    /// Unplug whatever feeds an element.
    Disconnect { at: Target },
    /// Take an element out, and its wires with it.
    Remove { at: Target },
    /// Set what an element is asked to do.
    Brief { at: Target, text: String },
    /// Set how hard each call inside it thinks.
    Effort { at: Target, effort: Effort },
    /// Set how many independent voices a panel converges.
    Voices { at: Target, n: u8 },
    /// Set a policy element's settings, whole.
    Policy { at: Target, policy: Policy },
    /// Rename an element.
    Label { at: Target, name: String },

    // ── the envelope ────────────────────────────────────────────────
    /// Name the system, for a person and for a registry.
    Name { name: String },
    /// Say what the system is for.
    About { text: String },
    /// Add a searchable capability or domain.
    Tag { word: String },
    /// Declare something that crosses in.
    Input { field: Field },
    /// Declare something that crosses out.
    Output { field: Field },
    /// Declare a property the result should uphold.
    Expect { expectation: Expectation },
    /// Refuse to run when Rebis proves more than this many calls. `None`
    /// removes the ceiling.
    Ceiling { calls: Option<u32> },
    /// Set a registry or pipeline value, or remove it with `None`.
    Metadata { key: String, value: Option<String> },
}

impl Edit {
    /// Whether this changes the shape of the graph.
    #[must_use]
    pub fn is_structural(&self) -> bool {
        matches!(
            self,
            Edit::Add { .. } | Edit::Connect { .. } | Edit::Disconnect { .. } | Edit::Remove { .. }
        )
    }

    /// Whether this edit puts a node somewhere the caller chose.
    ///
    /// A batch containing one of these is a caller managing its own layout —
    /// a program restoring a drawing, an importer, a test. Relaying such a
    /// batch out would silently discard the coordinates it just supplied,
    /// which is the difference between a framework that helps and one you
    /// have to work around.
    #[must_use]
    pub fn places_explicitly(&self) -> bool {
        matches!(self, Edit::Add { at: Some(_), .. })
    }

    /// Apply this edit, or explain why it cannot be.
    ///
    /// Prefer [`System::apply_all`], which is transactional. This is the
    /// single-edit door and it mutates in place on success.
    pub fn apply_to(self, system: &mut System) -> Result<Done, EditError> {
        match self {
            Edit::Add { element, at, label } => {
                if let Some(at) = at {
                    validate_position(at)?;
                }
                validate_element(&element)?;
                if let Some(label) = &label {
                    validate_label(label)?;
                }
                let said = format!(
                    "placed {}",
                    label.clone().unwrap_or_else(|| element.kind().to_string())
                );
                let graph = editable(system, "add an element")?;
                let Position { x, y } = at.unwrap_or_else(|| next_place(graph));
                let id = graph.place(element, x, y);
                if let Some(label) = label {
                    if let Some(node) = graph.node_mut(id) {
                        node.label = label;
                    }
                }
                Ok(Done {
                    said,
                    added: Some(id),
                })
            }
            Edit::Connect { from, to } => {
                let graph = editable(system, "connect elements")?;
                let a = from.node.resolve(graph)?;
                let b = to.resolve(graph)?;
                validate_connection(graph, a, from.port, b)?;
                let inlet = free_inlet(graph, b);
                graph.connect(a, from.port, b, inlet);
                Ok(Done::said(format!("{} → {to}", from.node)))
            }
            Edit::Disconnect { at } => {
                let graph = editable(system, "disconnect an element")?;
                let id = at.resolve(graph)?;
                graph.disconnect(id, 0);
                Ok(Done::said(format!("unplugged {at}")))
            }
            Edit::Remove { at } => {
                let graph = editable(system, "remove an element")?;
                let id = at.resolve(graph)?;
                graph.remove(id);
                Ok(Done::said(format!("removed {at}")))
            }
            Edit::Brief { at, text } => {
                if text.trim().is_empty() {
                    return Err(EditError::EmptyBrief);
                }
                let graph = editable(system, "set a brief")?;
                let id = at.resolve(graph)?;
                let node = graph.node_mut(id).expect("just resolved");
                match &mut node.element {
                    Element::Source { text: t } => *t = text.trim().to_string(),
                    Element::Agent { brief, .. }
                    | Element::Author { brief, .. }
                    | Element::Panel { brief, .. }
                    | Element::Escalate { brief, .. }
                    | Element::Verify { brief, .. }
                    | Element::Refine { brief, .. } => *brief = text.trim().to_string(),
                    Element::Router { question, .. } => *question = text.trim().to_string(),
                    Element::Recall { topic } => *topic = text.trim().to_string(),
                    other => {
                        return Err(EditError::NotApplicable {
                            which: at.clone(),
                            kind: other.kind(),
                            wanted: "anything it is asked to do",
                        })
                    }
                }
                Ok(Done::said(format!("briefed {at}")))
            }
            Edit::Effort { at, effort } => {
                let graph = editable(system, "set deliberation")?;
                let id = at.resolve(graph)?;
                let node = graph.node_mut(id).expect("just resolved");
                match &mut node.element {
                    Element::Agent { effort: e, .. }
                    | Element::Panel { effort: e, .. }
                    | Element::Escalate { effort: e, .. }
                    | Element::Verify { effort: e, .. } => *e = effort,
                    Element::Policy(policy) => policy.effort = Some(effort),
                    other => {
                        return Err(EditError::NotApplicable {
                            which: at.clone(),
                            kind: other.kind(),
                            wanted: "deliberation to set",
                        })
                    }
                }
                Ok(Done::said(format!("{at} at {}", effort.word())))
            }
            Edit::Voices { at, n } => {
                let graph = editable(system, "set voices")?;
                let id = at.resolve(graph)?;
                let node = graph.node_mut(id).expect("just resolved");
                match &mut node.element {
                    Element::Panel { voices, .. } => *voices = n.clamp(2, 5),
                    other => {
                        return Err(EditError::NotApplicable {
                            which: at.clone(),
                            kind: other.kind(),
                            wanted: "several voices",
                        })
                    }
                }
                Ok(Done::said(format!("{at} at {} voices", n.clamp(2, 5))))
            }
            Edit::Policy { at, policy } => {
                validate_policy(&policy)?;
                let graph = editable(system, "set a policy")?;
                let id = at.resolve(graph)?;
                let node = graph.node_mut(id).expect("just resolved");
                match &mut node.element {
                    Element::Policy(existing) => *existing = policy,
                    other => {
                        return Err(EditError::NotApplicable {
                            which: at.clone(),
                            kind: other.kind(),
                            wanted: "a policy to set",
                        })
                    }
                }
                Ok(Done::said(format!("policy set on {at}")))
            }
            Edit::Label { at, name } => {
                validate_label(&name)?;
                let graph = editable(system, "rename an element")?;
                let id = at.resolve(graph)?;
                graph.node_mut(id).expect("just resolved").label = name.trim().to_string();
                Ok(Done::said(format!("{at} is now `{}`", name.trim())))
            }

            Edit::Name { name } => {
                let name = name.trim();
                if name.is_empty() {
                    return Err(EditError::Empty { what: "a name" });
                }
                system.manifest.name = name.to_string();
                if system.manifest.id == Manifest::default().id {
                    system.manifest.id = slug(name);
                }
                Ok(Done::said(format!("named `{name}`")))
            }
            Edit::About { text } => {
                system.manifest.description = text.trim().to_string();
                Ok(Done::said("described"))
            }
            Edit::Tag { word } => {
                let word = word.trim().to_lowercase();
                if word.is_empty() {
                    return Err(EditError::Empty { what: "a tag" });
                }
                if !system.manifest.tags.contains(&word) {
                    system.manifest.tags.push(word.clone());
                }
                Ok(Done::said(format!("tagged {word}")))
            }
            Edit::Input { field } => {
                validate_field(&field)?;
                let said = format!("takes `{}`", field.name);
                replace_field(&mut system.contract.inputs, field);
                Ok(Done::said(said))
            }
            Edit::Output { field } => {
                validate_field(&field)?;
                let said = format!("gives `{}`", field.name);
                replace_field(&mut system.contract.outputs, field);
                Ok(Done::said(said))
            }
            Edit::Expect { expectation } => {
                if expectation.name.trim().is_empty() {
                    return Err(EditError::Empty {
                        what: "an expectation name",
                    });
                }
                if expectation.description.trim().is_empty() {
                    return Err(EditError::Empty {
                        what: "what the expectation checks",
                    });
                }
                let name = expectation.name.clone();
                match system
                    .contract
                    .expectations
                    .iter_mut()
                    .find(|e| e.name == name)
                {
                    Some(existing) => *existing = expectation,
                    None => system.contract.expectations.push(expectation),
                }
                Ok(Done::said(format!("expects `{name}`")))
            }
            Edit::Ceiling { calls } => {
                system.profile.call_ceiling = calls;
                Ok(Done::said(match calls {
                    Some(n) => format!("ceiling {n} calls"),
                    None => "ceiling removed".to_string(),
                }))
            }
            Edit::Metadata { key, value } => {
                let key = key.trim();
                if key.is_empty() {
                    return Err(EditError::Empty {
                        what: "a metadata key",
                    });
                }
                match value {
                    Some(value) => {
                        system.manifest.metadata.insert(key.to_string(), value);
                        Ok(Done::said(format!("{key} set")))
                    }
                    None => {
                        system.manifest.metadata.remove(key);
                        Ok(Done::said(format!("{key} cleared")))
                    }
                }
            }
        }
    }
}

/// What one edit did, in the framework's own words.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Done {
    /// A line a person can read in a transcript.
    pub said: String,
    /// Set only by [`Edit::Add`].
    pub added: Option<NodeId>,
}

impl Done {
    fn said(said: impl Into<String>) -> Self {
        Done {
            said: said.into(),
            added: None,
        }
    }
}

/// What a best-effort batch did and did not manage.
///
/// [`System::apply_all`] is transactional and returns an error instead.
/// This is for the conversational path, where a person is better served by
/// four edits landing and one being explained than by all five vanishing.
#[derive(Clone, Debug, Default)]
pub struct Applied {
    pub done: Vec<String>,
    pub refused: Vec<String>,
    /// Every node [`Edit::Add`] created, in order.
    pub added: Vec<NodeId>,
}

/// An edit could not be safely applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditError {
    /// The graph is not editable because the program is authored Rebis.
    NotAGraph {
        wanted: &'static str,
    },
    MissingNode {
        which: Target,
    },
    /// The element is real but is not the kind this edit is about.
    NotApplicable {
        which: Target,
        kind: &'static str,
        wanted: &'static str,
    },
    /// A wire that would not typecheck, or would feed a port that is not there.
    BadConnection {
        why: String,
    },
    EmptyBrief,
    Empty {
        what: &'static str,
    },
    /// A coordinate that is not a number, which would make the canvas unusable.
    BadPosition,
    /// A label with a newline in it, which would break the line syntax.
    BadLabel,
    BadPolicy {
        why: &'static str,
    },
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EditError::NotAGraph { wanted } => write!(
                f,
                "cannot {wanted}: this system is authored Rebis, which the framework preserves \
                 byte for byte rather than rewriting"
            ),
            EditError::MissingNode { which } => write!(f, "{which} is not in this system"),
            EditError::NotApplicable {
                which,
                kind,
                wanted,
            } => write!(f, "{which} is a {kind}, which has no {wanted}"),
            EditError::BadConnection { why } => write!(f, "{why}"),
            EditError::EmptyBrief => write!(f, "a brief cannot be empty"),
            EditError::Empty { what } => write!(f, "{what} cannot be empty"),
            EditError::BadPosition => write!(f, "a position must be a finite number"),
            EditError::BadLabel => write!(f, "a label must be one line and not empty"),
            EditError::BadPolicy { why } => write!(f, "{why}"),
        }
    }
}

impl Error for EditError {}

// ── the line syntax ─────────────────────────────────────────────────

/// What a builder's turn contained.
#[derive(Clone, Debug, Default)]
pub struct Reply {
    /// The edits, in the order they were written.
    pub edits: Vec<Edit>,
    /// Whether the turn asked for the system to be run.
    pub run: bool,
    /// Everything that was not an edit — what the person reads.
    pub prose: String,
}

/// Read a builder's reply into edits and prose.
///
/// One edit per line, beginning with a slash; everything else is prose.
/// That choice matters: an agent that must emit *only* structure cannot
/// explain itself, and an agent that explains itself in prose the host
/// silently drops is worse than one that cannot explain at all. Both
/// travel together, and both are kept.
#[must_use]
pub fn parse(reply: &str) -> Reply {
    let mut out = Reply::default();
    let mut prose = Vec::new();
    for line in reply.lines() {
        let trimmed = line.trim();
        let Some(body) = trimmed
            .strip_prefix('/')
            .or_else(|| trimmed.strip_prefix("> "))
        else {
            if !trimmed.is_empty() {
                prose.push(trimmed.to_string());
            }
            continue;
        };
        if body.trim().eq_ignore_ascii_case("run") {
            out.run = true;
            continue;
        }
        match one(body) {
            Some(edit) => out.edits.push(edit),
            // A slash line the parser does not know is shown rather than
            // dropped. Silently eating it is how a builder loops: it says
            // the thing, nothing happens, it says the thing again.
            None => prose.push(trimmed.to_string()),
        }
    }
    out.prose = prose.join("\n");
    out
}

fn one(body: &str) -> Option<Edit> {
    let (head, rest) = body.split_once(' ').unwrap_or((body, ""));
    let rest = rest.trim();
    match head.to_lowercase().as_str() {
        "place" => {
            let (kind, name) = rest.split_once(" as ").unwrap_or((rest, ""));
            let element = element_named(kind.trim().to_lowercase().as_str())?;
            Some(Edit::Add {
                element,
                at: None,
                label: Some(name.trim().to_string()).filter(|n| !n.is_empty()),
            })
        }
        "wire" => {
            let (from, to) = rest
                .split_once(" -> ")
                .or_else(|| rest.split_once(" to "))?;
            let raw = from.trim();
            let (name, port) = match raw.rsplit_once(':') {
                Some((name, port)) => (name.trim(), port.trim().parse::<usize>().ok()?),
                None => (raw, 0),
            };
            Some(Edit::Connect {
                from: Endpoint::new(name, port),
                to: Target::named(to.trim()),
            })
        }
        "unwire" => Some(Edit::Disconnect {
            at: Target::named(rest),
        }),
        "remove" => Some(Edit::Remove {
            at: Target::named(rest),
        }),
        "brief" => {
            let (at, text) = rest.split_once(':')?;
            Some(Edit::Brief {
                at: Target::named(at.trim()),
                text: text.trim().to_string(),
            })
        }
        "effort" => {
            let (at, rung) = rest.rsplit_once(' ')?;
            Some(Edit::Effort {
                at: Target::named(at.trim()),
                effort: effort_named(rung.trim())?,
            })
        }
        // `takes` is accepted because it is what the vocabulary said before
        // a take came to mean a kept run. Both words, one meaning, and no
        // silently ignored line in an old transcript.
        "voices" | "takes" => {
            let (at, n) = rest.rsplit_once(' ')?;
            Some(Edit::Voices {
                at: Target::named(at.trim()),
                n: n.trim().parse().ok()?,
            })
        }
        "label" => {
            let (at, name) = rest.split_once(" as ")?;
            Some(Edit::Label {
                at: Target::named(at.trim()),
                name: name.trim().to_string(),
            })
        }
        "name" => Some(Edit::Name {
            name: rest.to_string(),
        }),
        "about" => Some(Edit::About {
            text: rest.to_string(),
        }),
        "tag" => Some(Edit::Tag {
            word: rest.to_string(),
        }),
        "input" => {
            let (name, about) = rest.split_once(':')?;
            Some(Edit::Input {
                field: Field::required(name.trim(), about.trim()),
            })
        }
        "output" => {
            let (name, about) = rest.split_once(':')?;
            Some(Edit::Output {
                field: Field::required(name.trim(), about.trim()),
            })
        }
        "expect" => {
            let (name, about) = rest.split_once(':')?;
            Some(Edit::Expect {
                expectation: Expectation::required(name.trim(), about.trim()),
            })
        }
        "ceiling" => Some(Edit::Ceiling {
            calls: match rest.to_lowercase().as_str() {
                "none" | "off" | "" => None,
                n => Some(n.parse().ok()?),
            },
        }),
        _ => None,
    }
}

#[must_use]
pub fn effort_named(rung: &str) -> Option<Effort> {
    Some(match rung.to_lowercase().as_str() {
        "low" => Effort::Low,
        "medium" | "med" => Effort::Medium,
        "high" => Effort::High,
        "max" => Effort::Max,
        _ => return None,
    })
}

/// Build a fresh element from the word a builder used for it.
///
/// The old gear names are still accepted. A system saved when the framework
/// called an agent a `synth` should still load, and a model that learned
/// the old word should still be understood rather than ignored.
#[must_use]
pub fn element_named(kind: &str) -> Option<Element> {
    Some(match kind {
        "source" | "input" | "ask" => Element::Source {
            text: String::new(),
        },
        "out" | "output" | "answer" => Element::Out,
        "agent" | "synth" => Element::Agent {
            brief: "Do the work and give the result.".into(),
            effort: Effort::Low,
        },
        "author" | "modular" | "generate" => Element::Author {
            brief: "Write a program that answers this.".into(),
            scope: 1,
        },
        "panel" => Element::Panel {
            brief: "Do the work and give the result.".into(),
            voices: 3,
            effort: Effort::Low,
        },
        "escalate" => Element::Escalate {
            brief: "Do the work and give the result.".into(),
            effort: Effort::Low,
        },
        "verify" | "check" => Element::Verify {
            brief: "Do the work and give the result.".into(),
            effort: Effort::Low,
        },
        "refine" | "loop" => Element::Refine {
            brief: "Tighten this without losing anything.".into(),
            until: "Has this stopped changing?".into(),
            rounds: 2,
        },
        "router" | "route" => Element::Router {
            question: "Which way does this need to go?".into(),
            lean: 1,
        },
        "recall" | "memory" => Element::Recall {
            topic: "what was established before".into(),
        },
        "keep" => Element::Keep,
        "recorder" | "record" => Element::Recorder { armed: true },
        "private" => Element::Private,
        "policy" | "sends" | "effects" | "fx" => Element::Policy(Policy::default()),
        _ => return None,
    })
}

/// The vocabulary, as a builder is told it.
///
/// Generated from [`Element::palette`] rather than written out, because a
/// prompt describing elements the parser does not accept is a failure that
/// stays invisible until someone reads a transcript wondering why nothing
/// happened. Anything on the palette is in the prompt; anything in the
/// prompt can be placed.
#[must_use]
pub fn vocabulary() -> String {
    let mut kinds = String::new();
    for element in Element::palette() {
        kinds.push_str(&format!("  {:<10} {}\n", element.kind(), element.blurb()));
    }
    format!(
        "{HOW}\nWHAT YOU CAN PLACE:\n{}\n\n{ADVICE}",
        kinds.trim_end()
    )
}

const HOW: &str = "\
You build an AI system. Reply with plain prose for the person, and put each edit on its own \
line beginning with a slash. Only these edits exist:

THE GRAPH
  /place KIND as NAME       put an element in
  /wire NAME[:OUT] -> NAME  wire one outlet into another (a router has :0 and :1)
  /unwire NAME              unplug what feeds it
  /brief NAME: TEXT         set what it is asked to do
  /effort NAME low|medium|high|max
  /voices NAME N            how many independent voices a panel converges
  /label NAME as NAME       rename it
  /remove NAME

WHAT THE SYSTEM IS
  /name TEXT                what this system is called
  /about TEXT               what it is for, in one sentence
  /tag WORD                 a capability or domain it belongs to
  /input NAME: TEXT         something that must be given to it
  /output NAME: TEXT        something it gives back
  /expect NAME: TEXT        a property its answers must uphold
  /ceiling N                refuse to run above N proven calls
  /run                      run it
";

const ADVICE: &str = "\
Prefer a SHAPE over a bare agent: escalate and panel already contain the checking a person \
would otherwise have to wire by hand. Reach for escalate first — it is cheaper than a panel on \
work that was never in doubt, and dearer only where doubt is real. Give the system a name, an \
about and its contract as soon as you know them; a system nobody can describe is one nobody \
can reuse. Say what you are doing and why in one or two sentences; do not list the edits back \
in prose.";

// ── checks ──────────────────────────────────────────────────────────

fn editable<'a>(system: &'a mut System, wanted: &'static str) -> Result<&'a mut Graph, EditError> {
    match &mut system.program {
        Program::Graph(graph) => Ok(graph),
        Program::Source(_) => Err(EditError::NotAGraph { wanted }),
    }
}

/// Where a node goes when the caller did not say.
///
/// Left to right in the order they arrive, wrapping, so a system a builder
/// assembles reads the way it runs before anyone has moved anything.
fn next_place(graph: &Graph) -> Position {
    let x = 40.0 + graph.nodes.len() as f32 * 172.0;
    Position::new(x % 900.0, 90.0 + (x / 900.0).floor() * 190.0)
}

/// The first inlet with nothing in it, or the last one if all are taken.
fn free_inlet(graph: &Graph, to: NodeId) -> usize {
    let inlets = graph
        .node(to)
        .map(|n| n.element.inlets())
        .unwrap_or(1)
        .max(1);
    graph.feeding(to).len().min(inlets - 1)
}

fn validate_connection(
    graph: &Graph,
    from: NodeId,
    port: usize,
    to: NodeId,
) -> Result<(), EditError> {
    if from == to {
        return Err(EditError::BadConnection {
            why: "an element cannot feed itself".into(),
        });
    }
    let (Some(source), Some(sink)) = (graph.node(from), graph.node(to)) else {
        return Err(EditError::BadConnection {
            why: "one end of that wire is not here".into(),
        });
    };
    let outlets = source.element.outlets();
    if port >= outlets {
        return Err(EditError::BadConnection {
            why: format!(
                "`{}` has {outlets} outlet{}, so there is no outlet {port}",
                source.name(),
                if outlets == 1 { "" } else { "s" }
            ),
        });
    }
    if sink.element.inlets() == 0 {
        return Err(EditError::BadConnection {
            why: format!("`{}` takes nothing in", sink.name()),
        });
    }
    if !source.element.gives().feeds(sink.element.accepts()) {
        return Err(EditError::BadConnection {
            why: format!(
                "`{}` gives {} and `{}` takes {}",
                source.name(),
                source.element.gives().label(),
                sink.name(),
                sink.element.accepts().label()
            ),
        });
    }
    Ok(())
}

fn validate_position(position: Position) -> Result<(), EditError> {
    if position.x.is_finite() && position.y.is_finite() {
        Ok(())
    } else {
        Err(EditError::BadPosition)
    }
}

fn validate_label(label: &str) -> Result<(), EditError> {
    if label.trim().is_empty() || label.contains('\n') {
        Err(EditError::BadLabel)
    } else {
        Ok(())
    }
}

fn validate_element(element: &Element) -> Result<(), EditError> {
    match element {
        Element::Policy(policy) => validate_policy(policy),
        Element::Component { id, source, .. }
            if id.trim().is_empty() || source.trim().is_empty() =>
        {
            Err(EditError::Empty {
                what: "a component's id and source",
            })
        }
        _ => Ok(()),
    }
}

fn validate_policy(policy: &Policy) -> Result<(), EditError> {
    if policy.limit == Some(0) {
        return Err(EditError::BadPolicy {
            why: "an answer limit of zero characters would refuse every answer",
        });
    }
    Ok(())
}

fn validate_field(field: &Field) -> Result<(), EditError> {
    if field.name.trim().is_empty() {
        return Err(EditError::Empty {
            what: "a contract field's name",
        });
    }
    Ok(())
}

/// Declaring the same field twice replaces it rather than duplicating it.
/// A builder revising its own contract is the normal case, not an error.
fn replace_field(fields: &mut Vec<Field>, field: Field) {
    match fields.iter_mut().find(|f| f.name == field.name) {
        Some(existing) => *existing = field,
        None => fields.push(field),
    }
}

/// A manifest id from a name: lowercase, hyphenated, nothing exotic.
pub(crate) fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "untitled-system".to_string()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn built(reply: &str) -> System {
        let mut system = System::default();
        let parsed = parse(reply);
        let applied = system.apply_each(parsed.edits);
        assert!(applied.refused.is_empty(), "refused: {:?}", applied.refused);
        system
    }

    /// The vocabulary a builder is given and the vocabulary the parser
    /// accepts are the same vocabulary.
    ///
    /// The failure this prevents is silent and expensive: an element on the
    /// palette that the prompt never mentions is one no agent will ever
    /// reach for, and a kind in the prompt the parser refuses is a turn
    /// spent producing a line that does nothing.
    #[test]
    fn everything_offered_can_be_placed() {
        let prompt = vocabulary();
        for element in Element::palette() {
            let kind = element.kind();
            assert!(
                prompt.contains(kind),
                "`{kind}` can be placed but the prompt never says so"
            );
            assert!(
                element_named(kind).is_some(),
                "the prompt offers `{kind}` and the parser refuses it"
            );
        }
    }

    /// A name and an id come out of one line, because a builder that has to
    /// remember to set both will set one.
    #[test]
    fn naming_a_system_gives_it_an_id() {
        let system = built("/name Release Notes Writer");
        assert_eq!(system.manifest.name, "Release Notes Writer");
        assert_eq!(system.manifest.id, "release-notes-writer");
    }

    /// The envelope is editable in the same breath as the graph, from the
    /// same reply, by the same vocabulary.
    #[test]
    fn one_reply_builds_the_system_and_says_what_it_is() {
        let system = built(
            "I'll wire a reviewer and declare what it needs.\n\
             /name Change Reviewer\n\
             /about Reads a diff and says whether it is sound.\n\
             /input diff: the change to read\n\
             /output verdict: sound, or what is wrong with it\n\
             /expect grounded: every objection quotes the diff\n\
             /ceiling 4\n\
             /place source as change\n\
             /place escalate as review\n\
             /place out as verdict\n\
             /wire change -> review\n\
             /wire review -> verdict\n\
             /brief review: Review this change and say whether it is sound.",
        );
        assert_eq!(system.manifest.name, "Change Reviewer");
        assert_eq!(system.contract.inputs.len(), 1);
        assert_eq!(system.contract.outputs.len(), 1);
        assert_eq!(system.contract.expectations.len(), 1);
        assert_eq!(system.profile.call_ceiling, Some(4));
        let built = system.build();
        assert!(built.is_clean(), "{:?}", built.diagnostics);
        assert_eq!(built.price.fires, 2);
    }

    /// Prose survives, and so does a slash line nobody understands — an
    /// edit silently dropped is how a builder ends up repeating itself.
    #[test]
    fn prose_and_unknown_lines_are_both_kept() {
        let reply = parse("Here is the plan.\n/place escalate as work\n/frobnicate work\n/run");
        assert_eq!(reply.edits.len(), 1);
        assert!(reply.run);
        assert!(reply.prose.contains("Here is the plan."));
        assert!(reply.prose.contains("/frobnicate work"));
    }

    /// A wire the type system would refuse is refused before it is drawn,
    /// not reported after the program fails to compile.
    #[test]
    fn a_wire_that_could_not_work_is_not_made() {
        let mut system = System::default();
        let parsed = parse("/place out as end\n/place source as start\n/wire end -> start");
        let applied = system.apply_each(parsed.edits);
        assert_eq!(applied.refused.len(), 1, "{applied:?}");
    }

    /// A batch lands whole or not at all, so a builder can never leave a
    /// system half-edited by proposing one bad edit among good ones.
    #[test]
    fn a_transactional_batch_that_fails_changes_nothing() {
        let mut system = built("/place source as ask\n/place escalate as work");
        let before = system.canonical_source();
        let outcome = system.apply_all([
            Edit::Brief {
                at: Target::named("work"),
                text: "Do it well.".into(),
            },
            Edit::Voices {
                at: Target::named("work"),
                n: 3,
            },
        ]);
        assert!(outcome.is_err(), "an escalate has no voices to set");
        assert_eq!(
            system.canonical_source(),
            before,
            "the brief that would have landed was rolled back with the batch"
        );
    }

    /// The old gear words still parse. A transcript or a saved system from
    /// before the rename is not a thing that stops working.
    #[test]
    fn the_old_names_are_still_understood() {
        assert!(matches!(
            element_named("synth"),
            Some(Element::Agent { .. })
        ));
        assert!(matches!(
            element_named("modular"),
            Some(Element::Author { .. })
        ));
        assert!(matches!(element_named("sends"), Some(Element::Policy(_))));
        let reply = parse("/takes panel 4");
        assert!(matches!(
            reply.edits.first(),
            Some(Edit::Voices { n: 4, .. })
        ));
    }
}
