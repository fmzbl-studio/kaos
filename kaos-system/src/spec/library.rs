//! The standard library, in the system.
//!
//! Forty modules and three hundred macros exist in Rebis, and the studio
//! reaching for none of them would be the largest thing wrong with it. The
//! elements in [`super::element`] are the shapes a person needs most
//! — but "most" is not "all", and the argument for a floor of shapes
//! rather than primitives collapses the moment the shelf runs out.
//!
//! So this is the shelf: every module the library offers, what each is
//! for, and whether the floor can already place it. A module that has an
//! element says which; a module that does not is still reachable,
//! because the source it produces is Rebis like anything else.
//!
//! # Why this is a table and not a folder of files
//!
//! The library is the part of Rebis that took the most work and it is
//! invisible from an interface that only offers primitives. A person
//! should be able to see that `std/assurance` exists and what it is for
//! without reading a repository — and the studio should be able to say
//! honestly which of it is one drag away and which is not yet.

/// One module of the standard library.
pub struct Module {
    pub name: &'static str,
    /// What it is for, in the person's language.
    pub about: &'static str,
    /// The element that already offers it, if one does.
    pub element: Option<&'static str>,
}

/// The shelf.
///
/// Ordered by what a person reaches for, like the palette — the modules
/// behind the elements first, then the ones worth knowing exist.
pub const SHELF: &[Module] = &[
    Module {
        name: "std/harness",
        about: "Several approaches to one problem, judged. The panel's own shape, and the module \
                that argues why the approaches must DIFFER rather than resample.",
        element: Some("panel"),
    },
    Module {
        name: "std/assurance",
        about: "Check a result against the request and take the correction. The verification a \
                person would otherwise wire by hand, with the branch that makes it a check.",
        element: Some("verify"),
    },
    Module {
        name: "std/loops",
        about: "Judged iteration, and convergence when refining stops changing the answer.",
        element: Some("refine"),
    },
    Module {
        name: "std/escalate",
        about: "Mediators that can write their own way out of a disagreement — a judge that \
                spends more only on the questions its own read says need it.",
        element: Some("escalate"),
    },
    Module {
        name: "std/memory",
        about: "Keeping what a run established, and curating what is kept.",
        element: Some("keep"),
    },
    Module {
        name: "std/imaginary",
        about: "Working without remembering the working. Explore, learn, and keep only what was \
                learned.",
        element: Some("private"),
    },
    Module {
        name: "std/meta",
        about: "Programs that write programs, scoped to the forms they may reach for.",
        element: Some("author"),
    },
    Module {
        name: "std/control",
        about: "Lazy flow control: when, unless, guard. One branch runs and the other is never \
                expanded.",
        element: Some("router"),
    },
    // ── on the shelf, not yet in the system ────────────────────────
    Module {
        name: "std/committee",
        about: "A panel that shares a reading of the problem before deliberating — for work \
                where the constraints are easy to skim past.",
        element: None,
    },
    Module {
        name: "std/spread",
        about: "Best-of-k over one framing. Cancels draw noise, and nothing else.",
        element: None,
    },
    Module {
        name: "std/debate",
        about: "Two positions argued against each other, and cross-examined.",
        element: None,
    },
    Module {
        name: "std/dialectic",
        about: "A thesis, its objection, and what survives both.",
        element: None,
    },
    Module {
        name: "std/sieve",
        about: "Several gates over one subject, and what passes all of them.",
        element: None,
    },
    Module {
        name: "std/amend",
        about: "Changing your mind, and holding a line while you do.",
        element: None,
    },
    Module {
        name: "std/correspondence",
        about: "Reading a topic at two scales and checking they still agree.",
        element: None,
    },
    Module {
        name: "std/seam",
        about: "Reading what the host can see — a file, a source, a picture.",
        element: None,
    },
    Module {
        name: "std/tournament",
        about: "Many candidates, reduced by rounds.",
        element: None,
    },
    Module {
        name: "std/reflexion",
        about: "An attempt, a critique of it, and a second attempt knowing.",
        element: None,
    },
];

/// How much of the shelf the floor can already place.
#[must_use]
pub fn reach() -> (usize, usize) {
    (
        SHELF.iter().filter(|m| m.element.is_some()).count(),
        SHELF.len(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::Element;

    /// Every module that claims an element names one that exists.
    ///
    /// The failure this prevents is a shelf that lies: a module labelled
    /// as reachable, a person going to look for it, and no such thing on
    /// the palette.
    #[test]
    fn every_claimed_instrument_is_really_on_the_rail() {
        let rail: Vec<&str> = Element::palette().iter().map(|i| i.kind()).collect();
        for module in SHELF {
            if let Some(kind) = module.element {
                assert!(
                    rail.contains(&kind),
                    "{} says it is `{kind}`, which is not on the palette",
                    module.name
                );
            }
        }
    }

    /// Every module on the shelf is one the language actually has.
    ///
    /// Checked against the real directory rather than a list kept here,
    /// because a shelf that drifts from the library is worse than no shelf
    /// — it sends a person looking for something that was renamed.
    #[test]
    fn every_module_on_the_shelf_exists() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .map(|p| p.join("rebis/src/std"));
        let Some(dir) = dir.filter(|d| d.is_dir()) else {
            // The library is not beside us; nothing to check against, and
            // failing here would only punish a different checkout layout.
            return;
        };
        for module in SHELF {
            let file = dir.join(format!(
                "{}.rebis",
                module.name.strip_prefix("std/").unwrap_or(module.name)
            ));
            assert!(
                file.is_file(),
                "the shelf offers {}, which is not in the library",
                module.name
            );
        }
    }

    /// The shelf is honest about how much of itself the floor can place.
    #[test]
    fn the_shelf_knows_what_it_cannot_yet_do() {
        let (reachable, total) = reach();
        assert!(reachable > 0 && reachable < total, "{reachable}/{total}");
    }
}
