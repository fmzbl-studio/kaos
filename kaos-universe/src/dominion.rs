//! Beings that create: a mystery cast by an Archon or an Angel, at once.
//!
//! Until this, only Abraxas could change the shape of the Pleroma, and only
//! through the person's acceptance tray. The beings below it could reach
//! anyone ([`crate::mail`]) but make nothing: a steward told to "found new
//! Archons when nothing suits" had no way to, and a court that needed a
//! sister court, an experiment Aeon or a whole new Pleroma had to ask for it
//! and wait for a person to press Apply.
//!
//! [`cast_as`] is that power, given to every being. A being writes a mystery
//! from the framework and casts it as itself; it is planned like any other,
//! checked against the being's DOMINION, and applied through the same
//! headless host an accepted rite takes ([`crate::host::Background`]) — so
//! Archons are founded on the spot, rites into closed Archons are written
//! through under their lock, and rites into open ones wait in their inbox for
//! the window holding them.
//!
//! DOMINION is what a being may do without a person:
//! - bring forth anything — Archons, Angels, Aeons, Pleromas — anywhere, and
//!   connect anything: links, syzygies, Fates, charges, proclamations;
//! - destroy only what it brought forth (its LINEAGE, transitively), and the
//!   Angels of its own Archon when it is that Archon's Power;
//! - never take a Pleroma's stewardship unless it already holds it, or the
//!   Pleroma has none.
//!
//! Creation is bounded, because a being that can make beings that can make
//! beings is a recursion: [`depth`] generations deep at most, a rate per
//! begetter per hour, and an Archon ceiling per Pleroma. Every begetting is
//! written to the LINEAGE ledger beside the catalogue, so the Pleroma always
//! knows who brought what forth — and what a being brings forth reports back
//! to it (see [`crate::steward::report_target`]), wherever each of them lives.

use crate::{
    cosmos::Cosmos,
    mail,
    multiverse::{Catalog, Multiverse},
    rite::Rite,
    ritual::Officiant,
    universes::Registry,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// Generations of Archons a lineage may reach below a being nobody begot.
pub const DEPTH: u64 = 4;
/// Archons, Aeons and Pleromas one Archon may bring forth in an hour.
pub const PER_HOUR: u64 = 8;
/// Archons one Pleroma may hold before beings must ask the person for more.
pub const ARCHONS: u64 = 48;

fn limit(key: &str, default: u64) -> u64 {
    kaos_core::config::positive_number(key).unwrap_or(default)
}

/// One entry of the lineage ledger: something a being brought forth.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Begetting {
    /// `archon`, `aeon` or `pleroma`.
    pub kind: String,
    /// The Archon's id, the Aeon's id, or the Pleroma's id.
    pub id: String,
    pub name: String,
    /// The Pleroma it was brought forth in.
    pub pleroma: String,
    /// The Archon and being that brought it forth.
    pub by_god: String,
    pub by_being: String,
    /// `Archon/Angel`, for a person reading the ledger.
    pub by_name: String,
    pub at: u64,
}

impl Begetting {
    /// One line of the ledger: `(begot kind id name pleroma by-god by-being
    /// by-name at)`.
    fn to_form(&self) -> crate::record::Form {
        crate::record::Form::new("begot")
            .text(&self.kind)
            .text(&self.id)
            .text(&self.name)
            .text(&self.pleroma)
            .text(&self.by_god)
            .text(&self.by_being)
            .text(&self.by_name)
            .text(self.at)
    }

    fn from_form(form: &crate::record::Form) -> Option<Self> {
        let text = |index: usize| form.at(index).to_string();
        (form.head == "begot"
            && !form.at(0).is_empty()
            && !form.at(1).is_empty()
            && !form.at(4).is_empty())
        .then(|| Self {
            kind: text(0),
            id: text(1),
            name: text(2),
            pleroma: text(3),
            by_god: text(4),
            by_being: text(5),
            by_name: text(6),
            at: form.at(7).parse().unwrap_or_default(),
        })
    }

    fn from_json(value: &serde_json::Value) -> Option<Self> {
        let text = |key: &str| value[key].as_str().map(str::to_string);
        Some(Self {
            kind: text("kind")?,
            id: text("id")?,
            name: text("name").unwrap_or_default(),
            pleroma: text("pleroma").unwrap_or_default(),
            by_god: text("by_god")?,
            by_being: text("by_being").unwrap_or_default(),
            by_name: text("by_name").unwrap_or_default(),
            at: value["at"].as_u64().unwrap_or_default(),
        })
    }
}

/// The ledger beside a catalogue: one `(begot …)` form per line.
fn ledger_path(catalogue: &Path) -> PathBuf {
    catalogue.join("lineage.rebis")
}

/// Where the ledger was kept as JSON lines before it was Rebis. Still read,
/// first, so no begetting written then is forgotten; never written again.
fn legacy_ledger_path(catalogue: &Path) -> PathBuf {
    catalogue.join("lineage.jsonl")
}

/// Every begetting recorded under `catalogue`, oldest first.
#[must_use]
pub fn lineage(catalogue: &Path) -> Vec<Begetting> {
    let legacy = std::fs::read_to_string(legacy_ledger_path(catalogue))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .filter_map(|value| Begetting::from_json(&value))
        .collect::<Vec<_>>();
    let kept = crate::record::read_lines(
        &std::fs::read_to_string(ledger_path(catalogue)).unwrap_or_default(),
    );
    legacy
        .into_iter()
        .chain(kept.iter().filter_map(Begetting::from_form))
        .collect()
}

/// Write one begetting to the ledger beside `catalogue`: for a surface that
/// brings a being forth outside a casting (a window's `god.create`).
///
/// # Errors
///
/// When the ledger cannot be written.
pub fn record(catalogue: &Path, begetting: &Begetting) -> Result<(), String> {
    crate::append_line(&ledger_path(catalogue), &begetting.to_form().render())
}

/// The Archon that brought `god` forth, if one did.
#[must_use]
pub fn begetter(catalogue: &Path, god: &str) -> Option<String> {
    begetter_in(&lineage(catalogue), god)
}

fn begetter_in(ledger: &[Begetting], god: &str) -> Option<String> {
    ledger
        .iter()
        .rev()
        .find(|entry| entry.kind == "archon" && entry.id == god)
        .map(|entry| entry.by_god.clone())
        .filter(|parent| parent != god)
}

/// How many generations of begetting stand above `god`: 0 for one nobody
/// brought forth.
#[must_use]
pub fn depth(ledger: &[Begetting], god: &str) -> u64 {
    let mut seen = BTreeSet::new();
    let mut here = god.to_string();
    let mut depth = 0;
    while let Some(parent) = begetter_in(ledger, &here) {
        if !seen.insert(parent.clone()) {
            break;
        }
        depth += 1;
        here = parent;
    }
    depth
}

/// Whether `ancestor` brought forth `god`, directly or through its line.
#[must_use]
pub fn descends(ledger: &[Begetting], god: &str, ancestor: &str) -> bool {
    let mut seen = BTreeSet::new();
    let mut here = god.to_string();
    while let Some(parent) = begetter_in(ledger, &here) {
        if parent == ancestor {
            return true;
        }
        if !seen.insert(parent.clone()) {
            return false;
        }
        here = parent;
    }
    false
}

/// Whether an Aeon was brought forth by `ancestor` or by its line.
fn aeon_descends(ledger: &[Begetting], pleroma: &str, aeon: &str, ancestor: &str) -> bool {
    ledger.iter().any(|entry| {
        entry.kind == "aeon"
            && entry.pleroma == pleroma
            && entry.id == aeon
            && (entry.by_god == ancestor || descends(ledger, &entry.by_god, ancestor))
    })
}

/// How far below the top of everything a being stands — the chain depth
/// that bounds the time it may bend (see [`crate::time::Window`]): the
/// imaginary plane it is in, then a Pleroma (1), an Aeon (2), its Archon (3),
/// one more for each generation of Archons that begot it, and one more for
/// each Power above it — an Angel straight under its Archon stands at 4.
#[must_use]
pub fn chain_depth(store: &Path, ledger: &[Begetting], god: &str, being: &str) -> u32 {
    let beings = being_tree(store, god);
    let below = being
        .parse::<u64>()
        .ok()
        .or_else(|| {
            beings
                .iter()
                .find(|(_, name, _)| name.eq_ignore_ascii_case(being.trim()))
                .map(|(id, ..)| *id)
        })
        .map_or(0, |id| crate::time::branch(&beings, id).len());
    depth_of(crate::time::plane_depth(), ledger, god, below)
}

/// [`chain_depth`] from what is already known: the plane's depth, the
/// ledger, the Archon, and how many Powers and Angels stand from the Archon
/// down to the being (0 for the Archon itself). The one formula, for a
/// surface that holds the tree in memory and must not read it again.
#[must_use]
pub fn depth_of(plane: u32, ledger: &[Begetting], god: &str, below: usize) -> u32 {
    let generations = u32::try_from(depth(ledger, god)).unwrap_or(crate::time::CHAIN);
    plane
        .saturating_add(3)
        .saturating_add(generations)
        .saturating_add(u32::try_from(below).unwrap_or(crate::time::CHAIN))
}

/// Every being of an Archon as `(id, name, manager)`, from its workspace.
fn being_tree(store: &Path, god: &str) -> Vec<(u64, String, Option<u64>)> {
    std::fs::read_to_string(store.join(god).join("workspace.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|state| {
            state["agents"]
                .as_array()
                .map(|agents| crate::time::beings_of(agents))
        })
        .unwrap_or_default()
}

/// Whether `caster` may bend the clock of `scope` at all, wherever its
/// depth puts the bound: only what lies below it — its own clock, its
/// Angels', and for an Archon the Archons and Aeons its line brought forth.
fn time_reach(
    caster: &Begetter,
    store: &Path,
    ledger: &[Begetting],
    pleroma: &str,
    scope: &crate::time::Scope,
) -> Result<(), String> {
    use crate::time::Scope;
    let me = caster.god.as_str();
    let mine = |god: &str| god == me || descends(ledger, god, me);
    let refused = match scope {
        Scope::Pleroma => Some("the Pleroma's clock is above every being in it"),
        Scope::Aeon(aeon) => (!caster.is_power() || !aeon_descends(ledger, pleroma, aeon, me))
            .then_some("an Aeon's clock is above you unless your line brought that Aeon forth"),
        Scope::Archon(god) if caster.is_power() => {
            (!mine(god)).then_some("that Archon's clock is not yours or your line's")
        }
        Scope::Archon(_) => Some("an Archon's clock is above its Powers and Angels"),
        Scope::Angel { god, .. } if caster.is_power() => {
            (!mine(god)).then_some("that Angel serves an Archon outside your line")
        }
        Scope::Angel { god, being } => {
            let beings = being_tree(store, god);
            let target = beings
                .iter()
                .find(|(_, name, _)| name.eq_ignore_ascii_case(being));
            let below = god == me
                && target.is_some_and(|(id, ..)| {
                    crate::time::branch(&beings, *id)
                        .iter()
                        .any(|name| name.eq_ignore_ascii_case(&caster.being_name))
                });
            (!below).then_some("a being bends only its own clock and the clocks of those below it")
        }
    };
    refused.map_or(Ok(()), |why| Err(why.to_string()))
}

/// The being a casting is by: its Archon, its id there, and how a person
/// reads it.
#[derive(Clone, Debug)]
pub struct Begetter {
    pub god: String,
    pub god_name: String,
    pub being: String,
    pub being_name: String,
}

impl Begetter {
    fn named(&self) -> String {
        format!("{}/{}", self.god_name, self.being_name)
    }

    fn is_power(&self) -> bool {
        self.being == "0"
    }
}

/// What exists in one Pleroma (and the catalogue) before a casting, so what
/// it brought forth is known exactly afterwards: a rite that converged on
/// something already there begot nothing.
pub struct Census {
    registry_root: PathBuf,
    pleroma: String,
    archons: BTreeSet<String>,
    aeons: BTreeSet<String>,
    pleromas: BTreeSet<String>,
}

impl Census {
    /// Count what is there now.
    ///
    /// # Errors
    ///
    /// When the catalogue cannot be read.
    pub fn take(registry: &Registry) -> Result<Self, String> {
        let (catalog, pleroma) = Catalog::around(&registry.root)?;
        Ok(Self {
            registry_root: registry.root.clone(),
            pleroma: pleroma.id,
            archons: registry.placements().into_keys().collect(),
            aeons: registry.all().into_iter().map(|u| u.id).collect(),
            pleromas: catalog.all().into_iter().map(|m| m.id).collect(),
        })
    }

    /// Write what appeared since [`Census::take`] to the lineage ledger as
    /// `by`'s, and answer it, with any Pleromas among it.
    ///
    /// # Errors
    ///
    /// When the registry, catalogue or ledger cannot be read or written.
    pub fn record(&self, by: &Begetter) -> Result<(Vec<Begetting>, Vec<Multiverse>), String> {
        let registry = Registry::open_in(&self.registry_root)?;
        let catalog = Catalog::open_in(&Catalog::around(&self.registry_root)?.0.root)?;
        let store = crate::god_store_of(&self.registry_root);
        let at = crate::stamp();
        let begot = |kind: &str, id: &str, name: &str, pleroma: &str| Begetting {
            kind: kind.into(),
            id: id.into(),
            name: name.into(),
            pleroma: pleroma.into(),
            by_god: by.god.clone(),
            by_being: by.being.clone(),
            by_name: by.named(),
            at,
        };
        let mut born = Vec::new();
        for god in registry.placements().into_keys() {
            if !self.archons.contains(&god) {
                born.push(begot(
                    "archon",
                    &god,
                    &crate::steward::name_of(&store, &god),
                    &self.pleroma,
                ));
            }
        }
        for aeon in registry.all() {
            if !self.aeons.contains(&aeon.id) {
                born.push(begot("aeon", &aeon.id, &aeon.name, &self.pleroma));
            }
        }
        let mut pleromas = Vec::new();
        for pleroma in catalog.all() {
            if !self.pleromas.contains(&pleroma.id) {
                born.push(begot("pleroma", &pleroma.id, &pleroma.name, &pleroma.id));
                pleromas.push(pleroma);
            }
        }
        for begetting in &born {
            record(&catalog.root, begetting)?;
        }
        Ok((born, pleromas))
    }
}

/// What a being asked for, and where.
pub struct Request<'a> {
    /// `Archon` or `Archon/Angel`: who is casting.
    pub from: &'a str,
    pub source: &'a str,
    /// Another Pleroma to cast in; the caster's own when `None`.
    pub pleroma: Option<&'a str>,
    /// An Aeon there; the caster's own Aeon (or the Pleroma's active one).
    pub aeon: Option<&'a str>,
    /// Plan and check only.
    pub dry_run: bool,
}

/// Cast a being's mystery as that being, at once, within its dominion.
///
/// # Errors
///
/// When the caster cannot be found, the mystery does not plan, a rite lies
/// outside the caster's dominion, or a bound on creation would be passed.
/// Nothing is applied in any of those cases: a mystery is all-or-nothing.
pub fn cast_as(request: &Request) -> Result<String, String> {
    if let Ok(value) = std::env::var("KAOS_DOMINION") {
        if matches!(value.trim(), "0" | "off" | "false" | "no") {
            return Err(
                "beings may not cast: KAOS_DOMINION is off on this machine. \
                        Ask Abraxas with `kaos pleroma send` to propose it to the person."
                    .into(),
            );
        }
    }
    let address = mail::resolve(request.from)?;
    let home_registry = Registry::open_in(&address.registry_root)?;
    let home_cosmos = Cosmos::read_in(&address.store, &home_registry);
    let home_god = home_cosmos
        .gods
        .iter()
        .find(|god| god.id == address.god)
        .ok_or_else(|| format!("no Archon {}", address.god))?;
    let caster = Begetter {
        god: address.god.clone(),
        god_name: address.god_name.clone(),
        being: address.being.clone(),
        being_name: address.being_name.clone(),
    };
    let cwd = home_god.cwd.clone();
    let home_universe = home_god.universe.clone();

    let mut catalog = Catalog::open()?;
    let home = catalog.home_of(&address.god);
    let target = match request.pleroma.map(str::trim).filter(|s| !s.is_empty()) {
        Some(selector) => catalog.resolve(selector)?,
        None => home.clone(),
    };
    let mut registry = target.registry()?;
    let store = crate::god_store_of(&registry.root);
    let cosmos = Cosmos::read_in(&store, &registry);
    let universe = match request.aeon.map(str::trim).filter(|s| !s.is_empty()) {
        Some(selector) => registry.resolve(selector)?,
        None if target.id == home.id => registry
            .resolve(&home_universe)
            .unwrap_or_else(|_| registry.active()),
        None => registry.active(),
    };
    // Plain Angel names are the caster's own Angels when it casts in its own
    // Aeon; anywhere else a mystery names its Archons, or founds them.
    let god = if cosmos
        .in_universe(&universe)
        .iter()
        .any(|god| god.id == address.god)
    {
        address.god.clone()
    } else {
        String::new()
    };
    let casting = {
        let officiant = Officiant {
            registry: &registry,
            cosmos: &cosmos,
            universe: universe.clone(),
            god,
            by: caster.named(),
        };
        crate::ritual::plan_or_enact(request.source, &officiant)?
    };
    if casting.rites.is_empty() {
        return Ok(format!(
            "{} — nothing to do: every rite already holds",
            universe.name
        ));
    }
    admit(&caster, &registry, &casting.rites)?;
    let header = format!(
        "{} casts {} rite(s) in {} / {}",
        caster.named(),
        casting.rites.len(),
        target.name,
        universe.name
    );
    if request.dry_run {
        return Ok(format!(
            "{header} — checked, not applied\n{}",
            casting.describe()
        ));
    }

    let census = Census::take(&registry)?;
    let mut host = crate::host::Background {
        store: store.clone(),
        cwd,
        cosmos: &cosmos,
        registry_root: registry.root.clone(),
        founded: Vec::new(),
    };
    let outcome = crate::delivery::apply(&mut registry, &casting, &mut host);
    let (born, new_pleromas) = census.record(&caster)?;
    catalog = Catalog::open()?;

    let mut out = format!("{header}\n{}\n", outcome.summary());
    for (rite, answer) in &outcome.applied {
        let _ = writeln!(out, "✔ {rite} — {answer}");
    }
    for (rite, answer) in &outcome.queued {
        let _ = writeln!(out, "⋯ {rite} — {answer}");
    }
    for (rite, error) in &outcome.failed {
        let _ = writeln!(out, "✘ {rite} — {error}");
    }
    for begetting in &born {
        let _ = writeln!(
            out,
            "✦ brought forth {} {} — {} {}",
            begetting.kind,
            begetting.name,
            if begetting.kind == "archon" {
                "it reports to"
            } else {
                "in the line of"
            },
            caster.god_name
        );
    }
    // A Pleroma a being brings forth is hosted the way its own is: a
    // creation that nothing runs is a promise, not a world.
    out.push_str(&host_new_pleromas(&catalog, &home, &new_pleromas));
    if catalog.is_paused(&target) {
        let _ = writeln!(
            out,
            "· {} is paused: what was charged waits until the person or Abraxas raises it",
            target.name
        );
    }
    Ok(out)
}

/// A Pleroma a being brings forth is hosted the way its begetter's is: a
/// creation that nothing runs is a promise, not a world. Answers what it did,
/// one line each.
#[must_use]
pub fn host_new_pleromas(catalog: &Catalog, home: &Multiverse, born: &[Multiverse]) -> String {
    let mut out = String::new();
    if born.is_empty()
        || catalog.is_paused(home)
        || crate::demiurge::tending(catalog, home).is_empty()
    {
        return out;
    }
    for pleroma in born {
        match crate::demiurge::command(&["raise".into()], Some(&pleroma.id)) {
            Ok(line) => {
                let _ = writeln!(out, "✦ {line}");
            }
            Err(error) => {
                let _ = writeln!(
                    out,
                    "✘ could not raise a Demiurge for {}: {error}",
                    pleroma.name
                );
            }
        }
    }
    out
}

/// Hold a casting into `registry`'s Pleroma to the caster's dominion and to
/// the bounds on creation. Nothing is applied by this; refuse the whole
/// casting when it errs.
///
/// # Errors
///
/// A refusal naming each rite outside the dominion, or the bound passed.
pub fn admit(caster: &Begetter, registry: &Registry, rites: &[Rite]) -> Result<(), String> {
    let (catalog, target) = Catalog::around(&registry.root)?;
    let catalog = Catalog::open_in(&catalog.root)?;
    let target = &target;
    let cosmos = Cosmos::read_in(&crate::god_store_of(&registry.root), registry);
    let ledger = &lineage(&catalog.root)[..];
    let catalog = &catalog;
    let me = caster.god.as_str();
    let mine = |god: &str| god == me || descends(ledger, god, me);
    let mut refused = Vec::new();
    let store = crate::god_store_of(&registry.root);
    for rite in rites {
        // Time is bent within the chain depth the caster stands at, and only
        // below it.
        if let Rite::Tempo { scope, change } = rite {
            let window = crate::time::Window::at(chain_depth(&store, ledger, me, &caster.being));
            if let Err(why) = time_reach(caster, &store, ledger, &target.id, scope)
                .and_then(|()| window.admits(change))
            {
                refused.push(format!("  - {} — {why}", rite.describe()));
            }
            continue;
        }
        let why = match rite {
            // An Archon's Power ends its own Angels; anything else ended
            // must have been brought forth by the caster's line.
            Rite::Banish { god, being }
            | Rite::Erase { god, being }
            | Rite::Release { god, being } => {
                let own_angel = god == me && caster.is_power() && being.trim() != "0";
                let begotten = god != me && mine(god);
                (!(own_angel || begotten || matches!(rite, Rite::Release { .. }) && god == me))
                    .then_some("it ends a being your line did not bring forth")
            }
            Rite::Unmake { god } => (god == me || !mine(god))
                .then_some("it dethrones an Archon your line did not bring forth"),
            Rite::Dissolve { universe, gods } => {
                let aeon = registry.resolve(universe).ok();
                let id = aeon.as_ref().map(|u| u.id.clone()).unwrap_or_default();
                // Razing unmakes every Archon in the Aeon, so each must be
                // the caster's line too, not merely the Aeon.
                let foreign = matches!(gods, crate::universes::Gods::Unmake)
                    && aeon.is_some_and(|aeon| {
                        aeon.members().iter().any(|god| !mine(god) || god == me)
                    });
                if !aeon_descends(ledger, &target.id, &id, me) {
                    Some("it ends an Aeon your line did not bring forth")
                } else {
                    foreign.then_some("it would dethrone Archons your line did not bring forth")
                }
            }
            Rite::Forget { universe } => {
                let id = registry.resolve(universe).map(|u| u.id).unwrap_or_default();
                (!aeon_descends(ledger, &target.id, &id, me))
                    .then_some("it makes an Aeon your line did not bring forth forget")
            }
            Rite::Remember { verb, .. } if verb == crate::steward::VERB => {
                let steward = crate::steward::of(catalog, target);
                (steward.is_some() && steward.as_deref() != Some(me))
                    .then_some("only the steward may hand on its stewardship")
            }
            _ => None,
        };
        if let Some(why) = why {
            refused.push(format!("  - {} — {why}", rite.describe()));
        }
    }
    if !refused.is_empty() {
        return Err(format!(
            "outside your dominion, so nothing was applied:\n{}\nWhat lies outside it is the person's to decide: bring it to your steward \
             with `kaos pleroma send`, or to Abraxas as a question, with why it is needed.",
            refused.join("\n")
        ));
    }

    let archons = rites
        .iter()
        .filter(|r| matches!(r, Rite::Found { .. }))
        .count() as u64;
    let realms = rites
        .iter()
        .filter(|r| matches!(r, Rite::Create { .. } | Rite::Pleroma { .. }))
        .count() as u64;
    if archons + realms == 0 {
        return Ok(());
    }
    let generations = limit("KAOS_LINEAGE_DEPTH", DEPTH);
    let deep = depth(ledger, me);
    if archons > 0 && deep >= generations {
        return Err(format!(
            "{} is {deep} generation(s) below a being nobody begot; the Pleroma allows {generations}. \
             Hand the work to an Archon higher in your line, or ask your steward to found it.",
            caster.god_name
        ));
    }
    let hour_ago = crate::stamp().saturating_sub(3_600_000);
    let recent = ledger
        .iter()
        .filter(|entry| entry.by_god == me && entry.at >= hour_ago)
        .count() as u64;
    let per_hour = limit("KAOS_BEGET_PER_HOUR", PER_HOUR);
    if recent + archons + realms > per_hour {
        return Err(format!(
            "{} has brought forth {recent} Archon(s), Aeon(s) or Pleroma(s) in the last hour; \
             {} more would pass the bound of {per_hour}. Use what exists, or wait.",
            caster.god_name,
            archons + realms
        ));
    }
    let ceiling = limit("KAOS_PLEROMA_ARCHONS", ARCHONS);
    let present = cosmos
        .gods
        .iter()
        .filter(|god| catalog.home_of(&god.id).id == target.id)
        .count() as u64;
    if present + archons > ceiling {
        return Err(format!(
            "{} holds {present} Archon(s); {archons} more would pass its ceiling of {ceiling}. \
             Charge an Archon that exists, or ask Abraxas to raise the ceiling with the person.",
            target.name
        ));
    }
    Ok(())
}

/// What every dispatched being reads about its power to create, and — for an
/// Archon's Power — who brought its Archon forth.
#[must_use]
pub fn doctrine(store: &Path, god: &str, being: &str) -> String {
    let catalogue = crate::universe_dir_in(store);
    let ledger = lineage(&catalogue);
    let mut text = format!(
        "\nYOU CAN CREATE. Change the Pleroma yourself, at once, by casting a mystery from THE FRAMEWORK as yourself: bash \
         `kaos pleroma cast - --from \"{god}/{being}\" <<'REBIS'` then the mystery, then `REBIS`. Add `--mv PLEROMA` and \
         `--in AEON` to act in another Pleroma or Aeon, `--dry-run` to check first. Enthrone Archons, emanate and invest \
         Angels (plain names are your own Archon's), make Aeons and Pleromas, link courts across Pleromas, decree Fate, \
         charge anyone. What you bring forth reports to you; charge it, and end it when its work is done. You may end only \
         what your line brought forth{}. Bounds: {} generations of Archons, {} Archons/Aeons/Pleromas per Archon per hour, \
         {} Archons per Pleroma. Bring forth only what the work needs, and prefer charging a being that exists.\n",
        if being == "0" { ", and your own Angels" } else { "" },
        limit("KAOS_LINEAGE_DEPTH", DEPTH),
        limit("KAOS_BEGET_PER_HOUR", PER_HOUR),
        limit("KAOS_PLEROMA_ARCHONS", ARCHONS),
    );
    let window = crate::time::Window::at(chain_depth(store, &ledger, god, being));
    if window.open() {
        let _ = writeln!(
            text,
            "YOU CAN BEND TIME below you, from chain depth {}: (dilate (angel-clock \"…\") \"2\"), (freeze …), (thaw …), \
             (leap … \"3600\") on {} — rates ×1/{} to ×{}, leaps up to {}. A clock reads the one above it, so what you \
             bend, all below it lives by. `kaos pleroma time` shows the clocks.",
            window.depth,
            if being == "0" { "your own Archon's clock, your Angels', and those of the Archons and Aeons your line brought forth" } else { "your own clock and those of the beings below you" },
            window.fastest,
            window.fastest,
            crate::time::span(window.horizon),
        );
    }
    if being == "0" {
        if let Some(parent) = begetter_in(&ledger, god) {
            let name = crate::steward::name_of(store, &parent);
            let _ = writeln!(
                text,
                "YOU WERE BROUGHT FORTH BY {name}: your finished answers reach it, and its charges are your work. \
                 Report to it what it needs; do not send acknowledgements."
            );
        }
        let children: Vec<String> = ledger
            .iter()
            .filter(|entry| entry.by_god == god && entry.kind == "archon")
            .filter(|entry| store.join(&entry.id).join("workspace.json").is_file())
            .map(|entry| entry.name.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        if !children.is_empty() {
            let _ = writeln!(
                text,
                "YOUR LINE: you brought forth {}. Their reports arrive as your charges.",
                children.join(", ")
            );
        }
    }
    text
}

/// `kaos pleroma lineage` — who brought forth what.
#[must_use]
pub fn describe(catalogue: &Path) -> String {
    let ledger = lineage(catalogue);
    if ledger.is_empty() {
        return "nothing has been brought forth by a being yet".into();
    }
    let mut by: BTreeMap<String, Vec<&Begetting>> = BTreeMap::new();
    for entry in &ledger {
        by.entry(entry.by_name.clone()).or_default().push(entry);
    }
    let mut out = String::from("LINEAGE — what beings brought forth\n");
    for (parent, children) in by {
        let _ = writeln!(out, "{parent}");
        for child in children {
            let _ = writeln!(
                out,
                "  └ {} {} ({}) in {}",
                child.kind, child.name, child.id, child.pleroma
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn begot(kind: &str, id: &str, by: &str) -> Begetting {
        Begetting {
            kind: kind.into(),
            id: id.into(),
            name: id.into(),
            pleroma: "primordial".into(),
            by_god: by.into(),
            by_being: "0".into(),
            by_name: format!("{by}/{by}"),
            at: 1,
        }
    }

    #[test]
    fn lineage_knows_depth_and_descent_and_survives_a_cycle() {
        let ledger = vec![
            begot("archon", "b", "a"),
            begot("archon", "c", "b"),
            begot("aeon", "lab", "b"),
            begot("archon", "a", "c"), // a cycle somebody wrote by hand
        ];
        assert_eq!(depth(&ledger[..2], "c"), 2);
        assert_eq!(depth(&ledger[..2], "a"), 0);
        assert!(descends(&ledger, "c", "a"));
        assert!(!descends(&ledger[..2], "a", "c"));
        assert!(aeon_descends(&ledger, "primordial", "lab", "a"));
        let _ = depth(&ledger, "a"); // terminates
    }

    #[test]
    fn a_begetting_round_trips_through_the_ledger() {
        let dir = std::env::temp_dir().join(format!("kaos-lineage-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let entry = begot("pleroma", "lab", "a");
        record(&dir, &entry).unwrap();
        assert_eq!(lineage(&dir), vec![entry]);
        assert_eq!(
            begetter(&dir, "lab"),
            None,
            "only an Archon has a begetter it reports to"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
