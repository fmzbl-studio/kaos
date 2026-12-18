//! Systems that are parts of other systems.
//!
//! A component is a finished system folded into one element of another. It
//! is the framework extending itself: a component compiles to a Rebis macro,
//! a macro is a value, so anything you build becomes something you can place
//! — and components nest, because there is nothing special about the outer
//! system that made it able to hold one.
//!
//! # What was wrong with the old form and what fixes it
//!
//! The studio used to fold a graph into an element that carried its source
//! *and a copy of its price*. Two things were wrong with that. The price was
//! derived data stored beside the thing it was derived from, so it could —
//! and would — go stale the moment either moved; a component now carries no
//! price at all and is priced from its source like everything else. And the
//! result lived only on the canvas that made it, so "a system you kept" was
//! kept nowhere: close the tab and it was gone. A component is now published
//! to a library on disk, which is what makes it reusable rather than merely
//! foldable.
//!
//! # Why a component is a release and not a link
//!
//! [`Element::Component`] carries the exact source it was published with.
//! Resolving by id at run time would be a live dependency: an unrelated edit
//! to a component would silently change every system that placed it, and the
//! system that broke would be one nobody had touched. So a placement is a
//! release — pinned, self-contained, reproducible — and [`Components::stale`]
//! tells you when the library has moved on, which is a thing you choose to
//! take rather than a thing that happens to you.

use super::cost;
use super::element::Element;
use super::system::{is_safe_id, write_atomically, System, SystemError};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// One published, reusable system.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Component {
    /// Stable identity. Systems that place this component name this id.
    pub id: String,
    /// What a person calls it.
    pub name: String,
    /// What it is for.
    #[serde(default)]
    pub about: String,
    /// The published Rebis.
    pub source: String,
    /// When it was published, in seconds since the epoch.
    #[serde(default)]
    pub at: u64,
}

impl Component {
    /// Publish a system as a component.
    ///
    /// The system must be [ready](System::ready): a component is a promise
    /// to whoever places it, and publishing something that does not compile
    /// makes the promise worthless at exactly the moment it is relied on.
    pub fn publish(system: &System) -> Result<Component, SystemError> {
        let built = system.ready()?;
        Ok(Component {
            id: system.manifest.id.clone(),
            name: system.manifest.name.clone(),
            about: system.manifest.description.clone(),
            source: built.source,
            at: now(),
        })
    }

    /// The element that places this component in another system.
    #[must_use]
    pub fn element(&self) -> Element {
        Element::Component {
            id: self.id.clone(),
            name: self.name.clone(),
            source: self.source.clone(),
        }
    }

    /// What placing this costs, asked of the language rather than stored.
    #[must_use]
    pub fn price(&self) -> cost::Price {
        cost::of_source(&self.source)
    }
}

/// The component library on disk.
///
/// One directory, one file per component, named by id. Plain enough that a
/// person can read, diff, copy and delete components with the tools they
/// already have — a registry you need a client for is a registry that is
/// down when you need it.
#[derive(Clone, Debug)]
pub struct Components {
    root: PathBuf,
}

impl Components {
    /// The shared library, beside everything else Kaos keeps.
    #[must_use]
    pub fn shared() -> Components {
        Components::at(super::super::kaos_home().join("systems").join("components"))
    }

    #[must_use]
    pub fn at(root: impl Into<PathBuf>) -> Components {
        Components { root: root.into() }
    }

    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Where a component with this id lives, if the id may name a file at
    /// all.
    ///
    /// `None` rather than a sanitised path: an id the framework would refuse
    /// to save is one it must also refuse to *read*, because otherwise a
    /// crafted id in a system file becomes a way to make this open something
    /// outside the library. Both directions go through the same check.
    fn path_for(&self, id: &str) -> Option<PathBuf> {
        is_safe_id(id).then(|| self.root.join(format!("{id}.component.json")))
    }

    /// Write a component, replacing any earlier release under the same id.
    pub fn put(&self, component: &Component) -> Result<PathBuf, SystemError> {
        let Some(path) = self.path_for(&component.id) else {
            return Err(SystemError::Io(format!(
                "`{}` cannot be a component id: it is used as a filename",
                component.id
            )));
        };
        std::fs::create_dir_all(&self.root)
            .map_err(|e| SystemError::Io(format!("{}: {e}", self.root.display())))?;
        let mut json =
            serde_json::to_string_pretty(component).map_err(|e| SystemError::Io(e.to_string()))?;
        json.push('\n');
        write_atomically(&path, json.as_bytes())?;
        Ok(path)
    }

    pub fn get(&self, id: &str) -> Option<Component> {
        let text = std::fs::read_to_string(self.path_for(id)?).ok()?;
        serde_json::from_str(&text).ok()
    }

    /// Everything published, newest first.
    #[must_use]
    pub fn all(&self) -> Vec<Component> {
        let mut out: Vec<Component> = std::fs::read_dir(&self.root)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .ends_with(".component.json")
            })
            .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
            .filter_map(|text| serde_json::from_str::<Component>(&text).ok())
            .collect();
        out.sort_by(|a, b| b.at.cmp(&a.at));
        out
    }

    pub fn remove(&self, id: &str) -> Result<(), SystemError> {
        let Some(path) = self.path_for(id) else {
            return Err(SystemError::Io(format!("`{id}` is not a component id")));
        };
        std::fs::remove_file(&path).map_err(|e| SystemError::Io(format!("{}: {e}", path.display())))
    }

    /// Which components a system has placed at an older release than the
    /// library now holds.
    ///
    /// Reported, never applied. A pinned placement going out of date is
    /// news; a pinned placement changing under you is a bug.
    #[must_use]
    pub fn stale(&self, system: &System) -> Vec<String> {
        let Some(graph) = system.graph() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for node in &graph.nodes {
            let Element::Component { id, name, source } = &node.element else {
                continue;
            };
            if let Some(published) = self.get(id) {
                if &published.source != source {
                    out.push(format!(
                        "`{name}` was placed from an earlier release of `{id}`; the library has \
                         moved on"
                    ));
                }
            }
        }
        out
    }
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::edit::parse;

    fn a_reviewer() -> System {
        let mut system = System::default();
        let applied = system.apply_each(
            parse(
                "/name Reviewer\n\
                 /place source as change\n\
                 /place escalate as review\n\
                 /place out as verdict\n\
                 /wire change -> review\n\
                 /wire review -> verdict",
            )
            .edits,
        );
        assert!(applied.refused.is_empty(), "{applied:?}");
        system
    }

    /// A component is priced from its source every time it is asked, so it
    /// cannot disagree with the thing it is a component of.
    #[test]
    fn a_component_carries_no_price_of_its_own() {
        let system = a_reviewer();
        let component = Component::publish(&system).expect("publishes");
        assert_eq!(component.price().fires, system.build().price.fires);
    }

    /// Placing a component into a second system carries its work with it.
    #[test]
    fn a_placed_component_carries_what_is_inside_it() {
        let inner = a_reviewer();
        let component = Component::publish(&inner).expect("publishes");
        let inner_price = component.price().fires;
        assert!(inner_price > 0, "the reviewer is not free");

        let mut outer = System::default();
        outer
            .apply_all([
                crate::spec::Edit::Add {
                    element: component.element(),
                    at: None,
                    label: Some("review step".into()),
                },
                crate::spec::Edit::Add {
                    element: crate::spec::edit::element_named("out").unwrap(),
                    at: None,
                    label: Some("answer".into()),
                },
                crate::spec::Edit::Connect {
                    from: crate::spec::Endpoint::of("review step"),
                    to: crate::spec::Target::named("answer"),
                },
            ])
            .expect("the component places and wires");
        assert_eq!(
            outer.build().price.fires,
            inner_price,
            "the outer system pays for what the component does"
        );
    }

    /// A component id that could name a file outside the library is refused
    /// on the way in and on the way out.
    ///
    /// Reading matters as much as writing: a crafted id inside a system file
    /// would otherwise be a way to make the library open something that is
    /// not a component.
    #[test]
    fn a_hostile_component_id_is_refused_both_ways() {
        let dir = std::env::temp_dir().join(format!("kaos-components-safe-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let library = Components::at(&dir);

        let hostile = Component {
            id: "../escape".into(),
            name: "Escape".into(),
            about: String::new(),
            source: "(\n  (.)\n)".into(),
            at: 0,
        };
        assert!(library.put(&hostile).is_err(), "it was published");
        assert!(library.get("../escape").is_none(), "it was resolved");
        assert!(library.remove("../escape").is_err(), "it was removable");
        assert!(
            !dir.parent().unwrap().join("escape.component.json").exists(),
            "something was written outside the library"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Publishing, listing and resolving go through a real directory, and
    /// a placement that predates a republish is reported rather than
    /// silently swapped.
    #[test]
    fn the_library_reports_a_placement_that_has_gone_stale() {
        let dir = std::env::temp_dir().join(format!("kaos-components-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let library = Components::at(&dir);

        let system = a_reviewer();
        let component = Component::publish(&system).expect("publishes");
        library.put(&component).expect("written");
        assert_eq!(library.all().len(), 1);
        assert_eq!(
            library.get("reviewer").map(|c| c.name),
            Some("Reviewer".into())
        );

        let mut placed = System::default();
        placed
            .apply_all([crate::spec::Edit::Add {
                element: component.element(),
                at: None,
                label: Some("step".into()),
            }])
            .expect("placed");
        assert!(library.stale(&placed).is_empty(), "nothing has moved yet");

        let mut revised = system.clone();
        revised
            .apply_all([crate::spec::Edit::Effort {
                at: crate::spec::Target::named("review"),
                effort: crate::spec::Effort::High,
            }])
            .expect("revised");
        library
            .put(&Component::publish(&revised).expect("republishes"))
            .expect("written");

        let stale = library.stale(&placed);
        assert_eq!(stale.len(), 1, "{stale:?}");
        assert!(stale[0].contains("moved on"), "{stale:?}");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
