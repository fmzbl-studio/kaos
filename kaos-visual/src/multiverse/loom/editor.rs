//! Editor: Rebis, composed in the DAW — the piano roll of the Pleroma.
//!
//! A DAW's editor is where a part is written note by note and heard as it is
//! written. Here the part is a ritual: Rebis that changes the Pleroma. The page
//! has three columns, as an IDE has:
//!
//! - **Documents** at the left: the rituals saved in the Aeon being written
//!   for (the same files the Rituals tab lists, `<aeon>/rituals/<name>.rebis`),
//!   a new draft, and the Logos — the whole Pleroma as its own Rebis, opened
//!   read-only. Under them, **Insert**: real Rebis for whatever is selected in
//!   the arrangement — command an Angel, attune it, enthrone an Archon, decree
//!   a Fate — every one of which plans (a test holds them to it).
//! - **Source** in the middle: the ritual, coloured the way every Rebis
//!   surface in Kaos is, with line numbers, bracket matching, two-space Tab,
//!   Ctrl+Enter to check and Ctrl+S to save.
//! - **Plan** at the right: what the real planner (`kaos_universe::ritual::
//!   plan`) makes of the source, checked off the window 400 ms after typing
//!   stops. Planning applies nothing and fires no model; a mystery that thinks
//!   is refused by it, and only the explicit Enact runs it once with the
//!   configured model.
//!
//! Cast hands the plan to the consent tray, exactly as the Rituals tab's Plan
//! does: it waits under Rites for Apply, or is taken by Auto-accept — which
//! still keeps its hands off a plan that destroys work. Nothing on this page
//! applies a rite by itself.

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use eframe::egui;
use egui::{Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use kaos_universe::cosmos::Cosmos;
use kaos_universe::library;
use kaos_universe::rite::{Rite, Scope};
use kaos_universe::ritual::{self, Casting, Officiant};
use kaos_universe::simulation::Key;
use kaos_universe::universes::{Registry, Universe};

use super::{clip, counted, rite_colour, Bottom, Model};
use crate::multiverse::{Ask, Studio};
use crate::theme::{Ink, State};

/// How long typing has to stop before the source is checked again.
const SETTLE: Duration = Duration::from_millis(400);
/// How often the list of saved rituals is read again from disk.
const LISTED_EVERY: Duration = Duration::from_secs(1);
/// The width of the line-number gutter.
const GUTTER: f32 = 46.0;
/// The size code is set in.
const FONT: f32 = 13.0;
/// What a new ritual starts as: the framework imported, a place to write.
const BLANK: &str = "; A ritual: rites the planner checks as you type. Nothing changes\n; the Pleroma until you Cast it and consent.\n((# pleroma/core)\n  )\n";

/// The editor's stable widget id, so its cursor survives frames.
fn source_id() -> egui::Id {
    egui::Id::new("loom-editor-source")
}

/// Which document is open.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Doc {
    /// Not saved anywhere yet.
    #[default]
    Draft,
    /// A ritual saved in an Aeon.
    Ritual {
        aeon: String,
        name: String,
        path: PathBuf,
    },
    /// The Logos of the open Pleroma, read-only.
    Logos,
}

/// Why something the planner said is wrong, and where, when that is known.
#[derive(Clone, Debug)]
pub(crate) struct Problem {
    pub(crate) message: String,
    /// A byte offset into the checked source.
    at: Option<usize>,
    /// Whether `at` is where the language itself stopped (a syntax error), or
    /// only where the source names what the planner refused.
    exact: bool,
}

impl Problem {
    fn plain(message: String) -> Self {
        Self {
            message,
            at: None,
            exact: false,
        }
    }

    /// A planner refusal, placed at the first quoted name in it that the
    /// source also writes — "no Angel called \"Scout\"" points at `"Scout"`.
    fn located(message: String, source: &str) -> Self {
        let at = message
            .split('"')
            .skip(1)
            .step_by(2)
            .filter(|name| !name.trim().is_empty())
            .find_map(|name| source.find(&format!("\"{name}\"")));
        Self {
            message,
            at,
            exact: false,
        }
    }
}

/// One check of the source: what the planner made of it, and against what.
#[derive(Clone, Debug)]
pub(crate) struct Checked {
    revision: u64,
    pub(crate) source: String,
    /// The Aeon it was planned in, by id and by name.
    aeon: String,
    aeon_name: String,
    /// The Archon unqualified names belonged to, by name.
    archon: String,
    /// Whether this was Enact — the model asked — rather than a plan.
    enacted: bool,
    took: Duration,
    pub(crate) outcome: Result<Casting, Problem>,
}

/// The saved rituals of one Aeon, as last read.
struct Listing {
    aeon: String,
    aeon_name: String,
    rituals: Vec<(String, PathBuf)>,
    at: Instant,
    error: Option<String>,
}

/// How a save names its file.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Save {
    /// Where the document already lives; a draft takes the name field.
    InPlace,
    /// A new file under the name field; the old one stays.
    As,
    /// A new file under the name field; the old one goes.
    Rename,
}

/// Something insertable for the selection: real Rebis that plans.
#[derive(Clone, Debug)]
pub(crate) struct Snippet {
    pub(crate) label: String,
    pub(crate) form: String,
    pub(crate) destructive: bool,
    /// Whether it acts on the Aeon cast in, rather than on the selection.
    pub(crate) aeon: bool,
}

/// The Editor's own state, kept on [`super::Loom`].
#[derive(Default)]
pub(crate) struct Editor {
    pub(crate) doc: Doc,
    pub(crate) source: String,
    /// What is on disk for the document; it is unsaved while they differ.
    saved: String,
    /// The name field: what Save, Save as and Rename write under.
    pub(crate) name: String,
    /// The Aeon chosen by hand, or `None` to follow the selection.
    pub(crate) pin: Option<String>,
    started: bool,
    revision: u64,
    edited: Option<Instant>,
    running: Option<(u64, bool, Receiver<Checked>)>,
    pub(crate) checked: Option<Checked>,
    listed: Option<Listing>,
    /// A document waiting to be opened once unsaved changes are let go.
    leaving: Option<Doc>,
    /// A character index to put the cursor at on the next frame.
    goto: Option<usize>,
    /// The cursor's line and column, both from 1.
    cursor: (usize, usize),
    /// The last thing a button reported: text, and whether it went wrong.
    said: Option<(String, bool)>,
}

impl Editor {
    fn dirty(&self) -> bool {
        self.doc != Doc::Logos && self.source != self.saved
    }

    fn edited(&mut self) {
        self.revision += 1;
        self.edited = Some(Instant::now());
    }

    fn load(&mut self, doc: Doc, source: String) {
        self.name = match &doc {
            Doc::Ritual { name, .. } => name.clone(),
            _ => String::new(),
        };
        self.doc = doc;
        // An untouched draft is not unsaved work: only what is typed into it is.
        self.saved = source.clone();
        self.source = source;
        self.leaving = None;
        self.revision += 1;
        // A document just opened is checked at once, not after a pause.
        self.edited = None;
    }

    fn title(&self) -> String {
        match &self.doc {
            Doc::Draft if self.name.trim().is_empty() => "Untitled ritual".into(),
            Doc::Draft => self.name.trim().to_string(),
            Doc::Ritual { name, .. } => name.clone(),
            Doc::Logos => "The Logos".into(),
        }
    }
}

/// What a check needs, all of it owned, so it can run off the window.
struct Job {
    source: String,
    registry: PathBuf,
    cosmos: Cosmos,
    aeon: String,
    by: String,
    enact: bool,
}

/// Plan (or, when asked, enact) a source exactly as the Rituals tab does:
/// against the open multiverse's registry, in the chosen Aeon, with its first
/// Archon officiating. Nothing is written; no model is called unless `enact`.
fn check(job: Job, revision: u64) -> Checked {
    let started = Instant::now();
    let mut aeon_name = job.aeon.clone();
    let mut archon = String::new();
    let outcome = (|| {
        if let Err(error) = rebis_lang::parse(&job.source) {
            return Err(Problem {
                message: error.message,
                at: error.offset,
                exact: true,
            });
        }
        let registry = Registry::open_in(&job.registry).map_err(Problem::plain)?;
        let universe = registry.resolve(&job.aeon).map_err(Problem::plain)?;
        aeon_name.clone_from(&universe.name);
        let god = match job.cosmos.in_universe(&universe).first() {
            Some(god) => {
                archon.clone_from(&god.name);
                god.id.clone()
            }
            None => String::new(),
        };
        let officiant = Officiant {
            registry: &registry,
            cosmos: &job.cosmos,
            universe,
            god,
            by: job.by.clone(),
        };
        let planned = if job.enact {
            ritual::plan_or_enact(&job.source, &officiant)
        } else {
            ritual::plan(&job.source, &officiant)
        };
        planned.map_err(|message| Problem::located(message, &job.source))
    })();
    Checked {
        revision,
        source: job.source,
        aeon: job.aeon,
        aeon_name,
        archon,
        enacted: job.enact,
        took: started.elapsed(),
        outcome,
    }
}

/// `text` as a Rebis string literal, when it can be written as one plainly.
fn literal(text: &str) -> Option<&str> {
    let plain = !text.trim().is_empty() && !text.contains(['"', '\\', '\n', '/']);
    plain.then_some(text)
}

/// Whether a model route can be written as a Rebis string literal.
fn model_literal(model: &str) -> bool {
    !model.trim().is_empty() && !model.contains(['"', '\\', '\n'])
}

/// The snippets for a selection, from the Loom's picture of the Pleroma.
/// Angel and Archon snippets address them by id ("<archon>/<angel>"), which
/// the planner resolves exactly; Aeon snippets act on the Aeon the editor
/// casts in, so they come last and say which.
pub(super) fn snippets(
    model: &Model,
    selected: Option<&Key>,
    instrument: Option<&str>,
) -> Vec<Snippet> {
    let snippet = |label: String, form: String| Snippet {
        label,
        form,
        destructive: false,
        aeon: false,
    };
    let mut out = Vec::new();
    match selected {
        Some(Key::Being(god, id)) => {
            if let Some(angel) = model
                .archon(god)
                .and_then(|archon| archon.angels.iter().find(|a| a.id == *id))
            {
                let address = format!(
                    "{god}/{}",
                    literal(&angel.name).map_or_else(|| id.to_string(), str::to_string)
                );
                out.push(snippet(
                    "Command".to_string(),
                    format!("(command \"{address}\" \"Report where your work stands, in three lines.\")"),
                ));
                let mind = instrument.filter(|m| !m.is_empty()).unwrap_or(&angel.model);
                if model_literal(mind) {
                    out.push(snippet(
                        format!(
                            "Attune to {}",
                            clip(mind.rsplit('/').next().unwrap_or(mind), 16)
                        ),
                        format!("(ensoul \"{address}\" \"{mind}\")"),
                    ));
                }
                out.push(snippet(
                    "Set to watch".to_string(),
                    format!("(set-watch \"{address}\" \"900\" \"Check your work; answer nothing when all is well.\")"),
                ));
                out.push(Snippet {
                    label: "Cast down".to_string(),
                    form: format!("(cast-down \"{address}\")"),
                    destructive: true,
                    aeon: false,
                });
            }
        }
        Some(Key::God(god)) => {
            if let Some(archon) = model.archon(god) {
                // The Archon itself is its being 0; a household read without
                // one is led by its first Angel, which is addressed instead.
                let itself = archon.angels.iter().any(|a| a.id == 0);
                let lead = archon.angels.first();
                let head = match lead.filter(|_| !itself) {
                    Some(lead) => format!(
                        "{god}/{}",
                        literal(&lead.name).map_or_else(|| lead.id.to_string(), str::to_string)
                    ),
                    None => god.clone(),
                };
                out.push(snippet(
                    "Command".to_string(),
                    format!("(command \"{head}\" \"Report what is blocked and what you need.\")"),
                ));
                out.push(snippet(
                    "Emanate an Angel".to_string(),
                    format!("(in-archon \"{god}\"\n    ((emanate \"Scout\" \"Survey the open work and report what needs doing.\")))"),
                ));
                out.push(snippet(
                    "Ordain a Fate".to_string(),
                    format!("(in-archon \"{god}\"\n    ((ordain \"finish-first\" \"Finish what is started before taking new work.\")))"),
                ));
                let current = lead.map(|a| a.model.as_str()).unwrap_or_default();
                let mind = instrument.filter(|m| !m.is_empty()).unwrap_or(current);
                if model_literal(mind) {
                    out.push(snippet(
                        format!(
                            "Attune to {}",
                            clip(mind.rsplit('/').next().unwrap_or(mind), 16)
                        ),
                        if itself {
                            format!("(in-archon \"{god}\" ((ensoul \".\" \"{mind}\")))")
                        } else {
                            format!("(ensoul \"{head}\" \"{mind}\")")
                        },
                    ));
                }
            }
        }
        _ => {}
    }
    let snippet = |label: &str, form: &str| Snippet {
        label: label.into(),
        form: form.into(),
        destructive: false,
        aeon: true,
    };
    out.push(snippet(
        "Enthrone an Archon",
        "(enthrone \"Steward\" \"Keep this Aeon's work moving; report what is blocked.\")",
    ));
    out.push(snippet(
        "Decree a Fate",
        "(decree \"say-what-is-unchecked\" \"Say plainly what you did not check.\")",
    ));
    out.push(snippet(
        "Proclaim",
        "(reveal \"Re-read your Fate before you take the next task.\")",
    ));
    out
}

/// A whole ritual around one form: what a snippet becomes in an empty draft.
pub(crate) fn wrapped(form: &str) -> String {
    format!("((# pleroma/core)\n  {form})\n")
}

/// The nearest character boundary at or before a byte offset.
fn boundary(source: &str, at: usize) -> usize {
    let mut at = at.min(source.len());
    while !source.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// Line and column (both from 1) of a byte offset.
fn line_col(source: &str, at: usize) -> (usize, usize) {
    let before = &source[..boundary(source, at)];
    let line = before.matches('\n').count() + 1;
    let col = before
        .rsplit('\n')
        .next()
        .unwrap_or_default()
        .chars()
        .count()
        + 1;
    (line, col)
}

/// The character index of a byte offset.
fn char_index(source: &str, at: usize) -> usize {
    source[..boundary(source, at)].chars().count()
}

/// The byte offset of a character index.
fn byte_at(source: &str, index: usize) -> usize {
    source
        .char_indices()
        .nth(index)
        .map_or(source.len(), |(byte, _)| byte)
}

impl Studio {
    /// The Aeon the editor writes for and casts in: the one chosen by hand,
    /// else the selected Aeon (or the Aeon of the selected Archon or Angel),
    /// else the focused one — the Aeon the Rituals tab uses.
    pub(crate) fn editor_aeon(&self) -> String {
        if let Some(pin) = &self.loom.editor.pin {
            return pin.clone();
        }
        match &self.selected {
            Some(Key::Universe(id)) => id.clone(),
            Some(Key::God(god) | Key::Being(god, _)) => self
                .loom
                .model
                .archon(god)
                .map_or_else(|| self.focus.clone(), |archon| archon.universe.clone()),
            _ => self.focus.clone(),
        }
    }

    fn editor_aeon_name(&self, aeon: &str) -> String {
        self.loom
            .model
            .aeons
            .iter()
            .find(|a| a.id == aeon)
            .map(|a| a.name.clone())
            .or_else(|| {
                self.loom
                    .editor
                    .listed
                    .as_ref()
                    .filter(|l| l.aeon == aeon)
                    .map(|l| l.aeon_name.clone())
            })
            .unwrap_or_else(|| aeon.to_string())
    }

    fn editor_universe(&self, aeon: &str) -> Result<Universe, String> {
        self.registry()?.resolve(aeon)
    }

    /// What the chronicle will name as the cause: the ritual, or the Cosmos
    /// for a draft — as the Rituals tab names them.
    fn editor_by(&self) -> String {
        match &self.loom.editor.doc {
            Doc::Ritual { name, .. } => format!("ritual:{name}"),
            _ => "cosmos".into(),
        }
    }

    fn editor_job(&self, enact: bool) -> Job {
        Job {
            source: self.loom.editor.source.clone(),
            registry: self.open.root.clone(),
            cosmos: Cosmos {
                store: self.world.store.clone(),
                gods: self.world.gods.clone(),
            },
            aeon: self.editor_aeon(),
            by: self.editor_by(),
            enact,
        }
    }

    /// Check the source now, off the window. `enact` lets a mystery that
    /// thinks ask the configured model — only ever from the Enact button.
    pub(crate) fn editor_check(&mut self, enact: bool) {
        let job = self.editor_job(enact);
        let revision = self.loom.editor.revision;
        let (send, receive) = channel();
        let wake = self.wake.clone();
        let spawned = std::thread::Builder::new()
            .name("kaos-loom-check".into())
            .stack_size(16 << 20)
            .spawn(move || {
                let _ = send.send(check(job, revision));
                if let Some(ctx) = wake {
                    ctx.request_repaint();
                }
            });
        self.loom.editor.edited = None;
        match spawned {
            Ok(_) => self.loom.editor.running = Some((revision, enact, receive)),
            Err(error) => {
                self.loom.editor.said = Some((format!("Could not start the check: {error}"), true))
            }
        }
    }

    /// Check the source on this thread and keep the result — for the tests
    /// and the screenshots, which cannot wait on a pause.
    #[cfg(test)]
    pub(crate) fn editor_check_blocking(&mut self) {
        let revision = self.loom.editor.revision;
        self.loom.editor.checked = Some(check(self.editor_job(false), revision));
        self.loom.editor.edited = None;
    }

    /// Take in a finished check, and start one when the source settled.
    fn editor_follow(&mut self, ctx: &egui::Context) {
        if !self.loom.editor.started {
            self.loom.editor.started = true;
            self.loom.editor.load(Doc::Draft, BLANK.into());
            self.loom.editor.goto = Some(BLANK.chars().count() - 2);
        }
        let aeon = self.editor_aeon();
        let editor = &mut self.loom.editor;
        if let Some((_, _, receive)) = &editor.running {
            match receive.try_recv() {
                Ok(checked) => {
                    editor.running = None;
                    editor.checked = Some(checked);
                }
                Err(TryRecvError::Disconnected) => editor.running = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        if editor.source.trim().is_empty() {
            editor.checked = None;
            return;
        }
        let fresh = editor
            .checked
            .as_ref()
            .is_some_and(|c| c.revision == editor.revision && c.aeon == aeon);
        let busy = editor
            .running
            .as_ref()
            .is_some_and(|(revision, _, _)| *revision == editor.revision);
        if fresh || busy {
            return;
        }
        let edited = editor.edited;
        match edited {
            Some(at) if at.elapsed() < SETTLE => ctx.request_repaint_after(SETTLE - at.elapsed()),
            _ => self.editor_check(false),
        }
    }

    /// The rituals saved in the editor's Aeon, read again every second.
    fn editor_listing(&mut self) {
        let aeon = self.editor_aeon();
        let due = self
            .loom
            .editor
            .listed
            .as_ref()
            .is_none_or(|l| l.aeon != aeon || l.at.elapsed() >= LISTED_EVERY);
        if !due {
            return;
        }
        let listing = match self.editor_universe(&aeon) {
            Ok(universe) => Listing {
                aeon,
                aeon_name: universe.name.clone(),
                rituals: library::written(&universe),
                at: Instant::now(),
                error: None,
            },
            Err(error) => Listing {
                aeon: aeon.clone(),
                aeon_name: aeon,
                rituals: Vec::new(),
                at: Instant::now(),
                error: Some(error),
            },
        };
        self.loom.editor.listed = Some(listing);
        // A ritual deleted under the editor — by the Delete dialog, or from a
        // shell — stays open as an unsaved draft rather than vanishing.
        let editor = &mut self.loom.editor;
        if let Doc::Ritual { name, path, .. } = &editor.doc {
            if !path.exists() {
                editor.said = Some((
                    format!("{name} is no longer saved; it stays open here as a draft."),
                    false,
                ));
                editor.doc = Doc::Draft;
                editor.saved.clear();
            }
        }
    }

    /// Open a document, unless the open one has unsaved changes — then ask.
    pub(crate) fn editor_open(&mut self, doc: Doc) {
        if self.loom.editor.dirty() && self.loom.editor.doc != doc {
            self.loom.editor.leaving = Some(doc);
            return;
        }
        self.editor_open_now(doc);
    }

    fn editor_open_now(&mut self, doc: Doc) {
        match &doc {
            Doc::Draft => {
                self.loom.editor.load(Doc::Draft, BLANK.into());
                self.loom.editor.goto = Some(BLANK.chars().count() - 2);
            }
            Doc::Ritual { aeon, path, name } => match std::fs::read_to_string(path) {
                Ok(source) => {
                    self.loom.editor.pin = Some(aeon.clone());
                    self.loom.editor.load(doc.clone(), source);
                }
                Err(error) => {
                    self.loom.editor.said = Some((format!("Could not read {name}: {error}"), true))
                }
            },
            Doc::Logos => {
                let spoken = match &self.logos.seen {
                    Some(seen) => Ok(seen.logos.source.clone()),
                    None => self.registry().map(|registry| {
                        kaos_universe::logos::speak(
                            &self.open.name,
                            &registry,
                            &self.world,
                            &kaos_universe::host::running(),
                        )
                        .source
                    }),
                };
                match spoken {
                    Ok(source) => self.loom.editor.load(Doc::Logos, source),
                    Err(error) => {
                        self.loom.editor.said =
                            Some((format!("Could not speak the Logos: {error}"), true))
                    }
                }
            }
        }
    }

    /// Save the source as a ritual — `library::save`, the Rituals tab's own
    /// persistence: `<aeon>/rituals/<name>.rebis`, refused unless it parses.
    pub(crate) fn editor_save(&mut self, how: Save) -> Result<PathBuf, String> {
        let editor = &self.loom.editor;
        if editor.doc == Doc::Logos {
            return Err("The Logos is read-only: copy it to a draft to change it.".into());
        }
        let (aeon, name, old) = match (&editor.doc, how) {
            (Doc::Ritual { aeon, name, path }, Save::InPlace) => {
                (aeon.clone(), name.clone(), Some(path.clone()))
            }
            (Doc::Ritual { path, .. }, _) => (
                self.editor_aeon(),
                editor.name.trim().to_string(),
                Some(path.clone()),
            ),
            (_, Save::Rename) => return Err("Only a saved ritual can be renamed.".into()),
            _ => (self.editor_aeon(), editor.name.trim().to_string(), None),
        };
        if name.is_empty() {
            return Err("Name the ritual first.".into());
        }
        let universe = self.editor_universe(&aeon)?;
        let slug = Registry::slug(name.trim_end_matches(".rebis"));
        let target = universe.rituals_dir().join(format!("{slug}.rebis"));
        let same = old.as_ref() == Some(&target);
        if how != Save::InPlace && same {
            return Err("Type a new name first.".into());
        }
        if !same && target.exists() {
            return Err(format!(
                "{} already has a ritual called {slug}: open it, or choose another name.",
                universe.name
            ));
        }
        let source = self.loom.editor.source.clone();
        let path = library::save(&universe, &name, &source)?;
        if how == Save::Rename {
            if let Some(old) = &old {
                std::fs::remove_file(old)
                    .map_err(|e| format!("Saved {slug}, but could not remove the old file: {e}"))?;
            }
        }
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or(slug);
        let editor = &mut self.loom.editor;
        editor.doc = Doc::Ritual {
            aeon: universe.id.clone(),
            name: stem.clone(),
            path: path.clone(),
        };
        editor.name = stem;
        editor.saved = source;
        editor.pin = Some(universe.id);
        editor.listed = None;
        Ok(path)
    }

    /// Hand the plan to the consent tray — what the Rituals tab's Plan does —
    /// so Apply, Auto-accept and the wait on destructive plans behave as they
    /// do everywhere. The source is planned once more, now, against the
    /// Pleroma as it is; an enacted plan is taken as the model decided it.
    pub(crate) fn editor_cast(&mut self) -> Result<usize, String> {
        if self.pending.is_some() {
            return Err("A plan is already waiting for your consent under Rites: apply or dismiss it first.".into());
        }
        let editor = &self.loom.editor;
        if editor.doc == Doc::Logos {
            return Err("The Logos is read-only: copy it to a draft to cast from it.".into());
        }
        let aeon = self.editor_aeon();
        let enacted = editor
            .checked
            .as_ref()
            .filter(|c| c.enacted && c.revision == editor.revision && c.aeon == aeon)
            .map(|c| c.outcome.clone());
        let outcome = match enacted {
            Some(outcome) => outcome,
            None => check(self.editor_job(false), editor.revision).outcome,
        };
        let casting = outcome.map_err(|problem| problem.message)?;
        if casting.rites.is_empty() {
            return Err("This ritual plans no rites: there is nothing to cast.".into());
        }
        let rites = casting.rites.len();
        self.note(format!(
            "Planned {} in the Editor: {} waiting for consent",
            self.loom.editor.title(),
            counted(rites, "rite", "rites")
        ));
        self.pending = Some(casting);
        self.loom.bottom = Bottom::Rites;
        Ok(rites)
    }

    /// Insert a form at the cursor — or, with no cursor yet, before the
    /// ritual's last closing paren; an empty draft becomes a whole ritual.
    pub(crate) fn editor_insert(&mut self, ctx: &egui::Context, form: &str) {
        let editor = &mut self.loom.editor;
        if editor.doc == Doc::Logos {
            return;
        }
        let range = egui::text_edit::TextEditState::load(ctx, source_id())
            .and_then(|state| state.cursor.char_range());
        let (text, start, end) = if editor.source.trim().is_empty() {
            let whole = wrapped(form);
            let end = whole.chars().count();
            editor.source.clear();
            (whole, 0, end)
        } else if let Some(range) = range {
            let (a, b) = (range.primary.index, range.secondary.index);
            (form.to_string(), a.min(b), a.max(b))
        } else {
            let at = editor
                .source
                .rfind(')')
                .map_or(editor.source.chars().count(), |byte| {
                    char_index(&editor.source, byte)
                });
            (format!("\n  {form}"), at, at)
        };
        let (from, to) = (byte_at(&editor.source, start), byte_at(&editor.source, end));
        editor.source.replace_range(from..to, &text);
        editor.goto = Some(start + text.chars().count());
        editor.edited();
    }

    /// Tab: two spaces at the cursor, or two more at the start of every line
    /// a selection spans.
    fn editor_indent(&mut self, ctx: &egui::Context) {
        let editor = &mut self.loom.editor;
        let Some(range) = egui::text_edit::TextEditState::load(ctx, source_id())
            .and_then(|s| s.cursor.char_range())
        else {
            return;
        };
        let (a, b) = (
            range.primary.index.min(range.secondary.index),
            range.primary.index.max(range.secondary.index),
        );
        let (from, to) = (byte_at(&editor.source, a), byte_at(&editor.source, b));
        if editor.source[from..to].contains('\n') {
            let start = editor.source[..from].rfind('\n').map_or(0, |n| n + 1);
            let block = editor.source[start..to].to_string();
            let lines = block.split('\n').count();
            let indented = block
                .split('\n')
                .map(|line| format!("  {line}"))
                .collect::<Vec<_>>()
                .join("\n");
            editor.source.replace_range(start..to, &indented);
            editor.goto = Some(b + 2 * lines);
        } else {
            editor.source.replace_range(from..to, "  ");
            editor.goto = Some(a + 2);
        }
        editor.edited();
    }

    fn editor_said(&mut self, result: Result<String, String>) {
        self.loom.editor.said = Some(match result {
            Ok(text) => {
                self.note(text.clone());
                (text, false)
            }
            Err(text) => (text, true),
        });
    }

    fn editor_save_clicked(&mut self, how: Save) {
        let result = self
            .editor_save(how)
            .map(|path| format!("Saved {}", path.display()));
        self.editor_said(result);
    }

    fn editor_cast_clicked(&mut self) {
        let result = self.editor_cast().map(|rites| {
            format!(
                "{} waiting for consent under Rites{}",
                counted(rites, "rite", "rites"),
                if self.auto_accept {
                    " — Auto-accept takes it unless it destroys work"
                } else {
                    ""
                }
            )
        });
        self.editor_said(result);
    }

    /// The page.
    pub(super) fn loom_editor(&mut self, ui: &mut egui::Ui, ink: Ink) {
        self.editor_follow(ui.ctx());
        self.editor_listing();
        let (save, check) = ui.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::COMMAND, egui::Key::S),
                i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter),
            )
        });
        if save {
            self.editor_save_clicked(Save::InPlace);
        }
        if check && !self.loom.editor.source.trim().is_empty() {
            self.editor_check(false);
        }
        let chrome = egui::Frame::none()
            .fill(ink.chrome)
            .inner_margin(egui::Margin::symmetric(12.0, 10.0));
        let id = ui.id();
        egui::TopBottomPanel::top(id.with("loom-editor-bar"))
            .frame(
                egui::Frame::none()
                    .fill(ink.chrome)
                    .inner_margin(egui::Margin::symmetric(14.0, 8.0)),
            )
            .show_inside(ui, |ui| self.editor_bar(ui, ink));
        egui::SidePanel::left(id.with("loom-editor-documents"))
            .resizable(true)
            .default_width(200.0)
            .width_range(160.0..=340.0)
            .frame(chrome)
            .show_inside(ui, |ui| self.editor_documents(ui, ink));
        egui::SidePanel::right(id.with("loom-editor-plan"))
            .resizable(true)
            .default_width(330.0)
            .width_range(260.0..=620.0)
            .frame(chrome)
            .show_inside(ui, |ui| self.editor_plan(ui, ink));
        egui::TopBottomPanel::bottom(id.with("loom-editor-status"))
            .exact_height(24.0)
            .frame(
                egui::Frame::none()
                    .fill(ink.chrome)
                    .inner_margin(egui::Margin::symmetric(12.0, 4.0)),
            )
            .show_inside(ui, |ui| self.editor_status(ui, ink));
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(ink.ground))
            .show_inside(ui, |ui| self.editor_source(ui, ink));
    }

    /// The bar over the page: the document, its name, its Aeon, its actions.
    fn editor_bar(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let aeon = self.editor_aeon();
        let aeon_name = self.editor_aeon_name(&aeon);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let editor = &self.loom.editor;
            ui.label(RichText::new(clip(&editor.title(), 28)).font(kaos_system::ui::theme::semibold(16.0)).color(ink.ink));
            match &editor.doc {
                Doc::Logos => {
                    crate::kit::badge(ui, ink, State::Info, "read-only");
                }
                _ if editor.dirty() => {
                    crate::kit::badge(ui, ink, State::Warning, "unsaved");
                }
                Doc::Ritual { .. } => {
                    crate::kit::badge(ui, ink, State::Success, "saved");
                }
                Doc::Draft => {}
            }
            ui.add_space(6.0);
            let named = self.loom.editor.doc != Doc::Logos;
            ui.add_enabled(
                named,
                egui::TextEdit::singleline(&mut self.loom.editor.name)
                    .id_salt("loom-editor-name")
                    .hint_text("ritual name")
                    .desired_width(150.0),
            )
            .on_hover_text("What Save, Save as and Rename write under: <aeon>/rituals/<name>.rebis");
            ui.label(RichText::new("in").size(12.5).color(ink.mid));
            let mut pick: Option<Option<String>> = None;
            egui::ComboBox::from_id_salt("loom-editor-aeon")
                .selected_text(RichText::new(clip(&aeon_name, 18)).color(ink.ink))
                .width(150.0)
                .show_ui(ui, |ui| {
                    if ui.selectable_label(self.loom.editor.pin.is_none(), "Follow the selection").clicked() {
                        pick = Some(None);
                    }
                    for a in &self.loom.model.aeons {
                        if ui.selectable_label(self.loom.editor.pin.as_deref() == Some(a.id.as_str()), &a.name).clicked() {
                            pick = Some(Some(a.id.clone()));
                        }
                    }
                })
                .response
                .on_hover_text("The Aeon this ritual is checked, saved and cast in");
            if let Some(pin) = pick {
                self.loom.editor.pin = pin;
                // A saved ritual belongs to its Aeon: writing it for another
                // makes it a draft there, under the same name.
                if matches!(&self.loom.editor.doc, Doc::Ritual { aeon, .. } if Some(aeon) != self.loom.editor.pin.as_ref()) {
                    self.loom.editor.doc = Doc::Draft;
                    self.loom.editor.saved.clear();
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let editor = &self.loom.editor;
                let writable = editor.doc != Doc::Logos;
                let castable = writable && !editor.source.trim().is_empty();
                let cast = ui
                    .add_enabled_ui(castable, |ui| crate::kit::primary(ui, ink, "Cast"))
                    .inner
                    .on_hover_text("Plan it now and hand it to consent under Rites. Nothing is applied until you Apply (or Auto-accept takes it).");
                if cast.clicked() && castable {
                    self.editor_cast_clicked();
                }
                if ui
                    .add_enabled_ui(!self.loom.editor.source.trim().is_empty(), |ui| crate::kit::quiet(ui, ink, "Check"))
                    .inner
                    .on_hover_text("Plan it now (Ctrl+Enter). It is also checked as you type. Applies nothing, asks no model.")
                    .clicked()
                {
                    self.editor_check(false);
                }
                let editor = &self.loom.editor;
                let saved = matches!(editor.doc, Doc::Ritual { .. });
                let renamed = saved && editor.name.trim() != editor.title() && !editor.name.trim().is_empty();
                ui.add_space(4.0);
                if saved
                    && outline(ui, ink, "Delete", ink.danger)
                        .on_hover_text("Delete this ritual's file — asks first")
                        .clicked()
                {
                    if let Doc::Ritual { name, path, .. } = &self.loom.editor.doc {
                        self.ask = Some(Ask::DeleteRitual { name: name.clone(), path: path.clone() });
                    }
                }
                if ui
                    .add_enabled_ui(renamed, |ui| crate::kit::quiet(ui, ink, "Rename"))
                    .inner
                    .on_hover_text("Move this ritual to the name typed beside its title")
                    .clicked()
                    && renamed
                {
                    self.editor_save_clicked(Save::Rename);
                }
                if ui
                    .add_enabled_ui(renamed, |ui| crate::kit::quiet(ui, ink, "Save as"))
                    .inner
                    .on_hover_text("Save a copy under the name typed beside its title")
                    .clicked()
                    && renamed
                {
                    self.editor_save_clicked(Save::As);
                }
                let editor = &self.loom.editor;
                let savable = writable && (editor.dirty() || !saved) && (saved || !editor.name.trim().is_empty());
                if ui
                    .add_enabled_ui(savable, |ui| crate::kit::quiet(ui, ink, "Save"))
                    .inner
                    .on_hover_text(if saved || !self.loom.editor.name.trim().is_empty() {
                        "Save (Ctrl+S)"
                    } else {
                        "Name the ritual first"
                    })
                    .clicked()
                    && savable
                {
                    self.editor_save_clicked(Save::InPlace);
                }
            });
        });
    }

    /// The documents, and the snippets for the selection.
    fn editor_documents(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let mut open: Option<Doc> = None;
        let mut insert: Option<String> = None;
        let aeon = self.editor_aeon();
        let aeon_name = self.editor_aeon_name(&aeon);
        egui::ScrollArea::vertical()
            .id_salt("loom-editor-documents")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                crate::kit::section(ui, ink, "Rituals", &clip(&aeon_name, 18));
                let editor = &self.loom.editor;
                if document_row(ui, ink, "+", "New ritual", editor.doc == Doc::Draft, None).clicked() {
                    open = Some(Doc::Draft);
                }
                if let Some(listed) = &editor.listed {
                    if let Some(error) = &listed.error {
                        ui.label(RichText::new(error).size(12.0).color(ink.danger));
                    }
                    for (name, path) in &listed.rituals {
                        let on = matches!(&editor.doc, Doc::Ritual { path: here, .. } if here == path);
                        let mark = (on && editor.dirty()).then_some(("unsaved", ink.warning()));
                        if document_row(ui, ink, "◆", name, on, mark).on_hover_text(path.display().to_string()).clicked() {
                            open = Some(Doc::Ritual { aeon: listed.aeon.clone(), name: name.clone(), path: path.clone() });
                        }
                    }
                    if listed.rituals.is_empty() && listed.error.is_none() {
                        ui.label(RichText::new(format!("No rituals saved in {} yet.", listed.aeon_name)).size(12.0).color(ink.mid));
                    }
                }
                ui.add_space(12.0);
                crate::kit::section(ui, ink, "From the Pleroma", "");
                if document_row(ui, ink, "≡", "The Logos", editor.doc == Doc::Logos, Some(("read-only", ink.mid)))
                    .on_hover_text("The whole open Pleroma as the Rebis that brings it forth. Read-only: copy it to a draft to change it.")
                    .clicked()
                {
                    open = Some(Doc::Logos);
                }
                ui.add_space(12.0);
                let target = match &self.selected {
                    Some(Key::Being(god, id)) => self
                        .loom
                        .model
                        .archon(god)
                        .and_then(|a| a.angels.iter().find(|angel| angel.id == *id))
                        .map(|angel| angel.name.clone()),
                    Some(Key::God(god)) => self.loom.model.archon(god).map(|a| a.name.clone()),
                    _ => None,
                };
                let writable = editor.doc != Doc::Logos;
                let list = snippets(&self.loom.model, self.selected.as_ref(), self.loom.instrument.as_deref());
                let mut group = |ui: &mut egui::Ui, title: &str, note: &str, aeon: bool| {
                    crate::kit::section(ui, ink, title, &clip(note, 20));
                    ui.add_enabled_ui(writable, |ui| {
                        for snippet in list.iter().filter(|s| s.aeon == aeon) {
                            let mark = snippet.destructive.then_some(("destroys", ink.danger));
                            let response = document_row(ui, ink, "+", &snippet.label, false, mark);
                            if response.on_hover_text(RichText::new(&snippet.form).monospace()).clicked() {
                                insert = Some(snippet.form.clone());
                            }
                        }
                    });
                };
                match &target {
                    Some(name) => group(ui, "Insert for", name, false),
                    None => {
                        crate::kit::section(ui, ink, "Insert for", "nothing selected");
                        ui.label(RichText::new("Select an Archon or an Angel for rites that address it.").size(11.5).color(ink.faint));
                    }
                }
                ui.add_space(8.0);
                group(ui, "Insert in", &aeon_name, true);
            });
        if let Some(doc) = open {
            self.editor_open(doc);
        }
        if let Some(form) = insert {
            self.editor_insert(ui.ctx(), &form);
        }
    }

    /// The source: line numbers, Rebis colour, the matched bracket, and the
    /// line the planner refused marked in the gutter.
    fn editor_source(&mut self, ui: &mut egui::Ui, ink: Ink) {
        if let Some(target) = self.loom.editor.leaving.clone() {
            let mut answer = None;
            egui::Frame::none()
                .fill(ink.wash(State::Warning))
                .inner_margin(egui::Margin::symmetric(14.0, 8.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "{} has unsaved changes.",
                                self.loom.editor.title()
                            ))
                            .size(13.0)
                            .color(ink.ink),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if crate::kit::quiet(ui, ink, "Keep editing").clicked() {
                                answer = Some(false);
                            }
                            if outline(ui, ink, "Discard them", ink.danger).clicked() {
                                answer = Some(true);
                            }
                        });
                    });
                });
            match answer {
                Some(true) => self.editor_open_now(target),
                Some(false) => self.loom.editor.leaving = None,
                None => {}
            }
        }
        if self.loom.editor.doc == Doc::Logos {
            egui::Frame::none()
                .fill(ink.wash(State::Info))
                .inner_margin(egui::Margin::symmetric(14.0, 7.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("The Logos is the Pleroma as it stands, spoken as Rebis. It is read here, not written.").size(12.5).color(ink.ink));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if crate::kit::quiet(ui, ink, "Copy to a new ritual").clicked() {
                                let source = self.loom.editor.source.clone();
                                self.loom.editor.load(Doc::Draft, source);
                            }
                        });
                    });
                });
        }
        let id = source_id();
        let readonly = self.loom.editor.doc == Doc::Logos;
        let focused = ui.memory(|m| m.has_focus(id));
        if focused
            && !readonly
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Tab))
        {
            self.editor_indent(ui.ctx());
        }
        let goto = self.loom.editor.goto.take();
        if let Some(index) = goto {
            let mut state = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
            let cursor = egui::text::CCursor::new(index);
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::one(cursor)));
            state.store(ui.ctx(), id);
            ui.memory_mut(|m| m.request_focus(id));
        }
        let pair = crate::matched_pair(ui.ctx(), id, &self.loom.editor.source);
        // The refused line, when the last check is of this very text.
        let refused = self
            .loom
            .editor
            .checked
            .as_ref()
            .and_then(|c| match &c.outcome {
                Err(Problem { at: Some(at), .. }) if c.source == self.loom.editor.source => {
                    Some(line_col(&c.source, *at).0)
                }
                _ => None,
            });
        let mut layouter = |ui: &egui::Ui, text: &str, _wrap: f32| {
            ui.fonts(|fonts| {
                fonts.layout_job(crate::rebis_layout_job(text, ink, FONT, &|_| false, pair))
            })
        };
        let mut changed = false;
        let mut cursor = None;
        egui::ScrollArea::both()
            .id_salt("loom-editor-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let size = ui.available_size();
                let under = ui.painter().add(egui::Shape::Noop);
                let edit = |text: &mut dyn egui::TextBuffer,
                            ui: &mut egui::Ui,
                            layouter: &mut dyn FnMut(
                    &egui::Ui,
                    &str,
                    f32,
                )
                    -> std::sync::Arc<egui::Galley>| {
                    egui::TextEdit::multiline(text)
                        .id(id)
                        .code_editor()
                        .frame(false)
                        .margin(egui::Margin {
                            left: GUTTER + 12.0,
                            right: 16.0,
                            top: 10.0,
                            bottom: 10.0,
                        })
                        .desired_width(f32::INFINITY)
                        .min_size(size)
                        .layouter(layouter)
                        .show(ui)
                };
                let output = if readonly {
                    let mut text: &str = &self.loom.editor.source;
                    edit(&mut text, ui, &mut layouter)
                } else {
                    edit(&mut self.loom.editor.source, ui, &mut layouter)
                };
                changed = output.response.changed();
                cursor = output.cursor_range.map(|range| {
                    (
                        range.primary.pcursor.paragraph + 1,
                        range.primary.pcursor.offset + 1,
                    )
                });
                // The response is the text's own rect, inside the margin the
                // gutter is drawn in.
                let inner = output.response.rect;
                let rect = Rect::from_min_max(
                    Pos2::new(inner.left() - GUTTER - 12.0, inner.top() - 10.0),
                    Pos2::new(inner.right() + 16.0, inner.bottom() + 10.0),
                );
                let gutter = Rect::from_min_max(
                    rect.min,
                    Pos2::new(
                        rect.left() + GUTTER,
                        rect.bottom().max(ui.clip_rect().bottom()),
                    ),
                );
                let painter = ui.painter();
                painter.rect_filled(gutter, 0.0, crate::theme::blend(ink.ground, ink.rule, 0.18));
                painter.vline(gutter.right(), gutter.y_range(), Stroke::new(1.0, ink.rule));
                let current = cursor
                    .map(|(line, _)| line)
                    .filter(|_| output.response.has_focus());
                let mut line = 1;
                let mut bands = Vec::new();
                for row in &output.galley.rows {
                    let y = output.galley_pos.y + row.rect.center().y;
                    let band = Rect::from_x_y_ranges(
                        rect.left() + GUTTER..=rect.right().max(ui.clip_rect().right()),
                        output.galley_pos.y + row.rect.top()
                            ..=output.galley_pos.y + row.rect.bottom(),
                    );
                    let wrong = refused == Some(line);
                    if wrong {
                        bands.push(egui::Shape::rect_filled(band, 0.0, ink.wash(State::Danger)));
                    } else if current == Some(line) {
                        bands.push(egui::Shape::rect_filled(
                            band,
                            0.0,
                            crate::theme::blend(ink.ground, ink.rule, 0.22),
                        ));
                    }
                    if goto.is_some() && cursor.is_some_and(|(at, _)| at == line) {
                        ui.scroll_to_rect(band, Some(egui::Align::Center));
                    }
                    let colour = if wrong {
                        ink.danger
                    } else if current == Some(line) {
                        ink.ink
                    } else {
                        ink.faint
                    };
                    painter.text(
                        Pos2::new(gutter.right() - 9.0, y),
                        Align2::RIGHT_CENTER,
                        line.to_string(),
                        FontId::monospace(11.0),
                        colour,
                    );
                    if wrong {
                        painter.circle_filled(Pos2::new(gutter.left() + 8.0, y), 3.0, ink.danger);
                    }
                    if row.ends_with_newline {
                        line += 1;
                    }
                }
                ui.painter().set(under, egui::Shape::Vec(bands));
            });
        if changed {
            self.loom.editor.edited();
            self.loom.editor.said = None;
        }
        if let Some(at) = cursor {
            self.loom.editor.cursor = at;
        }
    }

    /// What the planner made of the source.
    fn editor_plan(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let aeon = self.editor_aeon();
        let aeon_name = self.editor_aeon_name(&aeon);
        crate::kit::section(ui, ink, "Plan", &format!("in {}", clip(&aeon_name, 20)));
        let editor = &self.loom.editor;
        let running = editor.running.as_ref().map(|(_, enact, _)| *enact);
        let thinks = ritual::thinks(&editor.source);
        let mut enact = false;
        let mut goto = None;
        if editor.source.trim().is_empty() {
            ui.label(
                RichText::new(
                    "Write a ritual, or insert a rite from the left. It is checked as you type.",
                )
                .size(12.5)
                .color(ink.mid),
            );
            return;
        }
        let Some(checked) = editor.checked.clone() else {
            ui.horizontal(|ui| {
                crate::kit::spinner(ui);
                ui.label(RichText::new("Checking…").size(12.5).color(ink.mid));
            });
            return;
        };
        let stale = checked.revision != editor.revision || checked.aeon != aeon;
        ui.horizontal_wrapped(|ui| {
            match &checked.outcome {
                Ok(casting) => {
                    crate::kit::badge(
                        ui,
                        ink,
                        State::Success,
                        if checked.enacted { "enacted" } else { "plans" },
                    );
                    ui.label(
                        RichText::new(counted(casting.rites.len(), "rite", "rites"))
                            .font(kaos_system::ui::theme::medium(13.5))
                            .color(ink.ink),
                    );
                    if casting.destructive() {
                        crate::kit::badge(ui, ink, State::Danger, "destroys work");
                    }
                }
                Err(_) if thinks && !checked.enacted => {
                    crate::kit::badge(ui, ink, State::Warning, "thinks");
                }
                Err(_) => {
                    crate::kit::badge(ui, ink, State::Danger, "refused");
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if running.is_some() {
                    crate::kit::spinner(ui);
                } else {
                    ui.label(
                        RichText::new(format!("{} ms", checked.took.as_millis()))
                            .monospace()
                            .size(10.5)
                            .color(ink.faint),
                    );
                }
            });
        });
        if stale {
            ui.label(
                RichText::new(if running == Some(true) {
                    "Asking the model… showing the last check."
                } else {
                    "Checking the latest edit… showing the last check."
                })
                .size(11.5)
                .color(ink.faint),
            );
        }
        ui.add_space(8.0);
        match &checked.outcome {
            Err(problem) if thinks && !checked.enacted => {
                ui.label(
                    RichText::new(
                        "This mystery thinks: (ask …) or (judge …) fire a model. Checking never calls one. \
                         Enact runs it once, now, with the configured model and shows what it decided — nothing is applied.",
                    )
                    .size(12.5)
                    .color(ink.ink),
                );
                ui.add_space(6.0);
                if ui
                    .add_enabled_ui(running.is_none(), |ui| {
                        crate::kit::quiet(ui, ink, "Enact — asks a model")
                    })
                    .inner
                    .clicked()
                {
                    enact = true;
                }
                let _ = problem;
            }
            Err(problem) => {
                egui::Frame::none()
                    .fill(ink.wash(State::Danger))
                    .rounding(8.0)
                    .inner_margin(egui::Margin::same(10.0))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        if let Some(at) = problem.at {
                            let (line, col) = line_col(&checked.source, at);
                            let place = if problem.exact {
                                format!("Line {line}, column {col}")
                            } else {
                                format!("Near line {line}")
                            };
                            let link = ui
                                .add(
                                    egui::Label::new(
                                        RichText::new(place)
                                            .monospace()
                                            .size(11.5)
                                            .color(ink.danger)
                                            .underline(),
                                    )
                                    .sense(Sense::click()),
                                )
                                .on_hover_text("Put the cursor there");
                            if link.clicked() {
                                goto = Some(char_index(&checked.source, at));
                            }
                        }
                        ui.label(RichText::new(&problem.message).size(12.5).color(ink.ink));
                    });
            }
            Ok(casting) => {
                egui::ScrollArea::vertical()
                    .id_salt("loom-editor-plan")
                    .auto_shrink([false, false])
                    .max_height(ui.available_height() - 28.0)
                    .show(ui, |ui| {
                        if casting.rites.is_empty() {
                            ui.label(
                                RichText::new("It plans, and would change nothing.")
                                    .size(12.5)
                                    .color(ink.mid),
                            );
                        }
                        for (n, rite) in casting.rites.iter().enumerate() {
                            rite_row(ui, ink, n + 1, rite);
                        }
                        let steps: Vec<_> = casting
                            .steps
                            .iter()
                            .filter(|(step, _)| !step.starts_with("asked · "))
                            .collect();
                        if !steps.is_empty() {
                            ui.add_space(10.0);
                            egui::CollapsingHeader::new(
                                RichText::new(format!("Steps fired · {}", steps.len()))
                                    .size(12.0)
                                    .color(ink.mid),
                            )
                            .id_salt("loom-editor-steps")
                            .show(ui, |ui| {
                                for (step, answer) in steps.iter().take(200) {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            RichText::new(clip(step, 60))
                                                .monospace()
                                                .size(11.0)
                                                .color(ink.secondary),
                                        );
                                        if !answer.is_empty() {
                                            ui.label(
                                                RichText::new(format!("→ {}", clip(answer, 80)))
                                                    .monospace()
                                                    .size(11.0)
                                                    .color(ink.mid),
                                            );
                                        }
                                    });
                                }
                            });
                        }
                        crate::multiverse::asked_ui(ui, ink, casting);
                    });
            }
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            let archon = if checked.archon.is_empty() {
                String::new()
            } else {
                format!(" · unqualified names serve {}", checked.archon)
            };
            ui.label(
                RichText::new(format!(
                    "Planned in {}{archon}. Nothing was applied.",
                    checked.aeon_name
                ))
                .size(11.0)
                .color(ink.faint),
            );
        });
        if enact {
            self.editor_check(true);
        }
        if let Some(index) = goto {
            self.loom.editor.goto = Some(index);
        }
    }

    fn editor_status(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let editor = &self.loom.editor;
        ui.horizontal(|ui| {
            let (line, col) = editor.cursor;
            let lines = editor.source.lines().count().max(1);
            ui.label(
                RichText::new(format!(
                    "Ln {}, Col {} · {}",
                    line.max(1),
                    col.max(1),
                    counted(lines, "line", "lines")
                ))
                .monospace()
                .size(11.0)
                .color(ink.mid),
            );
            if let Some((text, wrong)) = &editor.said {
                ui.add_space(10.0);
                ui.label(RichText::new(clip(text, 120)).size(11.5).color(if *wrong {
                    ink.danger
                } else {
                    ink.success()
                }));
            }
            if editor.said.is_none() && ui.available_width() > 330.0 {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new("Ctrl+Enter check · Ctrl+S save · Tab indents")
                            .monospace()
                            .size(10.5)
                            .color(ink.faint),
                    );
                });
            }
        });
    }
}

/// One rite of the plan: its number, its scope in a word, what it does in
/// plain words, and — when it destroys work — the word that says so.
fn rite_row(ui: &mut egui::Ui, ink: Ink, n: usize, rite: &Rite) {
    let scope = match rite.scope() {
        Scope::Multiverse => "PLEROMA",
        Scope::Universe => "AEON",
        Scope::God => "ARCHON",
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (number, _) = ui.allocate_exact_size(Vec2::new(18.0, 18.0), Sense::hover());
        ui.painter().text(
            number.right_center(),
            Align2::RIGHT_CENTER,
            n.to_string(),
            FontId::monospace(10.5),
            ink.faint,
        );
        let colour = rite_colour(ink, rite);
        let (chip, _) = ui.allocate_exact_size(Vec2::new(54.0, 18.0), Sense::hover());
        ui.painter()
            .rect_stroke(chip, 4.0, Stroke::new(1.0, colour.gamma_multiply(0.6)));
        ui.painter().text(
            chip.center(),
            Align2::CENTER_CENTER,
            scope,
            FontId::monospace(9.5),
            colour,
        );
        ui.vertical(|ui| {
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
            ui.label(
                RichText::new(rite.describe())
                    .size(12.5)
                    .color(if rite.destructive() {
                        ink.danger
                    } else {
                        ink.ink
                    }),
            );
            if rite.destructive() {
                ui.label(
                    RichText::new("destroys work — waits for a person even under Auto-accept")
                        .size(11.0)
                        .strong()
                        .color(ink.danger),
                );
            }
        });
    });
    ui.add_space(3.0);
}

/// A row of the document list: a glyph, a name, and an optional word at the
/// right in its colour.
fn document_row(
    ui: &mut egui::Ui,
    ink: Ink,
    glyph: &str,
    label: &str,
    on: bool,
    mark: Option<(&str, Color32)>,
) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 26.0), Sense::click());
    let enabled = ui.is_enabled();
    if on {
        ui.painter().rect_filled(rect, 5.0, ink.wash(State::Info));
    } else if response.hovered() && enabled {
        ui.painter()
            .rect_filled(rect, 5.0, crate::theme::blend(ink.chrome, ink.rule, 0.35));
    }
    let tone = if enabled { ink.ink } else { ink.faint };
    ui.painter().text(
        rect.left_center() + Vec2::new(10.0, 0.0),
        Align2::CENTER_CENTER,
        glyph,
        FontId::proportional(11.0),
        if on { ink.focus() } else { ink.faint },
    );
    // The name is measured, not guessed: it keeps every letter that fits
    // beside the word at the right.
    let room = mark.map_or(0.0, |(word, _)| word.chars().count() as f32 * 6.2 + 14.0);
    let width = rect.width() - 30.0 - room;
    let font = FontId::proportional(12.5);
    let fits = |text: &str| {
        ui.painter()
            .layout_no_wrap(text.to_string(), font.clone(), tone)
            .size()
            .x
            <= width
    };
    let mut chars = label.chars().count();
    while chars > 4 && !fits(&clip(label, chars)) {
        chars -= 1;
    }
    ui.painter().text(
        rect.left_center() + Vec2::new(22.0, 0.0),
        Align2::LEFT_CENTER,
        clip(label, chars),
        font.clone(),
        tone,
    );
    if let Some((word, colour)) = mark {
        ui.painter().text(
            rect.right_center() - Vec2::new(8.0, 0.0),
            Align2::RIGHT_CENTER,
            word,
            FontId::monospace(10.0),
            colour,
        );
    }
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// [`crate::kit::quiet`] in a colour of its own — for Delete and Discard.
fn outline(ui: &mut egui::Ui, ink: Ink, text: &str, colour: Color32) -> egui::Response {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), FontId::proportional(13.0), colour);
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(galley.size().x + 22.0, 30.0), Sense::click());
    let hovered = response.hovered();
    ui.painter().rect(
        rect,
        6.0,
        if hovered {
            ink.wash(State::Danger)
        } else {
            Color32::TRANSPARENT
        },
        Stroke::new(
            1.0,
            if hovered {
                colour
            } else {
                colour.gamma_multiply(0.55)
            },
        ),
    );
    ui.painter()
        .galley(rect.center() - galley.size() * 0.5, galley, colour);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::multiverse::loom::tests::populate;
    use crate::multiverse::Request;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "kaos-editor-{name}-{}-{}",
            std::process::id(),
            super::super::now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The Loom fixture, with its Aeons in the registry too, so the planner
    /// can resolve them as it would in a real Pleroma.
    pub(crate) fn fixture(studio: &mut Studio, store: &std::path::Path) {
        populate(studio, store);
        let mut registry = Registry::open_in(&studio.open.root).unwrap();
        for (id, name) in [("kenoma", "Kenoma"), ("ledger", "Ledger")] {
            if registry.all().iter().all(|u| u.id != id) {
                registry.create(id, name).unwrap();
            }
        }
        let model = super::super::model_of(&studio.universes, &studio.world, &studio.grove);
        studio.loom.model = model;
    }

    /// What the screenshots show: a saved ritual open in Kenoma, checked.
    pub(crate) fn stage(studio: &mut Studio, store: &std::path::Path) {
        fixture(studio, store);
        let universe = studio.editor_universe("kenoma").unwrap();
        library::save(
            &universe,
            "nightly-digest",
            &wrapped("(reveal \"Digest tonight.\")"),
        )
        .unwrap();
        let source = "; Weekly triage: a scout for the queue, a Fate to keep it honest,\n\
                      ; and a word to the Archon that runs it.\n\
                      ((# pleroma/core)\n  \
                      (in-archon \"kenoma-0\"\n    \
                      ((emanate \"Scout\" \"Survey the open work and report what needs doing.\")\n     \
                      (ordain \"finish-first\" \"Finish what is started before taking new work.\")))\n  \
                      (command \"kenoma-0/Lead\" \"Route the new reports by Friday.\")\n  \
                      (decree \"say-what-is-unchecked\" \"Say plainly what you did not check.\")\n  \
                      (cast-down \"kenoma-1/Angel 3\"))\n";
        library::save(&universe, "weekly-triage", source).unwrap();
        studio.loom.editor.started = true;
        studio.loom.editor.pin = Some("kenoma".into());
        let path = universe.rituals_dir().join("weekly-triage.rebis");
        studio.editor_open_now(Doc::Ritual {
            aeon: "kenoma".into(),
            name: "weekly-triage".into(),
            path,
        });
        studio.loom.editor.source.push_str("; edited\n");
        studio.loom.editor.edited();
        studio.editor_check_blocking();
    }

    /// Plan a source against the fixture in one Aeon, as Check does.
    fn plans(studio: &Studio, source: &str, aeon: &str) -> Result<Casting, String> {
        let job = Job {
            source: source.to_string(),
            registry: studio.open.root.clone(),
            cosmos: Cosmos {
                store: studio.world.store.clone(),
                gods: studio.world.gods.clone(),
            },
            aeon: aeon.to_string(),
            by: "test".into(),
            enact: false,
        };
        check(job, 0).outcome.map_err(|p| p.message)
    }

    #[test]
    fn every_snippet_plans_for_every_kind_of_selection() {
        let store = scratch("snippets");
        let mut studio = Studio::open_in(store.clone());
        fixture(&mut studio, &store);
        let angel = studio.loom.model.archon("kenoma-0").unwrap().angels[1]
            .key
            .clone();
        let mut seen = 0;
        for selected in [
            None,
            Some(Key::Universe("kenoma".into())),
            Some(Key::God("kenoma-0".into())),
            Some(angel),
        ] {
            studio.selected = selected.clone();
            let aeon = studio.editor_aeon();
            assert_eq!(
                aeon,
                if selected.is_none() {
                    studio.focus.clone()
                } else {
                    "kenoma".into()
                }
            );
            for instrument in [None, Some("openrouter:google/gemini-2.5-flash")] {
                for snippet in snippets(&studio.loom.model, selected.as_ref(), instrument) {
                    let casting =
                        plans(&studio, &wrapped(&snippet.form), &aeon).unwrap_or_else(|e| {
                            panic!("{} ({}) does not plan: {e}", snippet.label, snippet.form)
                        });
                    assert!(!casting.rites.is_empty(), "{} plans no rite", snippet.label);
                    assert_eq!(
                        casting.destructive(),
                        snippet.destructive,
                        "{} says whether it destroys",
                        snippet.label
                    );
                    seen += 1;
                }
            }
        }
        assert!(seen >= 20, "{seen}");
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn inserting_into_an_empty_draft_makes_a_whole_ritual_that_plans() {
        let store = scratch("insert");
        let mut studio = Studio::open_in(store.clone());
        fixture(&mut studio, &store);
        studio.loom.editor.started = true;
        studio.loom.editor.source.clear();
        let ctx = egui::Context::default();
        studio.editor_insert(&ctx, "(reveal \"Hello.\")");
        // A second insert, with no cursor yet, goes inside the ritual.
        studio.editor_insert(&ctx, "(decree \"plain\" \"Speak plainly.\")");
        let casting = plans(&studio, &studio.loom.editor.source, "kenoma").unwrap();
        assert_eq!(casting.rites.len(), 2, "{}", studio.loom.editor.source);
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn checking_applies_nothing() {
        let store = scratch("check");
        let mut studio = Studio::open_in(store.clone());
        fixture(&mut studio, &store);
        studio.loom.editor.started = true;
        studio.loom.editor.pin = Some("kenoma".into());
        studio.loom.editor.source = wrapped("(cast-down \"kenoma-0/Lead\")");
        studio.loom.editor.edited();
        studio.editor_check_blocking();
        let checked = studio.loom.editor.checked.clone().unwrap();
        let casting = checked.outcome.unwrap();
        assert!(casting.destructive());
        // And off the window, as typing does it.
        studio.loom.editor.edited();
        studio.editor_check(false);
        let (_, _, receive) = studio.loom.editor.running.take().unwrap();
        let checked = receive.recv_timeout(Duration::from_secs(30)).unwrap();
        assert!(checked.outcome.is_ok());
        assert!(studio.pending.is_none(), "a check proposes nothing");
        assert!(studio.requests.is_empty(), "a check casts nothing");
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn a_thinking_mystery_is_refused_by_check_without_a_model() {
        let store = scratch("thinks");
        let mut studio = Studio::open_in(store.clone());
        fixture(&mut studio, &store);
        studio.loom.editor.started = true;
        studio.loom.editor.source = wrapped("(reveal (ask \"What should the Aeon hear?\"))");
        studio.loom.editor.edited();
        assert!(ritual::thinks(&studio.loom.editor.source));
        studio.editor_check_blocking();
        let checked = studio.loom.editor.checked.clone().unwrap();
        assert!(checked.outcome.is_err(), "planning refuses to think");
        assert!(studio.editor_cast().is_err(), "and Cast will not send it");
        assert!(studio.pending.is_none());
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn a_syntax_error_says_where() {
        let store = scratch("syntax");
        let mut studio = Studio::open_in(store.clone());
        fixture(&mut studio, &store);
        studio.loom.editor.started = true;
        studio.loom.editor.source = "((# pleroma/core)\n  (reveal \"x\")\n  ))\n".into();
        studio.loom.editor.edited();
        studio.editor_check_blocking();
        let problem = studio
            .loom
            .editor
            .checked
            .clone()
            .unwrap()
            .outcome
            .unwrap_err();
        assert!(problem.exact);
        let (line, _) = line_col(&studio.loom.editor.source, problem.at.unwrap());
        assert_eq!(line, 3, "{problem:?}");
        // A refusal points at the name the planner could not find.
        let located = Problem::located(
            "no Angel called \"Ghost\" serves Archon x".into(),
            "(a)\n(command \"x/Ghost\" \"m\")\n(b \"Ghost\")",
        );
        assert_eq!(
            located
                .at
                .map(|at| line_col("(a)\n(command \"x/Ghost\" \"m\")\n(b \"Ghost\")", at).0),
            Some(3)
        );
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn cast_goes_to_consent_and_never_applies() {
        let store = scratch("cast");
        let mut studio = Studio::open_in(store.clone());
        fixture(&mut studio, &store);
        studio.loom.editor.started = true;
        studio.loom.editor.pin = Some("kenoma".into());
        studio.loom.editor.source = wrapped("(reveal \"Ship it.\")");
        studio.loom.editor.edited();
        let rites = studio.editor_cast().unwrap();
        assert_eq!(rites, 1);
        let pending = studio.pending.clone().expect("the plan waits for consent");
        assert_eq!(pending.universe, "kenoma", "cast in the editor's Aeon");
        assert_eq!(pending.by, "cosmos");
        assert!(
            studio
                .requests
                .iter()
                .all(|r| !matches!(r, Request::Cast(..) | Request::CastInBackground(..))),
            "nothing applied"
        );
        assert_eq!(
            studio.loom.bottom,
            Bottom::Rites,
            "the consent is put in view"
        );
        // A second cast never replaces a plan already waiting.
        studio.loom.editor.source = wrapped("(reveal \"Hold it.\")");
        assert!(studio.editor_cast().is_err());
        assert_eq!(studio.pending.as_ref().unwrap().source, pending.source);
        // The Logos is read, never cast.
        studio.pending = None;
        studio
            .loom
            .editor
            .load(Doc::Logos, wrapped("(reveal \"x\")"));
        assert!(studio.editor_cast().is_err());
        assert!(studio.pending.is_none());
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn save_rename_and_reopen_round_trip_through_the_rituals_store() {
        let store = scratch("save");
        let mut studio = Studio::open_in(store.clone());
        fixture(&mut studio, &store);
        studio.loom.editor.started = true;
        studio.loom.editor.pin = Some("ledger".into());
        let source = wrapped("(decree \"books\" \"Balance the books daily.\")");
        studio.loom.editor.load(Doc::Draft, source.clone());
        assert!(
            studio.editor_save(Save::InPlace).is_err(),
            "a draft needs a name"
        );
        studio.loom.editor.name = "Daily Books".into();
        let path = studio.editor_save(Save::InPlace).unwrap();
        let universe = studio.editor_universe("ledger").unwrap();
        assert_eq!(
            library::written(&universe),
            vec![("daily-books".to_string(), path.clone())],
            "the Rituals tab's own store"
        );
        assert_eq!(library::read(&universe, "daily-books").unwrap(), source);
        assert!(!studio.loom.editor.dirty());
        // Save as keeps the original; Rename moves it.
        studio.loom.editor.name = "books-copy".into();
        studio.editor_save(Save::As).unwrap();
        studio.loom.editor.name = "books-final".into();
        studio.editor_save(Save::Rename).unwrap();
        let names: Vec<String> = library::written(&universe)
            .into_iter()
            .map(|(n, _)| n)
            .collect();
        assert_eq!(
            names,
            vec!["books-final".to_string(), "daily-books".to_string()]
        );
        // Save as onto an existing ritual is refused, not overwritten.
        studio.loom.editor.name = "daily-books".into();
        assert!(studio.editor_save(Save::As).is_err());
        // Reopening reads back exactly what was written.
        studio.editor_open(Doc::Draft);
        let (name, path) = library::written(&universe).remove(0);
        studio.editor_open(Doc::Ritual {
            aeon: universe.id.clone(),
            name: name.clone(),
            path: path.clone(),
        });
        assert_eq!(studio.loom.editor.source, source);
        assert_eq!(studio.loom.editor.title(), "books-final");
        // Unsaved changes are not dropped by opening another document.
        studio.loom.editor.source.push_str("; more\n");
        studio.editor_open(Doc::Draft);
        assert!(studio.loom.editor.leaving.is_some());
        assert!(studio.loom.editor.source.ends_with("; more\n"));
        // Delete asks, through the dialog every surface uses.
        studio.loom.editor.leaving = None;
        studio.ask = None;
        if let Doc::Ritual { name, path, .. } = studio.loom.editor.doc.clone() {
            studio.ask = Some(Ask::DeleteRitual { name, path });
        }
        assert!(matches!(studio.ask, Some(Ask::DeleteRitual { .. })));
        std::fs::remove_file(&path).unwrap();
        studio.loom.editor.listed = None;
        studio.editor_listing();
        assert_eq!(
            studio.loom.editor.doc,
            Doc::Draft,
            "a deleted ritual stays open as a draft"
        );
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }
}
