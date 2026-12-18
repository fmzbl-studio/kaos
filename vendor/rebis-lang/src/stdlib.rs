//! The embedded standard library: definition-only Rebis modules compiled
//! into the crate and resolved under the reserved `std/` namespace.
//!
//! Every orchestration entry point consults std **before** the host's
//! resolver, and `std/*` never falls through: an unknown std name is
//! `ModuleNotFound`, and a host file mapped to a std name is never read.
//! Everything outside `std/` remains host policy, unchanged.
//!
//! The sources are ordinary Rebis (see `docs/STD.md` for the design):
//! structural modules carry no prompt text; three phrasal modules
//! (`std/canon`, `std/shape`, `std/grimoire`) carry canonical protocol phrasings.

use crate::agents::ModuleResolver;
use crate::syntax::ModuleName;

/// Name → source for every embedded module, in stable alphabetical order.
const STD_MODULES: &[(&str, &str)] = &[
    ("std/amend", include_str!("std/amend.rebis")),
    ("std/archive", include_str!("std/archive.rebis")),
    ("std/assurance", include_str!("std/assurance.rebis")),
    ("std/canon", include_str!("std/canon.rebis")),
    ("std/capture", include_str!("std/capture.rebis")),
    ("std/category", include_str!("std/category.rebis")),
    ("std/committee", include_str!("std/committee.rebis")),
    ("std/context", include_str!("std/context.rebis")),
    ("std/control", include_str!("std/control.rebis")),
    (
        "std/correspondence",
        include_str!("std/correspondence.rebis"),
    ),
    ("std/debate", include_str!("std/debate.rebis")),
    ("std/dialectic", include_str!("std/dialectic.rebis")),
    (
        "std/divine-geometry",
        include_str!("std/divine-geometry.rebis"),
    ),
    ("std/escalate", include_str!("std/escalate.rebis")),
    ("std/evolve", include_str!("std/evolve.rebis")),
    ("std/flow", include_str!("std/flow.rebis")),
    ("std/gate", include_str!("std/gate.rebis")),
    ("std/geometry", include_str!("std/geometry.rebis")),
    ("std/grimoire", include_str!("std/grimoire.rebis")),
    ("std/group", include_str!("std/group.rebis")),
    ("std/harness", include_str!("std/harness.rebis")),
    ("std/imaginary", include_str!("std/imaginary.rebis")),
    ("std/investigate", include_str!("std/investigate.rebis")),
    ("std/items", include_str!("std/items.rebis")),
    ("std/linear", include_str!("std/linear.rebis")),
    ("std/list", include_str!("std/list.rebis")),
    ("std/loops", include_str!("std/loops.rebis")),
    ("std/map", include_str!("std/map.rebis")),
    ("std/measure", include_str!("std/measure.rebis")),
    ("std/memory", include_str!("std/memory.rebis")),
    ("std/meta", include_str!("std/meta.rebis")),
    ("std/mirror", include_str!("std/mirror.rebis")),
    ("std/parallel", include_str!("std/parallel.rebis")),
    ("std/pathways", include_str!("std/pathways.rebis")),
    ("std/provenance", include_str!("std/provenance.rebis")),
    ("std/regulation", include_str!("std/regulation.rebis")),
    ("std/roles", include_str!("std/roles.rebis")),
    ("std/signals", include_str!("std/signals.rebis")),
    ("std/reflexion", include_str!("std/reflexion.rebis")),
    ("std/retrieve", include_str!("std/retrieve.rebis")),
    ("std/rescue", include_str!("std/rescue.rebis")),
    ("std/sample", include_str!("std/sample.rebis")),
    ("std/seam", include_str!("std/seam.rebis")),
    ("std/search", include_str!("std/search.rebis")),
    ("std/shape", include_str!("std/shape.rebis")),
    ("std/sieve", include_str!("std/sieve.rebis")),
    ("std/source", include_str!("std/source.rebis")),
    ("std/spiral", include_str!("std/spiral.rebis")),
    ("std/spread", include_str!("std/spread.rebis")),
    ("std/thought", include_str!("std/thought.rebis")),
    ("std/tournament", include_str!("std/tournament.rebis")),
    ("std/veil", include_str!("std/veil.rebis")),
];

/// The embedded modules as `(name, source)` pairs, for host tooling
/// (completion, search, documentation).
#[must_use]
pub fn std_modules() -> &'static [(&'static str, &'static str)] {
    STD_MODULES
}

fn embedded(name: &str) -> Option<String> {
    if let Some((_, source)) = STD_MODULES.iter().find(|(module, _)| *module == name) {
        return Some((*source).to_string());
    }

    // A namespace is itself importable. Resolve it to ordinary child imports
    // so each module still goes through cycle detection, caching, events, and
    // the host-configured module budget.
    let prefix = format!("{name}/");
    let children = STD_MODULES
        .iter()
        .map(|(module, _)| *module)
        .filter(|module| module.starts_with(&prefix))
        .collect::<Vec<_>>();
    (!children.is_empty()).then(|| {
        format!(
            "({})",
            children
                .iter()
                .map(|module| format!("(# {module})"))
                .collect::<Vec<_>>()
                .join(" ")
        )
    })
}

fn is_std(name: &str) -> bool {
    name == "std" || name.starts_with("std/")
}

/// Wraps a host resolver with the embedded standard library. `std/*`
/// resolves from the crate and never falls through to the host.
pub(crate) struct WithStd<'a>(pub &'a dyn ModuleResolver);

impl ModuleResolver for WithStd<'_> {
    fn resolve(&self, module: &ModuleName) -> Result<Option<String>, String> {
        let name = module.as_str();
        match embedded(name) {
            Some(source) => Ok(Some(source)),
            None if is_std(name) => Ok(None),
            None => self.0.resolve(module),
        }
    }

    // A wrapper, not a new resolver — a name this delegates to the host must
    // delegate its freshness the same way, or every host resolver capable of
    // reporting one is unwrapped straight back to "never changes" here, at
    // the one seam every run passes through. `std/*` itself is compiled into
    // this crate and never changes within a process, so the default answers
    // for it.
    fn fingerprint(&self, module: &ModuleName) -> u64 {
        let name = module.as_str();
        if embedded(name).is_some() || is_std(name) {
            0
        } else {
            self.0.fingerprint(module)
        }
    }
}

/// The `Sync` twin of [`WithStd`] for the concurrent evaluation path.
pub(crate) struct WithStdSync<'a>(pub &'a (dyn ModuleResolver + Sync));

impl ModuleResolver for WithStdSync<'_> {
    fn resolve(&self, module: &ModuleName) -> Result<Option<String>, String> {
        let name = module.as_str();
        match embedded(name) {
            Some(source) => Ok(Some(source)),
            None if is_std(name) => Ok(None),
            None => self.0.resolve(module),
        }
    }

    // See `WithStd::fingerprint` — same wrapper, same reason.
    fn fingerprint(&self, module: &ModuleName) -> u64 {
        let name = module.as_str();
        if embedded(name).is_some() || is_std(name) {
            0
        } else {
            self.0.fingerprint(module)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn std_namespace_resolves_to_all_child_imports() {
        let source = embedded("std").expect("the std folder is importable");
        assert_eq!(source.matches("(# std/").count(), STD_MODULES.len());
    }

    struct FixedFingerprint(u64);

    impl ModuleResolver for FixedFingerprint {
        fn resolve(&self, _module: &ModuleName) -> Result<Option<String>, String> {
            Ok(None)
        }

        fn fingerprint(&self, _module: &ModuleName) -> u64 {
            self.0
        }
    }

    /// Every orchestration entry point wraps the host's resolver in
    /// `WithStd` before it ever reaches an `Engine`, so a host reporting a
    /// real fingerprint that this wrapper did not forward would be
    /// unwrappable back to "never changes" for every run there is — the bug
    /// that shipped alongside `ModuleResolver::fingerprint` itself and made
    /// every host resolver's answer here unreachable.
    #[test]
    fn a_hosts_fingerprint_reaches_through_the_std_wrapper() {
        let host = FixedFingerprint(7);
        let wrapped = WithStd(&host);
        let module = ModuleName::try_from("money/cycle").unwrap();
        assert_eq!(wrapped.fingerprint(&module), 7);

        let host = FixedFingerprint(9);
        let wrapped_sync = WithStdSync(&host);
        assert_eq!(wrapped_sync.fingerprint(&module), 9);
    }

    /// `std/*` is compiled into this crate and cannot change within a
    /// process, so the wrapper must not ask the host about it — a host that
    /// happens to resolve `std/canon` too (`resolve` never reaches it, but
    /// nothing stops `fingerprint` from being asked) must not be able to make
    /// the embedded copy look stale.
    #[test]
    fn the_std_namespace_ignores_the_hosts_fingerprint() {
        let host = FixedFingerprint(123);
        let wrapped = WithStd(&host);
        let module = ModuleName::try_from("std/canon").unwrap();
        assert_eq!(wrapped.fingerprint(&module), 0);
    }
}
