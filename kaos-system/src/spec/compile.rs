//! Turning a patch into Rebis.
//!
//! This is the only place in the application that knows what an element
//! *means*. Everything downstream — the price on a chip, the meter, the
//! type check, the run — reads the source this produces, so an element
//! cannot behave one way and be priced another.
//!
//! The shapes are the standard library's, written out rather than called.
//! Calling `std-attempt` directly would be tidier and is deliberately not
//! done: those macros take a fixed number of leads, and a panel here has a
//! number the person sets. Writing the shape out is what lets the count be
//! a setting instead of a constant. The compositions are identical — see
//! each function's own note.

use super::element::{Effort, Element};
use super::graph::{Graph, NodeId};

/// A person's words, made safe to put inside a program.
///
/// Everything a person types goes through the language's own formatter as a
/// `Prompt`, so quoting and newlines are escaped by the thing that will
/// parse them. A brief containing a quote mark cannot change the shape of
/// the program it sits in — which is the property that makes it safe to put
/// a stranger's words in a program at all.
pub fn text(value: &str) -> String {
    rebis_lang::format(&rebis_lang::Expr::Prompt(value.to_string()))
}

/// The leads a panel takes, when it takes several.
///
/// Different APPROACHES, not the same approach sampled again. `std/harness`
/// records the measurement behind that: identical resampling took a
/// twenty-problem suite from 14/20 to 17/20 and LOST one it had previously
/// got right, because the correct value was outvoted two to one. The
/// failures were not noise — they were one framing leading down the same
/// path each time.
const LEADS: [&str; 5] = [
    "Work through this step by step and give the result.",
    "Reach this by a different route than the obvious one, then give the result.",
    "Restate every constraint the request makes, satisfy each, then give the result.",
    "Work backward from what a correct answer would have to look like.",
    "Solve the smallest version of this first, then scale it up.",
];

/// What is feeding an element.
///
/// The distinction matters more than it looks. A quoted string in Rebis
/// **is a model call** — so a request compiled as a bare prompt would fire
/// the person's own words at a model and get an answer to a question they
/// did not ask. The request is DATA: it is interpolated into whatever
/// consumes it, by `$`, which assembles its operands into one string and
/// fires that once.
///
/// This is not a subtlety invented here. It is the same reading kaos's own
/// harness takes, and getting it wrong is what a test in this crate caught:
/// a source priced at one call, which is one call too many for a thing that
/// is not work.
#[derive(Clone, Debug)]
pub enum Feed<'a> {
    /// Nothing upstream.
    Nothing,
    /// A program whose answer flows in. Composed with an arrow.
    Runs(&'a str),
    /// The subject itself, already quoted. Interpolated, never fired.
    Datum(&'a str),
}

impl<'a> Feed<'a> {
    fn runs(&self) -> Option<&'a str> {
        match self {
            Feed::Runs(s) if !s.is_empty() => Some(s),
            _ => None,
        }
    }
    /// The subject to interpolate into a prompt, if there is one.
    fn datum(&self) -> Option<&'a str> {
        match self {
            Feed::Datum(s) => Some(s),
            _ => None,
        }
    }
}

/// Compile one element, given what feeds it.
pub fn element(kind: &Element, feed: Feed<'_>) -> String {
    let wrap = |body: String| -> String {
        match feed.runs() {
            Some(up) => format!("(-> {up}\n      {body})"),
            None => body,
        }
    };
    // A brief becomes `($ brief subject)` when there is a subject to work
    // on, and a bare prompt when there is not — `$` interpolates its
    // operands into one string and fires that once, so the subject reaches
    // the model as text rather than as a question of its own.
    let asked = |brief: &str| -> String {
        match feed.datum() {
            Some(subject) => format!("($ {} {subject})", text(brief)),
            None => text(brief),
        }
    };
    match kind {
        // The request is not work. Alone it is the free identity; what it
        // carries reaches the floor through `Feed::Datum`.
        Element::Source { .. } => "(.)".to_string(),
        Element::Out => feed.runs().unwrap_or("(.)").to_string(),

        Element::Agent { brief, effort } => wrap(effort_wrap(*effort, &asked(brief))),

        Element::Author { brief, scope } => {
            // `><` writes a program and runs it. The scope is a real
            // limit on what it may reach for — a narrower vocabulary
            // genuinely cannot produce a product or a loop.
            let forms = match scope {
                0 => "'(\"->\")",
                1 => "'(\"->\" \"%\")",
                2 => "'(\"->\" \"%\" \"[]\")",
                _ => "'(\"->\" \"<-\" \"%\" \"[]\" \"~\" \"$\")",
            };
            wrap(format!("(>< {forms} {})", asked(brief)))
        }

        Element::Panel {
            brief,
            voices,
            effort,
        } => {
            // `std-attempt`'s composition, with the lead count opened up.
            let n = (*voices).clamp(2, 5) as usize;
            let branches: Vec<String> = (0..n)
                .map(|i| effort_wrap(*effort, &format!("($ {} {})", text(LEADS[i]), asked(brief))))
                .collect();
            wrap(format!(
                "([{}]\n       {})",
                text(JUDGE),
                branches.join("\n       ")
            ))
        }

        Element::Escalate { brief, effort } => {
            // solo -> (triage ? pass : panel). The `(.)` branch is the free
            // identity: on a turn the triage does not doubt, the second
            // look costs nothing, which is the whole point of the shape.
            let solo = effort_wrap(*effort, &format!("($ {} {})", text(LEADS[0]), asked(brief)));
            let retry = effort_wrap(*effort, &format!("($ {} {})", text(LEADS[1]), asked(brief)));
            let retry2 = effort_wrap(*effort, &format!("($ {} {})", text(LEADS[2]), asked(brief)));
            wrap(format!(
                "(-> {solo}\n       (% ($ {triage} {brief_q})\n          (.)\n          ([{arbiter}] {retry} {retry2})))",
                triage = text(TRIAGE),
                brief_q = text(brief),
                arbiter = text(ARBITER),
            ))
        }

        Element::Verify { brief, effort } => {
            // `std-checked`: work, verify, gate, and one branch. The gate is
            // what separates this from appending a verifier.
            let work = effort_wrap(*effort, &format!("($ {} {})", text(LEADS[0]), asked(brief)));
            wrap(format!(
                "(-> {work}\n       {}\n       (% {} {} {}))",
                text(VERIFY),
                text(GATE),
                text(ACCEPT),
                text(REPAIR),
            ))
        }

        Element::Refine {
            brief,
            until,
            rounds,
        } => {
            // A draft followed by a bounded sequence of lazy settle gates.
            // Each failed gate refines once; a passing gate exits through
            // the identity. The hard bound lives on the element, so the
            // same visible knob controls both source and spend.
            let draft = format!("($ {} {})", text(LEADS[0]), asked(brief));
            wrap(format!(
                "(-> {draft}\n       {})",
                refine_rounds(brief, until, (*rounds).clamp(1, 4))
            ))
        }

        Element::Router { question, .. } => {
            // Both sides are filled in by whatever the router is patched
            // into; alone it is the question plus the cheaper branch.
            wrap(format!("(% {} (.) (.))", text(question)))
        }

        Element::Recall { topic } => {
            let recall = format!("(? {})", text(topic));
            match feed.runs() {
                Some(up) => format!("(-> {up} {recall})"),
                None => recall,
            }
        }
        Element::Keep => format!("(! {})", feed.runs().unwrap_or("(.)")),
        // A recorder is transparent to the program: it captures what passes
        // and changes nothing about what runs, so it compiles to its input.
        // The capture happens in the host — see `crate::takes`.
        Element::Recorder { .. } => feed.runs().unwrap_or("(.)").to_string(),
        Element::Private => format!("{{{}}}", feed.runs().unwrap_or("(.)")),

        Element::Policy(policy) => {
            // Wrappers, innermost first. `limit` is a declared ceiling on an
            // answer's length and is checked at run time rather than here —
            // a length cannot be known before an answer exists.
            let mut body = feed.runs().unwrap_or("(.)").to_string();
            if let Some(effort) = policy.effort {
                body = format!("(: {} {body})", effort.word());
            }
            if let Some(gate) = &policy.gate {
                body = format!("(@ {} {body})", text(gate));
            }
            if let Some(context) = &policy.context {
                body = format!("(+ {} {body})", text(context));
            }
            body
        }

        Element::Component { source, .. } => wrap(source.clone()),
    }
}

fn refine_rounds(brief: &str, until: &str, rounds: u8) -> String {
    if rounds == 0 {
        return "(.)".to_string();
    }
    let gate = text(&format!(
        "Judge whether the answer above is settled. Criterion: {until} Reply exactly 1 if it is settled, or 0 if another refinement is needed."
    ));
    let step = text(&format!(
        "Refine the answer above once more. Preserve everything already correct. Task: {brief} Return only the improved answer."
    ));
    format!(
        "(% {gate}\n          (.)\n          (-> {step}\n              {}))",
        refine_rounds(brief, until, rounds - 1)
    )
}

fn effort_wrap(effort: Effort, body: &str) -> String {
    if effort == Effort::Low {
        body.to_string()
    } else {
        format!("(: {} {body})", effort.word())
    }
}

const JUDGE: &str = "Independent takes at the same request appear above. They may disagree. \
    Decide which result is correct: prefer whichever the most takes reached, unless the reasoning \
    of an outlier is clearly right and the others share a mistake. Reply with the result only.";
const TRIAGE: &str = "Above is a request and a result someone produced for it. You are judging \
    that result, not producing one: do NOT carry out the request, do not compute anything, and do \
    not run any tool. Answer 0 if you can name a specific reason to doubt it — a constraint it \
    does not satisfy, a step that looks wrong, an ambiguity it resolved silently. Answer 1 if it \
    plainly does what was asked. When in doubt with no specific reason, answer 1. Your ENTIRE \
    reply must be exactly one character, 0 or 1.";
const ARBITER: &str = "Independent takes appear above. An earlier attempt at this request was \
    judged doubtful, so agreement between these is not by itself evidence. Decide which result \
    actually satisfies every constraint the request states, checking each against the request \
    rather than against the other takes. Reply with the result only.";
const VERIFY: &str = "Above is a request and a proposed result. Check the result by testing it \
    AGAINST THE REQUEST rather than by re-reading the reasoning that produced it: wherever the \
    request states a relationship, a criterion or an expected form, apply it and see whether it \
    holds. Report what you find in a few lines, then end with the corrected result — which is the \
    original result if the check passed.";
const GATE: &str = "Above is a verification of a proposed result. Answer exactly 1 if it \
    concluded the result was correct, or exactly 0 if it found an error and corrected it. Reply \
    with the single character and nothing else.";
const ACCEPT: &str = "Above is a verification that confirmed the result. Reply with that result \
    only — no working, no explanation.";
const REPAIR: &str = "Above is a verification that found an error and corrected it. Reply with \
    the CORRECTED result only — no working, no explanation.";

/// Compile a whole patch to one Rebis program.
///
/// Walks back from every sink, so a patch with several endings compiles to
/// a program with several forms. A cycle is cut where it closes: the
/// language prices recursion at one pass for exactly this reason, and
/// following it here would not terminate.
#[must_use]
pub fn graph(p: &Graph) -> String {
    // A router's outlets are control-flow edges, not two ordinary cables.
    // The traditional sink walk cannot see both downstream alternatives at
    // the router, so routed patches are compiled in signal direction.
    if p.nodes
        .iter()
        .any(|node| matches!(node.element, Element::Router { .. }))
    {
        return routed_patch(p);
    }
    let sinks: Vec<NodeId> = p.sinks();
    if sinks.is_empty() {
        return "(\n  (.)\n)".to_string();
    }
    let forms: Vec<String> = sinks
        .iter()
        .map(|id| compile_from(p, *id, &mut Vec::new()))
        .collect();
    format!("(\n  {}\n)", forms.join("\n  "))
}

fn routed_patch(p: &Graph) -> String {
    let roots: Vec<NodeId> = p
        .nodes
        .iter()
        .filter(|node| !p.wires.iter().any(|wire| wire.to == node.id))
        .map(|node| node.id)
        .collect();
    if roots.is_empty() {
        return "(\n  (.)\n)".to_string();
    }
    let forms = roots
        .into_iter()
        .map(|root| compile_forward(p, root, Feed::Nothing, &[]))
        .collect::<Vec<_>>();
    format!("(\n  {}\n)", forms.join("\n  "))
}

fn compile_forward(p: &Graph, id: NodeId, feed: Feed<'_>, seen: &[NodeId]) -> String {
    if seen.contains(&id) {
        return "(.)".to_string();
    }
    let mut path = seen.to_vec();
    path.push(id);
    let Some(node) = p.node(id) else {
        return "(.)".to_string();
    };

    if let Element::Source { text: subject } = &node.element {
        let subject = text(if subject.trim().is_empty() {
            "the request"
        } else {
            subject
        });
        return compile_outgoing(p, id, Feed::Datum(&subject), &path);
    }

    if let Element::Router { question, lean } = &node.element {
        let preference = match (*lean).min(2) {
            0 => "Prefer route A when both routes are suitable.",
            2 => "Prefer route B when both routes are suitable.",
            _ => "Choose only by which route best fits; neither route is preferred.",
        };
        let route_prompt = format!(
            "Route the work above. {question} {preference} Reply exactly 1 for route A or 0 for route B."
        );
        let condition = match feed.datum() {
            Some(subject) => format!("($ {} {subject})", text(&route_prompt)),
            None => text(&route_prompt),
        };
        // Within an arrow the conditional and either selected branch inherit
        // the upstream answer. A datum has no runtime stage, so it is carried
        // explicitly into each branch instead.
        let branch_feed = match feed.datum() {
            Some(subject) => Feed::Datum(subject),
            None => Feed::Nothing,
        };
        let a = compile_outlet(p, id, 0, branch_feed.clone(), &path);
        let b = compile_outlet(p, id, 1, branch_feed, &path);
        let choice = format!("(% {condition}\n       {a}\n       {b})");
        return match feed.runs() {
            Some(up) => format!("(-> {up}\n      {choice})"),
            None => choice,
        };
    }

    let current = element(&node.element, feed);
    compile_outgoing(p, id, Feed::Runs(&current), &path)
}

fn compile_outlet(p: &Graph, id: NodeId, outlet: usize, feed: Feed<'_>, seen: &[NodeId]) -> String {
    let mut wires = p
        .wires
        .iter()
        .filter(|wire| wire.from == id && wire.out == outlet)
        .copied()
        .collect::<Vec<_>>();
    wires.sort_by_key(|wire| (wire.inlet, wire.to));
    compile_wires(p, id, wires, feed, seen)
}

fn compile_outgoing(p: &Graph, id: NodeId, feed: Feed<'_>, seen: &[NodeId]) -> String {
    let mut wires = p
        .wires
        .iter()
        .filter(|wire| wire.from == id)
        .copied()
        .collect::<Vec<_>>();
    wires.sort_by_key(|wire| (wire.out, wire.inlet, wire.to));
    compile_wires(p, id, wires, feed, seen)
}

fn compile_wires(
    p: &Graph,
    id: NodeId,
    wires: Vec<super::graph::Wire>,
    feed: Feed<'_>,
    seen: &[NodeId],
) -> String {
    match wires.as_slice() {
        [] => feed
            .runs()
            .or_else(|| feed.datum())
            .unwrap_or("(.)")
            .to_string(),
        [wire] => compile_forward(p, wire.to, feed, seen),
        _ => {
            let name = format!("kaos_signal_{id}");
            let value = feed
                .runs()
                .or_else(|| feed.datum())
                .unwrap_or("(.)")
                .to_string();
            let branches = wires
                .iter()
                .map(|wire| compile_forward(p, wire.to, Feed::Runs(&name), seen))
                .collect::<Vec<_>>();
            format!("(= {name} {value}\n   ([(.)] {}))", branches.join(" "))
        }
    }
}

fn compile_from(p: &Graph, id: NodeId, seen: &mut Vec<NodeId>) -> String {
    if seen.contains(&id) {
        // The cycle closes here. See `patch`.
        return "(.)".to_string();
    }
    seen.push(id);
    let Some(node) = p.node(id) else {
        return "(.)".to_string();
    };
    // A source feeding this element is a SUBJECT, not a stage: it is
    // interpolated rather than run. Anything else upstream is a program
    // whose answer flows in.
    let feeding = p.feeding(id);
    let subject = feeding.iter().find_map(|w| match p.node(w.from) {
        Some(n) => match &n.element {
            Element::Source { text: t } if !t.trim().is_empty() => Some(text(t)),
            Element::Source { .. } => Some(text("the request")),
            _ => None,
        },
        None => None,
    });
    let ups: Vec<String> = feeding
        .iter()
        .filter(|w| {
            !matches!(
                p.node(w.from).map(|n| &n.element),
                Some(Element::Source { .. })
            )
        })
        .map(|w| compile_from(p, w.from, &mut seen.clone()))
        .collect();
    let runs = match ups.len() {
        0 => None,
        1 => Some(ups[0].clone()),
        // Several programs feeding one element gather into a product:
        // every branch runs, which is what a gather means.
        _ => Some(format!("([(.)] {})", ups.join(" "))),
    };
    let feed = match (&runs, &subject) {
        (Some(up), _) => Feed::Runs(up.as_str()),
        (None, Some(s)) => Feed::Datum(s.as_str()),
        (None, None) => Feed::Nothing,
    };
    element(&node.element, feed)
}
