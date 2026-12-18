//! A static check for unguarded generation — `docs/AGENT_GUIDE.md`'s own
//! warning, made checkable rather than merely written down.
//!
//! `><` runs whatever a model answers with as executable Rebis. The guide is
//! explicit about what that means: "Generated source is executable
//! authority: bound it with a lazy gate, imaginary space, expansion budget,
//! supervisor port, or invariant." Three of those five are visible in the
//! parse tree before anything runs — a `%` gate makes the generation lazy (it
//! never even fires unless its branch is chosen), a `{}` imaginary space
//! bounds what a bad generation can leave behind, and an `@` invariant
//! checks every arrow the generation's own output might route through. The
//! other two — an expansion budget and a supervisor port — are runtime
//! concepts (`RuntimeLimits`, a host [`crate::Inlet`]) with no shape in the
//! source for a static reader to find, so this module does not claim to
//! check them; it checks what it can actually see.
//!
//! **Opt-in and purely additive**, the same discipline `borrow.rs` and
//! `category.rs` follow: calling [`check_generation_guards`] never changes
//! what a program does. A program with no `><` in it reports nothing.

use crate::syntax::Expr;

/// One `><` this module found with none of the three static guards around it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuardDiagnostic {
    /// A plain-language description of the unguarded generation and where it
    /// sits.
    pub message: String,
}

impl GuardDiagnostic {
    fn new(message: String) -> Self {
        GuardDiagnostic { message }
    }
}

/// Exhaustive tree-walk, mirroring `category.rs`'s and `borrow.rs`'s own
/// copies — kept separate rather than shared, the same reasoning `tree.rs`
/// gives for keeping its own: each reader needs a slightly different view
/// (this one needs to track ancestry, which a plain child list does not).
fn children(expr: &Expr) -> Vec<&Expr> {
    match expr {
        Expr::Program(items)
        | Expr::Compose(items)
        | Expr::Numeric(items)
        | Expr::Imaginary(items)
        | Expr::Concat(items)
        | Expr::Meta(items)
        | Expr::Close(items)
        | Expr::Items(items)
        | Expr::ContextSelect(items)
        | Expr::ContextSearch(items)
        | Expr::Flashback(items) => items.iter().collect(),
        Expr::Quote(inner) | Expr::Quasi(inner) | Expr::Unquote(inner) | Expr::Invert(inner) => {
            vec![inner]
        }
        Expr::Rescue { body, fallback } => vec![body.as_ref(), fallback.as_ref()],
        Expr::Square { mediator, branches } => {
            let mut out = Vec::with_capacity(branches.len() + 1);
            out.push(mediator.as_ref());
            out.extend(branches.iter());
            out
        }
        Expr::Dream(body)
        | Expr::Thought(body)
        | Expr::Learn(body)
        | Expr::Unthought(body)
        | Expr::Load(body)
        | Expr::Effort { body, .. }
        | Expr::Model { body, .. }
        | Expr::Function { body, .. } => vec![body.as_ref()],
        Expr::Bind { value, body, .. } => vec![value.as_ref(), body.as_ref()],
        Expr::Conditional {
            condition,
            when_yes,
            when_no,
        } => vec![condition, when_yes, when_no],
        Expr::Forward(a, b) | Expr::Backflow(a, b) => vec![a.as_ref(), b.as_ref()],
        Expr::Context { context, body } => vec![context.as_ref(), body.as_ref()],
        Expr::Supersede { topic, body } => vec![topic.as_ref(), body.as_ref()],
        Expr::Invariant { check, body } => vec![check.as_ref(), body.as_ref()],
        Expr::Call { args, .. } => args.iter().collect(),
        Expr::Source
        | Expr::Prompt(_)
        | Expr::Symbol(_)
        | Expr::Identity
        | Expr::Ask
        | Expr::Import { .. } => Vec::new(),
    }
}

/// Walk `expr`, tracking whether the node currently being visited sits
/// inside a `%` branch, a `{}` space, or an `@` invariant's body — any one
/// of the three is enough to call a `><` beneath it guarded.
///
/// `%`'s condition, and `@`'s own check, are NOT guarded positions: a `><`
/// written as the CONDITION of a gate, or as the CHECK an invariant runs,
/// always fires (there is nothing lazy about deciding whether to be lazy),
/// so only a gate's two branches and an invariant's protected body count.
fn walk(expr: &Expr, guarded: bool, out: &mut Vec<GuardDiagnostic>) {
    match expr {
        Expr::Meta(_) => {
            if !guarded {
                out.push(GuardDiagnostic::new(
                    "`><` generates and runs a model's own answer as source, with none of \
                     `%`, `{}`, or `@` protecting it — a bad generation reaches full \
                     execution immediately, with no lazy gate to leave it unfired, no \
                     imaginary space to bound what it leaves behind, and no invariant \
                     checking what it routes through. Wrap it in one of the three, or use \
                     `check_generation_guards` only where this diagnostic is itself the \
                     signal a reviewer wants (docs/AGENT_GUIDE.md's \"Producing subsystems \
                     and healing them\")."
                        .to_string(),
                ));
            }
            // A generated program's own operands are inert data to THIS
            // reader — reading uninvoked model output as though it already
            // ran would be exactly the guess this module refuses to make —
            // so `><`'s own children are not walked further.
        }
        Expr::Conditional {
            condition,
            when_yes,
            when_no,
        } => {
            walk(condition, guarded, out);
            walk(when_yes, true, out);
            walk(when_no, true, out);
        }
        Expr::Imaginary(items) => {
            for item in items {
                walk(item, true, out);
            }
        }
        Expr::Invariant { check, body } => {
            walk(check, guarded, out);
            walk(body, true, out);
        }
        _ => {
            for child in children(expr) {
                walk(child, guarded, out);
            }
        }
    }
}

/// Every unguarded `><` in `program`.
///
/// A pure read of `program` — no model calls, cheap on a program with no
/// `><` in it at all (an empty result).
#[must_use]
pub fn check_generation_guards(program: &Expr) -> Vec<GuardDiagnostic> {
    let mut out = Vec::new();
    walk(program, false, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax::parse;

    fn check(source: &str) -> Vec<String> {
        let expr = parse(source).expect("parse");
        check_generation_guards(&expr)
            .into_iter()
            .map(|diagnostic| diagnostic.message)
            .collect()
    }

    #[test]
    fn a_program_with_no_meta_reports_nothing() {
        assert!(check(r#"(-> "a" "b")"#).is_empty());
    }

    #[test]
    fn a_bare_generation_at_top_level_is_unguarded() {
        assert_eq!(check(r#"(>< "write a plan")"#).len(), 1);
    }

    #[test]
    fn a_generation_inside_a_gates_branch_is_guarded() {
        assert!(check(r#"(% "settled?" (>< "write a plan") "not yet")"#).is_empty());
    }

    #[test]
    fn a_generation_as_the_gates_own_condition_is_not_guarded_by_it() {
        // Nothing is lazy about deciding whether to be lazy: the condition
        // itself always fires.
        assert_eq!(
            check(r#"(% (>< "decide") "yes-branch" "no-branch")"#).len(),
            1
        );
    }

    #[test]
    fn a_generation_inside_an_imaginary_space_is_guarded() {
        assert!(check(r#"{(>< "write a plan")}"#).is_empty());
    }

    #[test]
    fn a_generation_inside_an_invariants_body_is_guarded() {
        assert!(check(r#"(@ "check" (>< "write a plan"))"#).is_empty());
    }

    #[test]
    fn a_generation_as_the_invariants_own_check_is_not_guarded_by_it() {
        assert_eq!(check(r#"(@ (>< "decide the rule") "body")"#).len(), 1);
    }

    #[test]
    fn a_guard_does_not_leak_across_siblings() {
        // The gate's own protection covers its two branches, not everything
        // written after it in the same program.
        let source = r#"((% "c" "a" "b") (>< "unrelated"))"#;
        assert_eq!(check(source).len(), 1);
    }

    #[test]
    fn a_deeply_nested_unguarded_generation_is_still_found() {
        let source = r#"(-> "a" (-> "b" (>< "write a plan")))"#;
        assert_eq!(check(source).len(), 1);
    }

    #[test]
    fn two_unguarded_generations_are_both_reported() {
        let source = r#"((>< "first") (>< "second"))"#;
        assert_eq!(check(source).len(), 2);
    }

    #[test]
    fn nesting_one_guard_inside_another_still_reads_as_guarded() {
        let source = r#"(% "c" {(>< "write a plan")} "b")"#;
        assert!(check(source).is_empty());
    }
}
