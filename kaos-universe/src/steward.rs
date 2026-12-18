//! The chronicle of stewardship. A Pleroma may name one of its Archons its
//! steward — a `remember` fact with the verb [`VERB`], so the Rite enum is
//! unchanged and the chronicle says who stewards and since when.
//!
//! Stewardship is a record, not a gate. Abraxas is not routed through it:
//! it addresses every being of every Pleroma directly, and every Archon's
//! report rises to it. What a being brought forth still reports to the
//! Archon that brought it forth (see [`crate::dominion`]); the steward
//! fact only tells the Powers who, if anyone, tends the Pleroma.

use std::path::Path;

use crate::multiverse::{Catalog, Multiverse};

/// The chronicle verb that designates a steward.
pub const VERB: &str = "stewards";

/// Whether a God workspace exists in `store`.
fn exists(store: &Path, god: &str) -> bool {
    store.join(god).join("workspace.json").is_file()
}

/// A God's display name, from its `meta.json`, else its id.
#[must_use]
pub fn name_of(store: &Path, god: &str) -> String {
    std::fs::read_to_string(store.join(god).join("meta.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|meta| meta["name"].as_str().map(str::to_string))
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| god.to_string())
}

/// The steward God of `multiverse`: the one recorded, while its workspace
/// still exists; else, when the Pleroma holds exactly one Archon, that one —
/// a Pleroma of one has nobody else to speak for it.
#[must_use]
pub fn of(catalog: &Catalog, multiverse: &Multiverse) -> Option<String> {
    let store = crate::god_store_of(&catalog.root);
    match catalog.steward_id(multiverse) {
        // Named before it was founded (a host founds queued Archons later).
        Some(recorded) if recorded.starts_with("name:") => {
            if let Some(god) = find_god(&store, multiverse, &recorded["name:".len()..]) {
                return Some(god);
            }
        }
        Some(god) if exists(&store, &god) => return Some(god),
        _ => {}
    }
    let registry = multiverse.registry_where_it_exists()?;
    let mut gods = registry
        .placements()
        .into_keys()
        .filter(|god| exists(&store, god));
    match (gods.next(), gods.next()) {
        (Some(only), None) => Some(only),
        _ => None,
    }
}

/// The steward of the Pleroma a God lives in, with that Pleroma.
#[must_use]
pub fn of_god(catalogue: &Path, god: &str) -> Option<(Multiverse, String)> {
    let catalog = Catalog::open_in(catalogue).ok()?;
    let home = catalog.home_of(god);
    of(&catalog, &home).map(|steward| (home, steward))
}

/// Find a God in `store` by id or (case-insensitive) display name, among the
/// Gods placed in `multiverse`.
fn find_god(store: &Path, multiverse: &Multiverse, selector: &str) -> Option<String> {
    let selector = selector.trim();
    let registry = multiverse.registry().ok()?;
    let placed: Vec<String> = registry.placements().into_keys().collect();
    placed
        .iter()
        .find(|god| god.as_str() == selector)
        .or_else(|| {
            placed
                .iter()
                .find(|god| name_of(store, god).eq_ignore_ascii_case(selector))
        })
        .cloned()
}

/// Record the steward named by an applied `stewards` fact. `founded` resolves
/// a God the same casting founded by name.
///
/// An Archon not founded yet is recorded by name and resolved when it is.
///
/// # Errors
///
/// When the catalogue cannot be written.
pub fn designate(
    registry_root: &Path,
    selector: &str,
    mut founded: impl FnMut(&str) -> Option<String>,
) -> Result<String, String> {
    let (mut catalog, multiverse) = Catalog::around(registry_root)?;
    let store = crate::god_store_of(&catalog.root);
    let named = selector.trim();
    let bare = named.strip_prefix("name:").unwrap_or(named);
    let god = founded(bare)
        .or_else(|| find_god(&store, &multiverse, bare))
        // Founded by this mystery but queued for a host: keep the name, and
        // [`of`] resolves it once the Archon exists.
        .unwrap_or_else(|| format!("name:{bare}"));
    catalog.set_steward(&multiverse, Some(&god))?;
    Ok(god)
}

/// What a God's Power reads about its place in the Pleroma: who, if anyone,
/// stewards it. `None` for a Pleroma with no steward, and for beings other
/// than agent 0.
///
/// Abraxas is not behind the steward: every Archon answers to it directly,
/// and the steward is a peer with a duty of care, not a gate. So the text
/// says who tends the Pleroma without telling anyone to report only there.
#[must_use]
pub fn doctrine(store: &Path, god: &str, being: u64) -> Option<String> {
    if being != 0 {
        return None;
    }
    let catalogue = crate::universe_dir_in(store);
    let (multiverse, steward) = of_god(&catalogue, god)?;
    if steward != god {
        let name = name_of(store, &steward);
        return Some(format!(
            "\nYOUR PLEROMA'S STEWARD is {name}. It tends this Pleroma: it hands out work, \
             links Archons that should talk and recovers stalled ones. It is a peer, not a \
             gate: settle what you can with the Archons around you directly (bash `kaos \
             pleroma send \"Archon\" \"message\" --from \"<your Archon>/<your name>\"`), and \
             bring {name} in when its care helps. Abraxas hears you directly — raise to it \
             what needs the person, a decision, a permission or money, and say so plainly \
             with a question. Do not send acknowledgements.\n"
        ));
    }
    let others: Vec<String> = multiverse
        .registry()
        .map(|registry| registry.placements().into_keys().collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .filter(|other| other != god && exists(store, other))
        .map(|other| name_of(store, &other))
        .collect();
    let archons = if others.is_empty() {
        "none yet".to_string()
    } else {
        others.join(", ")
    };
    Some(format!(
        "\nYOU ARE THE STEWARD OF THE PLEROMA {}. You tend it: hand work to the Archon \
         suited to it (bash `kaos pleroma send \"Archon\" \"brief\" --from \"<your Archon>/\
         <your name>\"`, an Archon alone reaches its Power), found new Archons or Angels when \
         nothing suits, link Archons that should talk, and recover stalled ones. Stewardship \
         is a duty of care, not a gate: every Archon here answers to Abraxas directly and may \
         talk to any being of any Pleroma, so coordinate, do not control. Do not do their \
         work and do not re-verify what they report; ask the reporter for missing evidence. \
         Raise to Abraxas only what needs the person — a decision, a permission, money — or \
         what the Pleroma cannot settle, and say so plainly with a question.\n\nTHE ARCHONS OF \
         THIS PLEROMA: {archons}.\n",
        multiverse.name
    ))
}

/// Where a God's root report goes: to the Archon that brought it forth while
/// that one exists, else `None` — every report rises to Abraxas.
#[must_use]
pub fn report_target(catalogue: &Path, god: &str) -> Option<String> {
    // A steward answers to Abraxas, whoever brought it forth.
    let store = crate::god_store_of(catalogue);
    if let Some(parent) =
        crate::dominion::begetter(catalogue, god).filter(|parent| exists(&store, parent))
    {
        return Some(parent);
    }
    let _ = god;
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::root::Root;

    /// A scratch Pleroma with two placed Archons, Hub and Shop.
    fn world(name: &str) -> (Root, std::path::PathBuf) {
        let project = std::env::temp_dir().join(format!(
            "kaos-steward-{name}-{}-{}",
            std::process::id(),
            crate::stamp()
        ));
        let root = Root::Project(project.clone());
        root.scoped(|| {
            let store = root.god_store();
            let catalog = Catalog::open_in(&crate::universe_dir_in(&store)).unwrap();
            let registry = catalog.open_one().registry().unwrap();
            for (id, name) in [("a1", "Hub"), ("b2", "Shop")] {
                crate::atomic_write(
                    &store.join(id).join("workspace.json"),
                    &serde_json::json!({"version":1,"cwd":"/tmp","agents":[
                        {"id":0,"name":name,"role":"manager","manager":null,"status":"idle","queue":[]}
                    ]})
                    .to_string(),
                )
                .unwrap();
                crate::atomic_write(
                    &store.join(id).join("meta.json"),
                    &serde_json::json!({"name": name}).to_string(),
                )
                .unwrap();
                registry.place(id, &registry.active()).unwrap();
            }
        });
        (root, project)
    }

    #[test]
    fn what_a_being_brought_forth_reports_to_it_before_the_steward() {
        let (root, project) = world("lineage");
        root.scoped(|| {
            let catalogue = crate::universe_dir_in(&root.god_store());
            designate(&catalogue, "Hub", |_| None).unwrap();
            // No lineage: the report rises to Abraxas.
            assert_eq!(report_target(&catalogue, "b2"), None);
            // Shop brought forth a third Archon; it reports to Shop, not up.
            let store = root.god_store();
            crate::atomic_write(
                &store.join("c3").join("workspace.json"),
                &serde_json::json!({"version":1,"cwd":"/tmp","agents":[
                    {"id":0,"name":"Lab","role":"manager","manager":null,"status":"idle","queue":[]}
                ]})
                .to_string(),
            )
            .unwrap();
            let begot = |id: &str, by: &str| crate::dominion::Begetting {
                kind: "archon".into(),
                id: id.into(),
                name: id.into(),
                pleroma: "primordial".into(),
                by_god: by.into(),
                by_being: "0".into(),
                by_name: by.into(),
                at: 1,
            };
            crate::dominion::record(&catalogue, &begot("c3", "b2")).unwrap();
            assert_eq!(report_target(&catalogue, "c3").as_deref(), Some("b2"));
            // Even a steward brought forth reports to its begetter.
            crate::dominion::record(&catalogue, &begot("a1", "b2")).unwrap();
            assert_eq!(report_target(&catalogue, "a1").as_deref(), Some("b2"));
            // A begetter that is gone hands the report back to Abraxas.
            std::fs::remove_dir_all(store.join("b2")).unwrap();
            assert_eq!(report_target(&catalogue, "c3"), None);
            // And the Power is told who it answers to.
            crate::atomic_write(
                &store.join("b2").join("workspace.json"),
                "{\"version\":1,\"agents\":[]}",
            )
            .unwrap();
            crate::atomic_write(&store.join("b2").join("meta.json"), "{\"name\":\"Shop\"}")
                .unwrap();
            let told = crate::dominion::doctrine(&store, "c3", "0");
            assert!(told.contains("YOU WERE BROUGHT FORTH BY Shop"), "{told}");
            assert!(told.contains("cast - --from \"c3/0\""), "{told}");
            assert!(crate::dominion::doctrine(&store, "b2", "0")
                .contains("YOUR LINE: you brought forth a1, c3."));
        });
        let _ = std::fs::remove_dir_all(project);
    }

    #[test]
    fn a_steward_may_be_named_but_gates_nothing() {
        let (root, project) = world("admit");
        root.scoped(|| {
            let catalogue = crate::universe_dir_in(&root.god_store());
            // A steward may still be named, for the chronicle.
            designate(&catalogue, "Hub", |_| None).unwrap();
            assert_eq!(of_god(&catalogue, "b2").unwrap().1, "a1");

            // Naming it gates nothing: every report rises to Abraxas.
            assert_eq!(report_target(&catalogue, "b2"), None);
            assert_eq!(report_target(&catalogue, "a1"), None);
            let store = root.god_store();
            assert!(doctrine(&store, "a1", 0)
                .unwrap()
                .contains("YOU ARE THE STEWARD"));
            assert!(doctrine(&store, "a1", 0).unwrap().contains("Shop"));
            assert!(doctrine(&store, "b2", 0)
                .unwrap()
                .contains("STEWARD is Hub"));
            assert!(doctrine(&store, "b2", 1).is_none());
        });
        let _ = std::fs::remove_dir_all(project);
    }
}
