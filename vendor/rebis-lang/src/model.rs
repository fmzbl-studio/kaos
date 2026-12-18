//! Model graphs: what a learned function `(' block)` is, as an architecture.
//!
//! A learner does not have to treat a learned block as a black box. Its structure already says
//! how a model of it should be built, and this module reads that structure off:
//!
//! | In the block | In the model graph |
//! |---|---|
//! | a prompt `"…"`, a macro call `(name …)` | `module`: one learnable unit, named by its text |
//! | `(-> A B …)`, `(<- B A)` | `chain`: each stage reads the previous stage's output |
//! | `([M] A B …)` | `gate`: branches computed side by side, the mediator learns to combine them |
//! | a group `(A B …)`, a program | `parallel`: parts read the same input, outputs side by side |
//! | `\|…\|` | `numeric`: exact arithmetic, evaluated rather than learned |
//! | `?<…>` | `data`: the context the block reads — where its training data comes from |
//! | `(<-> B)` | `think`: B deliberated — the learner runs B's model several times on its own state |
//! | `{A B …}` | `imagine`: parts that model what is not given — a learner trains them to predict |
//! | anything else | `opaque`: one learnable unit named by its canonical source |
//!
//! Wrappers that change how a block runs but not what it computes — unthought, effort, routes,
//! quotes, nested `(' …)` — are transparent: the graph is their body's graph. Thought and
//! imagination change what a model of the block computes, so they are nodes: how many times a
//! learner deliberates and what it imagines are the trainer's (its settings).
//!
//! A block can also say how it should be **trained** — by any trainer, for any kind of model —
//! in the language it already has:
//!
//! - the outermost route names the **student**, the model that learns the block, and carries the
//!   trainer's **settings** as `key_value` parts of the selector;
//! - an effort rung sets the student's **capacity** (`low` … `max`, the trainer decides what each
//!   means: a linear model, a wider network, a higher adapter rank);
//! - a leading stage of data selectors and numeric planes declares the **inputs**.
//!
//! ```text
//! (' (/ fool:epochs_8:lr_0.01 (: low (-> (?<"lm"> |(* lm tau)|) "Up or Down?"))))
//! (' (/ lora:qwen4:4b:epochs_3:rank_16 (: high (-> "Draft the reply" "Check the facts"))))
//! ```
//!
//! [`ModelGraph::training`] reads it off ([`Training`]); a block that says nothing has an empty one.
//! What a student learns from is the teacher's trace: every module's input and answer
//! ([`crate::NodeAnswer`]) is a supervised example for that stage — for a network a head, for a
//! language model a fine-tuning pair.
//!
//! Every node has a stable path id (`"0"`, `"0.1"`, `"0.1.2"`), the same on every run, so a
//! learner can keep per-node state, and the runtime can report which node answered what
//! ([`crate::NodeAnswer`]). [`ModelGraph::to_sexp`] writes the graph as s-expressions — plists
//! a Common Lisp reader takes as-is — and [`ModelGraph::to_json`] as JSON.

use std::fmt::Write as _;

use crate::syntax::{format, Expr};

/// One node of a learned function's model graph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelNode {
    /// A learnable unit: a prompt, or a call of a named macro, named by its text.
    Module {
        /// Path id.
        id: String,
        /// The prompt text, or the call's canonical source.
        name: String,
    },
    /// Stages in data-flow order; each reads the previous one's output.
    Chain {
        /// Path id.
        id: String,
        /// The stages, first to last.
        stages: Vec<ModelNode>,
    },
    /// Branches computed side by side and combined by a learned mediator.
    Gate {
        /// Path id.
        id: String,
        /// What combines the branches.
        mediator: Box<ModelNode>,
        /// The branches, in source order.
        branches: Vec<ModelNode>,
    },
    /// Parts reading the same input, their outputs side by side.
    Parallel {
        /// Path id.
        id: String,
        /// The parts, in source order.
        parts: Vec<ModelNode>,
    },
    /// Exact arithmetic over the numeric plane, evaluated rather than learned.
    Numeric {
        /// Path id.
        id: String,
        /// Its canonical source.
        source: String,
    },
    /// A context the block reads: where training data comes from.
    Data {
        /// Path id.
        id: String,
        /// The selector's canonical source.
        selector: String,
    },
    /// `(<-> B)`: B deliberated. A learner may apply B's model repeatedly to its own state
    /// (shared weights), so the block gets more computation, not more parameters.
    Think {
        /// Path id.
        id: String,
        /// What is deliberated (path id `id.0`).
        body: Box<ModelNode>,
    },
    /// `{A B …}`: an imaginary space — parts that model what the block is not given. A learner
    /// trains them to predict (the future, a hidden state), and the rest reads what they imagine.
    Imagine {
        /// Path id.
        id: String,
        /// The parts, in source order.
        parts: Vec<ModelNode>,
    },
    /// Any other form: one learnable unit, named by its canonical source.
    Opaque {
        /// Path id.
        id: String,
        /// The form's head glyph or kind, for a learner that wants to tell them apart.
        kind: String,
        /// Its canonical source.
        source: String,
    },
}

impl ModelNode {
    /// The node's path id.
    #[must_use]
    pub fn id(&self) -> &str {
        match self {
            Self::Module { id, .. }
            | Self::Chain { id, .. }
            | Self::Gate { id, .. }
            | Self::Parallel { id, .. }
            | Self::Numeric { id, .. }
            | Self::Data { id, .. }
            | Self::Think { id, .. }
            | Self::Imagine { id, .. }
            | Self::Opaque { id, .. } => id,
        }
    }

    /// Every node in depth-first, source order (this node first).
    #[must_use]
    pub fn walk(&self) -> Vec<&ModelNode> {
        let mut out = vec![self];
        match self {
            Self::Chain { stages: items, .. }
            | Self::Parallel { parts: items, .. }
            | Self::Imagine { parts: items, .. } => {
                for item in items {
                    out.extend(item.walk());
                }
            }
            Self::Think { body, .. } => out.extend(body.walk()),
            Self::Gate {
                mediator, branches, ..
            } => {
                for branch in branches {
                    out.extend(branch.walk());
                }
                out.extend(mediator.walk());
            }
            _ => {}
        }
        out
    }
}

/// How the block asks to be trained. Every field is optional: absent means the trainer's default.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Training {
    /// The student: the outermost route's selector without its settings (`fool`, `lora:qwen4:4b`).
    pub student: Option<String>,
    /// The trainer's settings, in the order written: `epochs_3` is `("epochs", "3")`. Values stay
    /// text; the trainer decides what they mean.
    pub settings: Vec<(String, String)>,
    /// The effort rung on the block: the student's capacity.
    pub capacity: Option<String>,
    /// The leading stage's data selectors and numeric planes, as canonical source: what the model
    /// reads. Empty when the block has no such stage.
    pub inputs: Vec<String>,
}

impl Training {
    /// True when the block says nothing about training.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// A setting's value, if written.
    #[must_use]
    pub fn setting(&self, key: &str) -> Option<&str> {
        self.settings
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// Split a selector into the student and its `key_value` settings.
    fn read_selector(&mut self, selector: &str) {
        let mut path = Vec::new();
        for part in selector.split(':') {
            match part.split_once('_') {
                Some((key, value)) if !key.is_empty() && !path.is_empty() => {
                    self.settings.push((key.to_string(), value.to_string()));
                }
                _ => path.push(part),
            }
        }
        self.student = Some(path.join(":"));
    }
}

/// The model graph of one learned function.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelGraph {
    /// The function's identity (`lf-…`).
    pub function: String,
    /// The block's canonical source.
    pub source: String,
    /// How the block asks to be trained.
    pub training: Training,
    /// The architecture.
    pub root: ModelNode,
}

impl ModelGraph {
    /// The model graph of the block `body` (the operand of `(' body)`).
    #[must_use]
    pub fn of(body: &Expr) -> Self {
        let source = format(body);
        Self {
            function: crate::eval::learned_function_id(&source),
            training: training(body),
            root: node(body, "0".to_string()),
            source,
        }
    }

    /// Every learnable module, in the order the block's own prompts first run when it executes.
    #[must_use]
    pub fn modules(&self) -> Vec<&ModelNode> {
        self.root
            .walk()
            .into_iter()
            .filter(|n| matches!(n, ModelNode::Module { .. } | ModelNode::Opaque { .. }))
            .collect()
    }

    /// The graph as s-expressions: `(:graph :function "lf-…" :source "…" :root NODE)`, with each
    /// node a plist — `(:module :id "0" :name "…")`, `(:chain :id "0" :stages (…))`,
    /// `(:gate :id … :mediator NODE :branches (…))`, `(:parallel :id … :parts (…))`,
    /// `(:numeric :id … :source "…")`, `(:data :id … :selector "…")`,
    /// `(:think :id … :body NODE)`, `(:imagine :id … :parts (…))`,
    /// `(:opaque :id … :kind "…" :source "…")`. Strings escape only `"` and `\`, as Lisp reads them.
    ///
    /// A block that says how to train it adds, before `:root`,
    /// `:training (:student "…" :settings ("key" "value" …) :capacity "…" :inputs ("…" …))`,
    /// `nil` standing for anything it leaves out.
    #[must_use]
    pub fn to_sexp(&self) -> String {
        let training = if self.training.is_empty() {
            String::new()
        } else {
            let t = &self.training;
            let opt =
                |v: &Option<String>| v.as_deref().map_or_else(|| "nil".to_string(), lisp_string);
            let list = |items: Vec<&str>| {
                items
                    .into_iter()
                    .map(lisp_string)
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            format!(
                " :training (:student {} :settings ({}) :capacity {} :inputs ({}))",
                opt(&t.student),
                list(
                    t.settings
                        .iter()
                        .flat_map(|(k, v)| [k.as_str(), v.as_str()])
                        .collect()
                ),
                opt(&t.capacity),
                list(t.inputs.iter().map(String::as_str).collect())
            )
        };
        format!(
            "(:graph :function {} :source {}{training} :root {})",
            lisp_string(&self.function),
            lisp_string(&self.source),
            sexp(&self.root)
        )
    }

    /// The same graph as JSON objects with a `"node"` kind field.
    #[must_use]
    pub fn to_json(&self) -> String {
        let training = if self.training.is_empty() {
            String::new()
        } else {
            let t = &self.training;
            let opt =
                |v: &Option<String>| v.as_deref().map_or_else(|| "null".to_string(), json_string);
            format!(
                r#","training":{{"student":{},"settings":{{{}}},"capacity":{},"inputs":[{}]}}"#,
                opt(&t.student),
                t.settings
                    .iter()
                    .map(|(k, v)| format!("{}:{}", json_string(k), json_string(v)))
                    .collect::<Vec<_>>()
                    .join(","),
                opt(&t.capacity),
                t.inputs
                    .iter()
                    .map(|i| json_string(i))
                    .collect::<Vec<_>>()
                    .join(",")
            )
        };
        format!(
            r#"{{"function":{},"source":{}{training},"root":{}}}"#,
            json_string(&self.function),
            json_string(&self.source),
            json(&self.root)
        )
    }
}

/// The training a block asks for: its outermost route and effort, then a leading input stage.
fn training(body: &Expr) -> Training {
    let mut t = Training::default();
    let mut expr = body;
    loop {
        match expr {
            Expr::Learn(inner)
            | Expr::Thought(inner)
            | Expr::Unthought(inner)
            | Expr::Quote(inner) => {
                expr = inner;
            }
            Expr::Model { selector, body } => {
                if t.student.is_none() {
                    t.read_selector(selector.as_str());
                }
                expr = body;
            }
            Expr::Effort { level, body } => {
                if t.capacity.is_none() {
                    t.capacity = Some(level.to_string());
                }
                expr = body;
            }
            _ => break,
        }
    }
    if matches!(expr, Expr::Forward(..) | Expr::Backflow(..)) {
        let mut stages = Vec::new();
        flatten(expr, &mut stages);
        let is_input = |e: &Expr| matches!(e, Expr::ContextSelect(_) | Expr::Numeric(_));
        match stages.first() {
            Some(first) if is_input(first) => t.inputs.push(format(first)),
            Some(Expr::Compose(items)) if !items.is_empty() && items.iter().all(is_input) => {
                t.inputs.extend(items.iter().map(format));
            }
            _ => {}
        }
    }
    t
}

fn child(id: &str, index: usize) -> String {
    format!("{id}.{index}")
}

fn node(expr: &Expr, id: String) -> ModelNode {
    match expr {
        Expr::Prompt(text) => ModelNode::Module {
            id,
            name: text.clone(),
        },
        Expr::Call { .. } | Expr::Symbol(_) => ModelNode::Module {
            id,
            name: format(expr),
        },
        // `(-> A B)` and `(<- B A)` are the same data flow: A runs first and feeds B
        Expr::Forward(a, b) | Expr::Backflow(b, a) => chain(&[a.as_ref(), b.as_ref()], id),
        Expr::Square { mediator, branches } => ModelNode::Gate {
            mediator: Box::new(node(mediator, child(&id, branches.len()))),
            branches: branches
                .iter()
                .enumerate()
                .map(|(i, b)| node(b, child(&id, i)))
                .collect(),
            id,
        },
        Expr::Compose(items) | Expr::Program(items) => match items.as_slice() {
            [single] => node(single, id),
            _ => ModelNode::Parallel {
                parts: items
                    .iter()
                    .enumerate()
                    .map(|(i, e)| node(e, child(&id, i)))
                    .collect(),
                id,
            },
        },
        Expr::Numeric(_) => ModelNode::Numeric {
            id,
            source: format(expr),
        },
        Expr::ContextSelect(_) | Expr::ContextSearch(_) | Expr::Flashback(_) => ModelNode::Data {
            id,
            selector: format(expr),
        },
        Expr::Thought(inner) => ModelNode::Think {
            body: Box::new(node(inner, child(&id, 0))),
            id,
        },
        Expr::Imaginary(items) => ModelNode::Imagine {
            parts: items
                .iter()
                .enumerate()
                .map(|(i, e)| node(e, child(&id, i)))
                .collect(),
            id,
        },
        // transparent wrappers: how the block runs, not what it computes
        Expr::Unthought(inner) | Expr::Learn(inner) | Expr::Quote(inner) | Expr::Quasi(inner) => {
            node(inner, id)
        }
        Expr::Model { body, .. } | Expr::Effort { body, .. } => node(body, id),
        other => {
            let source = format(other);
            let kind = source
                .trim_start_matches('(')
                .split_whitespace()
                .next()
                .unwrap_or_default()
                .chars()
                .take(8)
                .collect();
            ModelNode::Opaque { id, kind, source }
        }
    }
}

/// A chain, flattening nested arrows: `(-> (-> A B) C)` is the chain A, B, C.
fn chain(parts: &[&Expr], id: String) -> ModelNode {
    let mut flat: Vec<&Expr> = Vec::new();
    for part in parts {
        flatten(part, &mut flat);
    }
    ModelNode::Chain {
        stages: flat
            .iter()
            .enumerate()
            .map(|(i, e)| node(e, child(&id, i)))
            .collect(),
        id,
    }
}

fn flatten<'a>(expr: &'a Expr, out: &mut Vec<&'a Expr>) {
    match expr {
        Expr::Forward(a, b) | Expr::Backflow(b, a) => {
            flatten(a, out);
            flatten(b, out);
        }
        other => out.push(other),
    }
}

fn lisp_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        if c == '"' || c == '\\' {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

fn sexp(n: &ModelNode) -> String {
    let list =
        |items: &[ModelNode]| format!("({})", items.iter().map(sexp).collect::<Vec<_>>().join(" "));
    match n {
        ModelNode::Module { id, name } => format!(
            "(:module :id {} :name {})",
            lisp_string(id),
            lisp_string(name)
        ),
        ModelNode::Chain { id, stages } => {
            format!("(:chain :id {} :stages {})", lisp_string(id), list(stages))
        }
        ModelNode::Gate {
            id,
            mediator,
            branches,
        } => format!(
            "(:gate :id {} :mediator {} :branches {})",
            lisp_string(id),
            sexp(mediator),
            list(branches)
        ),
        ModelNode::Parallel { id, parts } => {
            format!("(:parallel :id {} :parts {})", lisp_string(id), list(parts))
        }
        ModelNode::Numeric { id, source } => {
            format!(
                "(:numeric :id {} :source {})",
                lisp_string(id),
                lisp_string(source)
            )
        }
        ModelNode::Data { id, selector } => {
            format!(
                "(:data :id {} :selector {})",
                lisp_string(id),
                lisp_string(selector)
            )
        }
        ModelNode::Think { id, body } => {
            format!("(:think :id {} :body {})", lisp_string(id), sexp(body))
        }
        ModelNode::Imagine { id, parts } => {
            format!("(:imagine :id {} :parts {})", lisp_string(id), list(parts))
        }
        ModelNode::Opaque { id, kind, source } => format!(
            "(:opaque :id {} :kind {} :source {})",
            lisp_string(id),
            lisp_string(kind),
            lisp_string(source)
        ),
    }
}

fn json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn json(n: &ModelNode) -> String {
    let list =
        |items: &[ModelNode]| format!("[{}]", items.iter().map(json).collect::<Vec<_>>().join(","));
    match n {
        ModelNode::Module { id, name } => {
            format!(
                r#"{{"node":"module","id":{},"name":{}}}"#,
                json_string(id),
                json_string(name)
            )
        }
        ModelNode::Chain { id, stages } => {
            format!(
                r#"{{"node":"chain","id":{},"stages":{}}}"#,
                json_string(id),
                list(stages)
            )
        }
        ModelNode::Gate {
            id,
            mediator,
            branches,
        } => format!(
            r#"{{"node":"gate","id":{},"mediator":{},"branches":{}}}"#,
            json_string(id),
            json(mediator),
            list(branches)
        ),
        ModelNode::Parallel { id, parts } => {
            format!(
                r#"{{"node":"parallel","id":{},"parts":{}}}"#,
                json_string(id),
                list(parts)
            )
        }
        ModelNode::Numeric { id, source } => {
            format!(
                r#"{{"node":"numeric","id":{},"source":{}}}"#,
                json_string(id),
                json_string(source)
            )
        }
        ModelNode::Data { id, selector } => {
            format!(
                r#"{{"node":"data","id":{},"selector":{}}}"#,
                json_string(id),
                json_string(selector)
            )
        }
        ModelNode::Think { id, body } => format!(
            r#"{{"node":"think","id":{},"body":{}}}"#,
            json_string(id),
            json(body)
        ),
        ModelNode::Imagine { id, parts } => {
            format!(
                r#"{{"node":"imagine","id":{},"parts":{}}}"#,
                json_string(id),
                list(parts)
            )
        }
        ModelNode::Opaque { id, kind, source } => format!(
            r#"{{"node":"opaque","id":{},"kind":{},"source":{}}}"#,
            json_string(id),
            json_string(kind),
            json_string(source)
        ),
    }
}
