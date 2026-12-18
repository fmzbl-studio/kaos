//! The terminal Universe: one implementation, two front doors.
//!
//! `kaos pleroma …` in a shell and `/pleroma …` in the terminal app call
//! [`run`] with the same words and get the same text back. The only difference
//! is [`Ink`]: a shell that owns a terminal gets colour, a pane that renders
//! its own styling does not.
//!
//! The output is laid out rather than printed. A person reading `kaos pleroma`
//! should see the shape of the multiverse — which universes exist, which is
//! active, what is bonded to what, which Gods are awake, what the memory says
//! is happening — in one screen, and should never have to run a second command
//! to find out what to do next.

use std::fmt::Write as _;

use crate::chronicle::{self, Chronicle, Fact, Memory};
use crate::cosmos::Cosmos;
use crate::host::{self, Scope};
use crate::incarnation;
use crate::law::{self, Law};
use crate::library;
use crate::multiverse::Catalog;
use crate::ritual::{plan, Casting, Officiant};
use crate::universes::{Flow, Gods, Registry, Universe};
use crate::{delivery, rite::Rite};

/// Terminal styling, or nothing at all.
#[derive(Clone, Copy)]
pub struct Ink {
    pub colour: bool,
}

impl Ink {
    #[must_use]
    pub const fn plain() -> Self {
        Self { colour: false }
    }

    fn wrap(self, code: &str, text: &str) -> String {
        if self.colour {
            format!("\x1b[{code}m{text}\x1b[0m")
        } else {
            text.to_string()
        }
    }
    pub(crate) fn title(self, text: &str) -> String {
        self.wrap("1;35", text)
    }
    pub(crate) fn strong(self, text: &str) -> String {
        self.wrap("1", text)
    }
    pub(crate) fn faint(self, text: &str) -> String {
        self.wrap("2", text)
    }
    pub(crate) fn mark(self, text: &str) -> String {
        self.wrap("36", text)
    }
    pub(crate) fn warn(self, text: &str) -> String {
        self.wrap("33", text)
    }
}

/// Pad to a column width, counting characters rather than bytes.
fn pad(text: &str, width: usize) -> String {
    let count = text.chars().count();
    if count >= width {
        text.chars().take(width).collect()
    } else {
        format!("{text}{}", " ".repeat(width - count))
    }
}

fn shorten(text: &str, width: usize) -> String {
    let line = text
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("")
        .trim();
    if line.chars().count() > width {
        format!("{}…", line.chars().take(width - 1).collect::<String>())
    } else {
        line.to_string()
    }
}

/// What `kaos pleroma --help` and `/pleroma help` print.
#[must_use]
pub fn usage() -> String {
    "The Pleroma: Aeons (universes) holding Archons (Gods) and their Powers and\n\
     Angels (agents); Fate (law), gnosis (memory), syzygies (bonds), Sophia (hints).\n\
     \n\
     kaos pleroma                      the map: Aeons, Archons, Fate, gnosis\n\
     kaos pleroma aeons                every Aeon and its syzygies\n\
     kaos pleroma aeon NAME [--use]    bring forth an Aeon\n\
     kaos pleroma use NAME             make one active\n\
     kaos pleroma fork FROM NAME       copy its Fate and mysteries into a new one\n\
     kaos pleroma rm NAME --force      dissolve one; its Archons return to origin\n\
     kaos pleroma rm NAME --force --gods   dissolve it and dethrone its Archons too\n\
     kaos pleroma forget [--force]     an Aeon forgets everything it knew\n\
     kaos pleroma syzygy A B [FLOWS]   A receives law,memory,proclaim from B\n\
     kaos pleroma sever A B            break it\n\
     kaos pleroma archons [AEON]       the Archons and their courts\n\
     kaos pleroma show TARGET          the Rebis of an Angel, Archon or Aeon\n\
     kaos pleroma place ARCHON AEON    move an Archon\n\
     kaos pleroma fates [AEON]         the Fate in force, and where it flows from\n\
     kaos pleroma decree NAME TEXT     a Fate, now\n\
     kaos pleroma repeal NAME          lift one\n\
     kaos pleroma sophia [N EVERY|off] Sophia's hints for each Angel's run\n\
     \n\
     A Pleroma in a repository — .pleroma/ beside the code:\n\
     kaos pleroma init [DIR]           a manifest, a module, a declared world, a trial\n\
     kaos pleroma root                 which Pleroma a command here acts in\n\
     kaos pleroma check                type-check every module, mystery and trial\n\
     kaos pleroma test [NAME]          run .pleroma/tests against the planner\n\
     kaos pleroma up [MYSTERY]         make the declared world so; converges\n\
     kaos pleroma deps                 fetch pinned git dependencies\n\
     --root DIR | --root home          act in that Pleroma instead\n\
     \n\
     kaos pleroma mysteries            the framework, and yours\n\
     kaos pleroma mystery new NAME     scaffold one you can edit\n\
     kaos pleroma mystery show NAME    read one\n\
     kaos pleroma plan MYSTERY         what it would do; changes nothing\n\
     kaos pleroma cast MYSTERY [--yes] do it\n\
     kaos pleroma enact MYSTERY [--yes] run a mystery that thinks, live; --yes casts it\n\
     kaos pleroma imaginary            every { … } note and (imagine …) draft, by ID\n\
     kaos pleroma imaginary plan ID    dry-run an idea: the rites it would cast, none applied\n\
     kaos pleroma view [WIDTH]         the multiverse as one picture: Aeons, courts, syzygies, planes\n\
     kaos pleroma logos pattern PATH   one part (Aeon or Aeon/Archon) as the mystery that brings it forth\n\
     kaos pleroma imaginary add RITUAL TEXT · edit ID TEXT · realize ID · forget ID\n\
     kaos pleroma emanation [set FILE] the rules by which an Aeon brings forth Archons\n\
     kaos pleroma tick                 evaluate the emanation once, now\n\
     kaos pleroma run [--once]         the Demiurge: keep it all turning, no window open\n\
     kaos pleroma run --parallel       tend every Aeon each pass, not one per pass\n\
     kaos pleroma hosts                the Demiurges that are running\n\
     kaos pleroma stop                 end them\n\
     kaos pleroma demiurge [VERB]      command it: raise, wake, revive BEING|--all, rest\n\
     kaos pleroma cast - --from A/B    a being casts as itself, at once, in its dominion\n\
     kaos pleroma lineage              who brought forth which Archon, Aeon and Pleroma\n\
     kaos pleroma time                 the clocks: each part of the chain, its rate, frozen or ahead\n\
     kaos pleroma atlas [--json]       every part: its depth, its time, its reach, and what falls due\n\
     kaos pleroma export DEST          this Pleroma as a project: a mystery plus each\n\
                                       Aeon's gnosis, ready for git\n\
     kaos pleroma import PROJECT       cast a project's mystery into a world here\n\
     kaos pleroma remember S V O TEXT  write one fact\n\
     kaos pleroma recall QUERY         search the gnosis\n\
     kaos pleroma gnosis               the folded picture\n\
     kaos pleroma guide                the Rebis framework\n\
     \n\
     kaos pleroma pleromas             every Pleroma; the open one acts by default\n\
     kaos pleroma multiverse NAME      open another Pleroma\n\
     kaos pleroma multiverse new NAME  make one; it shares nothing with the others\n\
     kaos pleroma multiverse rm NAME --force   dissolve one\n\
     … --gods as well, to dethrone every Archon in it with their spheres\n\
     \n\
     kaos pleroma ensoul ARCHON [ANGEL] MODEL  the mind an Archon or Angel thinks with\n\
     kaos pleroma archon rm ARCHON --force     dethrone an Archon: its court and history\n\
     kaos pleroma angel rm ARCHON ANGEL --force   annihilate an Angel and all below it\n\
     \n\
     MYSTERY is a saved mystery's name, a path to a .rebis file, or - for stdin.\n\
     --in AEON and --god ARCHON override where a command acts."
        .to_string()
}

/// Flags pulled out of the words, leaving the positional arguments behind.
struct Options {
    words: Vec<String>,
    universe: Option<String>,
    god: Option<String>,
    yes: bool,
    force: bool,
    activate: bool,
    multiverse: Option<String>,
    /// Dissolve a universe or multiverse *and* unmake the Gods in it, rather
    /// than returning them to `origin`. Only `rm` reads it.
    gods: bool,
    /// Seconds between a background host's passes. Only `run` reads it.
    every: Option<u64>,
    /// Do the work once, here, instead of leaving a process behind.
    once: bool,
    /// Be the background host in this process rather than starting one. This
    /// is what the detached child is given; a person rarely types it.
    foreground: bool,
    /// Tend every universe of the scope on every pass, rather than handing
    /// them round the scheduler one at a time. Only `run` reads it; the
    /// default is the scheduler.
    parallel: bool,
    /// Apply God-scoped rites through the background host instead of merely
    /// leaving them in a God's inbox. The visual background-cast path uses
    /// this because Apply means the consented workspace changes must land even
    /// when no God tab is open and the sequencer is off.
    headless: bool,
    /// Who a `send` is from: `Archon/Angel` for a being, else the person.
    /// On `cast` and `enact`, the being casting in its own dominion.
    from: Option<String>,
    /// Plan and check a being's cast without applying it.
    dry_run: bool,
    /// A bare `--` came: every word after it is text, never a flag.
    literal: bool,
}

impl Options {
    fn read(args: &[String]) -> Self {
        let mut options = Self {
            words: Vec::new(),
            universe: None,
            god: None,
            yes: false,
            force: false,
            activate: false,
            multiverse: None,
            gods: false,
            every: None,
            once: false,
            foreground: false,
            parallel: false,
            headless: false,
            from: None,
            dry_run: false,
            literal: false,
        };
        let mut args = args.iter();
        while let Some(word) = args.next() {
            if options.literal {
                options.words.push(word.clone());
                continue;
            }
            // A message is text: once a `send` has its target, a dash-led word
            // is part of the body — a quoted `--help`, a `-f` in a command
            // line — not a flag. Observed: such a body was refused with the
            // usage line. Only the send's own trailing options still read as
            // options, and after a bare `--` not even those.
            let sending = options.words.first().is_some_and(|verb| verb == "send");
            if sending && word == "--" {
                options.literal = true;
                continue;
            }
            if sending
                && options.words.len() >= 2
                && !matches!(word.as_str(), "--from" | "--mv" | "--root")
            {
                options.words.push(word.clone());
                continue;
            }
            match word.as_str() {
                "--in" | "--universe" => options.universe = args.next().cloned(),
                "--mv" => options.multiverse = args.next().cloned(),
                "--god" => options.god = args.next().cloned(),
                "--yes" | "-y" => options.yes = true,
                "--force" | "-f" => options.force = true,
                "--gods" | "--with-gods" => options.gods = true,
                "--use" => options.activate = true,
                "--every" => options.every = args.next().and_then(|word| word.parse().ok()),
                "--once" | "--now" => options.once = true,
                "--foreground" | "--fg" => options.foreground = true,
                "--parallel" | "--all-at-once" => options.parallel = true,
                "--headless" => options.headless = true,
                "--from" => options.from = args.next().cloned(),
                "--dry-run" | "--check" => options.dry_run = true,
                // Read by `run` before anything else; see `enter_root`.
                "--root" => {
                    args.next();
                }
                other => options.words.push(other.to_string()),
            }
        }
        options
    }

    fn word(&self, index: usize) -> String {
        self.words.get(index).cloned().unwrap_or_default()
    }

    fn rest(&self, from: usize) -> String {
        self.words.get(from..).unwrap_or_default().join(" ")
    }
}

/// Settle which multiverse root this command acts in, and say so to every
/// process it starts.
///
/// `--root DIR` names a project outright (`--root home` the machine's own).
/// Otherwise the root is discovered from the working directory. Either way the
/// answer is exported as `KAOS_PLEROMA`, because a command here starts
/// children — a background host, Abraxas's scheduler, a God's worker — that
/// may run somewhere else and must still land in the same world.
fn enter_root(args: &[String]) {
    if crate::root::Root::overridden() {
        return;
    }
    let flags = args
        .iter()
        .position(|word| word == "--")
        .unwrap_or(args.len());
    if let Some(dir) = args[..flags]
        .iter()
        .position(|word| word == "--root")
        .and_then(|at| args.get(at + 1))
    {
        std::env::set_var(crate::root::ENV, dir);
        return;
    }
    if let crate::root::Root::Project(dir) = crate::root::Root::active() {
        std::env::set_var(crate::root::ENV, dir);
    }
}

fn verb_of(options: &Options) -> String {
    options.word(0)
}

/// Run one command.
///
/// # Errors
///
/// Returns the message a person should see when the command cannot be carried
/// out. Both hosts print it the same way they print any other failure.
pub fn run(args: &[String], ink: Ink) -> Result<String, String> {
    enter_root(args);
    let options = Options::read(args);
    // A project is set up before there is any multiverse to open.
    match verb_of(&options).as_str() {
        "init" => return crate::project::init_command(&options.rest(1), ink),
        "root" | "where" => return Ok(crate::project::root_command(ink)),
        "check" => return crate::project::check_command(&options.rest(1), ink),
        "test" | "tests" => return crate::project::test_command(&options.rest(1), ink),
        "deps" | "dependencies" => return crate::project::deps_command(ink),
        _ => {}
    }
    // Everything below acts inside one multiverse: the open one, or the one
    // `--mv` names. Two multiverses share nothing, so this is the first thing
    // resolved and the last thing that can be ambiguous.
    // The background host is scoped across multiverses rather than inside one,
    // so it is dispatched before everything below picks a single one to act in.
    if matches!(
        verb_of(&options).as_str(),
        "run" | "host" | "serve" | "hosts" | "stop"
    ) {
        return host_command(&options, ink);
    }
    // A being casting as itself: it names its own Pleroma, or `--mv` another.
    if matches!(verb_of(&options).as_str(), "cast" | "enact") {
        if let Some(from) = options.from.as_deref() {
            let source = being_source(&options.rest(1))?;
            return crate::dominion::cast_as(&crate::dominion::Request {
                from,
                source: &source,
                pleroma: options.multiverse.as_deref(),
                aeon: options.universe.as_deref(),
                dry_run: options.dry_run,
            });
        }
    }
    if verb_of(&options) == "lineage" {
        return Ok(crate::dominion::describe(
            &crate::multiverse::Catalog::open()?.root,
        ));
    }
    // Abraxas's direct line to the Demiurge: it names its own Pleroma.
    if verb_of(&options) == "demiurge" {
        return crate::demiurge::command(
            options.words.get(1..).unwrap_or_default(),
            options.multiverse.as_deref(),
        );
    }
    // A message crosses every Pleroma, so it is resolved before one is chosen.
    if verb_of(&options) == "send" {
        let target = options.word(1);
        let text = options.rest(2);
        // Help is a request only when it is the whole of what follows the
        // verb or the target; inside a message it is the message's text.
        let asks_help = |word: &str| matches!(word.trim(), "--help" | "-h" | "help");
        if target.is_empty()
            || text.trim().is_empty()
            || asks_help(&target)
            || (!options.literal && asks_help(&text))
        {
            return Err(
                "usage: kaos pleroma send ARCHON[/ANGEL] MESSAGE [--from ARCHON/ANGEL] — the target \
                 may be Abraxas; put -- before MESSAGE to send every word after it as text"
                    .into(),
            );
        }
        let from = options.from.clone().unwrap_or_else(|| "the person".into());
        return crate::mail::send(&target, &text, &from)
            .map(|receipt| format!("{} {receipt}", ink.title("✉")));
    }
    let mut catalog = Catalog::open()?;
    if matches!(
        verb_of(&options).as_str(),
        "multiverses" | "multiverse" | "pleromas"
    ) {
        return multiverse_command(&mut catalog, &options, ink);
    }
    let here = match &options.multiverse {
        Some(selector) => catalog.resolve(selector)?,
        None => catalog.open_one(),
    };
    let mut registry = here.registry()?;
    let universe = match &options.universe {
        Some(selector) => registry.resolve(selector)?,
        None => registry.active(),
    };
    let cosmos = Cosmos::read(&registry);
    let verb = verb_of(&options);
    match verb.as_str() {
        "" | "map" | "status" => Ok(map(&registry, &cosmos, &universe, ink)),
        // The whole multiverse as one picture: every pattern inside its
        // greater one, down to the planes inside this Pleroma.
        "view" | "picture" | "see" => {
            let width = options
                .word(1)
                .parse::<usize>()
                .ok()
                .or_else(|| std::env::var("COLUMNS").ok().and_then(|c| c.parse().ok()))
                .unwrap_or(100);
            let name = crate::multiverse::Catalog::open()
                .ok()
                .and_then(|catalog| {
                    catalog
                        .all()
                        .into_iter()
                        .find(|mv| mv.root == registry.root)
                })
                .map_or_else(|| "this Pleroma".to_string(), |mv| mv.name);
            Ok(crate::view::render(&name, &registry, &cosmos, ink, width))
        }
        // The clocks of this Pleroma, down the chain.
        "time" | "clocks" => Ok(format!(
            "{} {}\n{}",
            ink.title("⧗"),
            here.name,
            crate::time::render(&registry, &cosmos)
        )),
        // The whole Pleroma as the window's Atlas reads it: every part with
        // its depth, its time and its reach, and what falls due next.
        "atlas" => {
            let atlas = crate::atlas::Atlas::read(&here, &registry, &cosmos);
            let now = crate::stamp();
            if options.words.iter().any(|word| word == "--json") {
                serde_json::to_string_pretty(&atlas.to_json(now)).map_err(|e| e.to_string())
            } else {
                Ok(format!(
                    "{} {}\n{}",
                    ink.title("⌖"),
                    here.name,
                    atlas.render(now)
                ))
            }
        }
        "health" => Ok(crate::delivery_dispatch::health(
            &registry,
            &crate::god_store_of(&registry.root),
        )),
        "ls" | "list" | "universes" | "aeons" => Ok(universes(&registry, &cosmos, ink)),
        "new" | "create" | "aeon" => {
            let name = options.rest(1);
            if name.trim().is_empty() {
                return Err("usage: kaos pleroma new NAME".into());
            }
            let made = registry.create(&name, &name)?;
            if options.activate {
                registry.activate(&made)?;
            }
            Chronicle::open(&made)
                .remember(&Fact::new(&made.id, &made.id, "created", "universe", ""))?;
            Ok(format!(
                "{} — universe {} is ready{}\n{}",
                ink.title("✦"),
                ink.strong(&made.id),
                if options.activate { " and active" } else { "" },
                ink.faint(&format!(
                    "  kaos pleroma use {}   ·   kaos pleroma genesis set FILE   ·   kaos abraxas \"...\"",
                    made.id
                ))
            ))
        }
        "use" | "switch" | "enter" => {
            let target = registry.resolve(&options.rest(1))?;
            registry.activate(&target)?;
            Ok(format!(
                "{} {} is active\n{}",
                ink.title("✦"),
                ink.strong(&target.name),
                ink.faint(&summary_line(&registry, &cosmos, &target))
            ))
        }
        "fork" => {
            let source = registry.resolve(&options.word(1))?;
            let name = options.rest(2);
            if name.trim().is_empty() {
                return Err("usage: kaos pleroma fork FROM NAME".into());
            }
            let forked = registry.fork(&source, &name)?;
            Ok(format!(
                "{} {} forked from {} — {} law(s) and {} ritual(s) came with it",
                ink.title("✦"),
                ink.strong(&forked.id),
                source.name,
                law::read(&forked).len(),
                library::written(&forked).len()
            ))
        }
        "rm" | "delete" | "dissolve" => {
            let target = registry.resolve(&options.rest(1))?;
            let members = target.members();
            let gods = if options.gods {
                Gods::Unmake
            } else {
                Gods::Return
            };
            if !options.force {
                return Err(format!(
                    "dissolving {} removes its laws, rituals and memory{}. Repeat with --force{}.",
                    target.name,
                    if members.is_empty() {
                        String::new()
                    } else {
                        format!(
                            " and returns {} God(s) to origin{}",
                            members.len(),
                            names_of(&name_ids(&cosmos.gods, &members))
                        )
                    },
                    // Only worth saying when there is somebody to say it about.
                    if members.is_empty() {
                        String::new()
                    } else {
                        " · add --gods to unmake them with it".to_string()
                    }
                ));
            }
            // Name them before they are gone: an unmade God leaves nothing to
            // list afterwards, and a person who meant `--gods` in passing
            // should still be able to see what the word cost them.
            let displaced = registry.delete_with(&target, gods)?;
            let verb = if target.id == crate::universes::ORIGIN {
                "stays, emptied"
            } else {
                "dissolved"
            };
            Ok(match gods {
                Gods::Return => format!(
                    "{} {} {verb} · {} God(s) returned to origin",
                    ink.warn("✧"),
                    target.name,
                    displaced.len()
                ),
                Gods::Unmake => format!(
                    "{} {} {verb} · {}",
                    ink.warn("✧"),
                    target.name,
                    if displaced.is_empty() {
                        "it had no Gods".to_string()
                    } else {
                        format!(
                            "{} God(s) unmade with their workspaces: {}",
                            displaced.len(),
                            name_ids(&cosmos.gods, &displaced).join(", ")
                        )
                    }
                ),
            })
        }
        "bond" | "syzygy" => {
            let from = registry.resolve(&options.word(1))?;
            let to = registry.resolve(&options.word(2))?;
            let flows = Flow::parse_set(&options.rest(3))?;
            registry.bond(&from, &to, &flows)?;
            Ok(format!(
                "{} {} now receives {} from {}",
                ink.mark("↔"),
                ink.strong(&from.name),
                flows
                    .iter()
                    .map(|flow| flow.label())
                    .collect::<Vec<_>>()
                    .join(", "),
                ink.strong(&to.name)
            ))
        }
        "unbond" | "sever" => {
            let from = registry.resolve(&options.word(1))?;
            let to = registry.resolve(&options.word(2))?;
            registry.unbond(&from, &to)?;
            Ok(format!("{} {} → {} cut", ink.warn("✂"), from.name, to.name))
        }
        "gods" | "beings" | "archons" | "angels" => Ok(gods(&registry, &cosmos, &universe, ink)),
        // Total control from a shell too: what a window can remove, this can.
        "god" | "archon" if options.word(1) == "rm" || options.word(1) == "delete" => {
            let god = cosmos.god(&options.rest(2), &universe)?;
            if !options.force {
                return Err(format!(
                    "unmaking {} removes its agents, programs, conversation and history. Repeat with --force.",
                    god.name
                ));
            }
            deliver(
                &mut registry,
                &cosmos,
                &universe,
                Rite::Unmake {
                    god: god.id.clone(),
                },
                ink,
            )
        }
        "agent" | "being" | "angel" if options.word(1) == "rm" || options.word(1) == "delete" => {
            let god = cosmos.god(&options.word(2), &universe)?;
            let being = god
                .being(&options.rest(3))
                .ok_or_else(|| format!("{} has no being called {:?}", god.name, options.rest(3)))?;
            if being.id == 0 {
                return Err("a God is unmade, not erased: kaos pleroma god rm NAME --force".into());
            }
            if !options.force {
                return Err(format!(
                    "erasing {} removes it and its branch, with their transcripts and mail. Repeat with --force.",
                    being.name
                ));
            }
            let rite = Rite::Erase {
                god: god.id.clone(),
                being: being.id.to_string(),
            };
            deliver(&mut registry, &cosmos, &universe, rite, ink)
        }
        "model" | "attune" | "ensoul" => {
            // GOD MODEL, or GOD BEING MODEL: the last word is the model.
            let words = &options.words[1..];
            let (god, being, model) = match words.len() {
                2 => (words[0].clone(), "0".to_string(), words[1].clone()),
                n if n >= 3 => (words[0].clone(), words[1].clone(), words[n - 1].clone()),
                _ => return Err("usage: kaos pleroma model GOD [BEING] MODEL".into()),
            };
            let found = cosmos.god(&god, &universe)?;
            let being = if being == "0" {
                "0".to_string()
            } else {
                found
                    .being(&being)
                    .map(|b| b.id.to_string())
                    .ok_or_else(|| format!("{} has no being called {being:?}", found.name))?
            };
            deliver(
                &mut registry,
                &cosmos,
                &universe,
                Rite::Attune {
                    god: found.id.clone(),
                    being,
                    model,
                },
                ink,
            )
        }
        "forget" => {
            if !options.force {
                return Err(format!(
                    "{} would forget every fact it has kept, and the folded picture with it. Repeat with --force.",
                    universe.name
                ));
            }
            deliver(
                &mut registry,
                &cosmos,
                &universe,
                Rite::Forget {
                    universe: universe.id.clone(),
                },
                ink,
            )
        }
        "show" | "rebis" | "incarnation" => {
            show(&registry, &cosmos, &universe, &options.rest(1), ink)
        }
        "place" | "move" => {
            let god = cosmos.god(&options.word(1), &universe)?;
            let target = registry.resolve(&options.rest(2))?;
            crate::place(&registry, &god.id, &target)?;
            Ok(format!(
                "{} {} is now in {}",
                ink.mark("→"),
                ink.strong(&god.name),
                ink.strong(&target.name)
            ))
        }
        "laws" | "fates" | "fate" => Ok(laws(&registry, &universe, ink)),
        "decree" => {
            let name = options.word(1);
            let text = options.rest(2);
            if name.is_empty() || text.trim().is_empty() {
                return Err("usage: kaos pleroma decree NAME TEXT".into());
            }
            law::decree(&universe, &Law::new(&name, &text, &universe.id))?;
            Chronicle::open(&universe)
                .remember(&Fact::new(&universe.id, &name, "decreed", "law", &text).weighing(3))?;
            Ok(format!(
                "{} law {} is in force in {} — every being reads it from its next turn",
                ink.title("§"),
                ink.strong(&name),
                universe.name
            ))
        }
        "repeal" => {
            let name = options.rest(1);
            law::repeal(&universe, &name)?;
            Ok(format!(
                "{} law {name} repealed in {}",
                ink.warn("§"),
                universe.name
            ))
        }
        "hints" | "sophia" => {
            let first = options.word(1);
            if first.is_empty() {
                return Ok(match crate::hints::read(&universe).as_slice() {
                    [] => format!("{} grants no hint shots", universe.name),
                    grants => grants
                        .iter()
                        .map(|grant| {
                            format!(
                                "{} {}{}",
                                ink.mark("✧"),
                                grant.describe(),
                                if grant.god.is_empty() {
                                    String::new()
                                } else {
                                    format!(" · god {} only", grant.god)
                                }
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("\n"),
                });
            }
            let rite = if matches!(first.as_str(), "off" | "none" | "withhold") {
                Rite::Withhold {
                    universe: universe.id.clone(),
                    god: String::new(),
                }
            } else {
                let usage = "usage: kaos pleroma hints SHOTS EVERY [MODEL]   ·   hints off";
                let shots = first.parse().map_err(|_| usage.to_string())?;
                let every = match options.word(2) {
                    every if every.is_empty() => 20,
                    every => every.parse().map_err(|_| usage.to_string())?,
                };
                Rite::Grant {
                    universe: universe.id.clone(),
                    grant: crate::hints::Grant::new(shots, every, &options.rest(3))?,
                }
            };
            // The same rite a ritual would plan, applied to the same files and
            // remembered the same way — the shell is one host among three.
            match &rite {
                Rite::Grant { grant, .. } => crate::hints::grant(&universe, grant)?,
                _ => crate::hints::withhold(&universe, "")?,
            }
            crate::delivery::remember(&registry, &universe, &rite, "shell");
            Ok(format!("{} {}", ink.title("✧"), rite.describe()))
        }
        "imaginary" | "imagined" | "ideas" => {
            imaginary_command(&registry, &cosmos, &universe, &options, ink)
        }
        "rituals" | "mysteries" => Ok(rituals(&universe, ink)),
        "ritual" | "mystery" => ritual_command(&universe, &options, ink),
        "plan" | "cast" | "enact" => cast(
            &mut registry,
            &cosmos,
            &universe,
            &options,
            verb.as_str(),
            ink,
        ),
        "up" => up(&mut registry, &cosmos, &universe, &options, ink),
        "genesis" | "emanation" => genesis_command(&universe, &options, ink),
        "logos" => logos_command(&registry, &cosmos, &options, ink),
        "tick" => tick(&mut registry, &cosmos, &universe, ink),
        "remember" => {
            let (subject, verb, object) = (options.word(1), options.word(2), options.word(3));
            if subject.is_empty() || verb.is_empty() {
                return Err("usage: kaos pleroma remember SUBJECT VERB [OBJECT] [TEXT]".into());
            }
            let fact =
                Fact::new(&universe.id, &subject, &verb, &object, &options.rest(4)).weighing(5);
            Chronicle::open(&universe).remember(&fact)?;
            Ok(format!(
                "{} {}",
                ink.mark("✍"),
                fact.line_for_reading().trim()
            ))
        }
        "recall" | "search" => {
            let query = options.rest(1);
            // A key from a MEMORY INDEX line names one memory: answer it whole.
            if let Some(found) =
                kaos_core::memdex::resolve(&[crate::chronicle::memdex_dir(&universe)], &query)
            {
                return Ok(found);
            }
            let found = Chronicle::open(&universe).recall(&query, 40);
            if found.is_empty() {
                return Ok(format!("nothing in {} remembers {query:?}", universe.name));
            }
            let mut out = format!(
                "{} {} fact(s) in {}\n",
                ink.title("✦"),
                found.len(),
                universe.name
            );
            for fact in &found {
                let _ = writeln!(out, "  {}", fact.line_for_reading());
            }
            Ok(out)
        }
        "memory" | "mind" | "gnosis" => Ok(memory(&registry, &universe, ink)),
        "export" | "materialise" => {
            let dest = options.word(1);
            if dest.trim().is_empty() {
                return Err("usage: kaos pleroma export DEST [--mv NAME]".into());
            }
            let project = std::path::PathBuf::from(&dest);
            let source =
                crate::migration::export(&catalog, crate::migration::Source::Here, &project)?;
            Ok(format!(
                "{} {} ({}) materialised into {}\n  the program is {}/{}\n  cast it anywhere with `kaos pleroma import {}` and the world it names is built",
                ink.title("⇄"),
                ink.strong(&source.name),
                source.id,
                project.display(),
                project.display(),
                crate::migration::PROGRAM,
                project.display()
            ))
        }
        "import" | "incarnate" => {
            let src = options.word(1);
            if src.trim().is_empty() {
                return Err("usage: kaos pleroma import PROJECT".into());
            }
            let project = std::path::PathBuf::from(&src);
            let source = match &options.multiverse {
                Some(selector) => {
                    crate::migration::import_into(&catalog.resolve(selector)?, &project)?
                }
                None => crate::migration::import(&catalog, &project)?,
            };
            Ok(format!(
                "{} {} ({}) built from {}\n  universes converge on their ids: importing it again changes nothing",
                ink.title("⇄"),
                ink.strong(&source.name),
                source.id,
                project.display()
            ))
        }
        "guide" | "help" | "--help" | "-h" => Ok(if verb == "guide" {
            library::guide()
        } else {
            usage()
        }),
        other => Err(format!("unknown universe command {other:?}\n{}", usage())),
    }
}

/// Ids a warning names, as far as they have names to be named by. A God about
/// to be unmade is known by what it is called, not by the directory that is
/// about to stop existing — so the picture of the store is read while it is
/// still there and passed along beside the ids.
fn name_ids(gods: &[std::sync::Arc<crate::cosmos::God>], ids: &[String]) -> Vec<String> {
    ids.iter()
        .map(|id| {
            gods.iter()
                .find(|god| &god.id == id)
                .map_or_else(|| id.clone(), |god| god.name.clone())
        })
        .collect()
}

/// The first few ids a warning names, so a person sees *which* Gods before
/// they are moved or destroyed rather than only how many.
fn names_of(ids: &[String]) -> String {
    if ids.is_empty() {
        return String::new();
    }
    let shown: Vec<String> = ids.iter().take(4).cloned().collect();
    let more = ids.len() - shown.len();
    format!(
        " ({})",
        if more == 0 {
            shown.join(", ")
        } else {
            format!("{} +{more} more", shown.join(", "))
        }
    )
}

fn summary_line(registry: &Registry, cosmos: &Cosmos, universe: &Universe) -> String {
    let gods = cosmos.in_universe(universe);
    format!(
        "{} God(s) · {} being(s) · {} awake · {} law(s) · {} fact(s){}",
        gods.len(),
        gods.iter().map(|god| god.beings.len()).sum::<usize>(),
        gods.iter().map(|god| god.vigilant().len()).sum::<usize>(),
        law::in_force(registry, universe).len(),
        Chronicle::open(universe).len(),
        spend_clause(cosmos.tokens_in(universe))
    )
}

/// What a universe, a God or a being has spent, as a clause to hang off a
/// listing line — and nothing at all when it has spent nothing.
///
/// Silence rather than `0 in · 0 out`: most beings in a listing have never
/// taken a turn, and a column of zeroes would bury the one that has. This is
/// the same rule [`kaos_core::tokens::Usage::is_empty`] states for a span that
/// was never measured.
fn spend_clause(usage: kaos_core::tokens::Usage) -> String {
    if usage.is_empty() {
        String::new()
    } else {
        format!(" \u{00b7} \u{26a1} {}", usage.summary())
    }
}

/// The one screen: where everything is and what it is doing.
fn map(registry: &Registry, cosmos: &Cosmos, universe: &Universe, ink: Ink) -> String {
    let census = cosmos.census();
    let mut out = format!(
        "\n  {}{}\n\n",
        ink.title("✦ MULTIVERSE"),
        ink.faint(&format!(
            "{:>width$}",
            format!(
                "{} universes · {} gods · {} beings · {} awake · {} open{}",
                registry.all().len(),
                census["gods"],
                census["beings"],
                census["vigils"],
                census["open"],
                spend_clause(cosmos.tokens())
            ),
            width = 62
        ))
    );
    for entry in registry.all() {
        let active = entry.id == universe.id;
        let bonds = registry.bonds_from(&entry.id);
        let bonded = if bonds.is_empty() {
            String::new()
        } else {
            format!(
                "↔ {}",
                bonds
                    .iter()
                    .map(|(to, flows)| format!(
                        "{to} ({})",
                        flows
                            .iter()
                            .map(|flow| flow.label())
                            .collect::<Vec<_>>()
                            .join(",")
                    ))
                    .collect::<Vec<_>>()
                    .join("  ")
            )
        };
        // The universe's own spend sits in the row with what it is made of,
        // so "which universe is costing the money" is answered by reading
        // down one column rather than by opening each one.
        let spent = cosmos.tokens_in(&entry);
        let line = format!(
            "{} {}  {:>2} gods {:>4} beings {:>3} laws {:>6} facts {:>9} {:>9}   {}",
            if active { ink.mark("▸") } else { " ".into() },
            pad(&entry.id, 18),
            cosmos.in_universe(&entry).len(),
            cosmos
                .in_universe(&entry)
                .iter()
                .map(|god| god.beings.len())
                .sum::<usize>(),
            law::read(&entry).len(),
            Chronicle::open(&entry).len(),
            if spent.is_empty() {
                String::new()
            } else {
                format!("{} in", kaos_core::tokens::compact(spent.prompt))
            },
            if spent.is_empty() {
                String::new()
            } else {
                format!("{} out", kaos_core::tokens::compact(spent.output))
            },
            ink.faint(&bonded)
        );
        let _ = writeln!(out, "  {}", if active { ink.strong(&line) } else { line });
    }
    let gods = cosmos.in_universe(universe);
    let _ = write!(
        out,
        "\n  {} {}\n",
        ink.title(&universe.name.to_uppercase()),
        ink.faint(&summary_line(registry, cosmos, universe))
    );
    if gods.is_empty() {
        let _ = writeln!(
            out,
            "  {}",
            ink.faint("  no Gods here yet — `kaos abraxas \"...\"` or `kaos pleroma cast ...`")
        );
    }
    for god in gods.iter().take(8) {
        let _ = writeln!(
            out,
            "    {} {} {:>2} beings {:>2} awake  {}  {}",
            pad(&god.name, 20),
            ink.faint(&pad(&god.id, 10)),
            god.beings.len(),
            god.vigilant().len(),
            if god.open {
                ink.mark(&pad("open", 7))
            } else {
                ink.faint(&pad("closed", 7))
            },
            ink.faint(&shorten(&god.cwd.display().to_string(), 44))
        );
    }
    let laws = law::in_force(registry, universe);
    if !laws.is_empty() {
        let _ = writeln!(out, "\n  {}", ink.strong("Laws in force"));
        for law in laws.iter().take(6) {
            let _ = writeln!(
                out,
                "    {} {} {}",
                pad(&law.name, 16),
                if law.universe == universe.id {
                    "  ".into()
                } else {
                    ink.faint("↩ ")
                },
                shorten(&law.text, 72)
            );
        }
    }
    let facts = chronicle::readable(registry, universe, chronicle::DIGEST_WINDOW);
    let folded = Memory::fold(&facts);
    if folded.facts > 0 {
        let _ = writeln!(out, "\n  {}", ink.strong("Memory"));
        if let Some(((from, to), relation)) = folded.strongest(1).into_iter().next() {
            let _ = writeln!(
                out,
                "    {}",
                ink.faint(&format!(
                    "strongest  {from} → {to} ({}×)   habits  {}",
                    relation.weight,
                    folded
                        .habits(3)
                        .iter()
                        .map(|((verb, object), count)| format!("{verb} {object} ×{count}"))
                        .collect::<Vec<_>>()
                        .join("  ")
                ))
            );
        }
        for fact in facts.iter().rev().take(5).rev() {
            let _ = writeln!(out, "    {}", fact.line_for_reading());
        }
    }
    let _ = write!(
        out,
        "\n  {}\n",
        ink.faint(
            "kaos pleroma gods · laws · memory · rituals   ·   kaos abraxas \"what you want\""
        )
    );
    out
}

fn universes(registry: &Registry, cosmos: &Cosmos, ink: Ink) -> String {
    let mut out = format!("\n  {}\n\n", ink.title("✦ UNIVERSES"));
    for entry in registry.all() {
        let state = registry.state(&entry);
        let _ = writeln!(
            out,
            "  {} {} {}",
            if state["active"] == true {
                ink.mark("▸")
            } else {
                " ".into()
            },
            ink.strong(&pad(&entry.id, 20)),
            ink.faint(&format!(
                "{} · {} gods · {} laws · {} rituals · {} facts{}{}",
                entry.name,
                cosmos.in_universe(&entry).len(),
                state["laws"],
                state["rituals"],
                state["facts"],
                match state["forked_from"].as_str() {
                    Some(from) => format!(" · forked from {from}"),
                    None => String::new(),
                },
                spend_clause(cosmos.tokens_in(&entry))
            ))
        );
        for (to, flows) in registry.bonds_from(&entry.id) {
            let _ = writeln!(
                out,
                "      {} {to} {}",
                ink.mark("↔"),
                ink.faint(
                    &flows
                        .iter()
                        .map(|flow| flow.label())
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            );
        }
    }
    out
}

fn gods(registry: &Registry, cosmos: &Cosmos, universe: &Universe, ink: Ink) -> String {
    let gods = cosmos.in_universe(universe);
    if gods.is_empty() {
        return format!("{} has no Gods yet", universe.name);
    }
    let mut out = format!(
        "\n  {} {}\n",
        ink.title(&format!("✦ {}", universe.name.to_uppercase())),
        ink.faint(&summary_line(registry, cosmos, universe))
    );
    for god in gods {
        let _ = write!(
            out,
            "\n  {} {} {}\n",
            ink.strong(&god.name),
            ink.faint(&god.id),
            ink.faint(&format!(
                "{} · {} · {}{}",
                if god.open { "open" } else { "closed" },
                if god.auto { "auto" } else { "reviewed" },
                god.cwd.display(),
                spend_clause(god.tokens())
            ))
        );
        for being in &god.beings {
            let manager = being
                .manager
                .and_then(|id| god.beings.iter().find(|other| other.id == id))
                .map(|manager| manager.name.clone())
                .unwrap_or_else(|| "user".into());
            let _ = writeln!(
                out,
                "    {}{} {} {} {}",
                ink.faint(&"  ".repeat(usize::from(being.id != 0))),
                pad(&format!("{} {}", being.id, being.name), 26),
                pad(&being.role, 8),
                pad(&being.status, 12),
                ink.faint(&format!(
                    "→ {manager}{}{}",
                    match &being.vigil {
                        Some(vigil) => format!("  ✦ vigil every {}s", vigil.every),
                        None => String::new(),
                    },
                    spend_clause(being.tokens)
                ))
            );
        }
    }
    let _ = write!(
        out,
        "\n  {}\n",
        ink.faint("kaos pleroma show GOD        the God as Rebis\n  kaos pleroma show GOD/BEING  one being as Rebis")
    );
    out
}

fn show(
    registry: &Registry,
    cosmos: &Cosmos,
    universe: &Universe,
    target: &str,
    ink: Ink,
) -> Result<String, String> {
    let target = target.trim();
    if target.is_empty() {
        return Ok(incarnation::universe(registry, universe, cosmos));
    }
    if let Ok(other) = registry.resolve(target) {
        if cosmos.god(target, universe).is_err() {
            return Ok(incarnation::universe(registry, &other, cosmos));
        }
    }
    let (god_selector, being) = match target.split_once('/') {
        Some((god, being)) => (god, Some(being)),
        None => (target, None),
    };
    let god = cosmos.god(god_selector, universe)?;
    match being {
        None => Ok(format!(
            "{}\n{}",
            ink.faint(&format!(
                "; {} — cast this to rebuild the household",
                god.name
            )),
            incarnation::god(god)
        )),
        Some(being) => {
            let found = god
                .being(being)
                .ok_or_else(|| format!("{} has no being called {being:?}", god.name))?;
            Ok(incarnation::being(god, found))
        }
    }
}

fn laws(registry: &Registry, universe: &Universe, ink: Ink) -> String {
    let laws = law::in_force(registry, universe);
    if laws.is_empty() {
        return format!(
            "{} has no laws.\n{}",
            universe.name,
            ink.faint(
                "  kaos pleroma decree NAME TEXT   ·   or cast (constitution) from multiverse/law"
            )
        );
    }
    let mut out = format!(
        "\n  {} {}\n\n",
        ink.title(&format!("§ LAW OF {}", universe.name.to_uppercase())),
        ink.faint(&format!("{} in force", laws.len()))
    );
    for law in &laws {
        let _ = writeln!(
            out,
            "  {} {}\n    {}\n",
            ink.strong(&pad(&law.name, 18)),
            ink.faint(&if law.universe == universe.id {
                format!(
                    "decreed here{} · {}",
                    if law.god.is_empty() {
                        String::new()
                    } else {
                        format!(" · God {} only", law.god)
                    },
                    chronicle::ago(law.decreed)
                )
            } else {
                format!(
                    "inherited from {} · {}",
                    law.universe,
                    chronicle::ago(law.decreed)
                )
            }),
            law.text
        );
    }
    out
}

fn rituals(universe: &Universe, ink: Ink) -> String {
    let mut out = format!("\n  {}\n\n", ink.title("✦ THE FRAMEWORK"));
    for (module, source) in library::MODULES {
        let macros: Vec<String> = source
            .lines()
            .filter_map(|line| line.trim().strip_prefix("(~ "))
            .filter_map(|line| line.split_whitespace().next())
            .map(str::to_string)
            .collect();
        let _ = writeln!(
            out,
            "  {} {}",
            ink.strong(&pad(&format!("(# {module})"), 24)),
            ink.faint(&macros.join(" "))
        );
    }
    let written = library::written(universe);
    let _ = write!(
        out,
        "\n  {} {}\n",
        ink.title("✦ RITUALS OF"),
        ink.strong(&universe.name)
    );
    if written.is_empty() {
        let _ = writeln!(
            out,
            "  {}",
            ink.faint("  none yet — kaos pleroma ritual new NAME")
        );
    }
    for (name, path) in written {
        let lines = std::fs::read_to_string(&path)
            .map(|text| text.lines().count())
            .unwrap_or(0);
        let _ = writeln!(
            out,
            "  {} {}",
            ink.strong(&pad(&name, 24)),
            ink.faint(&format!("{lines} lines · (# rituals/{name})"))
        );
    }
    let _ = write!(
        out,
        "\n  {}\n",
        ink.faint("kaos pleroma plan NAME   see the rites   ·   kaos pleroma cast NAME   do them")
    );
    out
}

const SCAFFOLD: &str = "; A mystery: a declaration of what this Aeon should contain.\n\
     ; Cast it twice and you still have one of everything — rites converge on names.\n\
     ; Every rite is typed; `kaos pleroma plan NAME` checks it before anything runs.\n\
     (\n\
     \x20 ; an Archon with a court that can actually finish something, and in its\n\
     \x20 ; sphere a Fate and an Angel set to watch over it\n\
     \x20 (in-archon (pantheon \"NAME\" \"What it is for.\")\n\
     \x20   (guardian \"Warden\" \"900\" \"evidence\"\n\
     \x20     \"Do not report work as done without the output that shows it.\")))\n";

fn ritual_command(universe: &Universe, options: &Options, ink: Ink) -> Result<String, String> {
    match options.word(1).as_str() {
        "new" | "add" => {
            let name = options.rest(2);
            if name.trim().is_empty() {
                return Err("usage: kaos pleroma ritual new NAME".into());
            }
            let path = library::save(universe, &name, SCAFFOLD)?;
            Ok(format!(
                "{} {}\n{}",
                ink.title("✦"),
                path.display(),
                ink.faint("  edit it, then: kaos pleroma plan NAME")
            ))
        }
        "show" | "read" | "cat" => library::read(universe, &options.rest(2)),
        "rm" | "delete" => {
            let name = Registry::slug(&options.rest(2));
            let path = universe.rituals_dir().join(format!("{name}.rebis"));
            std::fs::remove_file(&path).map_err(|_| format!("no ritual called {name:?}"))?;
            Ok(format!("{} ritual {name} deleted", ink.warn("✧")))
        }
        _ => Ok(rituals(universe, ink)),
    }
}

/// `kaos pleroma imaginary …`: the Aeon's imaginary space — every `{ … }`
/// note and `(imagine …)` draft in its rituals and genesis — read and tended.
fn imaginary_command(
    registry: &Registry,
    cosmos: &Cosmos,
    universe: &Universe,
    options: &Options,
    ink: Ink,
) -> Result<String, String> {
    use crate::imaginary;
    const USAGE: &str = "usage: kaos pleroma imaginary [list | show ID | plan ID | add RITUAL TEXT | edit ID TEXT | realize ID | forget ID]";
    let id = options.word(2);
    let needs_id = || {
        if id.is_empty() {
            Err(USAGE.to_string())
        } else {
            imaginary::find(universe, &id)
        }
    };
    match options.word(1).as_str() {
        "" | "list" | "ls" => {
            let ideas = imaginary::ideas(universe);
            let mut out = format!(
                "\n  {} {}\n  {}\n\n",
                ink.title("✧ THE IMAGINARY SPACE OF"),
                ink.strong(&universe.name),
                ink.faint(
                    "{ … } notes plan to zero rites · (imagine …) drafts report and cast nothing"
                )
            );
            if ideas.is_empty() {
                let _ = writeln!(
                    out,
                    "  {}",
                    ink.faint("nothing imagined yet — kaos pleroma imaginary add RITUAL TEXT")
                );
            }
            for idea in &ideas {
                let _ = writeln!(
                    out,
                    "  {} {} {}\n      {}",
                    ink.strong(&pad(&idea.id, 16)),
                    ink.mark(&pad(
                        if idea.prose() {
                            "prose"
                        } else {
                            idea.kind.label()
                        },
                        6
                    )),
                    ink.faint(&format!("{} · line {}", idea.place.label, idea.line)),
                    idea.gist()
                );
            }
            Ok(out)
        }
        "show" | "read" | "cat" => {
            let idea = needs_id()?;
            Ok(format!(
                "{} {}\n{}",
                ink.title(&idea.id),
                ink.faint(&format!(
                    "{} · {}:{}",
                    idea.kind.label(),
                    idea.place.path.display(),
                    idea.line
                )),
                idea.text
            ))
        }
        "plan" | "dry" | "dry-run" | "imagine" => {
            let idea = needs_id()?;
            let god = cosmos
                .in_universe(universe)
                .first()
                .map(|god| god.id.clone())
                .unwrap_or_default();
            let officiant = crate::ritual::Officiant {
                registry,
                cosmos,
                universe: universe.clone(),
                god,
                by: "imagined".into(),
            };
            Ok(format!(
                "{} {}\n  {}",
                ink.title("✧"),
                ink.strong(&idea.id),
                imaginary::dry_run(&idea, &officiant).describe()
            ))
        }
        "add" | "new" => {
            let (ritual, text) = (options.word(2), options.rest(3));
            if ritual.is_empty() || text.trim().is_empty() {
                return Err(USAGE.into());
            }
            let idea = imaginary::imagine(universe, &ritual, &text)?;
            Ok(format!(
                "{} imagined {} in {}\n  {}",
                ink.title("✧"),
                ink.strong(&idea.id),
                idea.place.label,
                idea.text
            ))
        }
        "edit" | "set" => {
            let idea = needs_id()?;
            let text = options.rest(3);
            if text.trim().is_empty() {
                return Err(USAGE.into());
            }
            let edited = imaginary::edit(universe, &idea.id, &idea.text, &text)?;
            Ok(format!(
                "{} {} is now\n  {}",
                ink.title("✧"),
                ink.strong(&edited.id),
                edited.text
            ))
        }
        "realize" | "real" => {
            let idea = needs_id()?;
            imaginary::realize(universe, &idea.id, &idea.text)
                .map(|done| format!("{} {done}", ink.title("✦")))
        }
        "forget" | "rm" | "delete" => {
            let idea = needs_id()?;
            imaginary::forget(universe, &idea.id, &idea.text)
                .map(|done| format!("{} {done}", ink.warn("✧")))
        }
        _ => Err(USAGE.into()),
    }
}

/// Read a ritual from a name, a file, or stdin.
/// A being's mystery: `-` for stdin, a `.rebis` file, or the mystery itself.
fn being_source(selector: &str) -> Result<String, String> {
    let selector = selector.trim();
    if selector.starts_with('(') {
        return Ok(selector.to_string());
    }
    if selector.is_empty() || selector == "-" {
        use std::io::Read;
        let mut source = String::new();
        std::io::stdin()
            .read_to_string(&mut source)
            .map_err(|e| e.to_string())?;
        if source.trim().is_empty() {
            return Err("usage: kaos pleroma cast - --from ARCHON[/ANGEL] [--mv P] [--in AEON] [--dry-run], the mystery on stdin".into());
        }
        return Ok(source);
    }
    if std::path::Path::new(selector).is_file() {
        return std::fs::read_to_string(selector).map_err(|e| e.to_string());
    }
    Err(format!(
        "{selector:?} is not a mystery: pass it on stdin with -, as a .rebis file, or inline"
    ))
}

fn source_of(universe: &Universe, selector: &str) -> Result<String, String> {
    let selector = selector.trim();
    if selector.is_empty() {
        return Err("name a ritual, a .rebis file, or - for stdin".into());
    }
    if selector == "-" {
        use std::io::Read;
        let mut source = String::new();
        std::io::stdin()
            .read_to_string(&mut source)
            .map_err(|e| e.to_string())?;
        return Ok(source);
    }
    if selector.contains(['/', '.']) && std::path::Path::new(selector).is_file() {
        return std::fs::read_to_string(selector).map_err(|e| e.to_string());
    }
    library::read(universe, selector)
}

fn cast(
    registry: &mut Registry,
    cosmos: &Cosmos,
    universe: &Universe,
    options: &Options,
    verb: &str,
    ink: Ink,
) -> Result<String, String> {
    let source = source_of(universe, &options.rest(1))?;
    // A mystery that thinks fires models, so planning it (which is free) is
    // refused with the way to run it; `enact` runs it and shows what it
    // decided, `enact --yes` or `cast` also applies it.
    let thinks = crate::ritual::thinks(&source);
    if thinks && verb == "plan" {
        return Err(format!(
            "this mystery thinks — it asks a model — so planning it would spend nothing and show nothing true.\n  {}",
            ink.faint("kaos pleroma enact …   runs it live and shows the plan · add --yes to cast it")
        ));
    }
    let apply = verb == "cast" || (verb == "enact" && options.yes);
    // An empty `--god` names no God: a window casting a plan that belongs to
    // no God in particular — founding the first Archon of an empty Aeon —
    // passes it empty, and reading it as a God called "" refused every such
    // cast with "has no Gods yet".
    let god = match options.god.as_deref().filter(|god| !god.trim().is_empty()) {
        Some(selector) => cosmos.god(selector, universe)?.id.clone(),
        // In a project a ritual says which God it means — `found`, `in-god` —
        // rather than inheriting whichever God happened to be newest.
        None if crate::root::Root::active().project().is_some() => String::new(),
        None => cosmos
            .in_universe(universe)
            .first()
            .map(|god| god.id.clone())
            .unwrap_or_default(),
    };
    let mut asked = Vec::new();
    let casting = {
        let officiant = Officiant {
            registry,
            cosmos,
            universe: universe.clone(),
            god: god.clone(),
            by: "terminal".into(),
        };
        if thinks {
            let enacted = crate::ritual::enact(
                &source,
                &officiant,
                std::rc::Rc::new(crate::theurgy::ModelMind::configured()),
                crate::ritual::ASKS,
            )?;
            asked = enacted.asked;
            enacted.casting
        } else {
            plan(&source, &officiant)?
        }
    };
    let mut thought = String::new();
    for (n, question) in asked.iter().enumerate() {
        let _ = writeln!(
            thought,
            "  {} {}\n    {} {}",
            ink.mark(&format!("?{}", n + 1)),
            question.prompt.lines().next().unwrap_or_default(),
            ink.faint("→"),
            question.answer.lines().next().unwrap_or_default()
        );
    }
    let header = format!(
        "\n  {} {}\n  {}\n\n{}{}\n",
        ink.title(match (apply, thinks) {
            (true, _) => "✦ CASTING",
            (false, true) => "✦ ENACTED",
            (false, false) => "✦ PLAN",
        }),
        ink.strong(&universe.name),
        ink.faint(&format!(
            "{} rite(s){} · nothing is applied until every rite planned",
            casting.rites.len(),
            if god.is_empty() {
                String::new()
            } else {
                format!(" · beings in God {god}")
            }
        )),
        if thought.is_empty() {
            String::new()
        } else {
            format!("{thought}\n")
        },
        casting.describe()
    );
    if !apply {
        return Ok(format!(
            "{header}\n  {}\n",
            ink.faint(if thinks {
                "kaos pleroma enact … --yes   to cast what it decided"
            } else {
                "kaos pleroma cast … --yes   to apply"
            })
        ));
    }
    if casting.destructive() && !options.yes {
        return Err(format!(
            "{header}\n  {}\n",
            ink.warn("this ritual destroys work — repeat with --yes")
        ));
    }
    let outcome = if options.headless {
        // The visual background task has already received consent. Unlike an
        // ordinary terminal cast, it must not turn that consent back into an
        // inbox promise that only lands if a God window or sequencer happens
        // to wake later. Background performs the same locked write-through as
        // a universe host, without starting a persistent scheduler.
        let cwd = crate::root::Root::active()
            .workdir()
            .map_or_else(std::env::current_dir, Ok)
            .map_err(|error| error.to_string())?;
        let mut host = host::Background {
            store: cosmos.store.clone(),
            cwd,
            cosmos,
            registry_root: registry.root.clone(),
            founded: Vec::new(),
        };
        delivery::apply(registry, &casting, &mut host)
    } else {
        let mut host = delivery::Queue {
            cosmos,
            universe: universe.clone(),
        };
        delivery::apply(registry, &casting, &mut host)
    };
    let mut out = format!("{header}\n  {}\n", ink.strong(&outcome.summary()));
    for (rite, answer) in &outcome.applied {
        let _ = writeln!(out, "  {} {rite} {}", ink.mark("✔"), ink.faint(answer));
    }
    for (rite, answer) in &outcome.queued {
        let _ = writeln!(out, "  {} {rite} {}", ink.faint("⋯"), ink.faint(answer));
    }
    for (rite, error) in &outcome.failed {
        let _ = writeln!(out, "  {} {rite} — {error}", ink.warn("✘"));
    }
    Ok(out)
}

/// `kaos pleroma up [RITUAL]` — make the declared world so: plan the
/// project's `rituals/main.rebis` (or the ritual named) and apply it with a
/// host that founds Gods itself, so the world exists on disk without a window
/// or a background host. Rites converge, so `up` twice changes only what
/// drifted.
fn up(
    registry: &mut Registry,
    cosmos: &Cosmos,
    universe: &Universe,
    options: &Options,
    ink: Ink,
) -> Result<String, String> {
    let root = crate::root::Root::active();
    let name = match options.rest(1) {
        rest if rest.trim().is_empty() => "main".to_string(),
        rest => rest,
    };
    let source = library::read(universe, &name)?;
    let casting = {
        let officiant = Officiant {
            registry,
            cosmos,
            universe: universe.clone(),
            god: String::new(),
            by: format!("up {name}"),
        };
        plan(&source, &officiant)?
    };
    if casting.destructive() && !options.yes {
        return Err(format!(
            "{}
  {}
",
            casting.describe(),
            ink.warn("the declared world destroys work — repeat with --yes")
        ));
    }
    let mut host = host::Background {
        store: crate::god_store(),
        cwd: match root.workdir() {
            Some(dir) => dir,
            None => std::env::current_dir().map_err(|e| e.to_string())?,
        },
        cosmos,
        registry_root: registry.root.clone(),
        founded: Vec::new(),
    };
    let outcome = delivery::apply(registry, &casting, &mut host);
    let mut out = format!(
        "
  {} {}
  {}

",
        ink.title("✦ UP"),
        ink.strong(&format!("{name} → {}", universe.name)),
        ink.faint(&format!(
            "{} rite(s) · {}",
            casting.rites.len(),
            outcome.summary()
        ))
    );
    for (rite, answer) in &outcome.applied {
        let _ = writeln!(out, "  {} {rite} {}", ink.mark("✔"), ink.faint(answer));
    }
    for (rite, answer) in &outcome.queued {
        let _ = writeln!(out, "  {} {rite} {}", ink.faint("⋯"), ink.faint(answer));
    }
    for (rite, error) in &outcome.failed {
        let _ = writeln!(out, "  {} {rite} — {error}", ink.warn("✘"));
    }
    if outcome.failed.is_empty() {
        Ok(out)
    } else {
        Err(out)
    }
}

/// `kaos pleroma logos` — the Pleroma as the Rebis it is, spoken now (and
/// kept as a generation if it changed); `logos generations` lists what it has
/// been; `logos N` prints generation N; `logos diff N` what N changed.
fn logos_command(
    registry: &crate::universes::Registry,
    cosmos: &crate::cosmos::Cosmos,
    options: &Options,
    ink: Ink,
) -> Result<String, String> {
    let root = &registry.root;
    match options.word(1).as_str() {
        "generations" | "history" | "log" => {
            let kept = crate::logos::generations(root);
            if kept.is_empty() {
                return Ok("the Logos has not been spoken yet — `kaos pleroma logos`".into());
            }
            Ok(kept
                .iter()
                .map(|g| format!("{} {}", ink.mark("✦"), g.describe()))
                .collect::<Vec<_>>()
                .join("\n"))
        }
        "diff" => {
            let n: u64 = options
                .word(2)
                .parse()
                .map_err(|_| "usage: kaos pleroma logos diff N")?;
            let after =
                crate::logos::source_of(root, n).ok_or(format!("generation {n} is not kept"))?;
            let before = crate::logos::source_of(root, n.saturating_sub(1)).unwrap_or_default();
            Ok(crate::logos::diff(&before, &after)
                .into_iter()
                .filter(|(change, _)| *change != crate::logos::Change::Same)
                .map(|(change, line)| match change {
                    crate::logos::Change::Added => format!("+ {line}"),
                    _ => format!("- {line}"),
                })
                .collect::<Vec<_>>()
                .join("\n"))
        }
        "pattern" | "part" => {
            let path = options.rest(2);
            let logos =
                crate::logos::speak("this Pleroma", registry, cosmos, &crate::host::running());
            crate::logos::pattern_of(&logos, &path)
                .ok_or_else(|| format!("no part {path:?} — name an Aeon, or \"Aeon/Archon\""))
        }
        n if !n.is_empty() => {
            let n: u64 = n.parse().map_err(|_| {
                "usage: kaos pleroma logos [generations | N | diff N | pattern PATH]"
            })?;
            crate::logos::source_of(root, n).ok_or(format!("generation {n} is not kept"))
        }
        _ => {
            let name = crate::multiverse::Catalog::open()
                .ok()
                .and_then(|catalog| catalog.all().into_iter().find(|mv| &mv.root == root))
                .map_or_else(|| "this Pleroma".to_string(), |mv| mv.name);
            let (logos, _) =
                crate::logos::breathe(&name, registry, cosmos, &crate::host::running())?;
            Ok(logos.source)
        }
    }
}

fn genesis_command(universe: &Universe, options: &Options, ink: Ink) -> Result<String, String> {
    match options.word(1).as_str() {
        "set" | "write" => {
            let path = options.rest(2);
            let source = if path == "-" {
                source_of(universe, "-")?
            } else {
                std::fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?
            };
            library::set_genesis(universe, &source)?;
            Ok(format!(
                "{} {} grows its own Gods now — evaluated on every tick",
                ink.title("✦"),
                ink.strong(&universe.name)
            ))
        }
        "clear" | "rm" => {
            library::set_genesis(universe, "")?;
            Ok(format!("{} genesis cleared", ink.warn("✧")))
        }
        "seed" => {
            library::set_genesis(universe, "((# pleroma/emanation)\n (seeded-aeon))")?;
            Ok(format!(
                "{} seeded: a Steward when empty, a Coordinator when crowded, an Archivist when quiet",
                ink.title("✦")
            ))
        }
        _ => Ok(match library::genesis(universe) {
            Some(source) => source,
            None => format!(
                "{} has no genesis.\n{}",
                universe.name,
                ink.faint(
                    "  kaos pleroma genesis seed        the recommended rules\n  kaos pleroma genesis set FILE    your own"
                )
            ),
        }),
    }
}

/// Evaluate a universe's genesis once. Hosts do this on a slow timer; this is
/// the same thing, by hand, so a person can watch it decide.
fn tick(
    registry: &mut Registry,
    cosmos: &Cosmos,
    universe: &Universe,
    ink: Ink,
) -> Result<String, String> {
    let Some(source) = library::genesis(universe) else {
        return Err(format!(
            "{} has no genesis; `kaos pleroma genesis seed` gives it one",
            universe.name
        ));
    };
    let casting = {
        let officiant = Officiant {
            registry,
            cosmos,
            universe: universe.clone(),
            god: cosmos
                .in_universe(universe)
                .first()
                .map(|god| god.id.clone())
                .unwrap_or_default(),
            by: "genesis".into(),
        };
        plan(&source, &officiant)?
    };
    if casting.rites.is_empty() {
        return Ok(format!(
            "{} {} is as it should be — no rule fired",
            ink.faint("·"),
            universe.name
        ));
    }
    let mut host = delivery::Queue {
        cosmos,
        universe: universe.clone(),
    };
    let outcome = delivery::apply(registry, &casting, &mut host);
    let mut out = format!(
        "\n  {} {}\n\n",
        ink.title("✦ GENESIS"),
        ink.faint(&outcome.summary())
    );
    for (rite, answer) in outcome.applied.iter().chain(&outcome.queued) {
        let _ = writeln!(out, "  {} {rite} {}", ink.mark("✦"), ink.faint(answer));
    }
    Ok(out)
}

/// `kaos pleroma run` — leave something behind that keeps the Universe going.
///
/// Three shapes, one host. `--once` does a single pass here and prints what it
/// did, which is what a person runs when they want to see the thing work before
/// trusting it with a process. `--foreground` *is* the host, in this terminal,
/// and is what the detached child is started with. With neither, the command
/// starts that child and returns: the host outlives the shell, `kaos ps` lists
/// it, and `kaos pleroma stop` ends it.
fn host_command(options: &Options, ink: Ink) -> Result<String, String> {
    match verb_of(options).as_str() {
        "hosts" => return Ok(hosts(ink)),
        "stop" => return stop_hosts(ink),
        _ => {}
    }
    let scope = Scope {
        multiverse: options.multiverse.clone(),
        universe: options.universe.clone(),
        parallel: options.parallel,
    };
    let store = crate::god_store();
    // Where a founded God works. A God is a workspace over a project, and the
    // background host has no window to take one from. In a project root that
    // is the project; at home it is the directory the host was started in —
    // which the process record keeps, so a person reading `kaos ps` months
    // later can see which project it was tending.
    let cwd = match crate::root::Root::active().workdir() {
        Some(project) => project,
        None => std::env::current_dir().map_err(|e| e.to_string())?,
    };
    let every = std::time::Duration::from_secs(options.every.unwrap_or(host::EVERY).max(1));

    if options.once {
        let passes = host::sweep(&scope, &store, &cwd, true)?;
        let lines: Vec<String> = passes
            .iter()
            .filter(|pass| !pass.quiet())
            .flat_map(host::Pass::lines)
            .collect();
        let mut out = format!(
            "\n  {} {}\n\n",
            ink.title("✦ HOST"),
            ink.faint(&format!("one pass over {}", scope.describe()))
        );
        if lines.is_empty() {
            let _ = writeln!(out, "  {} nothing was waiting", ink.faint("·"));
        }
        for line in lines {
            let _ = writeln!(out, "  {line}");
        }
        return Ok(out);
    }

    if options.foreground {
        host::serve(&scope, &store, &cwd, every, |line| println!("{line}"))?;
        return Ok(String::new());
    }

    if let Some(already) = host::conflicting(&scope) {
        return Err(format!(
            "a background host ({}) is already tending {} — `kaos pleroma stop` ends it",
            already.id,
            Scope::of(&already.argv).describe()
        ));
    }
    let record = kaos_core::processes::spawn_detached(
        &kaos_binary()?,
        &host::argv(&scope, every),
        &cwd,
        &format!("{} · {}", host::LABEL, scope.describe()),
        &[],
    )?;
    Ok(format!(
        "\n  {} {}\n  {}\n\n  {}\n  {}\n",
        ink.title("✦ HOST"),
        ink.strong(&scope.describe()),
        ink.faint(&format!(
            "running as {} · every {}s · {} · founding into {}",
            record.id,
            every.as_secs(),
            scope.mode(),
            cwd.display()
        )),
        ink.faint(&format!(
            "kaos processes log {}   what it has done",
            record.id
        )),
        ink.faint("kaos pleroma stop            end it"),
    ))
}

/// The Kaos binary to start the host with. Normally this process — but a front
/// end that linked the library rather than shelling out is not a thing that
/// answers `universe run`, so its neighbour is tried before the PATH.
pub(crate) fn kaos_binary() -> Result<std::path::PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    if exe.file_name().is_some_and(|name| name == "kaos") {
        return Ok(exe);
    }
    let sibling = exe.with_file_name("kaos");
    if sibling.is_file() {
        return Ok(sibling);
    }
    Ok(std::path::PathBuf::from("kaos"))
}

fn hosts(ink: Ink) -> String {
    let records = host::running();
    if records.is_empty() {
        return format!(
            "nothing is hosting the Universe.\n{}",
            ink.faint("  kaos pleroma run   keeps it going with no window open")
        );
    }
    let mut out = format!("\n  {}\n\n", ink.title("✦ HOSTS"));
    for record in &records {
        let _ = writeln!(
            out,
            "  {}  {}\n      {}",
            ink.strong(&record.id),
            record.label,
            ink.faint(&format!("pid {} · in {}", record.pid, record.cwd.display()))
        );
    }
    out
}

fn stop_hosts(ink: Ink) -> Result<String, String> {
    let records = host::running();
    if records.is_empty() {
        return Ok("no background host is running".into());
    }
    let mut out = String::new();
    for record in &records {
        match kaos_core::processes::stop(&record.id) {
            Ok(()) => {
                let _ = writeln!(out, "  {} stopped {}", ink.mark("✔"), record.id);
            }
            Err(error) => {
                let _ = writeln!(out, "  {} {} — {error}", ink.warn("✘"), record.id);
            }
        }
    }
    Ok(out)
}

fn memory(registry: &Registry, universe: &Universe, ink: Ink) -> String {
    let facts = chronicle::readable(registry, universe, chronicle::DIGEST_WINDOW);
    let folded = Memory::fold(&facts);
    if folded.facts == 0 {
        return format!(
            "{} remembers nothing yet.\n{}",
            universe.name,
            ink.faint("  kaos pleroma remember SUBJECT VERB OBJECT TEXT")
        );
    }
    let mut out = format!(
        "\n  {} {}\n\n",
        ink.title(&format!("✦ MEMORY OF {}", universe.name.to_uppercase())),
        ink.faint(&format!(
            "{} facts · {} entities · {} relations · since {}",
            folded.facts,
            folded.entities.len(),
            folded.relations.len(),
            chronicle::ago(folded.span.0)
        ))
    );
    let _ = writeln!(out, "  {}", ink.strong("Most active"));
    for (name, entity) in folded.actors(8) {
        let verbs: Vec<String> = {
            let mut verbs: Vec<(&String, &usize)> = entity.verbs.iter().collect();
            verbs.sort_by_key(|(_, count)| std::cmp::Reverse(**count));
            verbs
                .into_iter()
                .take(3)
                .map(|(verb, count)| format!("{verb}×{count}"))
                .collect()
        };
        let _ = writeln!(
            out,
            "    {} {:>4} {}  {}",
            pad(&name, 26),
            entity.weight,
            ink.faint(&pad(&chronicle::ago(entity.last), 6)),
            ink.faint(&verbs.join(" "))
        );
    }
    let _ = writeln!(out, "\n  {}", ink.strong("Strongest relations"));
    for ((from, to), relation) in folded.strongest(8) {
        let verb = relation
            .verbs
            .iter()
            .max_by_key(|(_, count)| **count)
            .map(|(verb, _)| verb.clone())
            .unwrap_or_default();
        let _ = writeln!(
            out,
            "    {} {} {}  {}",
            pad(&from, 22),
            ink.mark(&pad(&format!("—{verb}→"), 18)),
            pad(&to, 22),
            ink.faint(&format!(
                "{}× · {}",
                relation.weight,
                chronicle::ago(relation.last)
            ))
        );
    }
    let habits = folded.habits(8);
    if !habits.is_empty() {
        let _ = writeln!(out, "\n  {}", ink.strong("Recurring"));
        for ((verb, object), count) in habits {
            let _ = writeln!(
                out,
                "    {} {}",
                pad(&format!("{verb} {object}"), 40),
                count
            );
        }
    }
    let _ = writeln!(out, "\n  {}", ink.strong("Latest"));
    let latest: Vec<&chronicle::Fact> = facts.iter().rev().take(14).rev().collect();
    for fact in &latest {
        let _ = writeln!(out, "    {}", fact.line_for_reading());
    }
    let index = chronicle::index(universe, &facts, &latest);
    if let Some((head, lines)) = index.split_once('\n') {
        let _ = writeln!(out, "\n  {}", ink.strong("Index"));
        let _ = writeln!(out, "    {}", ink.faint(head));
        for line in lines.lines() {
            let _ = writeln!(out, "    {line}");
        }
        let _ = writeln!(
            out,
            "    {}",
            ink.faint("kaos pleroma recall m:KEY   answers one whole")
        );
    }
    out
}

/// Apply one rite from the terminal, through the same delivery every other
/// caster uses, and say plainly where it landed.
fn deliver(
    registry: &mut Registry,
    cosmos: &Cosmos,
    universe: &Universe,
    rite: Rite,
    ink: Ink,
) -> Result<String, String> {
    let casting = Casting {
        source: format!("; cast from the terminal\n; {}", rite.describe()),
        universe: universe.id.clone(),
        god: String::new(),
        by: "terminal".into(),
        at: crate::stamp(),
        rites: vec![rite],
        steps: Vec::new(),
    };
    let mut host = delivery::Queue {
        cosmos,
        universe: universe.clone(),
    };
    let outcome = delivery::apply(registry, &casting, &mut host);
    let mut out = format!("  {}\n", ink.strong(&outcome.summary()));
    for (rite, answer) in outcome.applied.iter() {
        let _ = writeln!(out, "  {} {rite} {}", ink.mark("✔"), ink.faint(answer));
    }
    for (rite, answer) in outcome.queued.iter() {
        let _ = writeln!(out, "  {} {rite} {}", ink.faint("⋯"), ink.faint(answer));
    }
    for (rite, error) in &outcome.failed {
        let _ = writeln!(out, "  {} {rite} — {error}", ink.warn("✘"));
    }
    Ok(out)
}

/// What a host should show when an inbox was drained: the rites that landed.
#[must_use]
pub fn describe_rites(rites: &[Rite]) -> String {
    rites
        .iter()
        .map(Rite::describe)
        .collect::<Vec<_>>()
        .join("\n")
}

/// `kaos pleroma multiverses` and `kaos pleroma multiverse …`.
fn multiverse_command(
    catalog: &mut Catalog,
    options: &Options,
    ink: Ink,
) -> Result<String, String> {
    let rest = options.rest(1);
    match options.word(1).as_str() {
        "new" | "create" => {
            let name = options.rest(2);
            if name.trim().is_empty() {
                return Err("usage: kaos pleroma multiverse new NAME".into());
            }
            let made = catalog.create(&name)?;
            catalog.enter(&made)?;
            Ok(format!(
                "{} multiverse {} is open — it has its own origin and shares nothing with the others",
                ink.title("✦"),
                ink.strong(&made.id)
            ))
        }
        "rm" | "delete" | "dissolve" => {
            let target = catalog.resolve(&options.rest(2))?;
            let gods = if options.gods {
                Gods::Unmake
            } else {
                Gods::Return
            };
            // `where_it_exists`, so a listing of what is about to be destroyed
            // never creates the thing it is counting. The Gods are read from
            // the store in the same breath and for the same reason: after the
            // sweep their directory is gone, and a report naming only hex ids
            // says nothing about whose work was lost.
            let (displaced, named): (Vec<String>, Vec<std::sync::Arc<crate::cosmos::God>>) =
                target.registry_where_it_exists().map_or_else(
                    || (Vec::new(), Vec::new()),
                    |registry| {
                        let ids: Vec<String> = registry.placements().into_keys().collect();
                        let named =
                            Cosmos::read_in(&crate::god_store_of(&target.root), &registry).gods;
                        (ids, named)
                    },
                );
            if !options.force {
                return Err(format!(
                    "dissolving {} deletes every universe in it, with their laws, rituals and memory{}. Repeat with --force{}.",
                    target.name,
                    if displaced.is_empty() {
                        String::new()
                    } else {
                        format!(
                            " · {} God(s){}",
                            displaced.len(),
                            names_of(&name_ids(&named, &displaced))
                        )
                    },
                    if displaced.is_empty() {
                        String::new()
                    } else {
                        " · add --gods to unmake them with it".to_string()
                    }
                ));
            }
            let taken = catalog.dissolve_with(&target, gods)?;
            Ok(match gods {
                Gods::Return => format!(
                    "{} {} dissolved · {} God(s) now belong to no universe",
                    ink.warn("✧"),
                    target.name,
                    taken.len()
                ),
                Gods::Unmake => {
                    format!(
                        "{} {} dissolved · {}",
                        ink.warn("✧"),
                        target.name,
                        if taken.is_empty() {
                            "it had no Gods".to_string()
                        } else {
                            format!(
                                "{} God(s) unmade with their workspaces: {}",
                                taken.len(),
                                taken
                                    .iter()
                                    .map(|id| named
                                        .iter()
                                        .find(|god| &god.id == id)
                                        .map_or_else(|| id.clone(), |god| god.name.clone()))
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            )
                        }
                    )
                }
            })
        }
        "" | "ls" | "list" => Ok(multiverses(catalog, ink)),
        _ => {
            let target = catalog.resolve(&rest)?;
            catalog.enter(&target)?;
            let state = catalog.state(&target);
            Ok(format!(
                "{} {} is open · {} universes · {} Gods · {} laws{}\n{}",
                ink.title("✦"),
                ink.strong(&target.name),
                state["universes"],
                state["gods"],
                state["laws"],
                spend_clause(kaos_core::tokens::Usage {
                    prompt: state["tokens_in"].as_u64().unwrap_or(0),
                    output: state["tokens_out"].as_u64().unwrap_or(0),
                    calls: state["calls"].as_u64().unwrap_or(0),
                    ..kaos_core::tokens::Usage::default()
                }),
                ink.faint("  kaos pleroma   ·   kaos pleroma ls   ·   kaos abraxas \"...\"")
            ))
        }
    }
}

fn multiverses(catalog: &Catalog, ink: Ink) -> String {
    let mut out = format!("\n  {}\n\n", ink.title("✦ MULTIVERSES"));
    for multiverse in catalog.all() {
        let state = catalog.state(&multiverse);
        let _ = writeln!(
            out,
            "  {} {} {}",
            if state["open"] == true {
                ink.mark("▸")
            } else {
                " ".into()
            },
            ink.strong(&pad(&multiverse.id, 20)),
            ink.faint(&format!(
                "{} · {} universes · {} Gods · {} laws · {} facts{}",
                multiverse.name,
                state["universes"],
                state["gods"],
                state["laws"],
                state["facts"],
                spend_clause(kaos_core::tokens::Usage {
                    prompt: state["tokens_in"].as_u64().unwrap_or(0),
                    output: state["tokens_out"].as_u64().unwrap_or(0),
                    calls: state["calls"].as_u64().unwrap_or(0),
                    ..kaos_core::tokens::Usage::default()
                })
            ))
        );
    }
    let _ = write!(
        out,
        "\n  {}\n",
        ink.faint("kaos pleroma multiverse NAME   open one   ·   kaos pleroma multiverse new NAME   make one")
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A scratch Pleroma holding one closed Archon, Ledger, whose Power leads
    /// a Builder: what `kaos pleroma send` resolves against.
    fn send_world(name: &str) -> (crate::root::Root, std::path::PathBuf) {
        let project = std::env::temp_dir().join(format!(
            "kaos-command-send-{name}-{}-{}",
            std::process::id(),
            crate::stamp()
        ));
        let root = crate::root::Root::Project(project.clone());
        root.scoped(|| {
            let store = root.god_store();
            let god_root = store.join("a1b2");
            std::fs::create_dir_all(&god_root).unwrap();
            std::fs::write(
                god_root.join("workspace.json"),
                serde_json::json!({"version": 1, "cwd": project.display().to_string(), "agents": [
                    {"id": 0, "name": "Ledger", "role": "manager", "manager": null,
                     "status": "idle", "task": "", "queue": []},
                    {"id": 1, "name": "Builder", "role": "worker", "manager": 0,
                     "status": "idle", "task": "", "queue": []}
                ]})
                .to_string(),
            )
            .unwrap();
            std::fs::write(
                god_root.join("meta.json"),
                serde_json::json!({"name": "Ledger"}).to_string(),
            )
            .unwrap();
            let mut catalog = Catalog::open_in(&crate::universe_dir_in(&store)).unwrap();
            let multiverse = catalog.open_one();
            catalog.enter(&multiverse).unwrap();
            let registry = multiverse.registry().unwrap();
            crate::place(&registry, "a1b2", &registry.active()).unwrap();
        });
        (root, project)
    }

    fn send(args: &[&str]) -> Result<String, String> {
        let args: Vec<String> = args.iter().map(|word| (*word).to_string()).collect();
        run(&args, Ink::plain())
    }

    fn builder_queue(root: &crate::root::Root) -> Vec<String> {
        let path = root.god_store().join("a1b2").join("workspace.json");
        let state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        state["agents"][1]["queue"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item.as_str().unwrap_or_default().to_string())
            .collect()
    }

    /// Observed 2026-10-07: a message quoting `kaos abraxas --help` was
    /// refused with the usage line and exit 1. Once the body begins every
    /// word is the message's — dash-led or not — save a trailing
    /// `--from SENDER`, and after a bare `--` even that is text.
    #[test]
    fn a_send_body_with_dash_led_tokens_arrives_intact() {
        let (root, project) = send_world("dashes");
        root.scoped(|| {
            send(&[
                "send",
                "Ledger/Builder",
                "run `kaos abraxas --help` and keep -f out",
            ])
            .unwrap();
            send(&[
                "send",
                "Ledger/Builder",
                "check",
                "--help",
                "then",
                "-f",
                "--yes",
            ])
            .unwrap();
            send(&[
                "send",
                "Ledger/Builder",
                "use --in for the Aeon",
                "--from",
                "Ledger/Ledger",
            ])
            .unwrap();
            send(&[
                "send",
                "Ledger/Builder",
                "--",
                "--from",
                "is",
                "literal",
                "here",
            ])
            .unwrap();
            let queue = builder_queue(&root);
            assert_eq!(queue.len(), 4, "{queue:#?}");
            assert!(
                queue[0].ends_with("run `kaos abraxas --help` and keep -f out"),
                "{}",
                queue[0]
            );
            assert!(
                queue[1].ends_with("check --help then -f --yes"),
                "{}",
                queue[1]
            );
            assert!(
                queue[2].starts_with("MESSAGE from Ledger/Ledger"),
                "{}",
                queue[2]
            );
            assert!(queue[2].ends_with("use --in for the Aeon"), "{}", queue[2]);
            assert!(
                queue[3].starts_with("MESSAGE from the person"),
                "{}",
                queue[3]
            );
            assert!(queue[3].ends_with("--from is literal here"), "{}", queue[3]);
            // Asking for help, or sending nothing, is still the usage line.
            for asked in [
                &["send", "--help"][..],
                &["send", "Ledger/Builder"],
                &["send", "Ledger", "--help"],
            ] {
                assert!(
                    send(asked)
                        .unwrap_err()
                        .starts_with("usage: kaos pleroma send"),
                    "{asked:?}"
                );
            }
            assert_eq!(builder_queue(&root).len(), 4);
        });
        let _ = std::fs::remove_dir_all(project);
    }

    /// Observed 2026-10-07: a being answering Abraxas with the address its
    /// envelope gave, `Abraxas/0`, was refused — Abraxas is not an Archon of
    /// any Pleroma. Abraxas is a recipient wherever a send resolves, and a
    /// name that resolves to nothing is answered with the closest real ones.
    #[test]
    fn abraxas_is_a_recipient_and_a_wrong_name_gets_the_closest_names() {
        let (root, project) = send_world("abraxas");
        root.scoped(|| {
            for target in ["Abraxas/0", "abraxas", "Abraxas"] {
                let receipt = send(&[
                    "send",
                    target,
                    &format!("the audit needs a decision ({target})"),
                    "--from",
                    "Ledger/Builder",
                ])
                .unwrap_or_else(|error| panic!("{target}: {error}"));
                assert!(receipt.contains("Abraxas"), "{receipt}");
            }
            let inbox = crate::universe_dir_in(&root.god_store())
                .join("upward")
                .join("inbox");
            let mut letters: Vec<serde_json::Value> = std::fs::read_dir(&inbox)
                .unwrap()
                .map(|entry| {
                    serde_json::from_str(&std::fs::read_to_string(entry.unwrap().path()).unwrap())
                        .unwrap()
                })
                .collect();
            letters.sort_by_key(|letter| letter["id"].as_str().unwrap_or_default().to_string());
            assert_eq!(letters.len(), 3, "{letters:#?}");
            assert_eq!(letters[0]["from_god"], "a1b2");
            assert!(letters[0]["text"]
                .as_str()
                .unwrap()
                .contains("the audit needs a decision (Abraxas/0)"));
            let refused = send(&["send", "Ledgr/Buildr", "the audit is late"]).unwrap_err();
            assert!(refused.contains("Ledger/Builder"), "{refused}");
            let refused = send(&["send", "Abraxsa/0", "the audit is late"]).unwrap_err();
            assert!(refused.contains("Abraxas"), "{refused}");
        });
        let _ = std::fs::remove_dir_all(project);
    }

    /// The visual Apply tray has already obtained consent. Its detached cast
    /// must therefore change a closed God immediately, rather than leaving the
    /// exact same rite in an inbox until a window or sequencer happens to run.
    #[test]
    fn a_headless_cast_writes_through_to_a_closed_god() {
        let project = std::env::temp_dir().join(format!(
            "kaos-command-headless-cast-{}-{}",
            std::process::id(),
            crate::stamp()
        ));
        let root = crate::root::Root::Project(project.clone());
        root.scoped(|| {
            let store = root.god_store();
            let god_root = store.join("a1b2");
            std::fs::create_dir_all(&god_root).unwrap();
            std::fs::write(
                god_root.join("workspace.json"),
                serde_json::json!({
                    "version": 1,
                    "cwd": project.display().to_string(),
                    "agents": [{
                        "id": 0,
                        "name": "Steward",
                        "role": "manager",
                        "manager": null,
                        "status": "idle",
                        "task": "",
                        "queue": []
                    }]
                })
                .to_string(),
            )
            .unwrap();
            std::fs::write(
                god_root.join("meta.json"),
                serde_json::json!({"name": "Steward"}).to_string(),
            )
            .unwrap();

            let mut catalog = Catalog::open_in(&crate::universe_dir_in(&store)).unwrap();
            let multiverse = catalog.open_one();
            catalog.enter(&multiverse).unwrap();
            let registry = multiverse.registry().unwrap();
            let origin = registry.active();
            crate::place(&registry, "a1b2", &origin).unwrap();

            let mystery = project.join("apply-now.rebis");
            std::fs::write(&mystery, "((command \"0\" \"Apply this now.\"))").unwrap();
            let output = run(
                &[
                    "cast".into(),
                    mystery.display().to_string(),
                    "--yes".into(),
                    "--headless".into(),
                    "--mv".into(),
                    multiverse.id,
                    "--in".into(),
                    origin.id,
                    "--god".into(),
                    "a1b2".into(),
                ],
                Ink::plain(),
            )
            .unwrap();

            assert!(output.contains("1 applied"), "{output}");
            crate::workspace::charge(&god_root, "0", "Apply this now.").unwrap();
            let state: serde_json::Value = serde_json::from_str(
                &std::fs::read_to_string(god_root.join("workspace.json")).unwrap(),
            )
            .unwrap();
            assert_eq!(
                state["agents"][0]["queue"],
                serde_json::json!(["Apply this now."])
            );
            assert_eq!(
                state["agents"][0]["status"], "queued",
                "the visualization reflects the landed charge immediately"
            );
            assert!(
                delivery::collect(&god_root.join("universe").join("inbox")).is_empty(),
                "the consented rite was applied, not deferred to an inbox"
            );
        });
        let _ = std::fs::remove_dir_all(project);
    }
}
