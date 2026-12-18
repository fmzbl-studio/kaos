//! Commands: every change the Loom makes, as one typed verb.
//!
//! A control does not cast or order on its own. It builds a [`Command`] and
//! hands it to [`Studio::issue`], which plans it against what the Atlas
//! says is there — refusing, with the framework's own words, what the
//! person may not do or what would change nothing — then raises the one
//! question it needs (a leap, which time never undoes), sends it the way
//! that part of the system takes it (a rite through delivery, or an order
//! to a God's own workspace), writes a line to the Log, and keeps its
//! inverse so Ctrl+Z can take it back.
//!
//! Undo is honest. Only what has an exact inverse is kept; a leap, a retry
//! or a stop is not. And an undo checks the state first: if somebody else
//! changed the same thing since, it says so rather than reversing their
//! change blindly.

use std::collections::VecDeque;
use std::path::PathBuf;

use kaos_universe::rite::Rite;
use kaos_universe::time::{Change, Rate, Scope};

use super::{now_ms, Cell};
use crate::multiverse::{Ask, Studio};

/// The most commands the ledger keeps to undo.
const KEPT: usize = 50;

/// What an Angel order asks of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AgentAct {
    Retry,
    Pause,
    Resume,
    Stop,
}

impl AgentAct {
    fn word(self) -> &'static str {
        match self {
            Self::Retry => "retry",
            Self::Pause => "pause",
            Self::Resume => "resume",
            Self::Stop => "stop",
        }
    }
}

/// One change the Loom can make.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Command {
    /// Bend one clock: dilate, freeze, thaw — or leap, which asks first.
    Tempo { scope: Scope, change: Change },
    /// Set one clock to a rate and a freeze, casting only what differs.
    /// `Clock { rate: Rate::ONE, frozen: false }` is Restore.
    Clock {
        scope: Scope,
        rate: Rate,
        frozen: bool,
    },
    /// Mute: hold an Archon's new work, or release it.
    Hold { archon: String, on: bool },
    /// Arm: an Archon coordinates on its own, or asks.
    Auto { archon: String, on: bool },
    /// An order to one Angel of an Archon.
    Agent {
        archon: String,
        being: u64,
        act: AgentAct,
    },
    /// Many commands as one: what a batch over the picked bodies sends.
    /// Each part is planned on its own (a part already so, or out of reach,
    /// is left out and the rest still go); the rites into one Aeon go as
    /// one casting; undo takes the whole batch back as one entry.
    Batch {
        label: String,
        commands: Vec<Command>,
    },
}

/// How a planned command leaves the window.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Route {
    /// Rites, in one casting, into the Aeon `universe` (empty: the active one).
    Rites { rites: Vec<Rite>, universe: String },
    /// An order to the God whose workspace is at `root`.
    Order {
        root: PathBuf,
        order: crate::god::Order,
    },
    /// Several routes, sent in order: a batch.
    Many(Vec<Route>),
}

/// What can be seen of a command's effect: undo checks it is still so.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum State {
    Clock {
        scope: Scope,
        rate: Rate,
        frozen: bool,
    },
    Held {
        archon: String,
        on: bool,
    },
    Auto {
        archon: String,
        on: bool,
    },
    Paused {
        archon: String,
        being: u64,
        on: bool,
    },
    /// A batch's parts, in the order its inverse lists them.
    Many(Vec<State>),
}

/// A command planned against what is there: ready to send.
#[derive(Clone, Debug)]
pub(crate) struct Plan {
    /// For the Log and the undo menu: "Aeon Kenoma runs at ×2".
    pub(crate) label: String,
    pub(crate) route: Route,
    /// A question to put first; the command goes no further until it is
    /// answered (the answer sends it).
    pub(crate) ask: Option<Ask>,
    /// The exact inverse, or why there is none.
    pub(crate) undo: Result<Command, &'static str>,
    /// How things stand before, and how they will once it lands.
    pub(crate) before: Option<State>,
    pub(crate) after: Option<State>,
}

/// One command done, kept to undo.
#[derive(Clone, Debug)]
pub(crate) struct Done {
    pub(crate) label: String,
    pub(crate) command: Command,
    pub(crate) inverse: Command,
    before: Option<State>,
    after: Option<State>,
}

/// What the Loom did this session that can be taken back, and what was.
#[derive(Default)]
pub(crate) struct Ledger {
    pub(crate) done: VecDeque<Done>,
    pub(crate) undone: Vec<Done>,
}

impl Ledger {
    fn keep(&mut self, done: Done) {
        self.done.push_back(done);
        while self.done.len() > KEPT {
            self.done.pop_front();
        }
    }
}

impl Command {
    /// Plan it against what the Studio sees now.
    ///
    /// # Errors
    ///
    /// Why it cannot or need not be done: the time window's bound, a clock
    /// already so, an Archon or Angel that is not there.
    #[allow(dead_code)] // the preflight a batch reads before it sends anything
    pub(crate) fn plan(&self, s: &Studio) -> Result<Plan, String> {
        self.plan_from(s, None)
    }

    /// Plan it as though things stood as `assumed` rather than as the Studio
    /// sees them: how an undo is planned, from the state its command left —
    /// which may not have landed yet. Nothing is refused as already so then.
    fn plan_from(&self, s: &Studio, assumed: Option<&State>) -> Result<Plan, String> {
        let clock = match assumed {
            Some(State::Clock { rate, frozen, .. }) => Some((*rate, *frozen)),
            _ => None,
        };
        let switch = match assumed {
            Some(State::Held { on, .. } | State::Auto { on, .. } | State::Paused { on, .. }) => {
                Some(*on)
            }
            _ => None,
        };
        match self {
            Self::Batch { label, commands } => plan_batch(s, label, commands, assumed),
            Self::Tempo { scope, change } => plan_tempo(s, scope, change, clock),
            Self::Clock {
                scope,
                rate,
                frozen,
            } => plan_clock(s, scope, *rate, *frozen, clock),
            Self::Hold { archon, on } | Self::Auto { archon, on } => {
                let hold = matches!(self, Self::Hold { .. });
                let track = s
                    .loom
                    .model
                    .archon(archon)
                    .ok_or_else(|| format!("no Archon {archon} here"))?;
                let now = switch.unwrap_or(if hold { track.held } else { track.auto });
                if switch.is_none() && now == *on {
                    return Err(format!(
                        "{} is {} already",
                        track.name,
                        switch_word(hold, *on)
                    ));
                }
                let state = |on: bool| {
                    if hold {
                        State::Held {
                            archon: archon.clone(),
                            on,
                        }
                    } else {
                        State::Auto {
                            archon: archon.clone(),
                            on,
                        }
                    }
                };
                Ok(Plan {
                    label: format!("{} {}", track.name, switch_word(hold, *on)),
                    route: Route::Order {
                        root: track.root.clone(),
                        order: if hold {
                            crate::god::Order::Hold(*on)
                        } else {
                            crate::god::Order::Auto(*on)
                        },
                    },
                    ask: None,
                    undo: Ok(if hold {
                        Self::Hold {
                            archon: archon.clone(),
                            on: !on,
                        }
                    } else {
                        Self::Auto {
                            archon: archon.clone(),
                            on: !on,
                        }
                    }),
                    before: Some(state(now)),
                    after: Some(state(*on)),
                })
            }
            Self::Agent { archon, being, act } => {
                let track = s
                    .loom
                    .model
                    .archon(archon)
                    .ok_or_else(|| format!("no Archon {archon} here"))?;
                let angel = track
                    .angels
                    .iter()
                    .find(|a| a.id == *being)
                    .ok_or_else(|| format!("no Angel {being} serves {}", track.name))?;
                let held = angel.cell == Cell::Held;
                match act {
                    AgentAct::Pause if held && switch.is_none() => {
                        return Err(format!("{} is held already", angel.name))
                    }
                    AgentAct::Resume if !held && switch.is_none() => {
                        return Err(format!("{} is not held", angel.name))
                    }
                    _ => {}
                }
                let paused = |on: bool| State::Paused {
                    archon: archon.clone(),
                    being: *being,
                    on,
                };
                let (undo, before, after) = match act {
                    AgentAct::Pause => (
                        Ok(Self::Agent {
                            archon: archon.clone(),
                            being: *being,
                            act: AgentAct::Resume,
                        }),
                        Some(paused(false)),
                        Some(paused(true)),
                    ),
                    AgentAct::Resume => (
                        Ok(Self::Agent {
                            archon: archon.clone(),
                            being: *being,
                            act: AgentAct::Pause,
                        }),
                        Some(paused(true)),
                        Some(paused(false)),
                    ),
                    AgentAct::Retry => (
                        Err("a retry hands the work out again; it cannot be called back"),
                        None,
                        None,
                    ),
                    AgentAct::Stop => (
                        Err("a stopped turn is over; it cannot be resumed where it was"),
                        None,
                        None,
                    ),
                };
                Ok(Plan {
                    label: format!("{} of {}: {}", angel.name, track.name, act.word()),
                    route: Route::Order {
                        root: track.root.clone(),
                        order: crate::god::Order::Agent {
                            id: *being,
                            action: act.word().into(),
                        },
                    },
                    ask: None,
                    undo,
                    before,
                    after,
                })
            }
        }
    }
}

fn switch_word(hold: bool, on: bool) -> &'static str {
    match (hold, on) {
        (true, true) => "held",
        (true, false) => "released",
        (false, true) => "on Auto",
        (false, false) => "off Auto",
    }
}

/// The clock as the Atlas last read it: its rate and whether it stands.
fn clock_now(s: &Studio, scope: &Scope) -> Option<(Rate, bool)> {
    let atlas = s.loom.atlas.as_deref()?;
    Some(
        atlas
            .time()
            .clock(scope)
            .map_or((Rate::ONE, false), |clock| (clock.rate(), clock.frozen())),
    )
}

/// What a clock is called, and which Aeon a rite bending it is cast into.
fn named(s: &Studio, scope: &Scope) -> (String, String) {
    match s
        .loom
        .atlas
        .as_deref()
        .and_then(|atlas| atlas.find_scope(scope))
    {
        Some(node) => (node.title(), node.aeon.clone().unwrap_or_default()),
        None => {
            let aeon = match scope {
                Scope::Aeon(id) => id.clone(),
                _ => String::new(),
            };
            (scope.describe(), aeon)
        }
    }
}

fn plan_tempo(
    s: &Studio,
    scope: &Scope,
    change: &Change,
    assumed: Option<(Rate, bool)>,
) -> Result<Plan, String> {
    s.loom_reach().admits(change)?;
    let (title, universe) = named(s, scope);
    let now = assumed.or_else(|| clock_now(s, scope));
    if let Some((rate, frozen)) = now.filter(|_| assumed.is_none()) {
        match change {
            Change::Dilate(new) if *new == rate => {
                return Err(format!("{title} runs at ×{} already", rate.label()))
            }
            Change::Freeze if frozen => return Err(format!("{title} stands frozen already")),
            Change::Thaw if !frozen => return Err(format!("{title} is not frozen")),
            _ => {}
        }
    }
    let label = format!("{title} {}", change.describe());
    if let Change::Leap(seconds) = change {
        let falls = s
            .loom
            .atlas
            .as_deref()
            .and_then(|atlas| {
                Some(
                    atlas
                        .falls_due(atlas.find_scope(scope)?.id, *seconds, now_ms())
                        .len(),
                )
            })
            .unwrap_or(0);
        return Ok(Plan {
            label: label.clone(),
            route: Route::Rites {
                rites: vec![Rite::Tempo {
                    scope: scope.clone(),
                    change: change.clone(),
                }],
                universe: universe.clone(),
            },
            ask: Some(Ask::Leap {
                scope: scope.clone(),
                seconds: *seconds,
                label: title,
                universe,
                falls,
            }),
            undo: Err("time does not run back: a leap cannot be undone"),
            before: None,
            after: None,
        });
    }
    let (before, after) = match now {
        Some((rate, frozen)) => {
            let after = match change {
                Change::Dilate(new) => (*new, frozen),
                Change::Freeze => (rate, true),
                Change::Thaw => (rate, false),
                Change::Leap(_) => (rate, frozen),
            };
            (Some((rate, frozen)), Some(after))
        }
        None => (None, None),
    };
    let state = |(rate, frozen): (Rate, bool)| State::Clock {
        scope: scope.clone(),
        rate,
        frozen,
    };
    Ok(Plan {
        label,
        route: Route::Rites {
            rites: vec![Rite::Tempo {
                scope: scope.clone(),
                change: change.clone(),
            }],
            universe,
        },
        ask: None,
        undo: match before {
            Some((rate, frozen)) => Ok(Command::Clock {
                scope: scope.clone(),
                rate,
                frozen,
            }),
            None => match change {
                Change::Freeze => Ok(Command::Tempo {
                    scope: scope.clone(),
                    change: Change::Thaw,
                }),
                Change::Thaw => Ok(Command::Tempo {
                    scope: scope.clone(),
                    change: Change::Freeze,
                }),
                _ => Err("the clock was not read yet, so what it was is not known"),
            },
        },
        before: before.map(state),
        after: after.map(state),
    })
}

fn plan_clock(
    s: &Studio,
    scope: &Scope,
    rate: Rate,
    frozen: bool,
    assumed: Option<(Rate, bool)>,
) -> Result<Plan, String> {
    let reach = s.loom_reach();
    let (title, universe) = named(s, scope);
    let (was_rate, was_frozen) = assumed
        .or_else(|| clock_now(s, scope))
        .unwrap_or((Rate::ONE, false));
    let mut rites = Vec::new();
    // Thaw before the rate, freeze after it: the order `restore` keeps.
    if was_frozen && !frozen {
        rites.push(Change::Thaw);
    }
    if was_rate != rate {
        rites.push(Change::Dilate(rate));
    }
    if frozen && !was_frozen {
        rites.push(Change::Freeze);
    }
    if rites.is_empty() {
        return Err(format!("{title} is so already"));
    }
    for change in &rites {
        reach.admits(change)?;
    }
    let label = if rate == Rate::ONE && !frozen {
        format!("{title} restored to its parent's time")
    } else {
        format!(
            "{title} set to ×{}{}",
            rate.label(),
            if frozen { ", frozen" } else { "" }
        )
    };
    Ok(Plan {
        label,
        route: Route::Rites {
            rites: rites
                .into_iter()
                .map(|change| Rite::Tempo {
                    scope: scope.clone(),
                    change,
                })
                .collect(),
            universe,
        },
        ask: None,
        undo: Ok(Command::Clock {
            scope: scope.clone(),
            rate: was_rate,
            frozen: was_frozen,
        }),
        before: Some(State::Clock {
            scope: scope.clone(),
            rate: was_rate,
            frozen: was_frozen,
        }),
        after: Some(State::Clock {
            scope: scope.clone(),
            rate,
            frozen,
        }),
    })
}

/// Plan a batch: every part on its own, from where an undo left it when
/// `assumed` lists the parts; the parts that would change nothing or are
/// out of reach are left out. Rites into one Aeon join one casting.
fn plan_batch(
    s: &Studio,
    label: &str,
    commands: &[Command],
    assumed: Option<&State>,
) -> Result<Plan, String> {
    let parts = match assumed {
        Some(State::Many(parts)) => Some(parts),
        _ => None,
    };
    let mut casts: Vec<(String, Vec<Rite>)> = Vec::new();
    let mut orders: Vec<Route> = Vec::new();
    let mut inverses: Vec<Command> = Vec::new();
    let mut undo: Option<&'static str> = None;
    let (mut before, mut after) = (Some(Vec::new()), Some(Vec::new()));
    let mut refused: Vec<String> = Vec::new();
    for (n, command) in commands.iter().enumerate() {
        let plan = match command.plan_from(s, parts.and_then(|parts| parts.get(n))) {
            Ok(plan) if plan.ask.is_some() => {
                refused.push(format!("{} asks first; do it alone", plan.label));
                continue;
            }
            Ok(plan) => plan,
            Err(why) => {
                refused.push(why);
                continue;
            }
        };
        fn join(route: Route, casts: &mut Vec<(String, Vec<Rite>)>, orders: &mut Vec<Route>) {
            match route {
                Route::Rites { rites, universe } => {
                    match casts.iter_mut().find(|(u, _)| *u == universe) {
                        Some((_, joined)) => joined.extend(rites),
                        None => casts.push((universe, rites)),
                    }
                }
                Route::Many(routes) => routes.into_iter().for_each(|r| join(r, casts, orders)),
                order @ Route::Order { .. } => orders.push(order),
            }
        }
        join(plan.route, &mut casts, &mut orders);
        match plan.undo {
            Ok(inverse) => inverses.push(inverse),
            Err(why) => undo = undo.or(Some(why)),
        }
        match (plan.before, plan.after) {
            (Some(b), Some(a)) => {
                if let (Some(before), Some(after)) = (before.as_mut(), after.as_mut()) {
                    before.push(b);
                    after.push(a);
                }
            }
            _ => (before, after) = (None, None),
        }
    }
    if casts.is_empty() && orders.is_empty() {
        return Err(match refused.as_slice() {
            [] => format!("{label}: nothing to do"),
            [one] => one.clone(),
            many => format!("{label}: nothing to do — {}", many.join("; ")),
        });
    }
    let mut routes: Vec<Route> = casts
        .into_iter()
        .map(|(universe, rites)| Route::Rites { rites, universe })
        .collect();
    routes.extend(orders);
    Ok(Plan {
        label: if refused.is_empty() {
            label.to_string()
        } else {
            format!("{label} ({} left out)", refused.len())
        },
        route: Route::Many(routes),
        ask: None,
        undo: match undo {
            None => Ok(Command::Batch {
                label: label.to_string(),
                commands: inverses,
            }),
            Some(why) => Err(why),
        },
        before: before.map(State::Many),
        after: after.map(State::Many),
    })
}

impl Studio {
    /// Do one command: plan it, ask when it must, send it, log it and keep
    /// its inverse. Every new Loom control acts through here.
    ///
    /// # Errors
    ///
    /// Why it was not done; the same words are put in the status bar.
    pub(crate) fn issue(&mut self, command: Command) -> Result<(), String> {
        self.issue_as(command, None, true)
    }

    fn issue_as(
        &mut self,
        command: Command,
        assumed: Option<&State>,
        record: bool,
    ) -> Result<(), String> {
        let plan = match command.plan_from(self, assumed) {
            Ok(plan) => plan,
            Err(why) => {
                self.notice = Some(why.clone());
                return Err(why);
            }
        };
        if let Some(ask) = plan.ask {
            self.ask(ask);
            return Ok(());
        }
        self.send_route(plan.route);
        self.note(format!("Loom: {}", plan.label));
        if record {
            self.loom.ledger.undone.clear();
        }
        if let Ok(inverse) = plan.undo {
            if record {
                self.loom.ledger.keep(Done {
                    label: plan.label,
                    command,
                    inverse,
                    before: plan.before,
                    after: plan.after,
                });
            }
        }
        Ok(())
    }

    /// Put a planned route on its way.
    pub(crate) fn send_route(&mut self, route: Route) {
        match route {
            Route::Rites { rites, universe } => self.cast_all(rites, &universe, "loom"),
            Route::Order { root, order } => self.order(&root, order),
            Route::Many(routes) => routes.into_iter().for_each(|route| self.send_route(route)),
        }
    }

    /// How a state stands now, if it can be seen yet.
    fn standing(&self, state: &State) -> Option<bool> {
        Some(match state {
            State::Clock {
                scope,
                rate,
                frozen,
            } => clock_now(self, scope)? == (*rate, *frozen),
            State::Held { archon, on } => self.loom.model.archon(archon)?.held == *on,
            State::Auto { archon, on } => self.loom.model.archon(archon)?.auto == *on,
            State::Paused { archon, being, on } => {
                (self
                    .loom
                    .model
                    .archon(archon)?
                    .angels
                    .iter()
                    .find(|a| a.id == *being)?
                    .cell
                    == Cell::Held)
                    == *on
            }
            // A batch stands as left while any part does; it was changed
            // since only when every part was.
            State::Many(parts) => {
                let seen: Vec<bool> = parts
                    .iter()
                    .filter_map(|part| self.standing(part))
                    .collect();
                if seen.is_empty() {
                    return None;
                }
                seen.contains(&true)
            }
        })
    }

    /// Take back the last command, if it still stands as it was left — or
    /// has not landed yet. Anything else changed it since, and is left be.
    ///
    /// # Errors
    ///
    /// Nothing to undo, or why not.
    pub(crate) fn loom_undo(&mut self) -> Result<(), String> {
        let Some(done) = self.loom.ledger.done.pop_back() else {
            return Err("Nothing the Loom did can be undone".into());
        };
        let as_left = done.after.as_ref().and_then(|state| self.standing(state));
        let as_found = done.before.as_ref().and_then(|state| self.standing(state));
        if as_left == Some(false) && as_found == Some(false) {
            let why = format!(
                "Not undone: {} was changed since by something else",
                done.label
            );
            self.notice = Some(why.clone());
            return Err(why);
        }
        let label = done.label.clone();
        // Planned from where the command left things, so an undo of one not
        // landed yet still goes out after it, and puts things back.
        if let Err(why) = self.issue_as(done.inverse.clone(), done.after.as_ref(), false) {
            self.loom.ledger.done.push_back(done);
            return Err(why);
        }
        self.notice = None;
        self.note(format!("Loom: undid {label}"));
        self.loom.ledger.undone.push(done);
        Ok(())
    }

    /// Do again what was last undone.
    ///
    /// # Errors
    ///
    /// Nothing to redo, or why it cannot be done now.
    pub(crate) fn loom_redo(&mut self) -> Result<(), String> {
        let Some(done) = self.loom.ledger.undone.pop() else {
            return Err("Nothing was undone".into());
        };
        let undone = std::mem::take(&mut self.loom.ledger.undone);
        let result = self.issue(done.command.clone());
        self.loom.ledger.undone = undone;
        if result.is_err() {
            self.loom.ledger.undone.push(done);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::multiverse::loom::atlas::tests::pin_time_fixture;
    use crate::multiverse::loom::tests::populate;
    use crate::multiverse::Request;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "kaos-loom-command-{name}-{}-{}",
            std::process::id(),
            now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn peopled(name: &str) -> (Studio, PathBuf) {
        let store = scratch(name);
        let mut studio = Studio::open_in(store.clone());
        populate(&mut studio, &store);
        let open = studio.open.id.clone();
        studio
            .loom
            .refresh(&open, &studio.universes, &studio.world, &studio.grove, None);
        pin_time_fixture(&mut studio);
        studio.requests.clear();
        (studio, store)
    }

    fn rites(studio: &Studio) -> Vec<(Rite, String, String)> {
        studio
            .requests
            .iter()
            .filter_map(|r| match r {
                Request::Cast(casting, _) => Some(
                    casting
                        .rites
                        .iter()
                        .map(|rite| (rite.clone(), casting.universe.clone(), casting.by.clone()))
                        .collect::<Vec<_>>(),
                ),
                _ => None,
            })
            .flatten()
            .collect()
    }

    #[test]
    fn a_tempo_is_cast_by_the_loom_into_its_aeon_and_undone_exactly() {
        let (mut studio, store) = peopled("tempo");
        let archon = Scope::Archon("origin-1".into());
        studio
            .issue(Command::Tempo {
                scope: archon.clone(),
                change: Change::Dilate(Rate { num: 4, den: 1 }),
            })
            .unwrap();
        let cast = rites(&studio);
        assert_eq!(cast.len(), 1);
        assert_eq!(
            cast[0].0,
            Rite::Tempo {
                scope: archon.clone(),
                change: Change::Dilate(Rate { num: 4, den: 1 })
            }
        );
        assert_eq!((cast[0].1.as_str(), cast[0].2.as_str()), ("origin", "loom"));
        assert_eq!(studio.loom.ledger.done.len(), 1);
        // Undo, before it has even landed: back to ×1, running.
        studio.requests.clear();
        studio.loom_undo().unwrap();
        assert_eq!(
            rites(&studio)[0].0,
            Rite::Tempo {
                scope: archon.clone(),
                change: Change::Dilate(Rate::ONE)
            }
        );
        assert!(studio.loom.ledger.done.is_empty());
        assert_eq!(studio.loom.ledger.undone.len(), 1);
        studio.requests.clear();
        studio.loom_redo().unwrap();
        assert_eq!(
            rites(&studio)[0].0,
            Rite::Tempo {
                scope: archon,
                change: Change::Dilate(Rate { num: 4, den: 1 })
            }
        );
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn a_change_past_the_window_or_to_what_is_already_so_is_refused_before_it_is_sent() {
        let (mut studio, store) = peopled("refused");
        let refused = studio
            .issue(Command::Tempo {
                scope: Scope::Pleroma,
                change: Change::Dilate(Rate { num: 128, den: 1 }),
            })
            .unwrap_err();
        assert!(refused.contains("chain depth 0"), "{refused}");
        let already = studio
            .issue(Command::Tempo {
                scope: Scope::Aeon("kenoma".into()),
                change: Change::Dilate(Rate { num: 2, den: 1 }),
            })
            .unwrap_err();
        assert!(already.contains("already"), "{already}");
        let frozen = studio
            .issue(Command::Tempo {
                scope: Scope::Archon("kenoma-1".into()),
                change: Change::Freeze,
            })
            .unwrap_err();
        assert!(frozen.contains("frozen already"), "{frozen}");
        assert!(studio.requests.is_empty(), "nothing reached delivery");
        assert_eq!(studio.notice.as_deref(), Some(frozen.as_str()));
        // Restore thaws the frozen Archon and puts nothing else back.
        studio
            .issue(Command::Clock {
                scope: Scope::Archon("kenoma-1".into()),
                rate: Rate::ONE,
                frozen: false,
            })
            .unwrap();
        assert_eq!(
            rites(&studio)
                .iter()
                .map(|(r, ..)| r.clone())
                .collect::<Vec<_>>(),
            vec![Rite::Tempo {
                scope: Scope::Archon("kenoma-1".into()),
                change: Change::Thaw
            }]
        );
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn a_leap_asks_first_and_cannot_be_undone() {
        let (mut studio, store) = peopled("leap");
        studio
            .issue(Command::Tempo {
                scope: Scope::Aeon("ledger".into()),
                change: Change::Leap(3_600),
            })
            .unwrap();
        assert!(studio.requests.is_empty(), "a leap waits for its answer");
        assert!(
            matches!(&studio.ask, Some(Ask::Leap { seconds: 3_600, universe, .. }) if universe == "ledger"),
            "{:?}",
            studio.ask
        );
        assert!(studio.loom.ledger.done.is_empty(), "nothing to undo");
        let past = studio
            .issue(Command::Tempo {
                scope: Scope::Pleroma,
                change: Change::Leap(kaos_universe::time::HORIZON + 1),
            })
            .unwrap_err();
        assert!(past.contains("at most"), "{past}");
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn an_undo_leaves_alone_what_somebody_else_changed_since() {
        let (mut studio, store) = peopled("raced");
        let aeon = Scope::Aeon("ledger".into());
        studio
            .issue(Command::Tempo {
                scope: aeon.clone(),
                change: Change::Freeze,
            })
            .unwrap();
        // Meanwhile another surface set it to ×8, running.
        let now = now_ms();
        let mut time = crate::multiverse::loom::atlas::tests::fixture_time(now / 60_000 * 60_000);
        time.alter(
            &kaos_universe::time::chain(Some("ledger"), None, &[]),
            &Change::Dilate(Rate { num: 8, den: 1 }),
            now,
        );
        crate::multiverse::loom::atlas::tests::pin_atlas(&mut studio, time);
        studio.requests.clear();
        let why = studio.loom_undo().unwrap_err();
        assert!(why.contains("changed since"), "{why}");
        assert!(studio.requests.is_empty());
        // Orders round-trip through the God's workspace, and undo the same way.
        studio
            .issue(Command::Hold {
                archon: "origin-2".into(),
                on: true,
            })
            .unwrap();
        assert!(matches!(
            studio.requests.last(),
            Some(Request::Order {
                order: crate::god::Order::Hold(true),
                ..
            })
        ));
        studio.loom_undo().unwrap();
        assert!(matches!(
            studio.requests.last(),
            Some(Request::Order {
                order: crate::god::Order::Hold(false),
                ..
            })
        ));
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }
}
