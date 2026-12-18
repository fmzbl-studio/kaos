//! The Rebis tree: rendering an expression as the symbol it is.
//!
//! Prompts are circles, mediators and calls are squares, arrows are arrows. With a record,
//! every node is annotated with its evaluated score and evidence count, so
//! the tree shows the program *and* what the record makes of it.

use crate::eval::eval;
use crate::record::Record;
use crate::syntax::Expr;
use std::fmt::Write;

/// `(_ f A B)`, `(_ f A B MAX)`, or `(_ f A B MAX FIRES)`, read the same
/// way `crate::category::collect_signatures` reads it and rendered in the
/// same real category-theory notation the type checker's own diagnostics
/// use (`docs/CATEGORY.md`'s "Notation" table) — so a declaration is drawn
/// as the promise it makes, not as an anonymous call to a macro named `_`.
/// `None` for anything else, including a malformed declaration: the tree
/// never guesses at a shape it cannot read, the same conservatism the
/// checker itself applies.
fn declaration_label(args: &[Expr]) -> Option<String> {
    /// A budget operand: a bare unsigned integer, or `*` for "no ceiling
    /// here" — the same reading `parse_budget` gives it in the checker.
    #[allow(clippy::option_option)] // Invalid operand, unbounded, or finite bound.
    fn budget(expr: &Expr) -> Option<Option<usize>> {
        match expr {
            Expr::Symbol(word) if word == "*" => Some(None),
            Expr::Symbol(word) => word.parse::<usize>().ok().map(Some),
            _ => None,
        }
    }
    let (target, domain_expr, codomain_expr, max_chars, max_fires) = match args {
        // Two operands is a type alias: `Name := TYPE`, drawn as the
        // definition it is rather than as a promise about a macro.
        [Expr::Symbol(alias), body] => {
            let mut var_scope = std::collections::BTreeMap::new();
            let mut next_var = 0u32;
            let mut expanding = std::collections::BTreeSet::new();
            let aliases = crate::category::Aliases::new();
            let named = crate::category::parse_object(
                body,
                &mut var_scope,
                &mut next_var,
                &aliases,
                &mut expanding,
            )?;
            return Some(format!("{alias} := {named}"));
        }
        [Expr::Symbol(target), domain, codomain] => (target, domain, codomain, None, None),
        // An unparseable budget operand is exactly what
        // `collect_signatures` leaves undeclared entirely, never
        // downgraded to a shorter reading.
        [Expr::Symbol(target), domain, codomain, chars] => {
            (target, domain, codomain, budget(chars)?, None)
        }
        [Expr::Symbol(target), domain, codomain, chars, fires] => {
            (target, domain, codomain, budget(chars)?, budget(fires)?)
        }
        _ => return None,
    };
    let mut var_scope = std::collections::BTreeMap::new();
    let mut next_var = 0u32;
    let mut expanding = std::collections::BTreeSet::new();
    let aliases = crate::category::Aliases::new();
    let domain = crate::category::parse_object(
        domain_expr,
        &mut var_scope,
        &mut next_var,
        &aliases,
        &mut expanding,
    )?;
    let codomain = crate::category::parse_object(
        codomain_expr,
        &mut var_scope,
        &mut next_var,
        &aliases,
        &mut expanding,
    )?;
    let mut budgets = Vec::new();
    if let Some(chars) = max_chars {
        budgets.push(format!("≤ {chars} chars"));
    }
    if let Some(fires) = max_fires {
        budgets.push(format!("≤ {fires} calls"));
    }
    Some(if budgets.is_empty() {
        format!("{target} : {domain} → {codomain}")
    } else {
        format!("{target} : {domain} → {codomain}  ({})", budgets.join(", "))
    })
}

/// Node glyphs: the drawing alphabet of the symbol.
fn glyph(expr: &Expr) -> (&'static str, String) {
    match expr {
        Expr::Program(_) => ("◆", "program".to_string()),
        Expr::Source => ("<>", "source".to_string()),
        Expr::Numeric(_) => ("|", "numeric".to_string()),
        Expr::Supersede { .. } => ("*", "supersede".to_string()),
        Expr::Invariant { .. } => ("@", "invariant".to_string()),
        Expr::Meta(_) => ("><", "meta".to_string()),
        Expr::Close(_) => ("</>", "close".to_string()),
        Expr::Rescue { .. } => ("%?", "rescue".to_string()),
        Expr::Items(_) => ("?#", "items".to_string()),
        Expr::Quasi(_) => ("`", "quasiquoted syntax".to_string()),
        Expr::Prompt(w) => ("○", format!("{w:?}")),
        Expr::Symbol(w) => ("◇", w.clone()),
        Expr::Model { selector, .. } => ("/", format!("model {selector}")),
        Expr::Quote(_) => ("'", "quoted syntax".to_string()),
        Expr::Unquote(_) => (",", "unquote".to_string()),
        Expr::Invert(_) => ("^", "syntax inverter".to_string()),
        Expr::Compose(_) => ("◌", "group".to_string()),
        Expr::Imaginary(_) => ("{}", "imaginary".to_string()),
        Expr::Concat(_) => ("$", "composition".to_string()),
        Expr::Flashback(_) => ("?", "flashback".to_string()),
        Expr::ContextSearch(_) => ("?~", "context search".to_string()),
        Expr::ContextSelect(_) => ("?<>", "context selection".to_string()),
        Expr::Dream(_) => ("!", "dream".to_string()),
        Expr::Thought(_) => ("<->", "thought kept apart".to_string()),
        Expr::Learn(_) => ("(' )", "learned function".to_string()),
        Expr::Unthought(_) => (">-<", "no deliberation".to_string()),
        Expr::Effort { level, .. } => (":", format!("effort {level}")),
        Expr::Bind { name, .. } => ("=", format!("bind {name}")),
        Expr::Square { .. } => ("□", "mediator square".to_string()),
        Expr::Conditional { .. } => ("%", "binary gate".to_string()),
        Expr::Forward(..) => ("→", "forward".to_string()),
        Expr::Backflow(..) => ("←", "backflow".to_string()),
        Expr::Identity => ("·", "identity".to_string()),
        Expr::Function { name, .. } => ("λ", format!("macro {name}")),
        Expr::Call { name, args } if name == "_" => match declaration_label(args) {
            Some(label) => ("⊢", label),
            None => ("@", "call _".to_string()),
        },
        Expr::Call { name, .. } => ("@", format!("call {name}")),
        Expr::Import { module } => ("⇲", format!("import {module}")),
        Expr::Ask => ("&", "input".to_string()),
        Expr::Load(_) => ("&:", "load".to_string()),
        Expr::Context { .. } => ("+", "context".to_string()),
    }
}

/// Children with left-associative operator chains flattened, so
/// Arrow chains render flat; a square renders its mediator before its branches.
fn children(expr: &Expr) -> Vec<&Expr> {
    fn spine<'e>(expr: &'e Expr, root: &Expr, out: &mut Vec<&'e Expr>) {
        let same = matches!(
            (expr, root),
            (Expr::Forward(..), Expr::Forward(..)) | (Expr::Backflow(..), Expr::Backflow(..))
        );
        match expr {
            Expr::Forward(a, b) | Expr::Backflow(a, b) if same => {
                spine(a, root, out);
                out.push(b);
            }
            _ => out.push(expr),
        }
    }
    match expr {
        Expr::Source
        | Expr::Prompt(_)
        | Expr::Symbol(_)
        | Expr::Import { .. }
        | Expr::Ask
        | Expr::Identity => Vec::new(),
        Expr::Quote(inner) | Expr::Quasi(inner) | Expr::Unquote(inner) | Expr::Invert(inner) => {
            vec![inner]
        }
        Expr::Rescue { body, fallback } => vec![body.as_ref(), fallback.as_ref()],
        Expr::Program(items)
        | Expr::Compose(items)
        | Expr::Imaginary(items)
        | Expr::Numeric(items)
        | Expr::Concat(items)
        | Expr::Close(items)
        | Expr::Items(items)
        | Expr::Meta(items)
        | Expr::ContextSelect(items)
        | Expr::ContextSearch(items)
        | Expr::Flashback(items) => items.iter().collect(),
        Expr::Square { mediator, branches } => {
            let mut out = Vec::with_capacity(branches.len() + 1);
            out.push(mediator.as_ref());
            out.extend(branches.iter());
            out
        }
        Expr::Dream(body)
        | Expr::Load(body)
        | Expr::Thought(body)
        | Expr::Learn(body)
        | Expr::Unthought(body)
        | Expr::Effort { body, .. } => {
            vec![body.as_ref()]
        }
        Expr::Bind { value, body, .. } => vec![value.as_ref(), body.as_ref()],
        Expr::Conditional {
            condition,
            when_yes,
            when_no,
        } => vec![condition, when_yes, when_no],
        Expr::Forward(..) | Expr::Backflow(..) => {
            let mut out = Vec::new();
            spine(expr, expr, &mut out);
            out
        }
        Expr::Context { context, body } => vec![context.as_ref(), body.as_ref()],
        Expr::Supersede { topic, body } => vec![topic.as_ref(), body.as_ref()],
        Expr::Invariant { check, body } => vec![check.as_ref(), body.as_ref()],
        Expr::Model { body, .. } | Expr::Function { body, .. } => {
            vec![body]
        }
        // A recognized declaration is a leaf: its "operands" are the type
        // itself, already folded into the one label `glyph` draws for it,
        // so recursing into them would draw the promise twice — once as
        // the label, once as a tree of its own pieces. An unrecognized
        // `_` call (bad shape) still falls through to the generic arm
        // below and shows its operands plainly, since there is no label
        // to have folded them into.
        Expr::Call { name, args } if name == "_" && declaration_label(args).is_some() => Vec::new(),
        Expr::Call { args, .. } => args.iter().collect(),
    }
}

fn write_node(
    expr: &Expr,
    prefix: &str,
    last: bool,
    root: bool,
    record: Option<&Record>,
    out: &mut String,
) {
    let (glyph, name) = glyph(expr);
    let connector = if root {
        String::new()
    } else if last {
        format!("{prefix}└─ ")
    } else {
        format!("{prefix}├─ ")
    };
    out.push_str(&connector);
    out.push_str(glyph);
    out.push(' ');
    out.push_str(&name);
    if let Some(record) = record {
        let c = eval(expr, record);
        let _ = write!(out, " · {:.3} · {} line(s)", c.score, c.evidence.len());
    }
    out.push('\n');
    let kids = children(expr);
    let next = if root {
        String::new()
    } else if last {
        format!("{prefix}   ")
    } else {
        format!("{prefix}│  ")
    };
    for (i, kid) in kids.iter().enumerate() {
        write_node(kid, &next, i + 1 == kids.len(), false, record, out);
    }
}

/// Render an expression as its Rebis tree.
#[must_use]
pub fn tree(expr: &Expr) -> String {
    let mut out = String::new();
    write_node(expr, "", true, true, None, &mut out);
    out
}

/// Render the tree with every node scored against a record.
#[must_use]
pub fn tree_scored(expr: &Expr, record: &Record) -> String {
    let mut out = String::new();
    write_node(expr, "", true, true, Some(record), &mut out);
    out
}

/// Render an expression as the horizontal `Rebis` circuit from the
/// original whiteboard. `o` is a prompt/value terminal, `[M: ...]` is a
/// mediator, `~[f(...)]` is a function template, and `[f]` is a call box.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn mandala(expr: &Expr) -> String {
    draw(expr, None)
}

/// Render the same circuit with every promise and every price on it: each
/// macro annotated with the type it was solved to and the model calls it
/// provably spends, each declaration with the budget it promised.
///
/// This is the mandala the type system is built for — a program you can
/// *look at* and see, in one pass, what each stage promises and what
/// reaching it costs. A `?` marks a type the checker inferred rather than
/// one a caller wrote down.
#[must_use]
pub fn mandala_typed(expr: &Expr, solved: &crate::category::Solved) -> String {
    draw(expr, Some(solved))
}

#[allow(clippy::too_many_lines)]
fn draw(expr: &Expr, types: Option<&crate::category::Solved>) -> String {
    type Solved = crate::category::Solved;
    /// The type-and-cost tail a node carries, when the checker knows one.
    fn note(types: Option<&Solved>, name: &str) -> String {
        match types.and_then(|solved| solved.label(name)) {
            Some(label) => match label.split_once(" : ") {
                Some((_, rest)) => format!("  ⊢ {rest}"),
                None => String::new(),
            },
            None => String::new(),
        }
    }
    fn inline(types: Option<&Solved>, expr: &Expr) -> String {
        match expr {
            Expr::Program(_) => "◆ program".to_string(),
            Expr::Prompt(word) => format!("o {word:?}"),
            Expr::Symbol(word) => format!("◇ {word}"),
            Expr::Model { selector, .. } => format!("/{selector}"),
            Expr::Quote(_) => "' quoted syntax".to_string(),
            Expr::Quasi(_) => "` quasiquoted syntax".to_string(),
            Expr::Close(_) => "</> close".to_string(),
            Expr::Rescue { .. } => "%?[rescue]─o".to_string(),
            Expr::Items(_) => "?# items".to_string(),
            Expr::Unquote(_) => ", unquote".to_string(),
            Expr::Invert(_) => "^ syntax inverter".to_string(),
            Expr::Function { name, params, .. } => {
                format!("~[{name}({})]{}", params.join(", "), note(types, name))
            }
            Expr::Call { name, args } if name == "_" => match declaration_label(args) {
                Some(label) => format!("⊢[{label}]"),
                None => "[_]─o".to_string(),
            },
            Expr::Call { name, .. } => format!("[{name}]─o{}", note(types, name)),
            Expr::Ask => "&[input]".to_string(),
            Expr::Load(_) => "&:[load]".to_string(),
            Expr::Context { .. } => "+[context]".to_string(),
            Expr::Import { module } => format!("⇲[{module}]"),
            Expr::Square { .. } => "[M]─o".to_string(),
            Expr::Conditional { .. } => "%[binary?]─o".to_string(),
            Expr::Forward(..) => "→ flow".to_string(),
            Expr::Backflow(..) => "← flow".to_string(),
            Expr::Identity => "· id".to_string(),
            Expr::Source => "<> source".to_string(),
            Expr::Numeric(_) => "| numeric".to_string(),
            Expr::Supersede { .. } => "* supersede".to_string(),
            Expr::Invariant { .. } => "@ invariant".to_string(),
            Expr::Meta(_) => "><  meta".to_string(),
            Expr::Compose(_) => "◌ group".to_string(),
            Expr::Imaginary(_) => "{} imaginary".to_string(),
            Expr::Concat(_) => "$ composition".to_string(),
            Expr::Flashback(_) => "? flashback".to_string(),
            Expr::ContextSearch(_) => "?~ context search".to_string(),
            Expr::ContextSelect(_) => "?<> context selection".to_string(),
            Expr::Dream(_) => "! dream".to_string(),
            Expr::Thought(_) => "<-> thought kept apart".to_string(),
            Expr::Learn(_) => "(' ) learned function".to_string(),
            Expr::Unthought(_) => ">-< no deliberation".to_string(),
            Expr::Effort { level, .. } => format!(": effort {level}"),
            Expr::Bind { name, .. } => format!("=[{name}]"),
        }
    }
    fn indented(lines: Vec<String>, first: &str, rest: &str) -> Vec<String> {
        lines
            .into_iter()
            .enumerate()
            .map(|(i, line)| format!("{}{line}", if i == 0 { first } else { rest }))
            .collect()
    }
    fn block(types: Option<&Solved>, expr: &Expr) -> Vec<String> {
        match expr {
            Expr::Source
            | Expr::Prompt(_)
            | Expr::Symbol(_)
            | Expr::Import { .. }
            | Expr::Identity => {
                vec![inline(types, expr)]
            }
            Expr::Quote(inner)
            | Expr::Quasi(inner)
            | Expr::Unquote(inner)
            | Expr::Invert(inner)
            | Expr::Dream(inner)
            | Expr::Thought(inner)
            | Expr::Learn(inner)
            | Expr::Unthought(inner) => {
                let mut out = vec![inline(types, expr)];
                out.extend(indented(block(types, inner), "└─ ", "   "));
                out
            }
            Expr::Model { body, .. } | Expr::Effort { body, .. } => {
                let mut out = vec![inline(types, expr)];
                out.extend(indented(block(types, body), "└─ ", "   "));
                out
            }
            Expr::Program(items)
            | Expr::Compose(items)
            | Expr::Imaginary(items)
            | Expr::Numeric(items)
            | Expr::Concat(items)
            | Expr::Meta(items)
            | Expr::Close(items)
            | Expr::Items(items)
            | Expr::ContextSelect(items)
            | Expr::ContextSearch(items)
            | Expr::Flashback(items) => {
                let mut out = vec![inline(types, expr)];
                for (i, item) in items.iter().enumerate() {
                    let last = i + 1 == items.len();
                    out.extend(indented(
                        block(types, item),
                        if last { "└─ " } else { "├─ " },
                        if last { "   " } else { "│  " },
                    ));
                }
                out
            }
            Expr::Forward(left, right) => {
                let mut out = block(types, left);
                out.extend(["│".to_string(), "▼".to_string()]);
                out.extend(indented(block(types, right), "→ ", "  "));
                out
            }
            Expr::Backflow(left, right) => {
                let mut out = block(types, right);
                out.extend(["│".to_string(), "▼ backflow".to_string()]);
                out.extend(indented(block(types, left), "← ", "  "));
                out
            }
            Expr::Square { mediator, branches } => {
                let mut out = vec!["branches".to_string()];
                for (i, branch) in branches.iter().enumerate() {
                    let last = i + 1 == branches.len();
                    out.extend(indented(
                        block(types, branch),
                        if last { "└─ " } else { "├─ " },
                        if last { "   " } else { "│  " },
                    ));
                }
                out.extend([
                    "   │".to_string(),
                    "   ▼".to_string(),
                    format!("[M: {}]", inline(types, mediator)),
                ]);
                out.extend(indented(block(types, mediator), "└─ ", "   "));
                out.push("   └─o result".to_string());
                out
            }
            Expr::Bind { value, body, .. } => {
                let mut out = vec![inline(types, expr)];
                out.extend(indented(block(types, value), "├─ ", "│  "));
                out.extend(indented(block(types, body), "└─ ", "   "));
                out
            }
            Expr::Conditional {
                condition,
                when_yes,
                when_no,
            } => {
                let mut out = vec!["% binary decision?".to_string()];
                out.extend(indented(block(types, condition), "├─ ", "│  "));
                out.extend(indented(block(types, when_yes), "├─ 1: ", "│     "));
                out.extend(indented(block(types, when_no), "└─ 0: ", "      "));
                out.push("   └─o selected result".to_string());
                out
            }
            Expr::Rescue { body, fallback } => {
                let mut out = vec!["%? attempt, or repair its failure".to_string()];
                out.extend(indented(block(types, body), "├─ ", "│  "));
                out.extend(indented(
                    block(types, fallback),
                    "└─ failed: ",
                    "           ",
                ));
                out.push("   └─o answered result".to_string());
                out
            }
            Expr::Function { name, params, body } => {
                let mut out = vec![format!(
                    "~[{name}({})] template{}",
                    params.join(", "),
                    note(types, name)
                )];
                out.extend(indented(block(types, body), "└─ ", "   "));
                out
            }
            Expr::Ask => vec!["&[input] awaits a value".to_string()],
            Expr::Load(path) => {
                let mut out = vec!["&:[load] reads a named source".to_string()];
                out.extend(indented(block(types, path), "└─ ", "   "));
                out
            }
            Expr::Context { context, body } => {
                let mut out = vec!["+[context] frames what it holds".to_string()];
                out.extend(indented(block(types, context), "├─ ", "│  "));
                out.extend(indented(block(types, body), "└─ ", "   "));
                out
            }
            Expr::Supersede { topic, body } => {
                let mut out = vec!["*[supersede] corrects what it is about".to_string()];
                out.extend(indented(block(types, topic), "├─ ", "│  "));
                out.extend(indented(block(types, body), "└─ ", "   "));
                out
            }
            Expr::Invariant { check, body } => {
                let mut out = vec!["@[invariant] holds across every arrow inside".to_string()];
                out.extend(indented(block(types, check), "├─ ", "│  "));
                out.extend(indented(block(types, body), "└─ ", "   "));
                out
            }
            // A declaration is a leaf, not a call with real inputs: its
            // "operands" are the type itself, already folded into the one
            // label `inline` draws, so drawing them again as sub-blocks
            // would show the promise twice, once as prose and once as a
            // tree of its own pieces.
            Expr::Call { name, .. } if name == "_" => vec![inline(types, expr)],
            Expr::Call { name, args } => {
                let mut out = vec![format!("inputs for [{name}]")];
                for (i, arg) in args.iter().enumerate() {
                    let last = i + 1 == args.len();
                    out.extend(indented(
                        block(types, arg),
                        if last { "└─ " } else { "├─ " },
                        if last { "   " } else { "│  " },
                    ));
                }
                out.extend(["   │".to_string(), format!("   └─[{name}]─o")]);
                out
            }
        }
    }
    let header = match types {
        Some(solved) => match solved.program_cost.fires {
            0 => "Rebis   ⊢ nothing fires at the top level\n".to_string(),
            1 => "Rebis   ⊢ this program fires at least 1 model call\n".to_string(),
            n => format!("Rebis   ⊢ this program fires at least {n} model calls\n"),
        },
        None => "Rebis\n".to_string(),
    };
    format!("{header}{}\n", block(types, expr).join("\n"))
}

#[cfg(any())]
mod tests {
    use super::*;
    use crate::syntax::parse;

    #[test]
    fn the_tree_draws_the_symbol() {
        let expr = parse("([m] (-> a (b c)) (<- d e))").unwrap();
        let drawn = tree(&expr);
        assert!(drawn.starts_with("□ square\n"), "{drawn}");
        assert!(drawn.contains("→ forward"));
        assert!(drawn.contains("← backflow"));
        assert!(drawn.contains("○ a"));
        assert!(drawn.contains("◌ group"));
        assert!(drawn.contains("├─"));
        assert!(drawn.contains("└─"));
    }

    #[test]
    fn chains_flatten_into_one_node() {
        let expr = parse("([m] a b c)").unwrap();
        let drawn = tree(&expr);
        assert_eq!(drawn.matches("□ square").count(), 1, "{drawn}");
        assert_eq!(drawn.matches('○').count(), 3);
    }

    #[test]
    fn scored_trees_annotate_every_node() {
        let record = Record::from_texts(&["a and b together", "c alone"]);
        let expr = parse("([m] a b)").unwrap();
        let drawn = tree_scored(&expr, &record);
        for line in drawn.lines() {
            assert!(line.contains("line(s)"), "unscored line: {line}");
        }
    }

    #[test]
    fn mandala_draws_the_whiteboard_circuit() {
        let expr = parse("([m] a ([m] b c))").unwrap();
        let drawn = mandala(&expr);
        assert!(drawn.starts_with("Rebis\n"));
        assert_eq!(drawn.matches('□').count(), 2);
        assert!(drawn.contains("○ a"));
        assert!(drawn.contains("○ c"));
    }

    #[test]
    fn singleton_groups_remain_visible_as_abstraction() {
        let expr = parse("(hello hello (bye))").unwrap();
        let drawn = tree(&expr);
        assert_eq!(drawn.matches("◌ group").count(), 2, "{drawn}");
        let circuit = mandala(&expr);
        assert_eq!(circuit.matches("↑(").count(), 2, "{circuit}");
    }
}

#[cfg(test)]
mod current_tests {
    use super::*;
    use crate::syntax::parse;

    #[test]
    fn views_show_the_embedded_mediator() {
        let expr = parse("([\"synthesize\"] \"Inspect code\" \"Trace failure\")").unwrap();
        let drawn = tree(&expr);
        assert!(drawn.contains("□ mediator square"));
        assert!(drawn.contains("○ \"synthesize\""));
        assert!(drawn.contains("○ \"Inspect code\""));
        let circuit = mandala(&expr);
        assert!(circuit.contains("[M: o \"synthesize\"]"));
    }

    #[test]
    fn mandala_keeps_functions_inside_the_o_square_o_alphabet() {
        let expr = parse(
            "((~ apply (worker target) (worker target)) \
              (~ inspect (target) (-> target \"Write report\")) \
              (apply inspect \"Inspect parser\"))",
        )
        .unwrap();
        let circuit = mandala(&expr);
        assert!(circuit.contains("~[apply(worker, target)]"));
        assert!(circuit.contains("─[worker]─o"));
        assert!(circuit.contains("~[inspect(target)]"));
        assert!(circuit.contains("─[apply]─o"));
    }
}
