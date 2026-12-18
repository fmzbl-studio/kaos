//! The Logos: the whole Pleroma, spoken as one Rebis program.
//!
//! Everything a Pleroma is — its Aeons and the syzygies between them, the
//! Fates they decree, every Archon with its Powers, Angels, watches, yokes and
//! minds, every program an Angel is animated by, every genesis and every
//! ritual — is written here as the Rebis that brings it forth, in the words of
//! the framework (`(# pleroma)`). Nothing is kept beside it: the Logos is
//! spoken from the store, so it is exactly what is there.
//!
//! It is alive. The Demiurge speaks it again on every pass and so does a window
//! watching the Pleroma; whenever it came out different, the new text is kept
//! as the next **generation**, with what changed and why. The programs inside
//! it evolve too — a genesis enthrones, a program Angel is rewritten by
//! [`crate::theurgy::evolve`] once its performances show how it could do
//! better — and each of those changes is one more generation of one program.
//!
//! The Logos plans: it is a mystery in the framework's own words, so it is
//! type-checked like any other and, cast into an empty Pleroma, it would
//! bring forth this one. What lives rather than happens once — a genesis, a
//! ritual — is declared with `pleroma/logos`, which a plan holds rather than
//! casts: the Demiurge is what performs those.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::cosmos::{Being, Cosmos, God};
use crate::universes::{Registry, Universe};

/// How many generations a Pleroma keeps. Older ones are let go of, the log
/// line with them; the count keeps rising.
pub const KEPT: usize = 256;

/// What a part of the Logos is.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Kind {
    Aeon,
    Syzygy,
    Fate,
    Archon,
    Angel,
    Program,
    Inscription,
    Genesis,
    Ritual,
    Time,
}

impl Kind {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Aeon => "Aeon",
            Self::Syzygy => "Syzygy",
            Self::Fate => "Fate",
            Self::Archon => "Archon",
            Self::Angel => "Angel",
            Self::Program => "Program",
            Self::Inscription => "Inscription",
            Self::Genesis => "Genesis",
            Self::Ritual => "Ritual",
            Self::Time => "Time",
        }
    }

    /// Whether this part runs rather than only exists: a program the
    /// Demiurge performs, as against a thing it keeps.
    #[must_use]
    pub const fn lives(self) -> bool {
        matches!(self, Self::Program | Self::Genesis | Self::Ritual)
    }
}

/// One part of the Logos: what it is, whose it is, and its lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub kind: Kind,
    /// "Aeon/Archon/Angel" as far down as it goes.
    pub path: String,
    /// The first and one-past-last line of the part in [`Logos::source`].
    pub lines: (usize, usize),
    /// The part's own text, which is what a change to it is judged by.
    pub text: String,
}

impl Part {
    /// What a generation calls it: "Angel Origin/Ledger/Scribe".
    #[must_use]
    pub fn key(&self) -> String {
        format!("{} {}", self.kind.label(), self.path)
    }
}

/// The spoken Pleroma.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Logos {
    pub source: String,
    pub parts: Vec<Part>,
}

impl Logos {
    /// A short fingerprint of the text, which is what a generation is.
    #[must_use]
    pub fn hash(&self) -> String {
        hash(&self.source)
    }

    /// How many of each kind, for the census line. An Angel spoken in
    /// several lines — brought forth, ensouled, set on watch — is one Angel.
    #[must_use]
    pub fn census(&self) -> BTreeMap<Kind, usize> {
        let mut census = BTreeMap::new();
        for part in self.distinct() {
            *census.entry(part.kind).or_insert(0) += 1;
        }
        census
    }

    /// Each thing once, at the first line that speaks of it.
    #[must_use]
    pub fn distinct(&self) -> Vec<&Part> {
        let mut seen = BTreeSet::new();
        self.parts
            .iter()
            .filter(|part| seen.insert(part.key()))
            .collect()
    }
}

/// FNV-1a over the text, as hex.
fn hash(text: &str) -> String {
    let value = text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    format!("{value:016x}")
}

/// A Rebis prompt literal.
#[must_use]
pub fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.trim().chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => {}
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

/// A program as quoted syntax, indented under `pad`: what `animate`,
/// `inscribe` and the declarations take. Several top-level forms are
/// grouped so they stay one argument; anything that is not Rebis is kept as a
/// prompt, so the Logos still parses and nothing is lost.
fn program(source: &str, pad: &str) -> String {
    // Line comments cannot be kept inside one line of the Logos without
    // swallowing what follows them, so a program keeps its own lines.
    let source = source.trim();
    if rebis_lang::parse(source).is_err() {
        return quoted(source);
    }
    let body: Vec<&str> = source.lines().collect();
    let single = source.starts_with('(') && balanced_once(source);
    let mut out = String::from(if single { "'" } else { "'(" });
    for (at, line) in body.iter().enumerate() {
        if at > 0 {
            out.push('\n');
            out.push_str(pad);
            if !single {
                out.push(' ');
            }
        }
        out.push_str(line.trim_end());
    }
    if !single {
        out.push(')');
    }
    out
}

/// Whether `source` is exactly one parenthesised form (comments and strings
/// honoured), so it can be quoted as it is.
fn balanced_once(source: &str) -> bool {
    let mut depth = 0_i64;
    let mut closed_at = None;
    let mut chars = source.char_indices().peekable();
    let mut in_prompt = false;
    while let Some((at, ch)) = chars.next() {
        if in_prompt {
            match ch {
                '\\' => {
                    chars.next();
                }
                '"' => in_prompt = false,
                _ => {}
            }
            continue;
        }
        match ch {
            '"' => in_prompt = true,
            ';' => {
                for (_, c) in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            }
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 && closed_at.is_none() {
                    closed_at = Some(at);
                }
            }
            _ if closed_at.is_some() && !ch.is_whitespace() => return false,
            _ => {}
        }
    }
    depth == 0 && closed_at.is_some()
}

/// Writes the Logos, remembering where each part starts and ends.
struct Scribe {
    out: String,
    parts: Vec<Part>,
}

impl Scribe {
    fn line(&self) -> usize {
        self.out.matches('\n').count()
    }

    fn comment(&mut self, text: &str) {
        for line in text.lines() {
            let _ = writeln!(self.out, "; {line}");
        }
    }

    fn part(&mut self, kind: Kind, path: &str, text: &str) {
        let from = self.line();
        self.out.push_str(text);
        if !text.ends_with('\n') {
            self.out.push('\n');
        }
        self.parts.push(Part {
            kind,
            path: path.to_string(),
            lines: (from, self.line()),
            text: text.to_string(),
        });
    }
}

/// Whether a host on this machine tends a Pleroma under `registry_root`,
/// judged against the hosts in `running` — a snapshot of
/// [`crate::host::running`] — rather than by scanning the process table
/// again. `speak` runs per Pleroma per pass and asks this twice; one scan per
/// pass keeps an idle pass cheap (a machine-wide scan costs 30–200 ms).
#[must_use]
pub fn host_tends(running: &[kaos_core::processes::Record], registry_root: &Path) -> bool {
    let root = crate::root::Root::for_registry(registry_root);
    running.iter().any(|record| {
        let named = record.argv.iter().any(|a| a == "--root");
        if named {
            crate::host::root_of(&record.argv) == root
        } else {
            root == crate::root::Root::active()
        }
    })
}

/// Speak the Pleroma `name` — its registry and the Gods in it — as Rebis.
/// `running` is the caller's snapshot of [`crate::host::running`]; pass
/// [`crate::host::running`] itself when there is no snapshot at hand.
#[must_use]
pub fn speak(
    name: &str,
    registry: &Registry,
    cosmos: &Cosmos,
    running: &[kaos_core::processes::Record],
) -> Logos {
    let mut scribe = Scribe {
        out: String::new(),
        parts: Vec::new(),
    };
    scribe.comment(&format!(
        "The Logos of {name}: this Pleroma, as the Rebis that brings it forth.\n\
         Spoken from the store by the Demiurge on every pass; every change is a\n\
         generation. Programs marked `lives` are performed, not only kept."
    ));
    scribe.out.push_str("(# pleroma)\n(# pleroma/logos)\n(\n");
    let universes = registry.all();
    let names: BTreeMap<String, String> = universes
        .iter()
        .map(|u| (u.id.clone(), u.name.clone()))
        .collect();
    for universe in &universes {
        speak_aeon(&mut scribe, registry, cosmos, universe, &names);
    }
    // Syzygies after every Aeon they pair: cast into an empty Pleroma, a
    // syzygy can only name Aeons that already stand.
    let mut syzygies = Vec::new();
    for universe in &universes {
        for (to, flows) in registry.bonds_from(&universe.id) {
            let other = names.get(&to).cloned().unwrap_or(to);
            let flows: Vec<&str> = flows.iter().map(|flow| flow.label()).collect();
            syzygies.push((universe.name.clone(), other, flows.join(",")));
        }
    }
    if !syzygies.is_empty() {
        scribe
            .out
            .push_str("\n  ; ── syzygies ─────────────────────────────────────────────────────\n");
        for (from, to, flows) in syzygies {
            scribe.part(
                Kind::Syzygy,
                &format!("{from}→{to}"),
                &format!(
                    "  (syzygy {} {} {})",
                    quoted(&from),
                    quoted(&to),
                    quoted(&flows)
                ),
            );
        }
    }
    speak_time(&mut scribe, registry, cosmos, &names);
    // The generators are patterns of what they generate: the Demiurge that
    // keeps this world turning, and Abraxas's standing work in it. Cast, the
    // pattern raises its own host and gives its mind its work back. Authority
    // is never spoken: a grant of sovereignty is a person's, not a pattern's.
    let standing = abraxas_standing(&crate::root::Root::for_registry(&registry.root).sessions());
    if host_tends(running, &registry.root) || !standing.is_empty() {
        scribe.out.push_str(
            "\n  ; ── the generators: what keeps this world turning, and the mind in it\n",
        );
        if host_tends(running, &registry.root) {
            scribe.out.push_str("  (demiurge)\n");
        }
        for (every, task) in standing {
            let _ = writeln!(
                scribe.out,
                "  (abraxas-every {} {})",
                quoted(&every.to_string()),
                quoted(&task)
            );
        }
    }
    // The process that generates the pattern is one of its patterns: the
    // Logos ends with the act that speaks it, so a world cast from it speaks
    // itself, and speaking that world gives this text back — a fixed point.
    scribe.out.push_str(
        "\n  ; ── the pattern speaks itself ────────────────────────────────────\n  (breathe)\n",
    );
    scribe.out.push_str(")\n");
    Logos {
        source: scribe.out,
        parts: scribe.parts,
    }
}

/// Each part of the chain that keeps its own time, as the rites that bend it
/// so: the rate it runs at, and whether it stands frozen. What a clock has
/// already lived — its leaps, its lead — is history, not pattern, and is not
/// spoken; cast, the pattern bends a new world's clocks the same way.
fn speak_time(
    scribe: &mut Scribe,
    registry: &Registry,
    cosmos: &Cosmos,
    names: &BTreeMap<String, String>,
) {
    use crate::time::Scope;
    let time = crate::time::Time::of(&registry.root);
    let placements = registry.placements();
    let god_named = |id: &str| {
        cosmos
            .gods
            .iter()
            .find(|god| god.id == id)
            .map(|god| god.name.clone())
    };
    let mut lines = Vec::new();
    for (scope, clock) in time.clocks().filter(|(_, clock)| !clock.plain()) {
        let aeon_of = |god: &str| {
            placements
                .get(god)
                .and_then(|aeon| names.get(aeon))
                .cloned()
        };
        let (clock_of, path) = match scope {
            Scope::Pleroma => ("(pleroma-clock)".to_string(), "Pleroma".to_string()),
            Scope::Aeon(id) => {
                let Some(name) = names.get(id) else { continue };
                (format!("(aeon-clock {})", quoted(name)), name.clone())
            }
            Scope::Archon(god) => {
                let (Some(name), Some(aeon)) = (god_named(god), aeon_of(god)) else {
                    continue;
                };
                (
                    format!("(archon-clock {})", quoted(&name)),
                    format!("{aeon}/{name}"),
                )
            }
            Scope::Angel { god, being } => {
                let (Some(name), Some(aeon)) = (god_named(god), aeon_of(god)) else {
                    continue;
                };
                (
                    format!("(angel-clock {})", quoted(&format!("{name}/{being}"))),
                    format!("{aeon}/{name}/{being}"),
                )
            }
        };
        let mut text = String::new();
        if clock.rate() != crate::time::Rate::ONE {
            let _ = writeln!(
                text,
                "  (dilate {clock_of} {})",
                quoted(&clock.rate().label())
            );
        }
        if clock.frozen() {
            let _ = writeln!(text, "  (freeze {clock_of})");
        }
        lines.push((path, text));
    }
    if lines.is_empty() {
        return;
    }
    scribe
        .out
        .push_str("\n  ; ── time: each part of the chain that keeps its own ──────────────\n");
    for (path, text) in lines {
        scribe.part(Kind::Time, &path, &text);
    }
}

fn speak_aeon(
    scribe: &mut Scribe,
    _registry: &Registry,
    cosmos: &Cosmos,
    universe: &Universe,
    names: &BTreeMap<String, String>,
) {
    let aeon = &universe.name;
    let _ = writeln!(
        scribe.out,
        "\n  ; ── Aeon {aeon} {}",
        "─".repeat(60_usize.saturating_sub(aeon.chars().count()))
    );
    scribe.part(Kind::Aeon, aeon, &format!("  (aeon {})", quoted(aeon)));
    let _ = names;
    let fates = crate::law::read(universe);
    for fate in fates.iter().filter(|fate| fate.god.is_empty()) {
        scribe.part(
            Kind::Fate,
            &format!("{aeon}/{}", fate.name),
            &format!(
                "  (in-aeon {} {} {})",
                quoted(aeon),
                quoted(&fate.name),
                quoted(&fate.text)
            ),
        );
    }
    let mut gods: Vec<&God> = cosmos.in_universe(universe);
    gods.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
    for god in gods {
        speak_archon(scribe, universe, god, &fates);
    }
    if let Some(genesis) = crate::library::genesis(universe) {
        let _ = writeln!(
            scribe.out,
            "  ; lives · the genesis of {aeon}, evaluated by the Demiurge every {}s",
            crate::host::GENESIS_EVERY
        );
        scribe.part(
            Kind::Genesis,
            aeon,
            &format!(
                "  (genesis-of {}\n    {})",
                quoted(aeon),
                program(&genesis, "    ")
            ),
        );
    }
    for (ritual, path) in crate::library::written(universe) {
        let Ok(source) = std::fs::read_to_string(&path) else {
            continue;
        };
        scribe.part(
            Kind::Ritual,
            &format!("{aeon}/{ritual}"),
            &format!(
                "  (ritual-of {} {}\n    {})",
                quoted(aeon),
                quoted(&ritual),
                program(&source, "    ")
            ),
        );
    }
}

/// The programs a God has inscribed: `(title, explanation, source)`, from its
/// workspace, newest revision of each.
fn inscriptions(god: &God) -> Vec<(String, String, String)> {
    // The full workspace carries append-only control/message history and may
    // be tens of megabytes. Cosmos maintains an exact, freshness-checked
    // projection with the complete current programs; Logos needs only that.
    let Some(state) = crate::cosmos::read_projection(&god.root) else {
        return Vec::new();
    };
    state["programs"]
        .as_array()
        .map(|programs| {
            programs
                .iter()
                .filter_map(|program| {
                    let last = program["revisions"].as_array()?.last()?;
                    Some((
                        last["title"].as_str()?.to_string(),
                        last["explanation"].as_str().unwrap_or_default().to_string(),
                        last["source"].as_str()?.to_string(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn speak_archon(scribe: &mut Scribe, universe: &Universe, god: &God, fates: &[crate::Law]) {
    let aeon = &universe.name;
    let archon = format!("{aeon}/{}", god.name);
    let objective = god
        .beings
        .iter()
        .find(|being| being.id == 0)
        .map(|being| being.task.clone())
        .unwrap_or_default();
    let head = format!(
        "  (in-archon (enthrone-in {} {} {})\n    (",
        quoted(aeon),
        quoted(&god.name),
        quoted(&objective)
    );
    let from = scribe.line();
    let mut body: Vec<(Kind, String, String)> = Vec::new();
    let by_id: BTreeMap<u64, &Being> = god.beings.iter().map(|b| (b.id, b)).collect();
    let lord = |being: &Being| -> Option<String> {
        being
            .manager
            .filter(|id| *id != 0)
            .and_then(|id| by_id.get(&id))
            .map(|lord| lord.name.clone())
    };
    let god_model = by_id.get(&0).map(|b| b.model.clone()).unwrap_or_default();
    if !god_model.trim().is_empty() {
        body.push((
            Kind::Archon,
            archon.clone(),
            format!("(ensoul \".\" {})", quoted(&god_model)),
        ));
    }
    for fate in fates.iter().filter(|fate| fate.god == god.id) {
        body.push((
            Kind::Fate,
            format!("{archon}/{}", fate.name),
            format!("(ordain {} {})", quoted(&fate.name), quoted(&fate.text)),
        ));
    }
    // Lords before the beings under them, so every name a line uses has
    // already been brought forth.
    let mut order: Vec<&Being> = Vec::new();
    let mut placed: BTreeSet<u64> = BTreeSet::from([0]);
    let mut left: Vec<&Being> = god.beings.iter().filter(|b| b.id != 0).collect();
    while !left.is_empty() {
        let before = left.len();
        left.retain(|being| {
            let ready = being
                .manager
                .is_none_or(|m| placed.contains(&m) || !by_id.contains_key(&m));
            if ready {
                placed.insert(being.id);
                order.push(being);
            }
            !ready
        });
        if left.len() == before {
            order.append(&mut left);
        }
    }
    for being in order {
        let path = format!("{archon}/{}", being.name);
        let name = quoted(&being.name);
        let line = match (being.role.as_str(), lord(being)) {
            ("program", _) => {
                let evolved = crate::theurgy::evolved(&god.root, &being.name);
                let source = evolved
                    .as_ref()
                    .map_or(being.task.as_str(), |e| e.program.as_str());
                let mark = evolved.as_ref().map_or(String::new(), |e| {
                    format!(
                        "; lives · generation {} of its program\n      ",
                        e.generation
                    )
                });
                body.push((
                    Kind::Program,
                    path.clone(),
                    format!(
                        "{mark}(animate {name}\n        {})",
                        program(source, "        ")
                    ),
                ));
                None
            }
            ("manager", None) => Some(format!("(invest {name} {})", quoted(&being.task))),
            ("manager", Some(lord)) => Some(format!(
                "(invest-under {} {name} {})",
                quoted(&lord),
                quoted(&being.task)
            )),
            (_, None) => Some(format!("(emanate {name} {})", quoted(&being.task))),
            (_, Some(lord)) => Some(format!(
                "(emanate-under {} {name} {})",
                quoted(&lord),
                quoted(&being.task)
            )),
        };
        if let Some(line) = line {
            body.push((Kind::Angel, path.clone(), line));
        }
        if !being.model.trim().is_empty() && being.model != god_model {
            body.push((
                Kind::Angel,
                path.clone(),
                format!("(ensoul {name} {})", quoted(&being.model)),
            ));
        }
        if let Some(vigil) = &being.vigil {
            body.push((
                Kind::Angel,
                path.clone(),
                format!(
                    "(set-watch {name} {} {})",
                    quoted(&vigil.every.to_string()),
                    quoted(&vigil.charge)
                ),
            ));
        }
    }
    for (a, b) in &god.links {
        let (Some(a), Some(b)) = (by_id.get(a), by_id.get(b)) else {
            continue;
        };
        if a.id == 0 || b.id == 0 {
            continue;
        }
        body.push((
            Kind::Angel,
            format!("{archon}/{}", a.name),
            format!("(yoke {} {})", quoted(&a.name), quoted(&b.name)),
        ));
    }
    for (title, explanation, source) in inscriptions(god) {
        body.push((
            Kind::Inscription,
            format!("{archon}/{title}"),
            format!(
                "(inscribe {} {}\n        {})",
                quoted(&title),
                quoted(&explanation),
                program(&source, "        ")
            ),
        ));
    }
    // An Archon with no court is enthroned and nothing more: an empty body
    // would be an empty group, which plans nothing and refuses the Logos.
    if body.is_empty() {
        let alone = format!(
            "  (enthrone-in {} {} {})\n",
            quoted(aeon),
            quoted(&god.name),
            quoted(&objective)
        );
        scribe.out.push_str(&alone);
        scribe.parts.push(Part {
            kind: Kind::Archon,
            path: archon,
            lines: (from, scribe.line()),
            text: alone,
        });
        return;
    }
    // The Archon's own part is its whole sphere; the lines inside it are
    // parts of their own, so a change to one Angel reads as that Angel.
    scribe.out.push_str(&head);
    let mut inner = Vec::new();
    for (at, (kind, path, text)) in body.into_iter().enumerate() {
        if at > 0 {
            scribe.out.push_str("\n     ");
        }
        let start = scribe.line();
        scribe.out.push_str(&text);
        inner.push(Part {
            kind,
            path,
            lines: (start, scribe.line() + 1),
            text,
        });
    }
    scribe.out.push_str("))\n");
    scribe.parts.push(Part {
        kind: Kind::Archon,
        path: archon,
        lines: (from, scribe.line()),
        // What the Archon itself is: its name and objective. Its beings are
        // judged as themselves.
        text: head,
    });
    scribe.parts.extend(inner);
}

/// Whether a Demiurge tends the world this registry belongs to: a host
/// running for its root. Inside a plane, the plane's own process registry
/// holds only the plane's hosts.
#[must_use]
pub fn tended(registry_root: &Path) -> bool {
    host_tends(&crate::host::running(), registry_root)
}

/// Abraxas's standing work in a session store: every repeating schedule
/// still pending, as `(seconds, task)`. The sovereignty watchdog is not
/// standing work — it belongs to a grant of authority — and is left out.
#[must_use]
pub fn abraxas_standing(sessions: &Path) -> Vec<(u64, String)> {
    let mut standing: Vec<(u64, String)> = crate::abraxas::schedule::list(sessions)
        .iter()
        // A repetition with an end (`abraxas-watch`, `--for`) watches
        // something that ends; only one with none is the world's pattern.
        .filter(|job| {
            job["status"] == "pending" && job["kind"] != "watch" && job["until_at"].is_null()
        })
        .filter_map(|job| {
            Some((
                job["every_ms"].as_u64()? / 1000,
                job["note"].as_str()?.trim().to_string(),
            ))
        })
        .filter(|(every, task)| *every >= 10 && !task.is_empty())
        .collect();
    standing.sort();
    standing.dedup();
    standing
}

/// The pattern of one part of a Pleroma, alone: an Aeon (`"Ledger"`) with its
/// Fates and Archons, or an Archon with its court (`"Ledger/Auditor"`), as a
/// mystery that brings just that part forth in an empty Pleroma — and, ending
/// with `(breathe)`, speaks itself there. Every part is a pattern of its own
/// inside the greater one. `None` for a path the Logos does not hold.
#[must_use]
pub fn pattern_of(logos: &Logos, path: &str) -> Option<String> {
    let path = path.trim().trim_matches('/');
    let lines: Vec<&str> = logos.source.lines().collect();
    let block = |part: &Part| {
        lines[part.lines.0.min(lines.len())..part.lines.1.min(lines.len())].join("\n")
    };
    let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    // An Archon's own part — its sphere, or its enthronement alone — not the
    // lines about it inside its court, like its `(ensoul ".")`.
    let sphere = |part: &Part| {
        let text = part.text.trim_start();
        text.starts_with("(in-archon") || text.starts_with("(enthrone-in")
    };
    let mut body: Vec<String> = Vec::new();
    let (aeon, archon) = path
        .split_once('/')
        .map_or((path, None), |(a, rest)| (a, Some(rest)));
    let aeon_part = logos
        .parts
        .iter()
        .find(|p| p.kind == Kind::Aeon && same(&p.path, aeon))?;
    body.push(aeon_part.text.trim_end().to_string());
    match archon {
        Some(archon) => {
            let wanted = format!("{}/{archon}", aeon_part.path);
            let part = logos
                .parts
                .iter()
                .find(|p| p.kind == Kind::Archon && same(&p.path, &wanted) && sphere(p))?;
            body.push(block(part));
        }
        None => {
            let prefix = format!("{}/", aeon_part.path);
            for part in &logos.parts {
                let Some(rest) = part.path.strip_prefix(&prefix) else {
                    continue;
                };
                // Only what stands directly in the Aeon: its Fates, its
                // Archons (whose blocks carry their courts), what lives there.
                if rest.contains('/') {
                    continue;
                }
                match part.kind {
                    Kind::Archon if sphere(part) => body.push(block(part)),
                    Kind::Fate | Kind::Genesis | Kind::Ritual => {
                        body.push(part.text.trim_end().to_string())
                    }
                    _ => {}
                }
            }
        }
    }
    Some(format!(
        "; The pattern of {path}: one part of a Pleroma, as the Rebis that brings it forth alone.\n(# pleroma)\n(# pleroma/logos)\n(\n{}\n  (breathe)\n)\n",
        body.join("\n")
    ))
}

// ── generations ─────────────────────────────────────────────────────────

/// One generation of the Logos, as the log keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Generation {
    pub n: u64,
    pub at: u64,
    pub hash: String,
    pub lines: usize,
    pub added: usize,
    pub removed: usize,
    /// What changed, part by part: "+ Angel Origin/Ledger/Scribe".
    pub cause: Vec<String>,
}

impl Generation {
    fn saved(&self) -> Value {
        json!({"n":self.n,"at":self.at,"hash":self.hash,"lines":self.lines,
               "added":self.added,"removed":self.removed,"cause":self.cause})
    }

    fn restored(value: &Value) -> Option<Self> {
        Some(Self {
            n: value["n"].as_u64()?,
            at: value["at"].as_u64().unwrap_or(0),
            hash: value["hash"].as_str()?.to_string(),
            lines: value["lines"].as_u64().unwrap_or(0) as usize,
            added: value["added"].as_u64().unwrap_or(0) as usize,
            removed: value["removed"].as_u64().unwrap_or(0) as usize,
            cause: value["cause"]
                .as_array()
                .map(|c| {
                    c.iter()
                        .filter_map(|l| l.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default(),
        })
    }

    /// One line: "gen 12 · +3 −1 · + Angel Origin/Ledger/Scribe".
    #[must_use]
    pub fn describe(&self) -> String {
        let mut line = format!("gen {} · +{} −{}", self.n, self.added, self.removed);
        if let Some(first) = self.cause.first() {
            line.push_str(" · ");
            line.push_str(first);
            if self.cause.len() > 1 {
                let _ = write!(line, " (+{} more)", self.cause.len() - 1);
            }
        }
        line
    }
}

/// Where a Pleroma keeps its Logos.
#[must_use]
pub fn dir(registry_root: &Path) -> PathBuf {
    registry_root.join("logos")
}

fn log_path(registry_root: &Path) -> PathBuf {
    dir(registry_root).join("generations.jsonl")
}

fn source_path(registry_root: &Path, n: u64) -> PathBuf {
    dir(registry_root)
        .join("generations")
        .join(format!("{n:06}.rebis"))
}

fn delta_path(registry_root: &Path, n: u64) -> PathBuf {
    dir(registry_root)
        .join("generations")
        .join(format!("{n:06}.delta"))
}

const DELTA_HEAD: &str = "KLOGOS-DELTA 1";

/// Encode `after` against `before` as line replacement hunks. Consecutive
/// generations differ in a small part of a large source, so storing the
/// difference rather than the whole source keeps the history bounded.
fn encode_delta(before: &str, after: &str, base: u64) -> Option<String> {
    let before_trailing = before.ends_with('\n');
    let after_trailing = after.ends_with('\n');
    let strip = |text: &str, trailing: bool| -> String {
        if trailing {
            text[..text.len() - 1].to_string()
        } else {
            text.to_string()
        }
    };
    let a = strip(before, before_trailing);
    let b = strip(after, after_trailing);
    let changes = diff(&a, &b);
    let mut out = format!(
        "{DELTA_HEAD} base={base} trailing={}\n",
        u8::from(after_trailing)
    );
    let mut base_line = 0usize;
    let mut i = 0usize;
    let mut hunks = 0usize;
    while i < changes.len() {
        if changes[i].0 == Change::Same {
            base_line += 1;
            i += 1;
            continue;
        }
        let start = base_line;
        let mut removed = 0usize;
        let mut inserted: Vec<&str> = Vec::new();
        while i < changes.len() && changes[i].0 != Change::Same {
            match changes[i].0 {
                Change::Removed => {
                    removed += 1;
                    base_line += 1;
                }
                Change::Added => inserted.push(changes[i].1),
                Change::Same => unreachable!(),
            }
            i += 1;
        }
        out.push_str(&format!("@{start} {removed} {}\n", inserted.len()));
        for line in inserted {
            out.push_str(line);
            out.push('\n');
        }
        hunks += 1;
    }
    if hunks == 0 {
        // Identical text: a delta with no hunks still reproduces it.
        return Some(out);
    }
    Some(out)
}

fn apply_delta(registry_root: &Path, n: u64, text: &str) -> Option<String> {
    let mut lines = text.split('\n');
    let head = lines.next()?;
    let rest = head.strip_prefix(DELTA_HEAD)?;
    let mut base = None;
    let mut trailing = false;
    for field in rest.split_whitespace() {
        if let Some(value) = field.strip_prefix("base=") {
            base = value.parse::<u64>().ok();
        } else if let Some(value) = field.strip_prefix("trailing=") {
            trailing = value == "1";
        }
    }
    let base = base?;
    if base == n {
        return None;
    }
    let base_source = source_of(registry_root, base)?;
    let base_trailing = base_source.ends_with('\n');
    let stripped = if base_trailing {
        &base_source[..base_source.len() - 1]
    } else {
        &base_source[..]
    };
    let base_lines: Vec<&str> = stripped.split('\n').collect();
    let mut out_lines: Vec<&str> = Vec::new();
    let mut cursor = 0usize;
    let mut remaining: Vec<&str> = lines.collect();
    let mut at = 0usize;
    while at < remaining.len() {
        let header = remaining[at];
        at += 1;
        if header.is_empty() && at == remaining.len() {
            break;
        }
        let hunk = header.strip_prefix('@')?;
        let mut fields = hunk.split_whitespace();
        let start: usize = fields.next()?.parse().ok()?;
        let removed: usize = fields.next()?.parse().ok()?;
        let inserted: usize = fields.next()?.parse().ok()?;
        if start < cursor || start > base_lines.len() || start + removed > base_lines.len() {
            return None;
        }
        out_lines.extend_from_slice(&base_lines[cursor..start]);
        if at + inserted > remaining.len() {
            return None;
        }
        out_lines.extend_from_slice(&remaining[at..at + inserted]);
        at += inserted;
        cursor = start + removed;
    }
    let _ = remaining.drain(..);
    out_lines.extend_from_slice(&base_lines[cursor..]);
    let mut out = out_lines.join("\n");
    if trailing {
        out.push('\n');
    }
    Some(out)
}

/// Every generation still kept, oldest first.
#[must_use]
pub fn generations(registry_root: &Path) -> Vec<Generation> {
    std::fs::read_to_string(log_path(registry_root))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|value| Generation::restored(&value))
        .collect()
}

/// The text of generation `n`, while it is kept. Full generations live in
/// `.rebis`; later ones may be a line delta in `.delta` against a base.
#[must_use]
pub fn source_of(registry_root: &Path, n: u64) -> Option<String> {
    if let Ok(source) = std::fs::read_to_string(source_path(registry_root, n)) {
        return Some(source);
    }
    let text = std::fs::read_to_string(delta_path(registry_root, n)).ok()?;
    apply_delta(registry_root, n, &text)
}

fn write_generation(
    registry_root: &Path,
    n: u64,
    previous: &str,
    source: &str,
    base: Option<u64>,
) -> Result<(), String> {
    let full = source_path(registry_root, n);
    let delta = delta_path(registry_root, n);
    let encoded = base.and_then(|b| encode_delta(previous, source, b));
    if let Some(encoded) = encoded.filter(|d| d.len() + 16 < source.len()) {
        crate::atomic_write(&delta, &encoded)?;
        let _ = std::fs::remove_file(&full);
    } else {
        crate::atomic_write(&full, source)?;
        let _ = std::fs::remove_file(&delta);
    }
    Ok(())
}

/// Rewrite every kept full generation after the oldest as a delta against
/// its predecessor. Safe to call repeatedly: a crash between writing a delta
/// and removing its full source leaves both, and the full source wins on read
/// until the next call finishes the conversion.
fn compact_generations(registry_root: &Path) {
    let kept = generations(registry_root);
    for (i, generation) in kept.iter().enumerate() {
        if i == 0 {
            continue;
        }
        let full = source_path(registry_root, generation.n);
        let Ok(source) = std::fs::read_to_string(&full) else {
            continue;
        };
        let Some(previous_n) = kept.get(i - 1).map(|g| g.n) else {
            continue;
        };
        let Some(previous) = source_of(registry_root, previous_n) else {
            continue;
        };
        let Some(encoded) = encode_delta(&previous, &source, previous_n) else {
            continue;
        };
        if encoded.len() + 16 >= source.len() {
            continue;
        }
        let delta = delta_path(registry_root, generation.n);
        if crate::atomic_write(&delta, &encoded).is_ok() {
            let _ = std::fs::remove_file(&full);
        }
    }
}

fn needs_compaction(registry_root: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir(registry_root).join("generations")) else {
        return false;
    };
    entries
        .filter_map(Result::ok)
        .filter(|entry| entry.path().extension().and_then(|e| e.to_str()) == Some("rebis"))
        .count()
        > 1
}

fn remove_generation(registry_root: &Path, n: u64) {
    // A delta child whose base is being let go must be materialized first.
    let next = n + 1;
    if delta_path(registry_root, next).exists() {
        if let Ok(text) = std::fs::read_to_string(delta_path(registry_root, next)) {
            if text.starts_with(DELTA_HEAD)
                && text
                    .split_whitespace()
                    .any(|f| f == format!("base={n}"))
            {
                if let Some(source) = source_of(registry_root, next) {
                    let _ = crate::atomic_write(&source_path(registry_root, next), &source);
                    let _ = std::fs::remove_file(delta_path(registry_root, next));
                }
            }
        }
    }
    let _ = std::fs::remove_file(source_path(registry_root, n));
    let _ = std::fs::remove_file(delta_path(registry_root, n));
}

/// What changed between two spoken Pleromas, part by part.
#[must_use]
pub fn cause(before: &[Part], after: &[Part]) -> Vec<String> {
    let index = |parts: &[Part]| -> BTreeMap<String, String> {
        let mut map: BTreeMap<String, String> = BTreeMap::new();
        for part in parts {
            map.entry(part.key()).or_default().push_str(&part.text);
        }
        map
    };
    let (was, now) = (index(before), index(after));
    let mut cause = Vec::new();
    for (key, text) in &now {
        match was.get(key) {
            None => cause.push(format!("+ {key}")),
            Some(old) if old != text => cause.push(format!("~ {key}")),
            Some(_) => {}
        }
    }
    for key in was.keys().filter(|key| !now.contains_key(*key)) {
        cause.push(format!("− {key}"));
    }
    cause
}

/// Speak the Pleroma and keep it as a new generation when it changed. The
/// Demiurge does this every pass and a window watching the Pleroma on its slow
/// beat; the hash makes the two agree, so one change is one generation
/// whoever noticed it first. `running` is the caller's snapshot of
/// [`crate::host::running`], so a sweep over many Pleromas scans the process
/// table once rather than per Pleroma.
///
/// # Errors
///
/// When the Logos cannot be written.
pub fn breathe(
    name: &str,
    registry: &Registry,
    cosmos: &Cosmos,
    running: &[kaos_core::processes::Record],
) -> Result<(Logos, Option<Generation>), String> {
    let logos = speak(name, registry, cosmos, running);
    let root = &registry.root;
    if needs_compaction(root) {
        compact_generations(root);
    }
    let kept = generations(root);
    let hash = logos.hash();
    if kept.last().is_some_and(|last| last.hash == hash) {
        return Ok((logos, None));
    }
    let previous = kept
        .last()
        .and_then(|last| source_of(root, last.n))
        .unwrap_or_default();
    let (added, removed) = line_changes(&previous, &logos.source);
    let before = kept
        .last()
        .and_then(|last| {
            std::fs::read_to_string(dir(root).join("parts.json"))
                .ok()
                .map(|t| (last, t))
        })
        .and_then(|(_, text)| serde_json::from_str::<Value>(&text).ok())
        .map(|value| parts_restored(&value))
        .unwrap_or_default();
    let generation = Generation {
        n: kept.last().map_or(1, |last| last.n + 1),
        at: crate::stamp(),
        hash,
        lines: logos.source.lines().count(),
        added,
        removed,
        cause: if kept.is_empty() {
            vec!["the Logos is first spoken".into()]
        } else {
            cause(&before, &logos.parts)
        },
    };
    let path = source_path(root, generation.n);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let previous_n = kept.last().map(|last| last.n);
    write_generation(
        root,
        generation.n,
        &previous,
        &logos.source,
        previous_n,
    )?;
    crate::atomic_write(&dir(root).join("current.rebis"), &logos.source)?;
    crate::atomic_write(
        &dir(root).join("parts.json"),
        &parts_saved(&logos.parts).to_string(),
    )?;
    let mut lines: Vec<String> = kept.iter().map(|g| g.saved().to_string()).collect();
    lines.push(generation.saved().to_string());
    let from = lines.len().saturating_sub(KEPT);
    for gone in &kept[..from.min(kept.len())] {
        remove_generation(root, gone.n);
    }
    crate::atomic_write(&log_path(root), &(lines[from..].join("\n") + "\n"))?;
    Ok((logos, Some(generation)))
}

fn parts_saved(parts: &[Part]) -> Value {
    Value::Array(
        parts
            .iter()
            .map(|p| json!({"kind":p.kind.label(),"path":p.path,"text":p.text}))
            .collect(),
    )
}

fn parts_restored(value: &Value) -> Vec<Part> {
    let kinds = [
        Kind::Aeon,
        Kind::Syzygy,
        Kind::Fate,
        Kind::Archon,
        Kind::Angel,
        Kind::Program,
        Kind::Inscription,
        Kind::Genesis,
        Kind::Ritual,
        Kind::Time,
    ];
    value
        .as_array()
        .map(|parts| {
            parts
                .iter()
                .filter_map(|p| {
                    let kind = {
                        let label = p["kind"].as_str()?;
                        kinds.into_iter().find(|k| k.label() == label)?
                    };
                    Some(Part {
                        kind,
                        path: p["path"].as_str()?.to_string(),
                        lines: (0, 0),
                        text: p["text"].as_str()?.to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

// ── the difference between two generations ─────────────────────────────

/// One line of a difference.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Change {
    Same,
    Added,
    Removed,
}

/// The line difference from `before` to `after`: the longest common
/// subsequence, so a line moved is a line removed and added. Past a size the
/// table would not fit, everything not in the common head and tail is said to
/// have changed, which is still true.
#[must_use]
pub fn diff<'a>(before: &'a str, after: &'a str) -> Vec<(Change, &'a str)> {
    let a: Vec<&str> = before.lines().collect();
    let b: Vec<&str> = after.lines().collect();
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a[head..]
        .iter()
        .rev()
        .zip(b[head..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let (am, bm) = (&a[head..a.len() - tail], &b[head..b.len() - tail]);
    let mut out: Vec<(Change, &str)> = a[..head].iter().map(|l| (Change::Same, *l)).collect();
    if am.len().saturating_mul(bm.len()) > 4_000_000 {
        out.extend(am.iter().map(|l| (Change::Removed, *l)));
        out.extend(bm.iter().map(|l| (Change::Added, *l)));
    } else {
        let (n, m) = (am.len(), bm.len());
        let mut table = vec![0_u32; (n + 1) * (m + 1)];
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                table[i * (m + 1) + j] = if am[i] == bm[j] {
                    table[(i + 1) * (m + 1) + j + 1] + 1
                } else {
                    table[(i + 1) * (m + 1) + j].max(table[i * (m + 1) + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < n || j < m {
            if i < n && j < m && am[i] == bm[j] {
                out.push((Change::Same, am[i]));
                i += 1;
                j += 1;
            } else if j < m
                && (i == n || table[i * (m + 1) + j + 1] >= table[(i + 1) * (m + 1) + j])
            {
                out.push((Change::Added, bm[j]));
                j += 1;
            } else {
                out.push((Change::Removed, am[i]));
                i += 1;
            }
        }
    }
    out.extend(a[a.len() - tail..].iter().map(|l| (Change::Same, *l)));
    out
}

fn line_changes(before: &str, after: &str) -> (usize, usize) {
    diff(before, after)
        .iter()
        .fold((0, 0), |(added, removed), (change, _)| match change {
            Change::Added => (added + 1, removed),
            Change::Removed => (added, removed + 1),
            Change::Same => (added, removed),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_diff_says_what_was_added_and_removed() {
        let d = diff("a\nb\nc\n", "a\nx\nc\nd\n");
        let changed: Vec<_> = d.iter().filter(|(c, _)| *c != Change::Same).collect();
        assert_eq!(
            changed,
            vec![
                &(Change::Added, "x"),
                &(Change::Removed, "b"),
                &(Change::Added, "d")
            ]
        );
    }

    #[test]
    fn later_generations_are_stored_as_deltas_and_restore_exactly() {
        let root = std::env::temp_dir().join(format!("kaos-logos-delta-{}", crate::stamp()));
        let generations = dir(&root).join("generations");
        std::fs::create_dir_all(&generations).unwrap();
        let first: String = (0..4000).map(|n| format!("line {n}\n")).collect();
        let second = format!("{}line changed\n{}", &first[..4000], &first[8000..]);
        crate::atomic_write(&source_path(&root, 1), &first).unwrap();
        write_generation(&root, 2, &first, &second, Some(1)).unwrap();
        assert!(delta_path(&root, 2).exists());
        assert!(!source_path(&root, 2).exists());
        assert!(std::fs::metadata(delta_path(&root, 2)).unwrap().len() < 400);
        assert_eq!(source_of(&root, 1).as_deref(), Some(first.as_str()));
        assert_eq!(source_of(&root, 2).as_deref(), Some(second.as_str()));
        // Evicting the base materializes its delta child before it goes.
        remove_generation(&root, 1);
        assert!(!source_path(&root, 1).exists());
        assert!(source_path(&root, 2).exists());
        assert_eq!(source_of(&root, 2).as_deref(), Some(second.as_str()));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn old_full_generations_compact_into_deltas_without_changing_reads() {
        let root = std::env::temp_dir().join(format!("kaos-logos-compact-{}", crate::stamp()));
        std::fs::create_dir_all(dir(&root).join("generations")).unwrap();
        let first: String = (0..2000).map(|n| format!("line {n}\n")).collect();
        let second = first.replace("line 17\n", "line 17 changed\n");
        let third = second.replace("line 900\n", "line 900 changed\n");
        for (n, text) in [(1u64, &first), (2, &second), (3, &third)] {
            crate::atomic_write(&source_path(&root, n), text).unwrap();
            let generation = format!("{{\"n\":{n},\"at\":0,\"hash\":\"{n}\",\"lines\":2000,\"added\":0,\"removed\":0,\"cause\":[]}}");
            if n == 1 {
                crate::atomic_write(&log_path(&root), &(generation.clone() + "\n")).unwrap();
            } else {
                let mut log = std::fs::read_to_string(log_path(&root)).unwrap();
                log.push_str(&generation);
                log.push('\n');
                crate::atomic_write(&log_path(&root), &log).unwrap();
            }
        }
        assert!(needs_compaction(&root));
        compact_generations(&root);
        assert!(!needs_compaction(&root));
        assert!(source_path(&root, 1).exists());
        assert!(delta_path(&root, 2).exists() && delta_path(&root, 3).exists());
        assert_eq!(source_of(&root, 2).as_deref(), Some(second.as_str()));
        assert_eq!(source_of(&root, 3).as_deref(), Some(third.as_str()));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn programs_are_quoted_as_one_form() {
        assert_eq!(program("(-> \"a\" \"b\")", ""), "'(-> \"a\" \"b\")");
        assert_eq!(program("(a)\n(b)", ""), "'((a)\n (b))");
        assert!(balanced_once("(a ; ) comment\n b)"));
        assert!(!balanced_once("(a) (b)"));
    }
}
