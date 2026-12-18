//! What a patch costs — asked of the language, never counted here.
//!
//! Every number this module returns comes from `rebis_lang::solve` over the
//! source [`super::compile`] produced. There is no second implementation to
//! drift: change what an element compiles to and its price moves with it,
//! change the language's own cost rules and every price in the application
//! moves with them.
//!
//! # What a floor is, and why it is worth more than an estimate
//!
//! Rebis computes a **provable lower bound**: the calls a program cannot
//! avoid firing. Anything the checker cannot see through — a host builtin,
//! what a generated program will do, a recursive cycle — contributes zero
//! rather than a guess. That one-sidedness is the point. It supports exactly
//! one statement, and it is the useful one:
//!
//! > this patch declared a ceiling of k, and its own structure guarantees at
//! > least m > k, so it is refused.
//!
//! That refusal can never be a false alarm. The converse — "this will fire
//! at most k times" — is not available and is not claimed: bounding above
//! would need to see through generation, recursion and the host, and the
//! honest answer there is unbounded.

use super::graph::Graph;

/// What the language says a program spends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Price {
    /// Calls the program cannot avoid firing.
    pub fires: u32,
    /// The same calls, each multiplied by the deliberation it asks for.
    /// Equal to `fires` where no effort is declared anywhere.
    pub weight: u32,
    /// Whether a cycle was found. A cycle contributes nothing to the floor,
    /// so the number stays a property of the program rather than of how far
    /// the checker happened to walk — and the patch is unbounded above.
    pub unbounded: bool,
}

impl Price {
    #[must_use]
    pub fn is_free(self) -> bool {
        self.fires == 0
    }
}

/// Price a Rebis program.
///
/// Source that does not parse prices at zero rather than at a guess. That
/// is the sound direction for a floor — under-counting is safe, and a floor
/// that over-counts would make a budget refusal a false alarm, which is the
/// one thing this whole discipline promises cannot happen.
#[must_use]
pub fn of_source(source: &str) -> Price {
    match rebis_lang::parse(source) {
        Ok(program) => {
            let solved = rebis_lang::solve(&program);
            Price {
                fires: solved.program_cost.fires,
                weight: solved.program_cost.weight,
                unbounded: false,
            }
        }
        Err(_) => Price::default(),
    }
}

/// Price a whole patch.
#[must_use]
pub fn of_graph(p: &Graph) -> Price {
    let mut price = of_source(&super::compile::graph(p));
    price.unbounded = p.has_cycle();
    price
}

/// What one element costs on its own, for the chip on its plate.
#[must_use]
pub fn of_node(p: &Graph, id: super::graph::NodeId) -> Price {
    let Some(node) = p.node(id) else {
        return Price::default();
    };
    of_source(&format!(
        "(\n  {}\n)",
        super::compile::element(&node.element, super::compile::Feed::Nothing)
    ))
}

/// Whatever the checker found wrong with the patch, in its own words.
///
/// A patch is not required to typecheck to be drawn — you build in an
/// order that makes sense to you, and half a patch is often ill-typed on
/// the way to a whole one. This is shown, not enforced.
#[must_use]
pub fn diagnostics(p: &Graph) -> Vec<String> {
    match rebis_lang::parse(&super::compile::graph(p)) {
        Ok(program) => rebis_lang::typecheck(&program)
            .into_iter()
            .map(|d| d.message)
            .collect(),
        Err(error) => vec![format!("that patch does not parse: {error}")],
    }
}
