//! Time: every part of the chain keeps its own.
//!
//! A Pleroma has a clock, and so may each Aeon in it, each Archon, each Power
//! and each Angel. A clock does not read the wall: it reads its PARENT's
//! clock — an Angel its Power's, a Power its Archon's, an Archon its Aeon's,
//! an Aeon the Pleroma's, and the Pleroma the wall — so time composes down
//! the chain. An Aeon running twice as fast holds an Archon running twice as
//! fast again, whose Angels live four times faster than the person watching.
//! Freeze any part and everything below it stands still with it.
//!
//! A clock is a list of ERAS. An era begins at a moment of the parent's time,
//! with the clock's own reading then, and runs at a rate — or stands frozen.
//! Every change starts a new era where the last one is, so a clock never
//! jumps backwards: dilating, freezing and thawing bend it, and a LEAP is the
//! one change that moves it, and only forward. Before its first era a clock
//! simply is its parent's time.
//!
//! What time governs is everything the Demiurge does on a beat:
//! - a watch fires when its being's own time has passed its interval (but
//!   never more often than [`crate::vigil::MINIMUM_SECONDS`] of the wall —
//!   time bends, the wallet does not);
//! - a frozen being takes no turn: charges wait, as they do for a hold;
//! - an Aeon's genesis beats on the Aeon's time;
//! - Abraxas's standing work in a world (`abraxas-every`) runs on the
//!   Pleroma's time;
//! - the Demiurge passes as often as its fastest part needs.
//!
//! Who may bend time is bounded by the CHAIN DEPTH of the one bending it —
//! how far below the top of everything it stands. Abraxas stands at the top
//! (depth 0, or the depth of the imaginary plane it is in); a Pleroma is one
//! below, an Aeon two, an Archon three, a begotten Archon one more for each
//! generation above it, and each Power or Angel one more again. A being may
//! bend only what is below it — its own clock and its line's — and only as
//! far as its depth allows: [`Window::at`] halves the reach of a rate and of
//! a leap with every level, and at [`CHAIN`] there is no reach left.
//!
//! The clocks live in `time.rebis` beside the Pleroma's registry, one form per
//! clock, read with the language's own reader (see [`crate::record`]).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::record::{self, Form};

/// The record of a Pleroma's clocks, beside its registry.
pub const FILE: &str = "time.rebis";
/// The chain depth at which a being can bend no time at all.
pub const CHAIN: u32 = 6;
/// The farthest Abraxas may leap a clock at once: a week.
pub const HORIZON: u64 = 7 * 24 * 3600;
/// The leaps a surface offers, in seconds: see [`Window::leaps`].
pub const LEAPS: [u64; 6] = [60, 600, 3_600, 6 * 3_600, 24 * 3_600, HORIZON];
/// Eras a clock keeps. Older ones are let go; the clock reads the oldest one
/// kept backwards at its parent's pace, which is how it ran before any.
const ERAS_KEPT: usize = 64;

/// How fast a clock runs against its parent's: a ratio, so a half is a half.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rate {
    pub num: u64,
    pub den: u64,
}

impl Rate {
    pub const ONE: Self = Self { num: 1, den: 1 };

    /// Read "2", "1/2" or "0.25".
    ///
    /// # Errors
    ///
    /// Returns a message for anything that is not a positive ratio.
    pub fn parse(text: &str) -> Result<Self, String> {
        let text = text.trim().trim_start_matches(['x', '×']);
        let refused = || format!("{text:?} is not a rate: write \"2\", \"1/2\" or \"0.25\"");
        let (num, den) = if let Some((num, den)) = text.split_once('/') {
            (
                num.trim().parse::<u64>().map_err(|_| refused())?,
                den.trim().parse::<u64>().map_err(|_| refused())?,
            )
        } else if let Some((whole, fraction)) = text.split_once('.') {
            if fraction.len() > 6 || !fraction.chars().all(|c| c.is_ascii_digit()) {
                return Err(refused());
            }
            let den = 10_u64.pow(u32::try_from(fraction.len()).map_err(|_| refused())?);
            let whole = if whole.is_empty() {
                0
            } else {
                whole.parse::<u64>().map_err(|_| refused())?
            };
            let fraction = if fraction.is_empty() {
                0
            } else {
                fraction.parse::<u64>().map_err(|_| refused())?
            };
            (
                whole
                    .checked_mul(den)
                    .and_then(|w| w.checked_add(fraction))
                    .ok_or_else(refused)?,
                den,
            )
        } else {
            (text.parse::<u64>().map_err(|_| refused())?, 1)
        };
        if num == 0 || den == 0 || num > 1_000_000 || den > 1_000_000 {
            return Err(refused());
        }
        let divisor = gcd(num, den);
        Ok(Self {
            num: num / divisor,
            den: den / divisor,
        })
    }

    #[must_use]
    pub fn value(self) -> f64 {
        self.num as f64 / self.den as f64
    }

    /// "2", "1/2".
    #[must_use]
    pub fn label(self) -> String {
        if self.den == 1 {
            self.num.to_string()
        } else {
            format!("{}/{}", self.num, self.den)
        }
    }

    /// How many doublings above ×1 it runs: 1 for ×2, -1 for ×1/2. The axis
    /// a rate is drawn on.
    #[must_use]
    pub fn octaves(self) -> f64 {
        self.value().log2()
    }

    /// A power of two: ×2^`octaves`, ×1/2^`-octaves`.
    #[must_use]
    pub fn of_octaves(octaves: i32) -> Self {
        let power = 1_u64 << octaves.unsigned_abs().min(20);
        if octaves >= 0 {
            Self { num: power, den: 1 }
        } else {
            Self { num: 1, den: power }
        }
    }
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

/// A rate as a person reads it: "2", "0.5", "64".
#[must_use]
pub fn label(rate: f64) -> String {
    let text = format!("{rate:.3}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// One part of the chain that may keep its own time.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Scope {
    Pleroma,
    /// An Aeon, by id.
    Aeon(String),
    /// An Archon, by id (or `name:<Archon>` while it is being enthroned).
    Archon(String),
    /// A Power or Angel of an Archon, by the Archon's id and its own name.
    Angel {
        god: String,
        being: String,
    },
}

impl Scope {
    /// How the scope is written in a record and on the wire.
    #[must_use]
    pub fn key(&self) -> String {
        match self {
            Self::Pleroma => "pleroma".into(),
            Self::Aeon(id) => format!("aeon:{id}"),
            Self::Archon(id) => format!("archon:{id}"),
            Self::Angel { god, being } => format!("angel:{god}/{being}"),
        }
    }

    /// Read a key back.
    ///
    /// # Errors
    ///
    /// Returns a message for text that is no scope.
    pub fn parse(key: &str) -> Result<Self, String> {
        let key = key.trim();
        if key == "pleroma" {
            return Ok(Self::Pleroma);
        }
        let refused = || {
            format!("{key:?} is not a clock: a clock is (pleroma-clock), (aeon-clock …), (archon-clock …) or (angel-clock …)")
        };
        let (kind, rest) = key.split_once(':').ok_or_else(refused)?;
        let rest = rest.trim();
        if rest.is_empty() {
            return Err(refused());
        }
        match kind {
            "aeon" => Ok(Self::Aeon(rest.to_string())),
            "archon" => Ok(Self::Archon(rest.to_string())),
            "angel" => {
                let (god, being) = rest.rsplit_once('/').ok_or_else(refused)?;
                if god.trim().is_empty() || being.trim().is_empty() {
                    return Err(refused());
                }
                Ok(Self::Angel {
                    god: god.trim().to_string(),
                    being: being.trim().to_string(),
                })
            }
            _ => Err(refused()),
        }
    }

    /// The Archon this scope belongs to, when it belongs to one.
    #[must_use]
    pub fn god(&self) -> Option<&str> {
        match self {
            Self::Archon(god) | Self::Angel { god, .. } => Some(god),
            _ => None,
        }
    }

    /// The same scope with the Archon it names replaced: how a clock named
    /// for an Archon still being enthroned reaches it once it has an id.
    #[must_use]
    pub fn for_god(&self, id: &str) -> Self {
        match self {
            Self::Archon(_) => Self::Archon(id.to_string()),
            Self::Angel { being, .. } => Self::Angel {
                god: id.to_string(),
                being: being.clone(),
            },
            other => other.clone(),
        }
    }

    /// What the chain calls it: "the Pleroma", "Aeon lab".
    #[must_use]
    pub fn describe(&self) -> String {
        let archon = |god: &str| god.strip_prefix("name:").unwrap_or(god).to_string();
        match self {
            Self::Pleroma => "the Pleroma".into(),
            Self::Aeon(id) => format!("aeon {id}"),
            Self::Archon(god) => format!("archon {}", archon(god)),
            Self::Angel { god, being } => format!("{being} of archon {}", archon(god)),
        }
    }
}

/// One change to a clock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// Run at this rate against the parent from now on.
    Dilate(Rate),
    /// Stand still: the clock keeps its reading while its parent runs on.
    Freeze,
    /// Run again, at the rate it had.
    Thaw,
    /// Move forward this many of its own seconds at once.
    Leap(u64),
}

impl Change {
    /// The verb and its argument, as the wire and a casting write them.
    #[must_use]
    pub fn words(&self) -> (&'static str, String) {
        match self {
            Self::Dilate(rate) => ("dilate", rate.label()),
            Self::Freeze => ("freeze", String::new()),
            Self::Thaw => ("thaw", String::new()),
            Self::Leap(seconds) => ("leap", seconds.to_string()),
        }
    }

    /// Read a change back from its words.
    ///
    /// # Errors
    ///
    /// Returns a message for words that name no change.
    pub fn parse(verb: &str, argument: &str) -> Result<Self, String> {
        match verb.trim() {
            "dilate" => Ok(Self::Dilate(Rate::parse(argument)?)),
            "freeze" => Ok(Self::Freeze),
            "thaw" => Ok(Self::Thaw),
            "leap" => argument
                .trim()
                .parse::<u64>()
                .ok()
                .filter(|seconds| *seconds > 0)
                .map(Self::Leap)
                .ok_or_else(|| {
                    format!("a leap takes seconds, as text: \"3600\", not {argument:?}")
                }),
            other => Err(format!(
                "{other:?} is no change of time: dilate, freeze, thaw or leap"
            )),
        }
    }

    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::Dilate(rate) => format!("runs at ×{}", rate.label()),
            Self::Freeze => "stands still".into(),
            Self::Thaw => "runs again".into(),
            Self::Leap(seconds) => format!("leaps {} ahead", span(*seconds)),
        }
    }
}

/// Seconds as a person reads them: "90s", "15m", "3h", "2d".
#[must_use]
pub fn span(seconds: u64) -> String {
    match seconds {
        s if s < 120 => format!("{s}s"),
        s if s < 7_200 => format!("{}m", s / 60),
        s if s < 172_800 => format!("{}h", s / 3_600),
        s => format!("{}d", s / 86_400),
    }
}

/// One stretch of a clock: from `at` in the parent's time, reading `base`
/// then, running at `rate` or standing frozen. Milliseconds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Era {
    pub at: u64,
    pub base: u64,
    pub rate: Rate,
    pub frozen: bool,
}

/// The eras of one part of the chain.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Clock {
    pub eras: Vec<Era>,
}

impl Clock {
    /// This clock's reading when its parent reads `parent`.
    #[must_use]
    pub fn local(&self, parent: u64) -> u64 {
        let Some(first) = self.eras.first() else {
            return parent;
        };
        match self.eras.iter().rev().find(|era| era.at <= parent) {
            Some(era) if era.frozen => era.base,
            Some(era) => era
                .base
                .saturating_add(((parent - era.at) as f64 * era.rate.value()).round() as u64),
            None => first.base.saturating_sub(first.at - parent),
        }
    }

    /// What the clock read just before its parent read `parent`: the same
    /// as [`Self::local`], except that an era beginning exactly then is not
    /// yet in force. The two differ only by a leap taken at that moment.
    #[must_use]
    pub fn local_before(&self, parent: u64) -> u64 {
        let Some(first) = self.eras.first() else {
            return parent;
        };
        match self.eras.iter().rev().find(|era| era.at < parent) {
            Some(era) if era.frozen => era.base,
            Some(era) => era
                .base
                .saturating_add(((parent - era.at) as f64 * era.rate.value()).round() as u64),
            None => first.base.saturating_sub(first.at.saturating_sub(parent)),
        }
    }

    /// The era in force when the parent reads `parent`, if one is: before
    /// the first kept era the clock ran at its parent's pace.
    #[must_use]
    pub fn era_at(&self, parent: u64) -> Option<&Era> {
        self.eras.iter().rev().find(|era| era.at <= parent)
    }

    /// The earliest parent reading at which this clock reads `local` or
    /// more: the inverse of [`Self::local`]. `None` when it never will — it
    /// stands frozen short of it for good.
    #[must_use]
    pub fn parent_of(&self, local: u64) -> Option<u64> {
        let Some(first) = self.eras.first() else {
            return Some(local);
        };
        // Before the first era the clock ran at its parent's pace.
        if local <= first.base {
            return Some(first.at.saturating_sub(first.base - local));
        }
        for (n, era) in self.eras.iter().enumerate() {
            let end = self.eras.get(n + 1).map(|next| next.at);
            if local <= era.base {
                return Some(era.at);
            }
            if era.frozen {
                continue;
            }
            let reaches = end.map(|end| {
                era.base
                    .saturating_add(((end - era.at) as f64 * era.rate.value()).round() as u64)
            });
            if reaches.is_some_and(|reach| reach < local) {
                continue;
            }
            // Within this era: solve, then settle the rounding `local` uses.
            let mut at = era.at + ((local - era.base) as f64 / era.rate.value()).ceil() as u64;
            if let Some(end) = end {
                at = at.min(end);
            }
            while self.local(at) < local {
                at += 1;
            }
            while at > era.at && self.local(at - 1) >= local {
                at -= 1;
            }
            return Some(at);
        }
        None
    }

    /// Whether history older than the first kept era was let go: the clock
    /// was bent before it, so what it read then is not known exactly.
    #[must_use]
    pub fn trimmed(&self) -> bool {
        self.eras.len() >= ERAS_KEPT
            || self
                .eras
                .first()
                .is_some_and(|first| first.base != first.at)
    }

    /// The rate it runs at now, frozen or not.
    #[must_use]
    pub fn rate(&self) -> Rate {
        self.eras.last().map_or(Rate::ONE, |era| era.rate)
    }

    #[must_use]
    pub fn frozen(&self) -> bool {
        self.eras.last().is_some_and(|era| era.frozen)
    }

    /// Whether the clock runs as its parent does: never altered, or put back.
    #[must_use]
    pub fn plain(&self) -> bool {
        self.rate() == Rate::ONE && !self.frozen()
    }

    /// Apply a change when the parent reads `parent`.
    fn change(&mut self, parent: u64, change: &Change) {
        let base = self.local(parent);
        let (rate, frozen) = (self.rate(), self.frozen());
        if self.eras.is_empty() && matches!(change, Change::Leap(_)) {
            // A first change that leaps is kept after an era that says how
            // the clock stood before it, so the leap reads as a leap — and
            // not as older history let go ([`Self::trimmed`]).
            self.eras.push(Era {
                at: parent,
                base,
                rate,
                frozen,
            });
        }
        let era = match change {
            Change::Dilate(new) => Era {
                at: parent,
                base,
                rate: *new,
                frozen,
            },
            Change::Freeze => Era {
                at: parent,
                base,
                rate,
                frozen: true,
            },
            Change::Thaw => Era {
                at: parent,
                base,
                rate,
                frozen: false,
            },
            Change::Leap(seconds) => Era {
                at: parent,
                base: base.saturating_add(seconds.saturating_mul(1000)),
                rate,
                frozen,
            },
        };
        self.eras.push(era);
        let excess = self.eras.len().saturating_sub(ERAS_KEPT);
        self.eras.drain(..excess);
    }

    fn saved(&self, scope: &Scope) -> Form {
        self.eras
            .iter()
            .fold(Form::new("clock").text(scope.key()), |form, era| {
                form.form(
                    Form::new("era")
                        .text(era.at)
                        .text(era.base)
                        .text(era.rate.label())
                        .text(if era.frozen { "frozen" } else { "runs" }),
                )
            })
    }

    fn restored(form: &Form) -> Option<(Scope, Self)> {
        let scope = Scope::parse(form.at(0)).ok()?;
        let eras = form
            .forms("era")
            .filter_map(|era| {
                Some(Era {
                    at: era.at(0).parse().ok()?,
                    base: era.at(1).parse().ok()?,
                    rate: Rate::parse(era.at(2)).ok()?,
                    frozen: era.at(3) == "frozen",
                })
            })
            .collect();
        Some((scope, Self { eras }))
    }
}

/// What a chain of clocks says at one moment.
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    /// The innermost clock's time, in milliseconds.
    pub now: u64,
    /// How much faster than the wall it runs: the product down the chain,
    /// 0 when any part of it is frozen.
    pub rate: f64,
    /// The highest part of the chain standing still, if one is.
    pub frozen_by: Option<Scope>,
}

impl Reading {
    #[must_use]
    pub fn frozen(&self) -> bool {
        self.frozen_by.is_some()
    }

    /// How far ahead of the wall the clock reads (behind when negative), in
    /// seconds.
    #[must_use]
    pub fn lead(&self, wall: u64) -> i64 {
        (i128::from(self.now) - i128::from(wall)).clamp(i128::from(i64::MIN), i128::from(i64::MAX))
            as i64
            / 1000
    }
}

/// One stretch of a chain's time between two walls, at one pace: what a
/// tempo lane draws. Wall milliseconds.
#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub from: u64,
    pub to: u64,
    /// What the innermost clock reads at `from`, after any leap there.
    pub reads: u64,
    /// How much faster than the wall it ran: the product down the chain, 0
    /// while any part of it stood frozen.
    pub rate: f64,
    /// The innermost clock's own rate against its parent through it.
    pub own: Rate,
    /// The highest part of the chain standing still through it, if one did.
    pub frozen_by: Option<Scope>,
    /// How far the innermost clock leapt at `from`, in its own ms.
    pub leap_ms: u64,
}

impl Segment {
    fn same_pace(&self, other: &Self) -> bool {
        (self.rate - other.rate).abs() < 1e-12
            && self.own == other.own
            && self.frozen_by == other.frozen_by
    }

    /// How much of its own time passed through the stretch, in ms.
    #[must_use]
    pub fn lived(&self) -> u64 {
        ((self.to - self.from) as f64 * self.rate).round() as u64
    }
}

/// The chain above and including one being: the Pleroma, its Aeon, its
/// Archon, and each Power down to it. `branch` is the names from the Archon's
/// first lieutenant down to the being; empty for the Archon itself.
#[must_use]
pub fn chain(aeon: Option<&str>, god: Option<&str>, branch: &[String]) -> Vec<Scope> {
    let mut chain = vec![Scope::Pleroma];
    if let Some(aeon) = aeon {
        chain.push(Scope::Aeon(aeon.to_string()));
    }
    if let Some(god) = god {
        chain.push(Scope::Archon(god.to_string()));
        chain.extend(branch.iter().map(|being| Scope::Angel {
            god: god.to_string(),
            being: being.clone(),
        }));
    }
    chain
}

/// The names from the Archon's first lieutenant down to being `id`, given
/// each being's `(id, name, manager)`. Empty for the Archon (id 0) and for a
/// branch that loops.
#[must_use]
pub fn branch(beings: &[(u64, String, Option<u64>)], id: u64) -> Vec<String> {
    let mut names = Vec::new();
    let mut at = Some(id);
    while let Some(current) = at {
        if current == 0 || names.len() > beings.len() {
            break;
        }
        let Some((_, name, manager)) = beings.iter().find(|(being, ..)| *being == current) else {
            break;
        };
        names.push(name.clone());
        at = *manager;
    }
    if names.len() > beings.len() {
        return Vec::new();
    }
    names.reverse();
    names
}

/// The chain down to `scope` in the Pleroma of `registry`, read from where
/// things stand: an Archon's Aeon from the placements, an Angel's Powers
/// from its Archon's workspace.
///
/// # Errors
///
/// Returns a message when the Aeon, Archon or Angel is not there.
pub fn chain_of(registry: &crate::Registry, scope: &Scope) -> Result<Vec<Scope>, String> {
    let aeon_of = |god: &str| {
        registry.placements().get(god).cloned().ok_or_else(|| {
            format!("archon {god} is in no aeon of this Pleroma, so it keeps no time here")
        })
    };
    match scope {
        Scope::Pleroma => Ok(vec![Scope::Pleroma]),
        Scope::Aeon(id) => Ok(chain(Some(&registry.resolve(id)?.id), None, &[])),
        Scope::Archon(god) => Ok(chain(Some(&aeon_of(god)?), Some(god), &[])),
        Scope::Angel { god, being } => {
            let aeon = aeon_of(god)?;
            let workspace = crate::god_store_of(&registry.root)
                .join(god)
                .join("workspace.json");
            let agents: Vec<serde_json::Value> = std::fs::read_to_string(&workspace)
                .ok()
                .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
                .and_then(|state| state["agents"].as_array().cloned())
                .unwrap_or_default();
            let beings = beings_of(&agents);
            let wanted = being.trim().to_lowercase();
            let (id, ..) = beings
                .iter()
                .find(|(id, name, _)| name.to_lowercase() == wanted || id.to_string() == wanted)
                .ok_or_else(|| format!("no Angel called {being:?} serves archon {god}"))?;
            if *id == 0 {
                return Ok(chain(Some(&aeon), Some(god), &[]));
            }
            Ok(chain(Some(&aeon), Some(god), &branch(&beings, *id)))
        }
    }
}

/// [`chain_of`], or — for an Angel its Archon has not taken in yet, as when
/// a Logos is cast and the Archon's household waits in its inbox — the
/// chain it will have straight under its Archon.
///
/// # Errors
///
/// As [`chain_of`], for anything but such an Angel.
pub fn chain_or_assumed(registry: &crate::Registry, scope: &Scope) -> Result<Vec<Scope>, String> {
    chain_of(registry, scope).or_else(|why| match scope {
        Scope::Angel { god, being } => {
            let aeon = registry.placements().get(god).cloned().ok_or(why)?;
            Ok(chain(Some(&aeon), Some(god), std::slice::from_ref(being)))
        }
        _ => Err(why),
    })
}

/// Every clock of one Pleroma.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Time {
    path: PathBuf,
    clocks: BTreeMap<Scope, Clock>,
}

impl Time {
    /// The clocks of the Pleroma whose registry is at `root`.
    #[must_use]
    pub fn of(root: &Path) -> Self {
        let path = root.join(FILE);
        let clocks = std::fs::read_to_string(&path)
            .map(|text| {
                record::read(&text)
                    .iter()
                    .filter(|form| form.head == "clock")
                    .filter_map(Clock::restored)
                    .collect()
            })
            .unwrap_or_default();
        Self { path, clocks }
    }

    /// Whether every clock runs with the wall: nothing was ever bent, or all
    /// of it was put back. Callers read the wall then, as they always did.
    #[must_use]
    pub fn still(&self) -> bool {
        self.clocks
            .values()
            .all(|clock| clock.plain() && clock.eras.iter().all(|era| era.base == era.at))
    }

    /// Write the clocks back.
    ///
    /// # Errors
    ///
    /// Returns a message when the record cannot be written.
    pub fn save(&self) -> Result<(), String> {
        let forms: Vec<Form> = self
            .clocks
            .iter()
            .map(|(scope, clock)| clock.saved(scope))
            .collect();
        crate::atomic_write(
            &self.path,
            &record::document(
                "The time of this Pleroma: one clock for each part of the chain that\n\
                 keeps its own. Each era begins at a moment of the parent's time (ms),\n\
                 with the clock's own reading then, its rate, and whether it runs.\n\
                 Written by the time rites — (dilate …) (freeze …) (thaw …) (leap …).",
                &forms,
            ),
        )
    }

    #[must_use]
    pub fn clock(&self, scope: &Scope) -> Option<&Clock> {
        self.clocks.get(scope)
    }

    /// Every clock, in chain order.
    pub fn clocks(&self) -> impl Iterator<Item = (&Scope, &Clock)> {
        self.clocks.iter()
    }

    /// What `chain` reads when the wall reads `wall`. The rate and the
    /// freeze are the ones in force then, so a reading of the past says how
    /// the chain ran then (exactly, while its eras are kept).
    #[must_use]
    pub fn reading(&self, chain: &[Scope], wall: u64) -> Reading {
        let mut now = wall;
        let mut rate = 1.0;
        let mut frozen_by = None;
        for scope in chain {
            if let Some(clock) = self.clocks.get(scope) {
                if let Some(era) = clock.era_at(now) {
                    rate *= era.rate.value();
                    if era.frozen && frozen_by.is_none() {
                        frozen_by = Some(scope.clone());
                    }
                }
                now = clock.local(now);
            }
        }
        Reading {
            now,
            rate: if frozen_by.is_some() { 0.0 } else { rate },
            frozen_by,
        }
    }

    /// What `chain` read just before the wall read `wall`: the same reading
    /// as [`Self::reading`] but for a leap taken at that very moment.
    #[must_use]
    pub fn reading_before(&self, chain: &[Scope], wall: u64) -> u64 {
        chain.iter().fold(wall, |now, scope| {
            self.clocks
                .get(scope)
                .map_or(now, |clock| clock.local_before(now))
        })
    }

    /// The wall moment at which the innermost clock of `chain` first reads
    /// `local`: the inverse of a reading. `None` when it never will — some
    /// part of the chain stands frozen short of it.
    #[must_use]
    pub fn wall_of(&self, chain: &[Scope], local: u64) -> Option<u64> {
        chain.iter().rev().try_fold(local, |reading, scope| {
            self.clocks
                .get(scope)
                .map_or(Some(reading), |clock| clock.parent_of(reading))
        })
    }

    /// The wall moment before which `chain`'s history is not kept exactly:
    /// the latest start of the oldest era kept by any clock in it whose older
    /// eras were let go. `None` when nothing was trimmed. A picture of the
    /// chain before it is a guess and is drawn as one.
    #[must_use]
    pub fn horizon_of(&self, chain: &[Scope]) -> Option<u64> {
        chain
            .iter()
            .enumerate()
            .filter_map(|(level, scope)| {
                let clock = self.clocks.get(scope).filter(|clock| clock.trimmed())?;
                self.wall_of(&chain[..level], clock.eras.first()?.at)
            })
            .max()
    }

    /// How `chain` ran between two walls, as stretches of one pace each:
    /// split wherever an era of any clock in it begins, so a stretch's rate,
    /// its freeze and its own clock's rate hold all through it. A leap shows
    /// as the stretch it starts. Empty when `to <= from`.
    #[must_use]
    pub fn segments(&self, chain: &[Scope], from: u64, to: u64) -> Vec<Segment> {
        if to <= from {
            return Vec::new();
        }
        let mut cuts = vec![from];
        for (level, scope) in chain.iter().enumerate() {
            let Some(clock) = self.clocks.get(scope) else {
                continue;
            };
            for era in &clock.eras {
                if let Some(wall) = self.wall_of(&chain[..level], era.at) {
                    if wall > from && wall < to {
                        cuts.push(wall);
                    }
                }
            }
        }
        cuts.sort_unstable();
        cuts.dedup();
        let own_of = |wall: u64| -> Rate {
            let Some((scope, above)) = chain.split_last() else {
                return Rate::ONE;
            };
            let parent = self.reading(above, wall).now;
            self.clocks
                .get(scope)
                .and_then(|clock| clock.era_at(parent))
                .map_or(Rate::ONE, |era| era.rate)
        };
        let mut out: Vec<Segment> = Vec::new();
        for (n, at) in cuts.iter().enumerate() {
            let end = cuts.get(n + 1).copied().unwrap_or(to);
            let reading = self.reading(chain, *at);
            let leap_ms = reading.now.saturating_sub(self.reading_before(chain, *at));
            let segment = Segment {
                from: *at,
                to: end,
                reads: reading.now,
                rate: reading.rate,
                own: own_of(*at),
                frozen_by: reading.frozen_by,
                leap_ms,
            };
            // An era that changed nothing here (a rate set to what it was)
            // is no new stretch.
            match out.last_mut() {
                Some(last) if segment.leap_ms == 0 && last.same_pace(&segment) => {
                    last.to = segment.to
                }
                _ => out.push(segment),
            }
        }
        out
    }

    /// How much of `chain`'s own time passed between two walls, in ms.
    #[must_use]
    pub fn elapsed(&self, chain: &[Scope], from: u64, to: u64) -> u64 {
        self.reading(chain, to)
            .now
            .saturating_sub(self.reading(chain, from).now)
    }

    /// Change the innermost clock of `chain` when the wall reads `wall`.
    /// Answers what it did, in words.
    pub fn alter(&mut self, chain: &[Scope], change: &Change, wall: u64) -> String {
        let Some((scope, above)) = chain.split_last() else {
            return "no clock to change".into();
        };
        let parent = self.reading(above, wall).now;
        self.clocks
            .entry(scope.clone())
            .or_default()
            .change(parent, change);
        format!("{} {}", scope.describe(), change.describe())
    }

    /// The fastest anything here can run against the wall, as an upper bound:
    /// the fastest clock of each level, multiplied down. What the Demiurge
    /// paces its passes by.
    #[must_use]
    pub fn fastest(&self) -> f64 {
        let mut levels = [1.0_f64; 4];
        for (scope, clock) in &self.clocks {
            let level = match scope {
                Scope::Pleroma => 0,
                Scope::Aeon(_) => 1,
                Scope::Archon(_) => 2,
                Scope::Angel { .. } => 3,
            };
            if !clock.frozen() {
                levels[level] = levels[level].max(clock.rate().value());
            }
        }
        levels.iter().product()
    }
}

/// How far a being at some chain depth may bend time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    pub depth: u32,
    /// The fastest rate it may set, and one over it the slowest. 1 means it
    /// may set no rate but the parent's.
    pub fastest: u64,
    /// The farthest one leap may move a clock, in seconds.
    pub horizon: u64,
}

impl Window {
    /// The window at `depth`: Abraxas at 0 sets ×64 down to ×1/64 and leaps a
    /// week; every level below halves both; at [`CHAIN`] nothing is left.
    #[must_use]
    pub fn at(depth: u32) -> Self {
        let room = CHAIN.saturating_sub(depth);
        Self {
            depth,
            fastest: 1_u64 << room,
            horizon: if room == 0 { 0 } else { HORIZON >> depth },
        }
    }

    /// Whether anything may be bent from here at all.
    #[must_use]
    pub const fn open(&self) -> bool {
        self.depth < CHAIN
    }

    /// The rates this window may set, slowest first: the powers of two from
    /// ×1/fastest through ×1 to ×fastest. Only ×1 where nothing may be bent.
    #[must_use]
    pub fn rates(&self) -> Vec<Rate> {
        if !self.open() {
            return vec![Rate::ONE];
        }
        let room = i32::try_from(self.fastest.trailing_zeros()).unwrap_or(0);
        (-room..=room).map(Rate::of_octaves).collect()
    }

    /// The leaps a person is offered — a minute, ten minutes, an hour, six
    /// hours, a day, a week — each with whether this window takes it.
    #[must_use]
    pub fn leaps(&self) -> Vec<(u64, bool)> {
        LEAPS
            .iter()
            .map(|seconds| (*seconds, self.admits(&Change::Leap(*seconds)).is_ok()))
            .collect()
    }

    /// The next rate up (or down) from `rate` among [`Self::rates`]: from a
    /// rate between two of them, the nearer power of two that way.
    ///
    /// # Errors
    ///
    /// Says what the bound is when there is no next rate that way.
    pub fn step(&self, rate: Rate, up: bool) -> Result<Rate, String> {
        let here = rate.octaves();
        let next = if up {
            (here + 1e-9).floor() as i32 + 1
        } else {
            (here - 1e-9).ceil() as i32 - 1
        };
        let next = Rate::of_octaves(next);
        self.admits(&Change::Dilate(next))?;
        Ok(next)
    }

    /// Refuse a change this window does not reach.
    ///
    /// # Errors
    ///
    /// Says what the bound is.
    pub fn admits(&self, change: &Change) -> Result<(), String> {
        if !self.open() {
            return Err(format!(
                "at chain depth {} nothing may bend time: the chain allows it above depth {CHAIN}",
                self.depth
            ));
        }
        match change {
            Change::Dilate(rate) => {
                let fastest = self.fastest as f64;
                if rate.value() > fastest + 1e-9 || rate.value() * fastest < 1.0 - 1e-9 {
                    return Err(format!(
                        "×{} is outside what chain depth {} may set: ×1/{} to ×{}",
                        rate.label(),
                        self.depth,
                        self.fastest,
                        self.fastest
                    ));
                }
            }
            Change::Leap(seconds) if *seconds > self.horizon => {
                return Err(format!(
                    "a leap of {} is past what chain depth {} may take: {} at most",
                    span(*seconds),
                    self.depth,
                    span(self.horizon)
                ));
            }
            _ => {}
        }
        Ok(())
    }
}

/// The chain depth of the imaginary plane this process runs in: 0 in a real
/// Pleroma. A plane is a Pleroma inside a Pleroma, and those in it stand
/// that much further from the top.
#[must_use]
pub fn plane_depth() -> u32 {
    crate::plane::here().map_or(0, |plane| u32::try_from(plane.depth()).unwrap_or(CHAIN))
}

// ── where time is read ──────────────────────────────────────────────────

/// The time a God lives in: its Pleroma's clocks and its place in the
/// chain. `None` when no clock of any Pleroma governs it — then its watches
/// and turns follow the wall, exactly as before there was time.
pub struct Watch {
    time: Time,
    aeon: String,
    god: String,
}

/// The time of the God whose workspace is `god_root`.
#[must_use]
pub fn watch(god_root: &Path) -> Option<Watch> {
    let store = god_root.parent()?;
    let god = god_root.file_name()?.to_string_lossy().into_owned();
    let catalogue = store.join(".universe");
    if !catalogue.join("catalog.json").is_file() && !catalogue.join(FILE).is_file() {
        return None;
    }
    let catalog = crate::multiverse::Catalog::open_in(&catalogue).ok()?;
    catalog
        .all()
        .into_iter()
        .filter(|pleroma| pleroma.root.join(FILE).is_file())
        .find_map(|pleroma| {
            let aeon = pleroma
                .registry_where_it_exists()?
                .placements()
                .get(&god)?
                .clone();
            let time = Time::of(&pleroma.root);
            (!time.still()).then(|| Watch {
                time,
                aeon,
                god: god.clone(),
            })
        })
}

/// [`watch`], read again at most every few seconds per God: for a window
/// that asks once a frame.
#[must_use]
pub fn watch_cached(god_root: &Path) -> Option<std::sync::Arc<Watch>> {
    type Cache =
        std::collections::HashMap<PathBuf, (std::time::Instant, Option<std::sync::Arc<Watch>>)>;
    static CACHE: std::sync::OnceLock<std::sync::Mutex<Cache>> = std::sync::OnceLock::new();
    let mut cache = CACHE
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((at, watch)) = cache.get(god_root) {
        if at.elapsed() < std::time::Duration::from_secs(5) {
            return watch.clone();
        }
    }
    let watch = watch(god_root).map(std::sync::Arc::new);
    cache.insert(
        god_root.to_path_buf(),
        (std::time::Instant::now(), watch.clone()),
    );
    watch
}

impl Watch {
    /// The time of God `god` placed in Aeon `aeon`, under these clocks:
    /// how a caller that already holds the Pleroma's clocks (an Atlas, a
    /// test) asks without reading them again.
    #[must_use]
    pub fn new(time: Time, aeon: &str, god: &str) -> Self {
        Self {
            time,
            aeon: aeon.to_string(),
            god: god.to_string(),
        }
    }

    /// The chain of one being of this God, given every being's
    /// `(id, name, manager)`.
    #[must_use]
    pub fn chain(&self, beings: &[(u64, String, Option<u64>)], id: u64) -> Vec<Scope> {
        chain(Some(&self.aeon), Some(&self.god), &branch(beings, id))
    }

    #[must_use]
    pub fn reading(&self, chain: &[Scope], wall: u64) -> Reading {
        self.time.reading(chain, wall)
    }

    #[must_use]
    pub fn elapsed(&self, chain: &[Scope], from: u64, to: u64) -> u64 {
        self.time.elapsed(chain, from, to)
    }
}

/// Every being of a workspace as `(id, name, manager)`, read from its JSON.
#[must_use]
pub fn beings_of(agents: &[serde_json::Value]) -> Vec<(u64, String, Option<u64>)> {
    agents
        .iter()
        .filter_map(|agent| {
            Some((
                agent["id"].as_u64()?,
                agent["name"].as_str().unwrap_or_default().to_string(),
                agent["manager"].as_u64(),
            ))
        })
        .collect()
}

/// Whether an Aeon's genesis beats now. `wall_beat` is the host's own slow
/// tick, which is the answer while the Aeon keeps the wall's time; once its
/// time is bent the beat is its own — every [`crate::host::GENESIS_EVERY`]
/// seconds of the Aeon's time, never closer than one host pass of the wall,
/// and never while it stands frozen.
#[must_use]
pub fn genesis_due(
    registry: &crate::Registry,
    universe: &crate::Universe,
    wall_beat: bool,
) -> bool {
    let time = Time::of(&registry.root);
    if time.still() {
        return wall_beat;
    }
    let wall = crate::stamp();
    let reading = time.reading(&chain(Some(&universe.id), None, &[]), wall);
    if reading.frozen() {
        return false;
    }
    let path = universe.root.join("genesis.beat");
    let last = std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| {
            record::read(&text)
                .into_iter()
                .find(|form| form.head == "beat")
        })
        .and_then(|form| {
            Some((
                form.at(0).parse::<u64>().ok()?,
                form.at(1).parse::<u64>().ok()?,
            ))
        });
    let due = last.is_none_or(|(aeon, at)| {
        reading.now.saturating_sub(aeon) >= crate::host::GENESIS_EVERY * 1000
            && wall.saturating_sub(at) >= crate::host::EVERY * 1000
    });
    if due {
        let beat = Form::new("beat").text(reading.now).text(wall);
        let _ = crate::atomic_write(
            &path,
            &record::document(
                "The last genesis beat: the Aeon's time, then the wall's (ms).",
                &[beat],
            ),
        );
    }
    due
}

/// The interval Abraxas's standing work in a Pleroma runs at, in wall
/// milliseconds: `every` of the Pleroma's own time. `None` while the Pleroma
/// stands frozen.
#[must_use]
pub fn wall_interval(registry_root: &Path, every_ms: u64) -> Option<u64> {
    let time = Time::of(registry_root);
    let reading = time.reading(&[Scope::Pleroma], crate::stamp());
    if reading.frozen() {
        return None;
    }
    Some(((every_ms as f64 / reading.rate.max(1e-6)).round() as u64).max(10_000))
}

/// A Pleroma's clocks, as a person reads them.
#[must_use]
pub fn render(registry: &crate::Registry, cosmos: &crate::Cosmos) -> String {
    use std::fmt::Write as _;
    let time = Time::of(&registry.root);
    let wall = crate::stamp();
    let mut out = String::new();
    let line = |out: &mut String, pad: &str, name: &str, chain: &[Scope]| {
        let reading = time.reading(chain, wall);
        let own = chain.last().and_then(|scope| time.clock(scope));
        let state = match (&reading.frozen_by, own) {
            (Some(by), _) if Some(by) == chain.last() => "frozen".to_string(),
            (Some(by), _) => format!("still · {} is frozen", by.describe()),
            (None, _) => format!("×{}", label(reading.rate)),
        };
        let lead = reading.lead(wall);
        let lead = match lead {
            0 => String::new(),
            l if l > 0 => format!(" · {} ahead", span(l.unsigned_abs())),
            l => format!(" · {} behind", span(l.unsigned_abs())),
        };
        let own = own
            .filter(|clock| !clock.plain())
            .map_or(String::new(), |clock| {
                if clock.frozen() {
                    " · its own clock frozen".into()
                } else {
                    format!(" · its own ×{}", clock.rate().label())
                }
            });
        let _ = writeln!(out, "{pad}{name}  {state}{lead}{own}");
    };
    line(&mut out, "", "Pleroma", &[Scope::Pleroma]);
    for universe in registry.all() {
        line(
            &mut out,
            "  ",
            &format!("Aeon {}", universe.name),
            &chain(Some(&universe.id), None, &[]),
        );
        for god in cosmos.in_universe(&universe) {
            let beings: Vec<(u64, String, Option<u64>)> = god
                .beings
                .iter()
                .map(|being| (being.id, being.name.clone(), being.manager))
                .collect();
            line(
                &mut out,
                "    ",
                &format!("Archon {}", god.name),
                &chain(Some(&universe.id), Some(&god.id), &[]),
            );
            for being in god.beings.iter().filter(|being| being.id != 0) {
                let branch = branch(&beings, being.id);
                let altered = branch.iter().enumerate().any(|(at, _)| {
                    time.clock(&Scope::Angel {
                        god: god.id.clone(),
                        being: branch[at].clone(),
                    })
                    .is_some_and(|clock| !clock.plain())
                });
                if altered {
                    let pad = "  ".repeat(branch.len() + 2);
                    line(
                        &mut out,
                        &pad,
                        &being.name,
                        &chain(Some(&universe.id), Some(&god.id), &branch),
                    );
                }
            }
        }
    }
    let window = Window::at(plane_depth());
    let _ = write!(
        out,
        "\nAbraxas bends time here from chain depth {} (×1/{} to ×{}, leaps up to {}); each level below halves it.",
        window.depth,
        window.fastest,
        window.fastest,
        span(window.horizon)
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kaos-time-{name}-{}", crate::stamp()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn rates_read_as_ratios() {
        assert_eq!(Rate::parse("2").unwrap(), Rate { num: 2, den: 1 });
        assert_eq!(Rate::parse("1/2").unwrap(), Rate { num: 1, den: 2 });
        assert_eq!(Rate::parse("0.25").unwrap(), Rate { num: 1, den: 4 });
        assert_eq!(Rate::parse("x4").unwrap().label(), "4");
        assert_eq!(Rate::parse("2/4").unwrap().label(), "1/2");
        for bad in ["0", "-1", "", "a", "1/0", "0.0000001"] {
            assert!(Rate::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_first_leap_reads_as_a_leap_and_not_as_trimmed_history() {
        let mut time = Time::default();
        let archon = chain(Some("lab"), Some("scribe"), &[]);
        time.alter(&archon, &Change::Leap(3_600), 10_000_000);
        let clock = time.clock(&Scope::Archon("scribe".into())).unwrap();
        assert!(!clock.trimmed(), "{clock:?}");
        assert_eq!(time.horizon_of(&archon), None);
        assert_eq!(time.reading_before(&archon, 10_000_000), 10_000_000);
        assert_eq!(
            time.reading(&archon, 10_000_000).now,
            10_000_000 + 3_600_000
        );
        let leaps: Vec<u64> = time
            .segments(&archon, 0, 20_000_000)
            .iter()
            .map(|s| s.leap_ms)
            .collect();
        assert_eq!(leaps, [0, 3_600_000]);
    }

    #[test]
    fn time_composes_down_the_chain_and_never_runs_backwards() {
        let mut time = Time::of(&scratch("compose"));
        assert!(time.still());
        let aeon = chain(Some("lab"), None, &[]);
        let archon = chain(Some("lab"), Some("g1"), &[]);
        let angel = chain(Some("lab"), Some("g1"), &["Power".into(), "Scribe".into()]);
        // Nothing bent: every part reads the wall.
        assert_eq!(time.reading(&angel, 5_000).now, 5_000);

        time.alter(&aeon, &Change::Dilate(Rate::parse("2").unwrap()), 10_000);
        time.alter(&archon, &Change::Dilate(Rate::parse("3").unwrap()), 10_000);
        assert!(!time.still());
        let reading = time.reading(&angel, 11_000);
        assert!(
            (reading.rate - 6.0).abs() < 1e-9,
            "rates multiply down the chain"
        );
        assert_eq!(time.elapsed(&angel, 10_000, 11_000), 6_000);
        assert_eq!(time.elapsed(&aeon, 10_000, 11_000), 2_000);
        assert_eq!(time.elapsed(&[Scope::Pleroma], 10_000, 11_000), 1_000);

        // Freezing a Power stands its Angels still with it; the Archon runs on.
        let power = chain(Some("lab"), Some("g1"), &["Power".into()]);
        time.alter(&power, &Change::Freeze, 12_000);
        assert_eq!(time.elapsed(&angel, 12_000, 20_000), 0);
        assert_eq!(
            time.reading(&angel, 20_000).frozen_by,
            Some(Scope::Angel {
                god: "g1".into(),
                being: "Power".into()
            })
        );
        assert!(time.elapsed(&archon, 12_000, 20_000) > 0);
        let before = time.reading(&angel, 20_000).now;
        time.alter(&power, &Change::Thaw, 20_000);
        assert_eq!(
            time.reading(&angel, 20_000).now,
            before,
            "thawing resumes where it stood"
        );
        assert_eq!(
            time.elapsed(&angel, 20_000, 21_000),
            6_000,
            "at the rate it had"
        );

        // A leap moves forward only, and a dilation never moves the reading.
        let at = time.reading(&archon, 30_000).now;
        time.alter(&archon, &Change::Leap(60), 30_000);
        assert_eq!(time.reading(&archon, 30_000).now, at + 60_000);
        let at = time.reading(&archon, 31_000).now;
        time.alter(
            &archon,
            &Change::Dilate(Rate::parse("1/4").unwrap()),
            31_000,
        );
        assert_eq!(time.reading(&archon, 31_000).now, at);
        assert!(time.reading(&archon, 31_001).now >= at);

        // And it is kept as Rebis.
        time.save().unwrap();
        let text = std::fs::read_to_string(&time.path).unwrap();
        assert!(text.contains("(clock \"archon:g1\" (era "), "{text}");
        assert_eq!(Time::of(time.path.parent().unwrap()), time);
    }

    #[test]
    fn the_window_narrows_with_chain_depth() {
        let abraxas = Window::at(0);
        assert_eq!((abraxas.fastest, abraxas.horizon), (64, HORIZON));
        assert!(abraxas
            .admits(&Change::Dilate(Rate::parse("64").unwrap()))
            .is_ok());
        assert!(abraxas
            .admits(&Change::Dilate(Rate::parse("1/64").unwrap()))
            .is_ok());
        assert!(abraxas
            .admits(&Change::Dilate(Rate::parse("65").unwrap()))
            .is_err());
        let archon = Window::at(3);
        assert_eq!(archon.fastest, 8);
        assert!(archon
            .admits(&Change::Dilate(Rate::parse("8").unwrap()))
            .is_ok());
        assert!(archon
            .admits(&Change::Dilate(Rate::parse("16").unwrap()))
            .is_err());
        assert!(archon
            .admits(&Change::Dilate(Rate::parse("1/16").unwrap()))
            .is_err());
        assert!(archon.admits(&Change::Leap(HORIZON / 8)).is_ok());
        assert!(archon.admits(&Change::Leap(HORIZON / 8 + 1)).is_err());
        let bottom = Window::at(CHAIN);
        assert!(!bottom.open());
        assert!(bottom.admits(&Change::Freeze).is_err());
        assert!(Window::at(CHAIN - 1).admits(&Change::Freeze).is_ok());
    }

    #[test]
    fn watches_and_genesis_beat_on_the_time_of_their_part_of_the_chain() {
        let store = scratch("watch");
        let mut registry = crate::Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        let lab = registry.create("lab", "Lab").unwrap();
        let god = store.join("g1");
        std::fs::create_dir_all(&god).unwrap();
        crate::place(&registry, "g1", &lab).unwrap();
        let beings = vec![
            (0, "Ledger".to_string(), None),
            (1, "Warden".to_string(), Some(0)),
        ];
        assert!(
            watch(&god).is_none(),
            "nothing bent: the wall rules, as before"
        );

        // The Aeon runs ×4 from five minutes ago; a ten-minute watch that last
        // fired three minutes ago has lived twelve of its own minutes.
        let wall = crate::stamp();
        let mut time = Time::of(&registry.root);
        time.alter(
            &chain(Some("lab"), None, &[]),
            &Change::Dilate(Rate::parse("4").unwrap()),
            wall - 300_000,
        );
        time.save().unwrap();
        let vigil = crate::Vigil {
            every: 600,
            charge: "Look.".into(),
            last: wall - 180_000,
        };
        assert!(!vigil.due(wall, false), "by the wall it is not due");
        let watching = watch(&god).expect("a bent Aeon governs its Archons");
        let warden = watching.chain(&beings, 1);
        assert_eq!(
            warden.last(),
            Some(&Scope::Angel {
                god: "g1".into(),
                being: "Warden".into()
            })
        );
        let lived = watching.elapsed(&warden, vigil.last, wall);
        assert!((719_000..=721_000).contains(&lived), "{lived}");
        assert!(vigil.due_after(wall, false, lived), "by its own time it is");
        assert!(
            !vigil.due_after(wall, true, lived),
            "and still never interrupts"
        );
        let hot = crate::Vigil {
            last: wall - 30_000,
            ..vigil.clone()
        };
        assert!(
            !hot.due_after(wall, false, 10_000_000),
            "the wallet does not bend: a minute of the wall at least"
        );

        // Freeze the Warden alone: its watch stands, the Archon's runs on.
        time.alter(&warden, &Change::Freeze, wall);
        time.save().unwrap();
        let watching = watch(&god).unwrap();
        assert!(watching
            .reading(&watching.chain(&beings, 1), wall + 1)
            .frozen());
        assert!(!watching
            .reading(&watching.chain(&beings, 0), wall + 1)
            .frozen());

        // The Aeon's genesis beats on the Aeon's time, at most once a pass.
        assert!(
            genesis_due(&registry, &lab, false),
            "a bent Aeon beats on its own, the first time at once"
        );
        assert!(
            !genesis_due(&registry, &lab, true),
            "and not again until its time has passed"
        );
        time.alter(
            &chain(Some("lab"), None, &[]),
            &Change::Freeze,
            crate::stamp(),
        );
        time.save().unwrap();
        std::fs::remove_file(lab.root.join("genesis.beat")).unwrap();
        assert!(
            !genesis_due(&registry, &lab, true),
            "a frozen Aeon brings nothing forth"
        );
        let _ = std::fs::remove_dir_all(&store);
    }

    #[test]
    fn a_clock_is_read_backwards_exactly_where_it_was_read_forwards() {
        let mut time = Time::default();
        let aeon = chain(Some("lab"), None, &[]);
        let archon = chain(Some("lab"), Some("g1"), &[]);
        let rate = |text: &str| Change::Dilate(Rate::parse(text).unwrap());
        time.alter(&aeon, &rate("2"), 10_000);
        time.alter(&archon, &rate("3"), 20_000);
        time.alter(&archon, &Change::Freeze, 30_000);
        time.alter(&archon, &Change::Leap(5), 31_000);
        time.alter(&archon, &Change::Thaw, 40_000);
        time.alter(&archon, &rate("1/4"), 45_000);
        for local in (0..200_000).step_by(997) {
            let Some(wall) = time.wall_of(&archon, local) else {
                panic!("a clock that runs again reaches every reading: {local}");
            };
            assert!(
                time.reading(&archon, wall).now >= local,
                "{local} at {wall}"
            );
            assert!(
                wall == 0 || time.reading(&archon, wall - 1).now < local,
                "{local}: {wall} is the first"
            );
        }
        // Frozen for good, a clock never reaches past where it stands.
        time.alter(&aeon, &Change::Freeze, 50_000);
        let stood = time.reading(&archon, 50_000).now;
        assert_eq!(time.wall_of(&archon, stood + 1), None);
        // The past is read as it ran then, not as it runs now.
        let then = time.reading(&archon, 25_000);
        assert!((then.rate - 6.0).abs() < 1e-9, "{then:?}");
        assert_eq!(
            time.reading(&archon, 35_000).frozen_by,
            Some(Scope::Archon("g1".into()))
        );
        assert_eq!(
            time.reading(&archon, 60_000).frozen_by,
            Some(Scope::Aeon("lab".into()))
        );
    }

    #[test]
    fn segments_split_a_chain_where_any_clock_in_it_changed() {
        let minute = 60_000;
        let t0 = 1_000 * minute;
        let mut time = Time::default();
        let aeon = chain(Some("lab"), None, &[]);
        let archon = chain(Some("lab"), Some("g1"), &[]);
        time.alter(&aeon, &Change::Dilate(Rate::parse("2").unwrap()), t0);
        time.alter(
            &archon,
            &Change::Dilate(Rate::parse("3").unwrap()),
            t0 + 10 * minute,
        );
        time.alter(&archon, &Change::Freeze, t0 + 40 * minute);
        time.alter(&archon, &Change::Leap(3_600), t0 + 50 * minute);
        let segments = time.segments(&archon, t0 - 10 * minute, t0 + 60 * minute);
        let paces: Vec<(u64, f64, u64)> = segments
            .iter()
            .map(|s| ((s.from + 10 * minute - t0) / minute, s.rate, s.leap_ms))
            .collect();
        assert_eq!(
            paces,
            vec![
                (0, 1.0, 0),
                (10, 2.0, 0),
                (20, 6.0, 0),
                (50, 0.0, 0),
                (60, 0.0, 3_600_000)
            ],
            "{segments:#?}"
        );
        assert_eq!(segments[2].own, Rate::parse("3").unwrap());
        assert_eq!(
            segments[1].own,
            Rate::ONE,
            "the Archon's own clock was plain then"
        );
        assert_eq!(segments[3].frozen_by, Some(Scope::Archon("g1".into())));
        // Every stretch, with its leaps, adds up to what the chain lived.
        let lived: u64 = segments.iter().map(|s| s.lived() + s.leap_ms).sum();
        assert_eq!(
            lived,
            time.elapsed(&archon, t0 - 10 * minute, t0 + 60 * minute)
        );
        for segment in &segments {
            assert_eq!(segment.reads, time.reading(&archon, segment.from).now);
        }
        // The Aeon's lane is one flat ×2 from t0: what happens below it is not its.
        let lane = time.segments(&aeon, t0, t0 + 60 * minute);
        assert_eq!(lane.len(), 1);
        assert!((lane[0].rate - 2.0).abs() < 1e-9);
        assert!(time.segments(&aeon, t0, t0).is_empty());
        assert_eq!(time.horizon_of(&archon), None, "nothing let go yet");
        // Past the eras a clock keeps, its history is trimmed, and says so.
        for n in 0..(ERAS_KEPT as u64 + 2) {
            let change = if n % 2 == 0 {
                Change::Thaw
            } else {
                Change::Freeze
            };
            time.alter(&archon, &change, t0 + (70 + n) * minute);
        }
        let horizon = time.horizon_of(&archon).expect("trimmed");
        assert!(horizon > t0 + 60 * minute, "{horizon}");
    }

    #[test]
    fn a_window_offers_its_detents_and_leaps() {
        let rates: Vec<String> = Window::at(4).rates().into_iter().map(Rate::label).collect();
        assert_eq!(rates, ["1/4", "1/2", "1", "2", "4"]);
        assert_eq!(Window::at(0).rates().len(), 13);
        assert_eq!(Window::at(CHAIN).rates(), vec![Rate::ONE]);
        let leaps = Window::at(3).leaps();
        assert_eq!(leaps.len(), LEAPS.len());
        assert!(leaps.iter().find(|(s, _)| *s == 3_600).unwrap().1);
        assert!(
            !leaps.iter().find(|(s, _)| *s == HORIZON).unwrap().1,
            "a week is past depth 3"
        );
        let window = Window::at(4);
        assert_eq!(window.step(Rate::ONE, true).unwrap().label(), "2");
        assert_eq!(
            window
                .step(Rate::parse("3").unwrap(), true)
                .unwrap()
                .label(),
            "4"
        );
        assert_eq!(
            window
                .step(Rate::parse("3").unwrap(), false)
                .unwrap()
                .label(),
            "2"
        );
        assert_eq!(
            window
                .step(Rate::parse("1/2").unwrap(), false)
                .unwrap()
                .label(),
            "1/4"
        );
        assert!(window
            .step(Rate::parse("4").unwrap(), true)
            .unwrap_err()
            .contains("chain depth 4"));
        assert_eq!(Rate::of_octaves(-3).label(), "1/8");
        assert!((Rate::parse("8").unwrap().octaves() - 3.0).abs() < 1e-12);
    }

    #[test]
    fn a_branch_is_read_from_the_archon_down() {
        let beings = vec![
            (0, "Ledger".to_string(), None),
            (1, "Power".to_string(), Some(0)),
            (2, "Scribe".to_string(), Some(1)),
            (3, "Loop".to_string(), Some(4)),
            (4, "Pool".to_string(), Some(3)),
        ];
        assert!(branch(&beings, 0).is_empty());
        assert_eq!(
            branch(&beings, 2),
            vec!["Power".to_string(), "Scribe".to_string()]
        );
        assert!(branch(&beings, 3).is_empty(), "a loop is no branch");
        assert_eq!(
            Scope::parse(
                &Scope::Angel {
                    god: "g".into(),
                    being: "A".into()
                }
                .key()
            )
            .unwrap()
            .key(),
            "angel:g/A"
        );
        assert!(Scope::parse("nowhere").is_err());
    }
}
