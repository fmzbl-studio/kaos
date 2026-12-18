//! Planning a ritual: Rebis in, typed rites out, no model fired.
//!
//! The planner is an [`rebis_lang::Oracle`] whose every binding is a rite. A
//! prompt that is not a rite is an error rather than a model call — a ritual
//! that could quietly spend money would be a different kind of object, and the
//! one property that makes casting safe is that planning is free and total.
//!
//! Planning runs against a *simulated* Universe: a being invoked on line one
//! exists for the gate on line two, a universe created here can be bonded
//! below. Nothing touches disk. The plan is applied afterwards, all of it or
//! none of it, by [`crate::delivery`].

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Value};

use crate::chronicle::{self, Chronicle, Fact, Memory};
use crate::cosmos::Cosmos;
use crate::law::{self, Law};
use crate::library::Modules;
use crate::naming;
use crate::rite::Rite;
use crate::universes::{Registry, Universe};
use crate::vigil::Vigil;

/// Where a ritual is cast from: the universe it acts on, and the God its
/// unqualified rites address.
pub struct Officiant<'a> {
    pub registry: &'a Registry,
    pub cosmos: &'a Cosmos,
    pub universe: Universe,
    /// The God an unqualified being name belongs to. Empty when the caster has
    /// no God — then a ritual must qualify its beings, or found one first.
    pub god: String,
    /// What the chronicle records as the cause of these rites.
    pub by: String,
}

impl Officiant<'_> {
    /// The universe's own memory, folded — what the genesis senses read.
    #[must_use]
    pub fn memory(&self) -> Memory {
        Memory::fold(&chronicle::readable(
            self.registry,
            &self.universe,
            chronicle::DIGEST_WINDOW,
        ))
    }
}

/// A planned ritual: what it would do, and everything it did to decide that.
#[derive(Clone, Debug)]
pub struct Casting {
    pub source: String,
    pub universe: String,
    pub god: String,
    pub by: String,
    pub at: u64,
    pub rites: Vec<Rite>,
    /// Every binding the program fired, in order, for the trace panel.
    pub steps: Vec<(String, String)>,
}

impl Casting {
    /// A person-readable plan: the rites, in order, numbered.
    #[must_use]
    pub fn describe(&self) -> String {
        if self.rites.is_empty() {
            return "This mystery would change nothing.".into();
        }
        self.rites
            .iter()
            .enumerate()
            .map(|(index, rite)| format!("{:>2}. {}", index + 1, rite.describe()))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Whether the whole plan happens in imaginary planes. Such a plan is
    /// applied without asking, wherever Abraxas proposes it: nothing it does
    /// reaches the real Pleroma.
    #[must_use]
    pub fn imaginary(&self) -> bool {
        !self.rites.is_empty() && self.rites.iter().all(Rite::imaginary)
    }

    /// Whether anything in the plan destroys work.
    #[must_use]
    pub fn destructive(&self) -> bool {
        self.rites.iter().any(Rite::destructive)
    }

    #[must_use]
    pub fn saved(&self) -> Value {
        json!({"source":self.source,"universe":self.universe,"god":self.god,"by":self.by,
            "at":self.at,"rites":self.rites.iter().map(Rite::saved).collect::<Vec<_>>()})
    }

    /// Read a casting back — how a terminal hands work to a running host.
    ///
    /// # Errors
    ///
    /// Returns a message when a rite in it cannot be read.
    pub fn restored(value: &Value) -> Result<Self, String> {
        Ok(Self {
            source: value["source"].as_str().unwrap_or_default().to_string(),
            universe: value["universe"].as_str().unwrap_or_default().to_string(),
            god: value["god"].as_str().unwrap_or_default().to_string(),
            by: value["by"].as_str().unwrap_or_default().to_string(),
            at: value["at"].as_u64().unwrap_or_default(),
            rites: value["rites"]
                .as_array()
                .ok_or("casting has no rites")?
                .iter()
                .map(Rite::restored)
                .collect::<Result<Vec<_>, String>>()?,
            steps: Vec::new(),
        })
    }
}

/// Plan `source` against the Universe as it is.
///
/// # Errors
///
/// Returns the parse error, the first rite that could not be resolved, or the
/// runtime diagnostics — in every case having changed nothing.
pub fn plan(source: &str, officiant: &Officiant) -> Result<Casting, String> {
    planned(source, officiant).map(|(casting, _)| casting)
}

/// [`plan`], with the value the program ended on: what a performance answers.
fn planned(source: &str, officiant: &Officiant) -> Result<(Casting, Option<String>), String> {
    // The source must be Rebis on its own terms first, so a parse error points
    // at what was written rather than at the wrapper below.
    rebis_lang::parse(source).map_err(|error| error.to_string())?;
    let preamble = definitions(source);
    let (planner, result) = evaluate(
        source,
        &preamble,
        Planner::new(officiant),
        officiant,
        Vec::new(),
        None,
    );
    if UNTHOUGHT.with(|flag| flag.replace(false)) {
        return Err(NEEDS_A_MIND.to_string());
    }
    if let Some(error) = planner.failure {
        return Err(error);
    }
    diagnosed(&result)?;
    let casting = Casting {
        source: source.to_string(),
        universe: officiant.universe.id.clone(),
        god: officiant.god.clone(),
        by: officiant.by.clone(),
        at: crate::stamp(),
        rites: planner.rites,
        steps: result
            .firings
            .iter()
            .map(|firing| {
                (
                    firing.agent.clone(),
                    firing.answer.clone().unwrap_or_default(),
                )
            })
            .collect(),
    };
    Ok((casting, result.output.clone()))
}

/// Why a mystery that thinks is refused when it is only planned.
const NEEDS_A_MIND: &str = "this mystery thinks — (ask …) and (judge …) fire a model — so it must be enacted, not only planned: `kaos pleroma enact`";

thread_local! {
    /// Set when a mystery asked for a thought with no mind present. Checked
    /// after the whole program ran, so a `(%? …)` around the thought cannot
    /// hide it.
    static UNTHOUGHT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A mind a mystery can think with: one question in, one answer out. The
/// `model` is the route a `/` around the call chose, if any.
pub trait Mind {
    /// # Errors
    ///
    /// When the model cannot be reached or answers nothing.
    fn ask(&self, prompt: &str, model: Option<&str>) -> Result<String, String>;
}

/// One thing a mystery asked while it was enacted, and what it was told.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    pub prompt: String,
    pub answer: String,
    pub model: Option<String>,
}

/// What an enacted mystery decided: its plan of seals — cast like any other,
/// all-or-nothing, once accepted — and every question it put to a mind.
#[derive(Clone, Debug)]
pub struct Enactment {
    pub casting: Casting,
    pub asked: Vec<Asked>,
}

/// How many questions one enactment may put to minds, unless told otherwise.
pub const ASKS: usize = 64;

/// The mind of the enactment under way on this thread, the questions it has
/// been asked, and how many more it may be. Held here rather than on the
/// planner's host so that every sub-plan a mystery opens — `run`, `choose`,
/// `within`, a test — thinks with the same mind and spends the same budget.
struct Live {
    mind: std::rc::Rc<dyn Mind>,
    asked: Vec<Asked>,
    left: usize,
    /// A performance: prose prompts fire the mind too, as in any Rebis run,
    /// and `(&)` answers the charge the being was given.
    prose: bool,
    charge: Option<String>,
}

thread_local! {
    static LIVE: RefCell<Option<Live>> = const { RefCell::new(None) };
}

/// Enact `source`: run it once, live, with `mind` answering every `(ask …)`
/// and `(judge …)` it performs, and return what it decided. Nothing is
/// applied: the plan is handed back to be shown and cast like any other.
///
/// # Errors
///
/// Everything [`plan`] refuses, a mind that fails, or a mystery that asks
/// more than `most_asks` questions.
pub fn enact(
    source: &str,
    officiant: &Officiant,
    mind: std::rc::Rc<dyn Mind>,
    most_asks: usize,
) -> Result<Enactment, String> {
    let previous = LIVE.with(|live| {
        live.borrow_mut().replace(Live {
            mind,
            asked: Vec::new(),
            left: most_asks,
            prose: false,
            charge: None,
        })
    });
    let planned = plan(source, officiant);
    let live = LIVE.with(|live| std::mem::replace(&mut *live.borrow_mut(), previous));
    let asked = live.map(|live| live.asked).unwrap_or_default();
    planned.map(|casting| Enactment { casting, asked })
}

/// What a being whose work is a program did with one charge: the value its
/// program ended on (its answer), the rites it decided, and what it asked.
#[derive(Clone, Debug)]
pub struct Performance {
    pub said: String,
    pub casting: Casting,
    pub asked: Vec<Asked>,
}

/// Perform `program` — a program Angel's standing work — on `charge`. The
/// language means everything it means in any Rebis run: prose prompts fire
/// `mind`, arrows carry answers onward, `%` branches, `[vote]` decides, `/`
/// routes, `?` recalls, `(&)` is the charge. Rites of the Pleroma act on the
/// officiant's God, and are handed back to be cast like any plan. A
/// performance may not destroy: a program that would erase, unmake or
/// dissolve anything is refused as a whole.
///
/// # Errors
///
/// A refusal, a failed mind, too many questions, or a destructive plan.
pub fn perform(
    program: &str,
    charge: &str,
    officiant: &Officiant,
    mind: std::rc::Rc<dyn Mind>,
    most_asks: usize,
) -> Result<Performance, String> {
    let previous = LIVE.with(|live| {
        live.borrow_mut().replace(Live {
            mind,
            asked: Vec::new(),
            left: most_asks,
            prose: true,
            charge: Some(charge.to_string()),
        })
    });
    let result = planned(program, officiant);
    let live = LIVE.with(|live| std::mem::replace(&mut *live.borrow_mut(), previous));
    let asked = live.map(|live| live.asked).unwrap_or_default();
    let (casting, said) = result?;
    if casting.destructive() {
        return Err(
            "a being's program may not destroy: it planned to erase, unmake or dissolve".into(),
        );
    }
    Ok(Performance {
        said: said.unwrap_or_default().trim().to_string(),
        casting,
        asked,
    })
}

/// Plan `source`, or — when it thinks — enact it with the configured mind.
/// What a host that checks proposals (Abraxas) calls: a mystery that asks
/// a model is run once, live, and what it asked rides in the plan's trace,
/// each question beside its answer, for the person accepting it to read.
///
/// # Errors
///
/// What [`plan`] or [`enact`] refuse.
pub fn plan_or_enact(source: &str, officiant: &Officiant) -> Result<Casting, String> {
    if !thinks(source) {
        return plan(source, officiant);
    }
    let enacted = enact(
        source,
        officiant,
        std::rc::Rc::new(crate::theurgy::ModelMind::configured()),
        ASKS,
    )?;
    let mut casting = enacted.casting;
    let thought = enacted
        .asked
        .into_iter()
        .map(|asked| (format!("asked · {}", asked.prompt), asked.answer));
    casting.steps.splice(0..0, thought);
    Ok(casting)
}

/// Whether `source` thinks: calls a rite that fires a model, so it must be
/// enacted rather than only planned.
#[must_use]
pub fn thinks(source: &str) -> bool {
    let source = &unquoted(source);
    [
        "(ask ",
        "(judge ",
        "(ask-as ",
        "(consensus ",
        "(discern ",
        "(writ ",
        "(staffed ",
        "(voice-of ",
        "(verdict-of ",
        "(convene ",
        "(when-judged ",
        "(>< ",
        "(conjure ",
        "(court-from ",
        "(ask-or ",
        "(judge-or ",
        "(roles-for ",
        "(staff-from ",
    ]
    .iter()
    .any(|call| source.contains(call))
}

/// `source` with every quoted form — `'(...)` — taken out: a program an
/// Angel is animated by, or a course offered to `choose`, is data the
/// mystery hands on, not something the mystery itself does.
fn unquoted(source: &str) -> String {
    let chars: Vec<char> = source.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    let mut in_string = false;
    while i < chars.len() {
        let c = chars[i];
        if in_string {
            out.push(c);
            if c == '\\' && i + 1 < chars.len() {
                out.push(chars[i + 1]);
                i += 2;
                continue;
            }
            if c == '"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        if c == '"' {
            in_string = true;
            out.push(c);
            i += 1;
            continue;
        }
        // An imaginary block is never cast, so nothing in it thinks.
        if c == '{' {
            let mut depth = 0usize;
            let mut block_string = false;
            while i < chars.len() {
                let q = chars[i];
                if block_string {
                    if q == '\\' {
                        i += 1;
                    } else if q == '"' {
                        block_string = false;
                    }
                } else if q == '"' {
                    block_string = true;
                } else if q == '{' {
                    depth += 1;
                } else if q == '}' {
                    depth -= 1;
                    if depth == 0 {
                        i += 1;
                        break;
                    }
                }
                i += 1;
            }
            out.push_str("'()");
            continue;
        }
        // A backtick quotes too: a program Angel built with one is data the
        // mystery hands on, exactly as a `'` program is.
        if (c == '\'' || c == '`') && chars.get(i + 1) == Some(&'(') {
            // Skip to the matching close, strings and all.
            let mut depth = 0usize;
            let mut quoted_string = false;
            i += 1;
            while i < chars.len() {
                let q = chars[i];
                if quoted_string {
                    if q == '\\' {
                        i += 1;
                    } else if q == '"' {
                        quoted_string = false;
                    }
                } else if q == '"' {
                    quoted_string = true;
                } else if q == '(' {
                    depth += 1;
                } else if q == ')' {
                    depth -= 1;
                    if depth == 0 {
                        i += 1;
                        break;
                    }
                }
                i += 1;
            }
            out.push_str("'()");
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

/// `source` with every imaginary block — `{ ... }` — turned into quoted data.
///
/// In a mystery a block is a design note: the planner reads it and never
/// casts it. A sketch, a half-formed rule, a question for a model — anything
/// inside plans to zero rites and is never refused, because it never runs.
/// As quoted data it can still be carried: `(= n { ... })` binds the block's
/// text for the rites that take a program (`inscribe`, `test`,
/// `choose-fewest`, `conjure`). Braces inside a string or a comment are text.
///
/// The draft handed to `(imagine ...)` is quoted the same way, so
/// `(imagine (crew ...))` reads like `(imagine '(crew ...))`: written bare, the
/// draft would be expanded before the dry run could plan it apart.
fn imagined(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut chars = source.chars().peekable();
    let mut in_string = false;
    while let Some(c) = chars.next() {
        if !in_string && c == '(' {
            let ahead: String = chars.clone().take(8).collect();
            if ahead.starts_with("imagine") && ahead.chars().nth(7).is_some_and(char::is_whitespace)
            {
                out.push_str("(imagine");
                for _ in 0..7 {
                    chars.next();
                }
                while chars.peek().is_some_and(|next| next.is_whitespace()) {
                    out.push(chars.next().unwrap_or(' '));
                }
                if chars.peek() == Some(&'(') {
                    out.push('\'');
                }
                continue;
            }
        }
        if in_string {
            out.push(c);
            if c == '\\' {
                if let Some(next) = chars.next() {
                    out.push(next);
                }
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }
        match c {
            '"' => {
                in_string = true;
                out.push(c);
            }
            ';' => {
                out.push(c);
                for rest in chars.by_ref() {
                    out.push(rest);
                    if rest == '\n' {
                        break;
                    }
                }
            }
            '{' => out.push_str("'("),
            '}' => out.push(')'),
            _ => out.push(c),
        }
    }
    out
}

/// The field a rite's `+` framing arrives in. Not a wire field anyone writes:
/// `Fields::parse` fills it from the text above the rite.
const FRAMING: &str = "framing";

/// `asked` with the rite's `+` framing above it, when it has one.
fn framed(fields: &Fields, asked: &str) -> String {
    match fields.0.get(FRAMING) {
        Some(framing) if !framing.trim().is_empty() => format!("{}\n\n{asked}", framing.trim()),
        _ => asked.to_string(),
    }
}

/// A model's answer made safe to splice into a rite: it cannot open or close
/// a seal, and it cannot start a field of its own.
fn defang(answer: &str) -> String {
    answer
        .replace([OPEN, CLOSE], "")
        .lines()
        .map(|line| {
            if line.trim_start().starts_with("::") {
                format!("\u{00b7} {}", line.trim_start().trim_start_matches(':'))
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

/// A verdict read from an answer: its first standalone 1 or 0.
fn verdict(answer: &str) -> Option<bool> {
    answer
        .split(|c: char| !c.is_ascii_alphanumeric())
        .find_map(|word| match word.to_ascii_lowercase().as_str() {
            "1" | "yes" | "true" => Some(true),
            "0" | "no" | "false" => Some(false),
            _ => None,
        })
}

/// Run the ritual tests in `source` — every `(test ...)` in it — against the
/// Universe as it is. Nothing is applied, by the tests or by anything else in
/// the file: a test file is a program that only plans.
///
/// # Errors
///
/// Returns the parse error, or a refusal or diagnostic outside any test —
/// a test file that cannot run is not a test that failed.
pub fn test(source: &str, officiant: &Officiant) -> Result<Vec<TestOutcome>, String> {
    rebis_lang::parse(source).map_err(|error| error.to_string())?;
    let preamble = definitions(source);
    let (planner, result) = evaluate(
        source,
        &preamble,
        Planner::new(officiant),
        officiant,
        Vec::new(),
        None,
    );
    if let Some(error) = planner.failure {
        return Err(error);
    }
    diagnosed(&result)?;
    Ok(planner.tests)
}

fn diagnosed(result: &rebis_lang::Orchestration) -> Result<(), String> {
    if result.diagnostics.is_empty() {
        return Ok(());
    }
    Err(explained(
        result
            .diagnostics
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n"),
    ))
}

/// A refusal, with the repair it most likely needs said in the framework's
/// own words. The checker names the mismatch exactly; what a model then does
/// with "expected Text, found Law" was measured, and too often it wrote the
/// same ritual again. The mismatches worth a sentence are the ones between the
/// framework's own halves.
fn explained(error: String) -> String {
    let hint = if error.contains("consume `Text`") && error.contains("answers `Fate`") {
        Some(
            "a Fate shortcut — forbid, require, prefer, verify, budget, speak — decrees a Fate of its own; where the TEXT of a Fate belongs, use its voice: prohibition, obligation, preference, gate, ceiling, manner. (in-aeon \"lab\" \"spend\" (ceiling \"model calls\" \"$20\")), not (budget ...)",
        )
    } else if error.contains("consume `Angel`") && error.contains("answers `Name`") {
        Some("a name typed Name is not yet an Angel; emanate it first and pass what the emanation answers: (= a (emanate name task) (yoke a ...))")
    } else if error.contains("consume `Aeon`") && error.contains("answers `Name`") {
        Some("a Name is not an Aeon; bring it forth first and pass what (aeon name) answers: (= world (aeon name) (enthrone-in world ...))")
    } else if error.contains("consume `Archon`") {
        Some("an Archon is what (enthrone ...) or a court like (crew ...) answers, or an Archon's name as a string")
    } else {
        None
    };
    match hint {
        Some(hint) => format!("{error}\nHOW TO REPAIR IT: {hint}"),
        None => error,
    }
}

/// A program's own definitions — its imports, macros and declarations — as
/// source. A sub-plan (`choose`, `within`, a `test`) is a program of its own,
/// and it must be able to call what the program around it defined.
fn definitions(source: &str) -> String {
    fn collect(expr: &rebis_lang::Expr, out: &mut Vec<String>) {
        match expr {
            rebis_lang::Expr::Program(items) | rebis_lang::Expr::Compose(items) => {
                for item in items {
                    collect(item, out);
                }
            }
            rebis_lang::Expr::Function { .. } | rebis_lang::Expr::Import { .. } => {
                out.push(rebis_lang::format(expr));
            }
            rebis_lang::Expr::Call { name, .. } if name == "_" => {
                out.push(rebis_lang::format(expr));
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    if let Ok(expr) = rebis_lang::parse(source) {
        collect(&expr, &mut out);
    }
    out.join("\n")
}

/// The one evaluation every plan, sub-plan and test goes through.
///
/// The framework is always in scope. A ritual is a declaration of what should
/// exist; making its author also remember `(# pleroma/hierarchies)` turned every
/// forgotten import into "undefined macro" — the most common way a
/// model-written ritual failed. Importing a module twice is free.
fn evaluate(
    source: &str,
    preamble: &str,
    planner: Planner,
    officiant: &Officiant,
    scope: Vec<String>,
    expecting: Option<Expecting>,
) -> (Planner, rebis_lang::Orchestration) {
    let wrapped = format!("((# pleroma) {preamble}\n{})", imagined(source));
    let expression = match rebis_lang::parse(&wrapped) {
        Ok(expression) => expression,
        Err(error) => {
            let mut planner = planner;
            planner.failure.get_or_insert(error.to_string());
            return (
                planner,
                rebis_lang::orchestrate(
                    &rebis_lang::Expr::Identity,
                    &mut rebis_lang::Record::from_texts::<&str>(&[]),
                    &Refuse,
                ),
            );
        }
    };
    let planner = RefCell::new(planner);
    let host = Host {
        route: RefCell::new(None),
        planner: &planner,
        officiant,
        scope: RefCell::new(scope),
        preamble: preamble.to_string(),
        fences: RefCell::new(Vec::new()),
        expecting,
    };
    // `(%? attempt repair)` is transactional here. The runtime brackets every
    // attempt with events; the simulated Pleroma is snapshotted when one
    // starts and restored when it is rescued, so an attempt the Pleroma
    // refused — a yoke across Archons, a court over its fence — leaves no
    // seal behind, and the repair plans against the world as it was. The
    // refusal itself is in the repair's INPUT, where it can be read.
    let attempts: RefCell<Vec<Attempt>> = RefCell::new(Vec::new());
    let mut observer = |event: &rebis_lang::ExecutionEvent| match event {
        rebis_lang::ExecutionEvent::AttemptStarted => attempts.borrow_mut().push((
            planner.borrow().clone(),
            host.scope.borrow().clone(),
            host.fences.borrow().clone(),
        )),
        rebis_lang::ExecutionEvent::AttemptKept => {
            attempts.borrow_mut().pop();
        }
        rebis_lang::ExecutionEvent::Rescued { .. } => {
            if let Some((before, scope, fences)) = attempts.borrow_mut().pop() {
                *planner.borrow_mut() = before;
                *host.scope.borrow_mut() = scope;
                *host.fences.borrow_mut() = fences;
            }
        }
        _ => {}
    };
    let result = image_for(&officiant.universe).run_with_inlet(
        &expression,
        &mut rebis_lang::Record::from_texts::<&str>(&[]),
        &host,
        &Modules::for_universe(&officiant.universe),
        &ProjectFiles,
        rebis_lang::RuntimeLimits::standard()
            .with_model_calls(2048)
            .with_macro_expansions(16384)
            .with_module_imports(128),
        &mut observer,
    );
    // A `</>` inside a fence ends the mystery before the fence's own close
    // runs. The promise still holds: every fence left open is judged against
    // what the mystery cast, innermost first.
    let open: Vec<Fence> = host.fences.borrow_mut().drain(..).rev().collect();
    drop(host);
    for fence in open {
        let broken = fence.broken_by(&planner.borrow().rites);
        if let Some(broken) = broken {
            planner.borrow_mut().failure.get_or_insert(broken);
            break;
        }
    }
    (planner.into_inner(), result)
}

/// The live image a universe's rituals run in.
///
/// Module names resolve per universe (`rituals/x`, a project's own modules),
/// so each universe and project root gets its own image. Inside it the
/// framework is compiled once per process and recompiled only when a module's
/// fingerprint changes, so editing a `.pleroma` module or a written ritual
/// takes effect on the next cast with no restart, and planning a ritual costs
/// tens of microseconds rather than tens of milliseconds.
pub fn image_for(universe: &Universe) -> std::sync::Arc<rebis_lang::Image> {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex, OnceLock};
    static IMAGES: OnceLock<Mutex<HashMap<String, Arc<rebis_lang::Image>>>> = OnceLock::new();
    let key = format!(
        "{}\u{0}{}",
        universe.root.display(),
        crate::root::Root::active()
            .project()
            .map(|p| p.display().to_string())
            .unwrap_or_default()
    );
    let images = IMAGES.get_or_init(|| Mutex::new(HashMap::new()));
    let mut images = images
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    Arc::clone(
        images
            .entry(key)
            .or_insert_with(|| Arc::new(rebis_lang::Image::new())),
    )
}

/// What an attempt inside `(%? …)` is restored to when it is rescued: the
/// simulated Pleroma, the Archons in scope, and the open fences.
type Attempt = (Planner, Vec<String>, Vec<Fence>);

/// An oracle that answers nothing: what an unparseable sub-plan runs under.
struct Refuse;
impl rebis_lang::Oracle for Refuse {
    fn fire(&self, _prompt: &str) -> Option<String> {
        None
    }
}

/// `(&: "path")` in a ritual reads a file of the project it belongs to — an
/// objective, a charter, a list of services. Only inside the project, only
/// text, and never at home, where there is no project to be inside.
struct ProjectFiles;
impl rebis_lang::Inlet for ProjectFiles {
    /// `(&)` in a performance is the charge the being was given.
    fn ask(&self, _label: Option<&str>) -> Option<rebis_lang::Received> {
        let charge =
            LIVE.with(|live| live.borrow().as_ref().and_then(|live| live.charge.clone()))?;
        Some(rebis_lang::Received {
            text: charge,
            attachments: Vec::new(),
        })
    }

    fn load(&self, source: &str) -> Option<rebis_lang::Received> {
        let root = crate::root::Root::active();
        let project = root.project()?;
        let wanted = project.join(source.trim());
        let real = wanted.canonicalize().ok()?;
        if !real.starts_with(project.canonicalize().ok()?) || !real.is_file() {
            return None;
        }
        let text = std::fs::read_to_string(&real).ok()?;
        Some(rebis_lang::Received {
            text,
            attachments: Vec::new(),
        })
    }
}

/// A section a ritual has fenced off: where it began, and what it promised.
#[derive(Clone)]
struct Fence {
    from: usize,
    most: Option<usize>,
    reversible: bool,
}

impl Fence {
    /// Why the rites cast since this fence opened break its promise, if they
    /// do.
    fn broken_by(&self, rites: &[Rite]) -> Option<String> {
        let added = &rites[self.from.min(rites.len())..];
        if let Some(most) = self.most {
            if added.len() > most {
                return Some(format!(
                    "bounded to {most} rite(s), but this would cast {}: {}",
                    added.len(),
                    added
                        .iter()
                        .map(Rite::describe)
                        .collect::<Vec<_>>()
                        .join("; ")
                ));
            }
        }
        if self.reversible {
            if let Some(rite) = added.iter().find(|rite| rite.destructive()) {
                return Some(format!(
                    "bounded to reversible rites, but this would {}",
                    rite.describe()
                ));
            }
        }
        None
    }
}

/// A test's view of the plan it is judging.
#[derive(Clone)]
struct Expecting {
    planned: Result<Vec<Rite>, String>,
    failures: std::rc::Rc<RefCell<Vec<String>>>,
}

/// The simulated Universe a plan is built against.
#[derive(Clone)]
struct Planner {
    rites: Vec<Rite>,
    /// Beings that will exist: god id (or `name:<God>`) to names.
    beings: BTreeMap<String, BTreeSet<String>>,
    universes: BTreeSet<String>,
    /// Gods this ritual is founding, in order. A ritual that founds exactly
    /// one may address its beings without qualifying them.
    founded: Vec<String>,
    laws: BTreeSet<String>,
    vigils: BTreeSet<String>,
    /// The first refusal. Kept rather than thrown so the message survives the
    /// interpreter's own error reporting.
    failure: Option<String>,
    /// What every `(test ...)` in the program concluded, in order.
    tests: Vec<TestOutcome>,
    /// The Pleroma's clocks as this plan leaves them, so a question about
    /// time asked after a rite that bends it hears the bent answer.
    time: crate::time::Time,
}

/// One ritual test's verdict. See `(# pleroma/test)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestOutcome {
    pub name: String,
    /// Every expectation that did not hold, in words. Empty means it passed.
    pub failures: Vec<String>,
    /// What the ritual under test planned, or why it refused.
    pub planned: Result<Vec<String>, String>,
}

impl TestOutcome {
    #[must_use]
    pub fn passed(&self) -> bool {
        self.failures.is_empty()
    }
}

impl Planner {
    fn new(officiant: &Officiant) -> Self {
        let mut beings: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for god in &officiant.cosmos.gods {
            beings.insert(
                god.id.clone(),
                god.beings.iter().map(|being| being.name.clone()).collect(),
            );
        }
        Self {
            rites: Vec::new(),
            founded: Vec::new(),
            beings,
            universes: officiant
                .registry
                .all()
                .into_iter()
                .map(|universe| universe.id)
                .collect(),
            laws: law::in_force(officiant.registry, &officiant.universe)
                .into_iter()
                .map(|law| law.name)
                .collect(),
            vigils: officiant
                .cosmos
                .gods
                .iter()
                .flat_map(|god| {
                    god.vigilant()
                        .into_iter()
                        .map(|being| format!("{}/{}", god.id, being.name))
                })
                .collect(),
            failure: None,
            tests: Vec::new(),
            time: crate::time::Time::of(&officiant.registry.root),
        }
    }

    fn push(&mut self, rite: Rite) {
        self.rites.push(rite);
    }
}

/// Opens a rite on the wire. See `Fields::parse`.
pub const OPEN: char = '⟦';
/// Closes one.
pub const CLOSE: char = '⟧';

/// Whether a verb's field holds Rebis source — a ritual, alternatives,
/// expectations, a program to inscribe — handed to the verb as written. Every
/// other field is evaluated first: a rite nested inside it is performed and
/// replaced by its answer.
fn raw(verb: &str, key: &str) -> bool {
    matches!(
        (verb, key),
        ("choose", "a" | "b" | "c" | "d" | "body")
            | ("test", "ritual" | "expect")
            | ("imagine", "body")
            | ("in-plane", "body")
            | ("run", "body")
            | ("inscribe", "source")
            | ("animate", "program")
    )
}

/// The field a verb acts on, which an arrow may supply instead: in
/// `(-> (summon "Tester" "…") (watched "600" "…"))` the being the first stage
/// answers is the second stage's subject.
fn subject_of(verb: &str) -> Option<&'static str> {
    Some(match verb {
        "charge" | "consecrate" | "release" | "banish" | "resume" | "erase" | "attune"
        | "exists" | "vigilant" => "being",
        "unmake" | "place" | "scope" => "god",
        "repeal" | "lawful" => "name",
        "recall" | "clearance" => "being",
        "remember" => "subject",
        "forget" | "dissolve" => "universe",
        "wake" | "in-plane" => "plane",
        "dilate" | "freeze" | "thaw" | "leap" | "time-of" => "clock",
        "proclaim" => "text",
        _ => return None,
    })
}

/// The byte span of the first top-level `⟦ … ⟧` in `text`, brackets included.
fn first_block(text: &str) -> Option<(usize, usize)> {
    let start = text.find(OPEN)?;
    let mut depth = 0usize;
    for (at, character) in text[start..].char_indices() {
        if character == OPEN {
            depth += 1;
        } else if character == CLOSE {
            depth -= 1;
            if depth == 0 {
                return Some((start, start + at + character.len_utf8()));
            }
        }
    }
    None
}

/// Reads the fields of a rite prompt.
struct Fields(BTreeMap<String, String>);

/// A rite prompt's verb and fields, for another host speaking the same wire —
/// the manifest's. Nested rites are left as written.
#[must_use]
pub fn fields_of(prompt: &str) -> Option<(String, BTreeMap<String, String>)> {
    Fields::parse(prompt).map(|(verb, fields)| (verb, fields.0))
}

impl Fields {
    /// The protocol: `⟦verb`, then `::key` lines introducing values that run
    /// to the next `::key`, then `⟧`. A value may hold whole rites of its own
    /// — a call written as an argument arrives this way — and only a `::key`
    /// at the rite's own depth starts a field, so nesting is unambiguous. An
    /// arrow's `INPUT:` block, after the closing bracket, arrives as `input`
    /// and stands in for the verb's subject when the rite names none.
    ///
    /// Framing (`+`) may sit above the rite; anything without one is a model
    /// call, which a ritual refuses.
    fn parse(prompt: &str) -> Option<(String, Self)> {
        let (start, end) = first_block(prompt)?;
        let framing = prompt[..start].trim();
        let inner = &prompt[start + OPEN.len_utf8()..end - CLOSE.len_utf8()];
        let after = &prompt[end..];
        let input = after
            .split_once("INPUT:\n")
            .map(|(_, input)| input.trim().to_string())
            .filter(|input| !input.is_empty());
        let mut lines = inner.lines();
        let verb = lines.next()?.trim().to_string();
        if verb.is_empty() {
            return None;
        }
        let mut fields = BTreeMap::new();
        let mut key: Option<String> = None;
        let mut value = String::new();
        let mut depth = 0isize;
        for line in lines {
            let starts_field = depth == 0 && line.trim_end().starts_with("::");
            if starts_field {
                if let Some(key) = key.take() {
                    fields.insert(key, value.trim().to_string());
                }
                key = Some(line.trim_end()[2..].trim().to_string());
                value = String::new();
            } else if key.is_some() {
                if !value.is_empty() {
                    value.push('\n');
                }
                value.push_str(line);
            }
            depth += line.matches(OPEN).count() as isize - line.matches(CLOSE).count() as isize;
        }
        if let Some(key) = key {
            fields.insert(key, value.trim().to_string());
        }
        // Text above the rite is `+` framing. Only the thinking rites read it.
        if !framing.is_empty() && !fields.contains_key(FRAMING) {
            fields.insert(FRAMING.to_string(), framing.to_string());
        }
        if let Some(input) = input {
            if let Some(subject) = subject_of(&verb) {
                if fields
                    .get(subject)
                    .is_none_or(|value| value.trim().is_empty())
                {
                    fields.insert(subject.to_string(), input.clone());
                }
            }
            fields.insert("input".to_string(), input);
        }
        Some((verb, Self(fields)))
    }

    fn get(&self, key: &str) -> String {
        self.0.get(key).cloned().unwrap_or_default()
    }

    fn need(&self, key: &str, verb: &str) -> Result<String, String> {
        let value = self.get(key);
        if value.trim().is_empty() {
            return Err(format!("the {verb} rite needs a {key}"));
        }
        Ok(value)
    }

    fn number(&self, key: &str, fallback: u64) -> u64 {
        self.get(key).trim().parse().unwrap_or(fallback)
    }
}

struct Host<'a> {
    /// The model a `/` around the call being answered routed it to.
    route: RefCell<Option<String>>,
    planner: &'a RefCell<Planner>,
    officiant: &'a Officiant<'a>,
    /// Gods an enclosing `in-god` is speaking for, innermost last. An
    /// unqualified being named while one is set belongs to that God — which
    /// is what lets a materialised world carry a household: the founding
    /// names the God, and every line under it is scoped to that name.
    scope: std::cell::RefCell<Vec<String>>,
    /// The program's own definitions, for the sub-plans it opens.
    preamble: String,
    /// Open `(bounded ...)` / `(reversibly ...)` sections, innermost last.
    fences: RefCell<Vec<Fence>>,
    /// Set while the expectations of a `(test ...)` are being judged.
    expecting: Option<Expecting>,
}

impl rebis_lang::Oracle for Host<'_> {
    fn fire(&self, prompt: &str) -> Option<String> {
        self.try_fire(prompt).ok().flatten()
    }

    /// `[vote]` and `[first]` judge a conclave's answers by the same rule
    /// every Kaos run uses; `[check]` would run a command, which a mystery
    /// never may. Anything else means what the language says.
    fn mediate(&self, mediator: &str, branches: &[String]) -> rebis_lang::Mediation {
        kaos_agent::gate::Mediators::standard(String::new(), std::time::Duration::ZERO, false)
            .judge(mediator, branches)
    }

    fn try_fire_call(&self, request: rebis_lang::OracleCall<'_>) -> Result<Option<String>, String> {
        *self.route.borrow_mut() = request.model.map(str::to_string);
        self.try_fire(request.prompt)
    }

    fn try_fire(&self, prompt: &str) -> Result<Option<String>, String> {
        let refuse = |message: String| -> Result<Option<String>, String> {
            let mut planner = self.planner.borrow_mut();
            if planner.failure.is_none() {
                planner.failure = Some(message.clone());
            }
            Err(message)
        };
        match self.answer(prompt) {
            Ok(answer) => Ok(Some(answer)),
            Err(error) => refuse(error),
        }
    }
}

impl Host<'_> {
    /// Perform the rite `prompt` carries, after every rite nested in its
    /// fields, innermost first and left to right.
    fn answer(&self, prompt: &str) -> Result<String, String> {
        // Once the Pleroma has refused a rite, nothing after it plans: the
        // mystery is refused as a whole unless a `(%? …)` rescues the attempt
        // the refusal happened in — and then the snapshot it restores clears
        // this, so the repair plans. Refusing on from here is what makes a
        // court whose third seal was refused answer nothing, rather than its
        // Archon, so the rescue around it can tell.
        if let Some(refused) = self.planner.borrow().failure.clone() {
            return Err(refused);
        }
        let Some((verb, mut fields)) = Fields::parse(prompt) else {
            // `(>< …)`: a mystery that writes the rest of itself. The request
            // goes to the enactment's mind with the framework's guide, and the
            // program it answers is parsed and run by the language, in this
            // mystery's own scope — its rites planned like any written here.
            // Planning without a mind refuses, spending nothing.
            if rebis_lang::generates_source(prompt) {
                return self.write_mystery(prompt);
            }
            // A name, run — `(= lord "Ledger" ...)` binding a God by name — is
            // that name. Anything that reads as a sentence is a model call,
            // which a ritual refuses: the one mistake a model-written ritual
            // makes most often is to ask for work in prose.
            if name_like(prompt) {
                return Ok(prompt.trim().to_string());
            }
            // In a performance, prose is a prompt, as in any Rebis run.
            if LIVE.with(|live| live.borrow().as_ref().is_some_and(|live| live.prose)) {
                return self.think(prompt, None);
            }
            return Err(
                "a mystery fires no models: every prompt in it must be a rite of the Pleroma"
                    .into(),
            );
        };
        for (key, value) in &mut fields.0 {
            if !raw(&verb, key) && value.contains(OPEN) {
                *value = self.resolve(value)?;
            }
        }
        self.perform(&verb, &fields)
    }

    /// `text` with every top-level rite in it replaced by its answer.
    fn resolve(&self, text: &str) -> Result<String, String> {
        let mut out = String::new();
        let mut rest = text;
        while let Some((start, end)) = first_block(rest) {
            out.push_str(&rest[..start]);
            out.push_str(self.answer(&rest[start..end])?.trim());
            rest = &rest[end..];
        }
        out.push_str(rest);
        Ok(out)
    }

    /// Put `prompt` to the enactment's mind, within its budget, and keep what
    /// it answered. Refused, spending nothing, when no mind is present: a
    /// mystery that thinks is enacted, never merely planned.
    fn think(&self, prompt: &str, instruction: Option<&str>) -> Result<String, String> {
        self.think_as(prompt, instruction, None)
    }

    /// [`Self::think`] on a model of its own when `model` names one — a
    /// being's voice speaks with the mind it is attuned to — else wherever a
    /// `/` routed the call, else the enactment's mind.
    fn think_as(
        &self,
        prompt: &str,
        instruction: Option<&str>,
        model: Option<&str>,
    ) -> Result<String, String> {
        let asked = match instruction {
            Some(instruction) => format!("{prompt}\n\n{instruction}"),
            None => prompt.to_string(),
        };
        self.think_raw(prompt, &asked, model)
    }

    /// Ask `sent`, and keep it in the enactment's record as `recorded` — what
    /// the person accepting the plan reads beside the answer.
    fn think_raw(&self, recorded: &str, sent: &str, model: Option<&str>) -> Result<String, String> {
        let (prompt, asked) = (recorded, sent);
        let route = model
            .map(str::to_string)
            .or_else(|| self.route.borrow().clone());
        let mind = LIVE.with(|live| {
            let mut live = live.borrow_mut();
            let Some(live) = live.as_mut() else {
                // Kept outside the planner, so no `%?` can rescue it: a
                // mystery that would think is refused by planning whatever it
                // wraps the thought in, or plan and enact would disagree.
                UNTHOUGHT.with(|flag| flag.set(true));
                return Err(NEEDS_A_MIND.to_string());
            };
            if live.left == 0 {
                return Err("the mystery asked more questions than it was allowed".to_string());
            }
            live.left -= 1;
            Ok(live.mind.clone())
        })?;
        let answer = defang(&mind.ask(asked, route.as_deref())?);
        LIVE.with(|live| {
            if let Some(live) = live.borrow_mut().as_mut() {
                live.asked.push(Asked {
                    prompt: prompt.to_string(),
                    answer: answer.clone(),
                    model: route.clone(),
                });
            }
        });
        Ok(answer)
    }

    /// `(>< …)` in a mystery: the mind writes the rest of it.
    ///
    /// The runtime's authoring context teaches Rebis; the framework's guide
    /// teaches the rites, so what comes back is a mystery rather than a program
    /// about something else. Only the request is recorded — the guide is the
    /// same every time and a person reading what was asked wants the question.
    /// Defanged like every answer, so a mind cannot write a seal by hand: it
    /// can only call rites, which the planner types and performs.
    fn write_mystery(&self, prompt: &str) -> Result<String, String> {
        let request = prompt
            .rsplit_once("REQUEST:\n")
            .map_or(prompt, |(_, request)| request)
            .trim();
        let sent = format!(
            "{prompt}\n\nWrite it as a MYSTERY of the Pleroma: a Rebis program whose every \
             effect is a rite of the framework below, called exactly as its signature says. \
             Answer with the Rebis source alone.\n\n{}",
            crate::library::guide()
        );
        self.think_raw(&format!("(writes a mystery) {request}"), &sent, None)
    }

    /// The God an unqualified name belongs to: the one an enclosing `in-god`
    /// is speaking for, else the one this ritual was cast from, else — in a
    /// universe that has none — the single God this ritual is founding.
    /// Anything more ambiguous than that must be written out as "god/being".
    fn default_god(&self) -> String {
        if let Some(scoped) = self.scope.borrow().last() {
            return scoped.clone();
        }
        if !self.officiant.god.is_empty() {
            return self.officiant.god.clone();
        }
        let planner = self.planner.borrow();
        match planner.founded.as_slice() {
            [only] => format!("name:{only}"),
            _ => String::new(),
        }
    }

    /// Which God an unqualified name belongs to, and the bare name.
    fn address(&self, address: &str) -> Result<(String, String), String> {
        // A name this ritual founded is a God, not a being inside one.
        let bare = address.trim().to_string();
        if self.planner.borrow().founded.contains(&bare) {
            return Ok((format!("name:{bare}"), String::new()));
        }
        // A God handed on as a value — what `found` answers, `name:<God>` or
        // an id — is that God, not a being of it.
        if !bare.contains('/') {
            if bare.starts_with("name:") {
                return Ok((bare, String::new()));
            }
            if self.officiant.cosmos.gods.iter().any(|god| god.id == bare) {
                return Ok((bare, String::new()));
            }
        }
        let (god, being) = match address.trim().split_once('/') {
            Some((god, being)) => (god.trim().to_string(), being.trim().to_string()),
            None => (self.default_god(), address.trim().to_string()),
        };
        // A being this same ritual summoned under a God it is founding is
        // addressable afterwards by the name it was given, without repeating
        // the scope it was born in. Writing a household and then binding two
        // of its members is one thought, and it used to be refused because the
        // second half of it resolved against the officiating God instead of
        // the God three lines above. Only an unambiguous name is taken this
        // way: two Gods with a "Seer" each must still be told apart by hand.
        if !being.is_empty() && !self.exists(&god, &being) {
            if let Some(home) = self.sole_home(&being) {
                return Ok((home, being));
            }
        }
        if god.is_empty() {
            return Err(format!(
                "{address:?} does not say which Archon it serves, and this mystery has no Archon of its own; write \"Archon/Angel\", enthrone an Archon first, or put it inside (in-archon ...)"
            ));
        }
        // A God this ritual is about to found is addressed by name until it
        // exists; delivery resolves it once the host has created it.
        if god.starts_with("name:") || self.planner.borrow().beings.contains_key(&god) {
            return Ok((god, being));
        }
        match self.officiant.cosmos.god(&god, &self.officiant.universe) {
            Ok(found) => Ok((found.id.clone(), being)),
            Err(error) => Err(error),
        }
    }

    /// A being as it stands on disk, when `god` is a God on disk.
    /// A being's standing task and the model it is attuned to: from the rite
    /// in this mystery that made it, else from the being on disk.
    fn persona(&self, god: &str, being: &str) -> (String, String) {
        let planned = self
            .planner
            .borrow()
            .rites
            .iter()
            .rev()
            .find_map(|rite| match rite {
                Rite::Invoke {
                    god: at,
                    name,
                    model,
                    domain,
                    ..
                } if at == god && name == being => Some((domain.clone(), model.clone())),
                _ => None,
            });
        planned
            .or_else(|| {
                self.on_disk(god, being)
                    .map(|found| (found.task.clone(), found.model.clone()))
            })
            .unwrap_or_default()
    }

    fn on_disk(&self, god: &str, being: &str) -> Option<&crate::cosmos::Being> {
        self.officiant
            .cosmos
            .gods
            .iter()
            .find(|candidate| candidate.id == god)?
            .being(being)
    }

    /// The God a value names: an answer of `found` (`name:<God>` or an id), a
    /// God this ritual founds, or a God on disk by name or id.
    fn god_of(&self, value: &str) -> Result<String, String> {
        let value = value.trim();
        if value.starts_with("name:") {
            return Ok(value.to_string());
        }
        // An exact id first: ids are hashed from a directory and may share a
        // prefix, so a lookup that also accepts prefixes can call one ambiguous.
        if self.officiant.cosmos.gods.iter().any(|god| god.id == value) {
            return Ok(value.to_string());
        }
        if self
            .planner
            .borrow()
            .founded
            .iter()
            .any(|founded| founded.eq_ignore_ascii_case(value))
        {
            return Ok(format!("name:{value}"));
        }
        self.officiant
            .cosmos
            .god(value, &self.officiant.universe)
            .map(|found| found.id.clone())
    }

    /// A rite that acts on a being refuses a name nothing answers to. The
    /// exception is a God this same ritual is founding: its household does not
    /// exist yet anywhere, so the host checks those names when it applies them.
    fn require_being(&self, god: &str, being: &str) -> Result<(), String> {
        if god.starts_with("name:") || self.exists(god, being) {
            return Ok(());
        }
        Err(format!(
            "no Angel called {being:?} serves Archon {god}; emanate it before addressing it"
        ))
    }

    /// Whether `name` is the God `god` itself — its id or its name — rather
    /// than a being inside it.
    fn names_god(&self, god: &str, name: &str) -> bool {
        let name = name.trim();
        if name == god
            || god
                .strip_prefix("name:")
                .is_some_and(|founded| founded.eq_ignore_ascii_case(name))
        {
            return true;
        }
        self.officiant
            .cosmos
            .gods
            .iter()
            .find(|candidate| candidate.id == god)
            .is_some_and(|candidate| candidate.name.eq_ignore_ascii_case(name))
    }

    /// The one God this ritual has planned a being of that name into, when
    /// exactly one has. `None` when none has, or when more than one has —
    /// an ambiguous name is not resolved by guessing which was meant.
    fn sole_home(&self, being: &str) -> Option<String> {
        let wanted = being.trim().to_lowercase();
        let planner = self.planner.borrow();
        let mut homes = planner.beings.iter().filter(|(_, names)| {
            names
                .iter()
                .any(|name| name.trim().to_lowercase() == wanted)
        });
        let home = homes.next()?.0.clone();
        homes.next().is_none().then_some(home)
    }

    fn exists(&self, god: &str, being: &str) -> bool {
        let lowered = being.to_lowercase();
        if self
            .planner
            .borrow()
            .beings
            .get(god)
            .is_some_and(|names| names.iter().any(|name| name.to_lowercase() == lowered))
        {
            return true;
        }
        self.officiant
            .cosmos
            .gods
            .iter()
            .find(|candidate| candidate.id == god)
            .is_some_and(|candidate| candidate.being(being).is_some())
    }

    fn universe_named(&self, selector: &str) -> Result<String, String> {
        let selector = selector.trim();
        if selector.is_empty() || selector == "." || selector == "here" {
            return Ok(self.officiant.universe.id.clone());
        }
        if let Ok(universe) = self.officiant.registry.resolve(selector) {
            return Ok(universe.id);
        }
        let planned = Registry::slug(selector);
        if self.planner.borrow().universes.contains(&planned) {
            return Ok(planned);
        }
        Err(format!("no Aeon called {selector:?}"))
    }

    /// The God of `name` already living in `universe`: one this ritual is
    /// still founding (addressed `name:<Name>`), or one that exists on disk.
    /// A universe's census is what a genesis gate reads, so this is the same
    /// question the gate asked — asked once more, by name, before it spends a
    /// workspace on the answer.
    fn god_named(&self, universe: &str, name: &str) -> Option<String> {
        let wanted = name.trim().to_lowercase();
        if wanted.is_empty() {
            return None;
        }
        {
            let planner = self.planner.borrow();
            if planner
                .founded
                .iter()
                .any(|founded| founded.to_lowercase() == wanted)
            {
                return Some(format!("name:{}", name.trim()));
            }
        }
        let realm = self.officiant.registry.resolve(universe).ok()?;
        self.officiant
            .cosmos
            .in_universe(&realm)
            .into_iter()
            .filter(|god| god.name.to_lowercase() == wanted)
            .max_by_key(|god| god.updated)
            .map(|god| god.id.clone())
    }

    /// The clock of one part of the chain, by kind and address.
    fn clock(&self, kind: &str, of: &str) -> Result<crate::time::Scope, String> {
        use crate::time::Scope;
        Ok(match kind.trim() {
            "pleroma" => Scope::Pleroma,
            "aeon" => Scope::Aeon(self.universe_named(of)?),
            "archon" => Scope::Archon(self.god_of(of)?),
            "angel" => {
                // "Archon/Angel" of an Archon this mystery enthrones — what a
                // Logos says, cast into a world where it is not yet.
                let of = match of.split_once('/') {
                    Some((god, being))
                        if self
                            .planner
                            .borrow()
                            .founded
                            .iter()
                            .any(|f| f.eq_ignore_ascii_case(god.trim())) =>
                    {
                        format!("name:{}/{}", god.trim(), being.trim())
                    }
                    _ => of.to_string(),
                };
                let (god, being) = self.address(&of)?;
                if being.is_empty() || self.names_god(&god, &being) {
                    Scope::Archon(god)
                } else {
                    self.require_being(&god, &being)?;
                    let being = self
                        .on_disk(&god, &being)
                        .map_or(being, |found| found.name.clone());
                    Scope::Angel { god, being }
                }
            }
            other => {
                return Err(format!(
                    "{other:?} keeps no clock: pleroma, aeon, archon or angel"
                ))
            }
        })
    }

    /// The chain down to `scope`: as it stands on disk, or — for what this
    /// mystery is still bringing forth — as it will stand, in this Aeon.
    fn time_chain(&self, scope: &crate::time::Scope) -> Vec<crate::time::Scope> {
        use crate::time::{chain, Scope};
        crate::time::chain_of(self.officiant.registry, scope).unwrap_or_else(|_| {
            let here = self.officiant.universe.id.as_str();
            match scope {
                Scope::Pleroma => vec![Scope::Pleroma],
                Scope::Aeon(id) => chain(Some(id), None, &[]),
                Scope::Archon(god) => chain(Some(here), Some(god), &[]),
                Scope::Angel { god, being } => {
                    chain(Some(here), Some(god), std::slice::from_ref(being))
                }
            }
        })
    }

    fn perform(&self, verb: &str, fields: &Fields) -> Result<String, String> {
        // Any rite may carry a `::for` — the scope an enclosing `in-god`
        // wrote onto it. While one is set, unqualified beings belong to that
        // God: a household is written under its God, not re-qualified on
        // every line.
        let rite_for = fields.get("for");
        let scoped = if rite_for.trim().is_empty() {
            None
        } else {
            let named = rite_for
                .strip_prefix("name:")
                .unwrap_or(rite_for.trim())
                .trim()
                .to_string();
            // A God of this name already living where this is cast is who
            // the rite speaks for; a name this program is founding is who it
            // will speak for.
            Some(
                self.officiant
                    .cosmos
                    .god(&named, &self.officiant.universe)
                    .map(|found| found.id.clone())
                    .unwrap_or_else(|_| format!("name:{named}")),
            )
        };
        if let Some(scoped) = &scoped {
            self.scope.borrow_mut().push(scoped.clone());
        }
        let planned = self.perform_inner(verb, fields);
        if scoped.is_some() {
            self.scope.borrow_mut().pop();
        }
        planned
    }

    /// Plan `source` as a program of its own, starting from everything planned
    /// so far, and hand back what it would leave behind — without committing
    /// any of it. What `choose`, `within` and `test` are built on.
    fn subplan(&self, source: &str) -> (Result<Planner, String>, Option<String>) {
        if let Err(error) = rebis_lang::parse(source) {
            return (Err(format!("not Rebis: {error}")), None);
        }
        let start = {
            let mut planner = self.planner.borrow().clone();
            planner.failure = None;
            planner
        };
        let (planner, result) = evaluate(
            source,
            &self.preamble,
            start,
            self.officiant,
            self.scope.borrow().clone(),
            None,
        );
        if let Some(error) = planner.failure.clone() {
            return (Err(error), None);
        }
        if let Err(error) = diagnosed(&result) {
            return (Err(error), None);
        }
        (Ok(planner), result.output)
    }

    /// The rites a sub-plan added beyond what was already planned.
    fn added<'p>(&self, planned: &'p Planner) -> &'p [Rite] {
        let before = self.planner.borrow().rites.len();
        &planned.rites[before.min(planned.rites.len())..]
    }

    /// Adopt a sub-plan as the plan: its rites and everything it simulated.
    fn adopt(&self, planned: Planner) {
        let mut planner = self.planner.borrow_mut();
        let tests = std::mem::take(&mut planner.tests);
        *planner = planned;
        planner.tests.splice(0..0, tests);
    }

    /// Judge one expectation against the plan a test produced.
    fn expect(&self, expecting: &Expecting, fields: &Fields) -> Result<String, String> {
        let kind = fields.need("kind", "expect")?;
        let count = |rites: &[Rite], verb: &str| -> usize {
            rites
                .iter()
                .filter(|rite| rite.saved()["rite"].as_str() == Some(verb))
                .count()
        };
        let verdict: Result<(), String> = match (&expecting.planned, kind.trim()) {
            (Err(why), "refused") => {
                let says = fields.get("says");
                if says.trim().is_empty() || why.contains(says.trim()) {
                    Ok(())
                } else {
                    Err(format!("expected a refusal saying {says:?}, got: {why}"))
                }
            }
            (Ok(_), "refused") => Err("expected the mystery to be refused, but it planned".into()),
            (Err(why), _) => Err(format!("the mystery was refused: {why}")),
            (Ok(rites), "rites") => {
                let written = fields.need("verb", "expect")?;
                // Tests are written in the Pleroma's words; the seals keep
                // their wire names.
                let verb = match written.trim() {
                    "enthrone" => "found".to_string(),
                    "emanate" | "invest" => "invoke".to_string(),
                    "command" => "charge".to_string(),
                    "yoke" => "bind".to_string(),
                    "set-watch" | "watch" => "consecrate".to_string(),
                    "cast-down" => "banish".to_string(),
                    "raise" => "resume".to_string(),
                    "annihilate" => "erase".to_string(),
                    "ensoul" => "attune".to_string(),
                    "dethrone" => "unmake".to_string(),
                    "reveal" => "proclaim".to_string(),
                    "grant-sophia" | "sophia" => "grant".to_string(),
                    "aeon" => "create".to_string(),
                    "new-pleroma" => "pleroma".to_string(),
                    "syzygy" => "bond".to_string(),
                    "sever" => "unbond".to_string(),
                    other => other.to_string(),
                };
                let wanted = fields.number("count", 0) as usize;
                let found = count(rites, verb.trim());
                (found == wanted)
                    .then_some(())
                    .ok_or_else(|| format!("expected {wanted} {} rite(s), planned {found}", written.trim()))
            }
            (Ok(rites), "at-most") => {
                let most = fields.number("count", 0) as usize;
                (rites.len() <= most)
                    .then_some(())
                    .ok_or_else(|| format!("expected at most {most} rite(s), planned {}", rites.len()))
            }
            (Ok(rites), "reversible") => match rites.iter().find(|rite| rite.destructive()) {
                None => Ok(()),
                Some(rite) => Err(format!("expected nothing irreversible, planned: {}", rite.describe())),
            },
            (Ok(rites), "describes") => {
                let text = fields.need("text", "expect")?;
                rites
                    .iter()
                    .any(|rite| rite.describe().contains(text.trim()))
                    .then_some(())
                    .ok_or_else(|| format!("expected a rite mentioning {text:?}; planned: {}", rites.iter().map(Rite::describe).collect::<Vec<_>>().join("; ")))
            }
            (Ok(rites), "being") => {
                let wanted = fields.need("name", "expect")?;
                rites
                    .iter()
                    .any(|rite| matches!(rite, Rite::Invoke { name, .. } if name.eq_ignore_ascii_case(wanted.trim())))
                    .then_some(())
                    .ok_or_else(|| format!("expected an Angel called {wanted:?} to be emanated"))
            }
            (Ok(rites), "law") => {
                let wanted = fields.need("name", "expect")?;
                rites
                    .iter()
                    .any(|rite| matches!(rite, Rite::Decree { law, .. } if law.name == wanted.trim()))
                    .then_some(())
                    .ok_or_else(|| format!("expected a Fate called {wanted:?} to be decreed"))
            }
            (Ok(_), other) => {
                return Err(format!(
                    "unknown expectation {other:?}; expectations are rites, at-most, reversible, describes, being, law, refused"
                ))
            }
        };
        match verdict {
            Ok(()) => Ok("1".into()),
            Err(failure) => {
                expecting.failures.borrow_mut().push(failure);
                Ok("0".into())
            }
        }
    }

    /// What each verb does, once the scope is set.
    fn perform_inner(&self, verb: &str, fields: &Fields) -> Result<String, String> {
        if let Some(expecting) = &self.expecting {
            return match verb {
                "expect" => self.expect(expecting, fields),
                "empty" => Ok(yes(empty_list(&fields.get("of")))),
                other => Err(format!(
                    "an expectation judges a plan and casts nothing; {other:?} is a rite — put it in the ritual under test"
                )),
            };
        }
        match verb {
            // A being's own voice: the question put to the model it is
            // attuned to, as the being it is — its name and standing task —
            // so a council of Angels is a council of their minds, not one
            // mind asked three times. `::verdict` asks for 1 or 0.
            "voice" => {
                let (god, being) = self.address(&fields.need("being", verb)?)?;
                let question = framed(fields, &fields.need("question", verb)?);
                let (task, model) = self.persona(&god, &being);
                let framed = format!(
                    "You are {being}. Your standing work: {task}\n\nFrom where you stand, answer: {question}"
                );
                let pinned = (!model.trim().is_empty()).then_some(model);
                if fields.get("verdict").trim() == "1" {
                    let answer = self.think_as(
                        &framed,
                        Some("Answer with a single digit and nothing else: 1 for yes, 0 for no."),
                        pinned.as_deref(),
                    )?;
                    match verdict(&answer) {
                        Some(said) => Ok(yes(said)),
                        None => Err(format!(
                            "{being} answered neither 1 nor 0 to {question:?}: {answer:?}"
                        )),
                    }
                } else {
                    self.think_as(&framed, None, pinned.as_deref())
                }
            }
            // A being whose standing work is a program: an Angel like any
            // other, whose domain is the Rebis it performs when charged.
            "animate" => {
                let program = fields.need("program", verb)?;
                rebis_lang::parse(&program)
                    .map_err(|error| format!("an animating program must be Rebis: {error}"))?;
                let as_invoke = Fields(BTreeMap::from([
                    ("name".to_string(), fields.need("name", verb)?),
                    ("role".to_string(), "program".to_string()),
                    ("domain".to_string(), program),
                ]));
                self.perform_inner("invoke", &as_invoke)
            }
            // Theurgy: the two rites that think. See library/theurgy.rebis.
            // A `(+ framing …)` around a thinking rite reaches the mind: a
            // Fate's voice framing a question is part of what is asked.
            "ask" => self.think(&framed(fields, &fields.need("prompt", verb)?), None),
            "judge" => {
                let question = framed(fields, &fields.need("question", verb)?);
                let answer = self.think(
                    &question,
                    Some("Answer with a single digit and nothing else: 1 for yes, 0 for no."),
                )?;
                match verdict(&answer) {
                    Some(said) => Ok(yes(said)),
                    None => Err(format!(
                        "the judge answered neither 1 nor 0 to {question:?}: {answer:?}"
                    )),
                }
            }
            // A list is empty: the base case of every recursion over names.
            "empty" => Ok(yes(empty_list(&fields.get("of")))),
            // Source, planned here: what a macro that gathers rites — a
            // genesis and its rules — hands on, since Rebis runs a gathered
            // list as data rather than as the rites it holds.
            "run" => {
                let (planned, answer) = self.subplan(&fields.need("body", verb)?);
                self.adopt(planned?);
                Ok(answer.unwrap_or_default())
            }
            // A value, performed once: `(the x)` is how a household binds an
            // argument that may be a rite, so using it twice does not perform
            // it twice.
            "value" => Ok(fields.get("of")),
            // What a person calls a thing a rite answered: the being's own name
            // for "god/Being", the God's name for a God, even given as an id.
            // Addresses are for rites; prose a being reads wants names.
            "called" => {
                let value = fields.get("of");
                let value = value.trim();
                let (god, being) = match value.rsplit_once('/') {
                    Some((god, being)) => (god, being),
                    None => (value, ""),
                };
                if !being.is_empty() {
                    return Ok(being.trim().to_string());
                }
                let god = god.strip_prefix("name:").unwrap_or(god);
                Ok(self
                    .officiant
                    .cosmos
                    .gods
                    .iter()
                    .find(|candidate| candidate.id == god)
                    .map_or_else(|| god.to_string(), |found| found.name.clone()))
            }
            // A fence around a section: `(bounded ...)` and `(reversibly ...)`
            // open one before their body and close it after, and the close
            // refuses the ritual if the section broke its bound.
            "fence" => {
                if !fields.get("close").trim().is_empty() {
                    let fence = self
                        .fences
                        .borrow_mut()
                        .pop()
                        .ok_or("a fence closed that was never opened")?;
                    if let Some(broken) = fence.broken_by(&self.planner.borrow().rites) {
                        return Err(broken);
                    }
                    return Ok(yes(true));
                }
                let from = self.planner.borrow().rites.len();
                self.fences.borrow_mut().push(Fence {
                    from,
                    most: fields.get("rites").trim().parse().ok(),
                    reversible: fields.get("forbid").trim() == "destructive",
                });
                Ok(String::new())
            }
            // A household written as its God: plan the body with that God
            // in scope, and keep what it planned.
            "in-god" => {
                let god = self.god_of(&fields.need("god", verb)?)?;
                let body = fields.need("body", verb)?;
                self.scope.borrow_mut().push(god.clone());
                let (planned, _) = self.subplan(&body);
                self.scope.borrow_mut().pop();
                self.adopt(planned?);
                Ok(god)
            }
            // Several ways to one outcome; plan each apart and keep one.
            "choose" => {
                let by = fields.get("by");
                let mut candidates = Vec::new();
                let mut refusals = Vec::new();
                let mut alternatives: Vec<(String, String)> = ["a", "b", "c", "d"]
                    .iter()
                    .map(|key| ((*key).to_string(), fields.get(key)))
                    .filter(|(_, source)| !source.trim().is_empty())
                    .collect();
                alternatives.extend(
                    quoted_items(&fields.get("body"))
                        .into_iter()
                        .enumerate()
                        .map(|(at, source)| (format!("#{}", at + 1), source)),
                );
                for (key, source) in &alternatives {
                    let key = key.as_str();
                    match self.subplan(source) {
                        (Ok(planned), answer) => candidates.push((key, planned, answer)),
                        (Err(why), _) => refusals.push(format!("{key}: {why}")),
                    }
                }
                let before = self.planner.borrow().rites.len();
                let size =
                    |planned: &Planner| planned.rites.len() - before.min(planned.rites.len());
                let pick = match by.trim() {
                    "" | "first" => candidates.into_iter().next(),
                    "fewest" => candidates
                        .into_iter()
                        .min_by_key(|(_, planned, _)| size(planned)),
                    "most" => candidates
                        .into_iter()
                        .max_by_key(|(_, planned, _)| size(planned)),
                    "reversible" => candidates
                        .into_iter()
                        .find(|(_, planned, _)| !self.added(planned).iter().any(Rite::destructive)),
                    other => {
                        return Err(format!(
                            "choose picks by first, fewest, most or reversible, not {other:?}"
                        ))
                    }
                };
                match pick {
                    Some((_, planned, answer)) => {
                        self.adopt(planned);
                        Ok(answer.unwrap_or_default())
                    }
                    None => Err(format!(
                        "no alternative could be planned{}",
                        if refusals.is_empty() {
                            String::new()
                        } else {
                            format!(": {}", refusals.join("; "))
                        }
                    )),
                }
            }
            // A sub-plan held to a bound: at most N rites, nothing
            // irreversible. A bound that does not hold refuses the ritual.
            "within" => {
                let body = fields.need("body", verb)?;
                let most = fields.get("rites").trim().parse::<usize>().ok();
                let forbid = fields.get("forbid");
                let (planned, answer) = self.subplan(&body);
                let planned = planned?;
                let added = self.added(&planned);
                if let Some(most) = most {
                    if added.len() > most {
                        return Err(format!(
                            "bounded to {most} rite(s), but it would cast {}: {}",
                            added.len(),
                            added
                                .iter()
                                .map(Rite::describe)
                                .collect::<Vec<_>>()
                                .join("; ")
                        ));
                    }
                }
                if forbid.trim() == "destructive" {
                    if let Some(rite) = added.iter().find(|rite| rite.destructive()) {
                        return Err(format!(
                            "bounded to reversible rites, but it would {}",
                            rite.describe()
                        ));
                    }
                }
                self.adopt(planned);
                Ok(answer.unwrap_or_default())
            }
            // The dry run: plan the draft apart and report the rites it would
            // cast — or the refusal it would meet — and commit none of it. The
            // report costs no rites and no model calls.
            "imagine" => {
                let body = fields.need("body", verb)?;
                let body = body.trim();
                let draft = body.strip_prefix(['\'', '`']).unwrap_or(body);
                let (planned, _) = self.subplan(draft);
                Ok(match planned {
                    Ok(planned) => {
                        let added = self.added(&planned);
                        let mut report =
                            format!("imagined {} rite(s), nothing applied", added.len());
                        for rite in added {
                            report.push_str("\n  ");
                            report.push_str(&rite.describe());
                        }
                        report
                    }
                    Err(why) => format!("imagined, refused — nothing applied: {why}"),
                })
            }
            // A ritual test: plan the ritual apart, judge it, commit nothing.
            "test" => {
                let name = fields.need("name", verb)?;
                let ritual = fields.need("ritual", verb)?;
                let (planned, _) = self.subplan(&ritual);
                let before = self.planner.borrow().rites.len();
                let planned_rites = planned
                    .map(|planner| planner.rites[before.min(planner.rites.len())..].to_vec());
                let expecting = Expecting {
                    planned: planned_rites.clone(),
                    failures: std::rc::Rc::new(RefCell::new(Vec::new())),
                };
                let expectations = fields.get("expect");
                if !expectations.trim().is_empty() {
                    let (judged, result) = evaluate(
                        &expectations,
                        &self.preamble,
                        self.planner.borrow().clone(),
                        self.officiant,
                        Vec::new(),
                        Some(expecting.clone()),
                    );
                    if let Some(error) = judged.failure {
                        expecting.failures.borrow_mut().push(error);
                    } else if let Err(error) = diagnosed(&result) {
                        expecting.failures.borrow_mut().push(error);
                    }
                }
                let failures = expecting.failures.borrow().clone();
                let passed = failures.is_empty();
                self.planner.borrow_mut().tests.push(TestOutcome {
                    name,
                    failures,
                    planned: planned_rites.map(|rites| rites.iter().map(Rite::describe).collect()),
                });
                Ok(yes(passed))
            }
            // A scope is not a change to the Universe, so it plans no rite: it
            // says who the rites AFTER it are for. `::for` says the same thing
            // for one prompt, and can only ever say it for one — which is why
            // the arrangements worth scoping, every one of which expands to
            // several rites, could not be scoped at all until this existed.
            "scope" => {
                // Leaving answers the God that was left, which is what lets
                // `(in-god ...)` answer its God after the body has run.
                if !fields.get("leave").trim().is_empty() {
                    return Ok(self.scope.borrow_mut().pop().unwrap_or_default());
                }
                let named = fields.need("god", verb)?;
                let god = self.god_of(&named).unwrap_or_else(|_| {
                    format!(
                        "name:{}",
                        named.strip_prefix("name:").unwrap_or(&named).trim()
                    )
                });
                self.scope.borrow_mut().push(god);
                Ok(String::new())
            }
            "invoke" => {
                // An unnamed invocation names its being itself: the rite the
                // framework calls for a being is answered with the name the
                // being will carry, so nothing the Universe grows is anonymous.
                let name = match fields.get("name") {
                    n if !n.trim().is_empty() => n,
                    // Describe the assignment when no name was supplied.
                    // The returned name remains addressable by later rites.
                    _ => naming::agent(&fields.get("domain"), &fields.get("role")),
                };
                let under = fields.get("under");
                let role = match fields.get("role").trim() {
                    "" | "worker" => "worker".to_string(),
                    "manager" | "god" => "manager".to_string(),
                    // Animated by a program (see `animate`): its domain is
                    // the Rebis it performs when charged.
                    "program" => "program".to_string(),
                    other => {
                        return Err(format!(
                            "an Angel is a Power (manager), a worker or a program, not {other:?}"
                        ))
                    }
                };
                let (god, mut under) = if under.trim().is_empty() {
                    (self.default_god(), String::new())
                } else {
                    self.address(&under)?
                };
                // A lord is checked like any other being, or the ritual plans
                // and the God refuses it later, out of sight. Naming the God
                // itself means directly under it.
                if !under.is_empty() {
                    if self.names_god(&god, &under) {
                        under = String::new();
                    } else {
                        self.require_being(&god, &under)?;
                    }
                }
                if god.is_empty() {
                    // A universe with no God, asked for one: the manager being
                    // invoked at the top IS the God. This is what lets the
                    // first ritual cast into an empty universe work, and it is
                    // how a universe grows its own Gods from its genesis.
                    if role != "manager" {
                        return Err(format!(
                            "{name:?} needs an Archon to serve, and this Aeon has none; enthrone one first, or write \"Archon/Angel\""
                        ));
                    }
                    // Converges the same way `(found ...)` does: a God of this
                    // name already in the universe is charged, not rebuilt.
                    if let Some(existing) = self.god_named(&self.officiant.universe.id, &name) {
                        let mut planner = self.planner.borrow_mut();
                        planner.beings.entry(existing.clone()).or_default();
                        if !fields.get("domain").trim().is_empty() {
                            planner.push(Rite::Charge {
                                god: existing.clone(),
                                being: "0".into(),
                                message: fields.get("domain"),
                            });
                        }
                        return Ok(existing);
                    }
                    let mut planner = self.planner.borrow_mut();
                    planner.founded.push(name.clone());
                    planner.beings.entry(format!("name:{name}")).or_default();
                    planner.push(Rite::Found {
                        universe: self.officiant.universe.id.clone(),
                        name: name.clone(),
                        objective: fields.get("domain"),
                        by: self.officiant.by.clone(),
                    });
                    return Ok(format!("name:{name}"));
                }
                // Already so: a being of that name with that task. Nothing to
                // do, so nothing is planned — which is what lets `up` report
                // only what drifted, and not wake every being on every run.
                if self
                    .on_disk(&god, &name)
                    .is_some_and(|being| being.task.trim() == fields.get("domain").trim())
                {
                    return Ok(format!("{god}/{name}"));
                }
                let mut planner = self.planner.borrow_mut();
                planner
                    .beings
                    .entry(god.clone())
                    .or_default()
                    .insert(name.clone());
                planner.push(Rite::Invoke {
                    god: god.clone(),
                    name: name.clone(),
                    role,
                    under,
                    model: fields.get("model"),
                    domain: fields.get("domain"),
                });
                Ok(format!("{god}/{name}"))
            }
            "charge" => {
                let (god, being) = self.address(&fields.need("being", verb)?)?;
                // Charging a God is charging the God itself: its agent 0.
                let being = if being.is_empty() {
                    "0".to_string()
                } else {
                    being
                };
                let message = fields.need("message", verb)?;
                self.require_being(&god, &being)?;
                self.planner.borrow_mut().push(Rite::Charge {
                    god: god.clone(),
                    being: being.clone(),
                    message,
                });
                Ok(format!("{god}/{being}"))
            }
            "prioritize" => {
                let (god, being) = self.address(&fields.need("being", verb)?)?;
                if being.is_empty() {
                    return Err("prioritize needs an Angel, not the Archon itself".into());
                }
                self.require_being(&god, &being)?;
                let level = fields.need("level", verb)?;
                let level = level.trim().to_ascii_lowercase();
                if !matches!(level.as_str(), "high" | "urgent" | "normal" | "low") {
                    return Err("priority must be high, normal or low".into());
                }
                self.planner.borrow_mut().push(Rite::Prioritize {
                    god: god.clone(),
                    being: being.clone(),
                    level,
                });
                Ok(format!("{god}/{being}"))
            }
            "sequence" => {
                let mode = fields.need("mode", verb)?;
                let sequential = match mode.trim().to_ascii_lowercase().as_str() {
                    "sequential" | "on" | "1" | "true" => true,
                    "parallel" | "off" | "0" | "false" => false,
                    _ => return Err("sequence takes sequential or parallel".into()),
                };
                self.planner.borrow_mut().push(Rite::Sequence { sequential });
                Ok(format!("sequence {}", if sequential { "sequential" } else { "parallel" }))
            }
            "bind" => {
                let (god, a) = self.address(&fields.need("a", verb)?)?;
                let (other, b) = self.address(&fields.need("b", verb)?)?;
                self.require_being(&god, &a)?;
                self.require_being(&other, &b)?;
                if god != other {
                    return Err(
                        "Angels can only be yoked inside one Archon's sphere; between Archons, use a revelation or a syzygy".into(),
                    );
                }
                // Already bound on disk: no change.
                if let (Some(x), Some(y)) = (self.on_disk(&god, &a), self.on_disk(&god, &b)) {
                    let pair = (x.id.min(y.id), x.id.max(y.id));
                    let bound = self
                        .officiant
                        .cosmos
                        .gods
                        .iter()
                        .find(|candidate| candidate.id == god)
                        .is_some_and(|candidate| candidate.links.contains(&pair));
                    if bound {
                        return Ok(format!("{a} ↔ {b}"));
                    }
                }
                self.planner.borrow_mut().push(Rite::Bind {
                    god,
                    a: a.clone(),
                    b: b.clone(),
                });
                Ok(format!("{a} ↔ {b}"))
            }
            "consecrate" => {
                let (god, being) = self.address(&fields.need("being", verb)?)?;
                let vigil = Vigil::new(fields.number("every", 900), &fields.need("vigil", verb)?)?;
                self.require_being(&god, &being)?;
                if self
                    .on_disk(&god, &being)
                    .and_then(|b| b.vigil.as_ref())
                    .is_some_and(|kept| kept.every == vigil.every && kept.charge == vigil.charge)
                {
                    return Ok(format!("{god}/{being}"));
                }
                let mut planner = self.planner.borrow_mut();
                planner.vigils.insert(format!("{god}/{being}"));
                planner.push(Rite::Consecrate {
                    god: god.clone(),
                    being: being.clone(),
                    vigil,
                });
                Ok(format!("{god}/{being}"))
            }
            "release" => {
                let (god, being) = self.address(&fields.need("being", verb)?)?;
                self.require_being(&god, &being)?;
                let mut planner = self.planner.borrow_mut();
                planner.vigils.remove(&format!("{god}/{being}"));
                planner.push(Rite::Release {
                    god: god.clone(),
                    being: being.clone(),
                });
                Ok(format!("{god}/{being}"))
            }
            "banish" => {
                let (god, being) = self.address(&fields.need("being", verb)?)?;
                self.require_being(&god, &being)?;
                self.planner.borrow_mut().push(Rite::Banish {
                    god: god.clone(),
                    being: being.clone(),
                });
                Ok(format!("{god}/{being}"))
            }
            "resume" => {
                let (god, being) = self.address(&fields.need("being", verb)?)?;
                self.require_being(&god, &being)?;
                self.planner.borrow_mut().push(Rite::Resume {
                    god: god.clone(),
                    being: being.clone(),
                });
                Ok(format!("{god}/{being}"))
            }
            "erase" => {
                let (god, being) = self.address(&fields.need("being", verb)?)?;
                self.require_being(&god, &being)?;
                self.planner.borrow_mut().push(Rite::Erase {
                    god: god.clone(),
                    being: being.clone(),
                });
                Ok(format!("{god}/{being}"))
            }
            "attune" => {
                let model = fields.need("model", verb)?;
                let target = fields.get("being");
                let (god, being) = if target.trim().is_empty() || target.trim() == "." {
                    (self.default_god(), "0".to_string())
                } else {
                    self.address(&target)?
                };
                if god.is_empty() {
                    return Err("name the Archon or Angel to ensoul".into());
                }
                // A name of the God itself, or an empty being after "god/",
                // is the God: its agent 0.
                let being = if being.is_empty() {
                    "0".to_string()
                } else {
                    being
                };
                if being != "0" {
                    self.require_being(&god, &being)?;
                }
                self.planner.borrow_mut().push(Rite::Attune {
                    god: god.clone(),
                    being: being.clone(),
                    model,
                });
                Ok(format!("{god}/{being}"))
            }
            "unmake" => {
                let selector = fields.get("god");
                let god = if selector.trim().is_empty() {
                    self.officiant.god.clone()
                } else if selector.trim().starts_with("name:") {
                    selector.trim().to_string()
                } else {
                    self.officiant
                        .cosmos
                        .god(&selector, &self.officiant.universe)
                        .map(|found| found.id.clone())?
                };
                if god.is_empty() {
                    return Err("name the Archon to dethrone".into());
                }
                self.planner
                    .borrow_mut()
                    .push(Rite::Unmake { god: god.clone() });
                Ok(god)
            }
            "forget" => {
                let universe = self.universe_named(&fields.get("universe"))?;
                self.planner.borrow_mut().push(Rite::Forget {
                    universe: universe.clone(),
                });
                Ok(universe)
            }
            "inscribe" => {
                let god = match fields.get("god") {
                    named if !named.trim().is_empty() => self.address(&named)?.0,
                    _ => self.default_god(),
                };
                if god.is_empty() {
                    return Err("a program is inscribed in an Archon; this mystery has none — cast it from an Archon, or inside (in-archon ...)".into());
                }
                let source = fields.need("source", verb)?;
                rebis_lang::parse(&source)
                    .map_err(|error| format!("the inscribed program is not Rebis: {error}"))?;
                // An untitled program is titled for what it does.
                let title = match fields.get("title") {
                    t if !t.trim().is_empty() => t,
                    _ => title_from_text(&fields.get("explanation")),
                };
                self.planner.borrow_mut().push(Rite::Inscribe {
                    god,
                    title: title.clone(),
                    explanation: fields.get("explanation"),
                    source,
                });
                Ok(title)
            }
            "found" => {
                let universe = self.universe_named(&fields.get("universe"))?;
                // An unnamed founding names its God: the Universe grows one and
                // the name is the answer the ritual reads back. An empty name
                // means the same thing — it is how a genesis asks for a fresh
                // name every time a rule fires, where a written name would
                // repeat forever.
                let name = match fields.get("name") {
                    n if !n.trim().is_empty() => n,
                    _ => naming::god_for(&fields.get("objective")),
                };
                // An empty objective is a God woken with nothing to do — the
                // state a fresh workspace is already in, and what a
                // materialised world writes when the God it carries was
                // founded before it was given a purpose.
                let objective = fields.get("objective");
                // Converges, like every other rite: a God of this name already
                // living in that universe is charged, not duplicated. This is
                // the one rite whose effect is a whole workspace, so it is the
                // one whose duplication cannot be undone by hand — and the one
                // a genesis fires on a tick. A gate that stays open (`crowded`
                // while the Coordinator it founded is itself busy, `recurs`
                // over a motif that never decays) would otherwise grow a fresh
                // God every tick, in every window holding the universe open,
                // each of them evaluating the same genesis again.
                if let Some(existing) = self.god_named(&universe, &name) {
                    let mut planner = self.planner.borrow_mut();
                    planner.beings.entry(existing.clone()).or_default();
                    // A God the rite is scoped to counts as founded by this
                    // program too, so the rites below it — written inside an
                    // `in-god`, or plain — address it by name and delivery
                    // resolves them once it is on disk. Without this, a
                    // converged second pass finds the God on disk, plans no
                    // founding, and leaves the household below addressing a
                    // name nothing answers to.
                    if !planner
                        .founded
                        .iter()
                        .any(|founded| founded.eq_ignore_ascii_case(name.trim()))
                    {
                        planner.founded.push(name.clone());
                    }
                    // The God is named back and nothing is pushed. Its
                    // objective is a standing purpose, given once when it was
                    // founded; re-charging it on every tick would be a model
                    // call per tick forever, and every charge writes a fact —
                    // feeding the very chronicle a gate like `recurs` reads, so
                    // the rule that fires keeps itself open. A genesis whose
                    // gate stays satisfied now costs nothing per tick, which is
                    // what its own documentation promises.
                    drop(objective);
                    return Ok(existing);
                }
                let mut planner = self.planner.borrow_mut();
                // Recorded as a God this plan is founding, so the rites below
                // it can address it by name — which is how `(pantheon ...)`
                // reaches the God `(invoke ...)` made. A `found` that answered
                // with an address nothing resolved made the two spellings of
                // the same intention behave differently.
                planner.founded.push(name.clone());
                planner.beings.entry(format!("name:{name}")).or_default();
                planner.push(Rite::Found {
                    universe,
                    name: name.clone(),
                    objective,
                    by: self.officiant.by.clone(),
                });
                Ok(format!("name:{name}"))
            }
            "decree" => {
                // A law without a name takes the first words of its text — a
                // law is read by name in every repeal and listing, so "the one
                // about tests" has to resolve to something a person typed.
                let name = match fields.get("name") {
                    n if !n.trim().is_empty() => n,
                    _ => title_from_text(&fields.need("text", verb)?),
                };
                let text = fields.get("text");
                if text.trim().is_empty() {
                    return Err("the decree rite needs a text".into());
                }
                let scope = fields.get("scope");
                // `ordain`: a law for one God's beings alone — the God in
                // scope, which may be one this same ritual founds: delivery
                // gives it its id once the host has made it.
                let god = if scope.trim() == "god" {
                    let god = match fields.get("god") {
                        named if !named.trim().is_empty() => self.address(&named)?.0,
                        _ => self.default_god(),
                    };
                    if god.is_empty() {
                        return Err(format!(
                            "{name:?} is a Fate for one Archon, and this mystery names none; cast it from that Archon or inside (in-archon ...), or decree it for the whole Aeon"
                        ));
                    }
                    god
                } else {
                    String::new()
                };
                let targets: Vec<String> = match scope.trim() {
                    "all" => self
                        .officiant
                        .registry
                        .all()
                        .into_iter()
                        .map(|universe| universe.id)
                        .collect(),
                    "god" | "universe" | "" | "." | "here" => {
                        vec![self.officiant.universe.id.clone()]
                    }
                    other => vec![self.universe_named(other)?],
                };
                let mut planner = self.planner.borrow_mut();
                for universe in targets {
                    planner.laws.insert(name.clone());
                    // The same law, already in force here, is no change.
                    if universe == self.officiant.universe.id
                        && law::read(&self.officiant.universe).iter().any(|kept| {
                            kept.name == name && kept.text.trim() == text.trim() && kept.god == god
                        })
                    {
                        continue;
                    }
                    planner.push(Rite::Decree {
                        universe: universe.clone(),
                        law: Law::new(&name, &text, &universe).for_god(&god),
                    });
                }
                Ok(name)
            }
            "repeal" => {
                let name = fields.need("name", verb)?;
                let universe = &self.officiant.universe;
                // Refused at plan time, not at apply time: a law that arrives
                // through a bond is not this universe's to repeal, and a plan
                // that cannot be applied is not a plan.
                let decreed_here = law::read(universe).iter().any(|law| law.name == name)
                    || self.planner.borrow().rites.iter().any(|rite| {
                        matches!(rite, Rite::Decree { universe: at, law } if *at == universe.id && law.name == name)
                    });
                if !decreed_here {
                    return Err(
                        match law::in_force(self.officiant.registry, universe)
                            .into_iter()
                            .find(|law| law.name == name)
                        {
                            Some(inherited) => format!(
                                "Fate {name:?} flows here from {}; repeal it there, or sever the syzygy",
                                inherited.universe
                            ),
                            None => format!("{} has no Fate called {name:?}", universe.name),
                        },
                    );
                }
                let mut planner = self.planner.borrow_mut();
                planner.laws.remove(&name);
                planner.push(Rite::Repeal {
                    universe: self.officiant.universe.id.clone(),
                    name: name.clone(),
                });
                Ok(name)
            }
            "grant" | "withhold" => {
                // Hint shots, at the scope a law would take: the universe the
                // ritual is cast from, one God (the one in scope, even one this
                // ritual founds), every universe, or one named.
                let scope = fields.get("scope");
                let god = if scope.trim() == "god" {
                    let god = match fields.get("god") {
                        named if !named.trim().is_empty() => self.address(&named)?.0,
                        _ => self.default_god(),
                    };
                    if god.is_empty() {
                        return Err(
                            "Sophia for one Archon needs that Archon: cast from it or inside (in-archon ...)"
                                .into(),
                        );
                    }
                    god
                } else {
                    String::new()
                };
                let targets: Vec<String> = match scope.trim() {
                    "all" => self
                        .officiant
                        .registry
                        .all()
                        .into_iter()
                        .map(|universe| universe.id)
                        .collect(),
                    "god" | "universe" | "" | "." | "here" => {
                        vec![self.officiant.universe.id.clone()]
                    }
                    other => vec![self.universe_named(other)?],
                };
                if verb == "withhold" {
                    let mut planner = self.planner.borrow_mut();
                    for universe in targets {
                        planner.push(Rite::Withhold {
                            universe,
                            god: god.clone(),
                        });
                    }
                    return Ok("withheld".into());
                }
                let shots = usize::try_from(fields.number("shots", 0)).unwrap_or(usize::MAX);
                let every = usize::try_from(fields.number("every", 20)).unwrap_or(usize::MAX);
                let grant =
                    crate::hints::Grant::new(shots, every, &fields.get("oracle"))?.for_god(&god);
                let described = grant.describe();
                let mut planner = self.planner.borrow_mut();
                for universe in targets {
                    if universe == self.officiant.universe.id
                        && crate::hints::read(&self.officiant.universe)
                            .iter()
                            .any(|kept| {
                                kept.god == grant.god
                                    && kept.shots == grant.shots
                                    && kept.every == grant.every
                                    && kept.oracle == grant.oracle
                            })
                    {
                        continue;
                    }
                    planner.push(Rite::Grant {
                        universe,
                        grant: grant.clone(),
                    });
                }
                Ok(described)
            }
            "proclaim" => {
                let text = fields.need("text", verb)?;
                self.planner.borrow_mut().push(Rite::Proclaim {
                    universe: self.officiant.universe.id.clone(),
                    text,
                });
                Ok("proclaimed".into())
            }
            "remember" => {
                // A fact nobody named is recorded under its own words, which is
                // what the fold reads; an empty subject would be a fact about
                // no one.
                let subject = match fields.get("subject") {
                    s if !s.trim().is_empty() => s,
                    _ => title_from_text(&fields.get("text")),
                };
                let verb_of = fields.need("verb", verb)?;
                // The same fact, word for word, is already remembered: a
                // declared world that notes why a watcher exists notes it once,
                // not on every `up`.
                let (object, text) = (fields.get("object"), fields.get("text"));
                let known = Chronicle::open(&self.officiant.universe)
                    .recent(4096)
                    .iter()
                    .any(|fact| {
                        fact.subject == subject.trim()
                            && fact.verb == verb_of.trim()
                            && fact.object == object.trim()
                            && fact.text.trim() == text.trim()
                    });
                if known {
                    return Ok(subject);
                }
                self.planner.borrow_mut().push(Rite::Remember {
                    universe: self.officiant.universe.id.clone(),
                    subject: subject.clone(),
                    verb: verb_of,
                    object: fields.get("object"),
                    text: fields.get("text"),
                });
                Ok(subject)
            }
            // An imaginary plane: answered by its address, which is what
            // `in-plane` and `wake` take. Converges on the name, here and in
            // what this mystery already opened.
            "plane" => {
                let name = fields.get("name").trim().to_string();
                let id = crate::plane::Plane::id_of(&name)?;
                if let Some(here) = crate::plane::here() {
                    if here.depth() >= crate::plane::MAX_DEPTH {
                        return Err(format!(
                            "planes nest {} deep and no further",
                            crate::plane::MAX_DEPTH
                        ));
                    }
                }
                let exists = crate::plane::Plane::find(&id).is_ok();
                let mut planner = self.planner.borrow_mut();
                if !planner.universes.insert(format!("plane:{id}")) || exists {
                    return Ok(id);
                }
                let blank = !fields.get("blank").trim().is_empty();
                planner.push(Rite::Plane {
                    name,
                    mirror: fields.get("mirror").trim().to_string(),
                    blank,
                });
                Ok(id)
            }
            // The small, grown into a world of its own: one part's pattern,
            // read from the Logos, unfolded alone into a blank plane.
            "unfold-pattern" => {
                let name = fields.need("name", verb)?;
                let path = fields.need("path", verb)?;
                let id = crate::plane::Plane::id_of(&name)?;
                let logos = crate::logos::speak(
                    "this Pleroma",
                    self.officiant.registry,
                    self.officiant.cosmos,
                    &crate::host::running(),
                );
                let source = crate::logos::pattern_of(&logos, &path).ok_or_else(|| {
                    format!("this Pleroma holds no part {path:?} — an Aeon, or \"Aeon/Archon\"")
                })?;
                let mut planner = self.planner.borrow_mut();
                if planner.universes.insert(format!("plane:{id}"))
                    && crate::plane::Plane::find(&id).is_err()
                {
                    planner.push(Rite::Plane {
                        name: name.clone(),
                        mirror: String::new(),
                        blank: true,
                    });
                }
                planner.push(Rite::InPlane {
                    plane: id.clone(),
                    source,
                });
                Ok(id)
            }
            // The generators, as patterns of the world they generate.
            "demiurge" => {
                let mut planner = self.planner.borrow_mut();
                if planner.universes.insert("demiurge".into()) {
                    planner.push(Rite::Demiurge);
                }
                Ok("turning".into())
            }
            "abraxas-every" => {
                let every: u64 =
                    fields.need("every", verb)?.trim().parse().map_err(|_| {
                        "abraxas-every takes seconds, as text: \"3600\"".to_string()
                    })?;
                if every < 10 {
                    return Err("Abraxas repeats every 10 seconds at the most".into());
                }
                let task = fields.need("task", verb)?.trim().to_string();
                let mut planner = self.planner.borrow_mut();
                if planner
                    .universes
                    .insert(format!("abraxas-every:{every}:{task}"))
                {
                    planner.push(Rite::AbraxasEvery {
                        every,
                        task: task.clone(),
                    });
                }
                Ok(task)
            }
            "abraxas-watch" => {
                let every: u64 = fields
                    .need("every", verb)?
                    .trim()
                    .parse()
                    .map_err(|_| "abraxas-watch takes seconds, as text: \"120\"".to_string())?;
                if every < 10 {
                    return Err("Abraxas repeats every 10 seconds at the most".into());
                }
                let hours: u64 = fields.need("hours", verb)?.trim().parse().map_err(|_| {
                    "abraxas-watch takes its limit in hours, as text: \"12\"".to_string()
                })?;
                if !(1..=168).contains(&hours) {
                    return Err(
                        "a watch lasts from 1 to 168 hours; work with no end is (abraxas-every …)"
                            .into(),
                    );
                }
                let task = fields.need("task", verb)?.trim().to_string();
                let mut planner = self.planner.borrow_mut();
                if planner
                    .universes
                    .insert(format!("abraxas-watch:{every}:{task}"))
                {
                    planner.push(Rite::AbraxasWatch {
                        every,
                        lasting: hours * 3600,
                        task: task.clone(),
                    });
                }
                Ok(task)
            }
            // Time. A clock is named by the part of the chain it belongs to;
            // the rites bend it, converging on what it already is.
            "clock" => Ok(self.clock(&fields.get("kind"), &fields.get("of"))?.key()),
            "dilate" | "freeze" | "thaw" | "leap" => {
                let scope = crate::time::Scope::parse(&fields.need("clock", verb)?)?;
                let change = crate::time::Change::parse(
                    verb,
                    &fields.get(if verb == "dilate" { "rate" } else { "seconds" }),
                )?;
                // However high the caster, it bends time only as far as the
                // chain allows where this is cast; a being's own depth is
                // judged again when it casts (see `dominion::admit`).
                crate::time::Window::at(crate::time::plane_depth()).admits(&change)?;
                let chain = self.time_chain(&scope);
                let mut planner = self.planner.borrow_mut();
                let clock = planner.time.clock(&scope).cloned().unwrap_or_default();
                let changes = match &change {
                    crate::time::Change::Dilate(rate) => clock.rate() != *rate,
                    crate::time::Change::Freeze => !clock.frozen(),
                    crate::time::Change::Thaw => clock.frozen(),
                    crate::time::Change::Leap(_) => true,
                };
                if changes {
                    planner.time.alter(&chain, &change, crate::stamp());
                    planner.push(Rite::Tempo {
                        scope: scope.clone(),
                        change,
                    });
                }
                Ok(scope.key())
            }
            "time-of" => {
                let scope = crate::time::Scope::parse(&fields.need("clock", verb)?)?;
                let wall = crate::stamp();
                let planner = self.planner.borrow();
                let reading = planner.time.reading(&self.time_chain(&scope), wall);
                Ok(match fields.get("ask").trim() {
                    "rate" => crate::time::label(reading.rate),
                    "lead" => reading.lead(wall).to_string(),
                    "frozen" => yes(reading.frozen()),
                    "bent" => yes(planner
                        .time
                        .clock(&scope)
                        .is_some_and(|clock| !clock.plain())),
                    other => {
                        return Err(format!(
                            "time-of answers rate, lead, frozen or bent, not {other:?}"
                        ))
                    }
                })
            }
            // The generating act, once per mystery: it speaks the whole.
            "breathe" => {
                let mut planner = self.planner.borrow_mut();
                if planner.universes.insert("breathe".into()) {
                    planner.push(Rite::Breathe);
                }
                Ok("breathed".into())
            }
            // A mystery cast inside a plane. Its source is carried as written
            // and planned by the plane's own planner when it lands, against
            // the plane's Pleroma; here it only has to be Rebis.
            "in-plane" => {
                let plane = crate::plane::Plane::id_of(&fields.need("plane", verb)?)?;
                let body = fields.need("body", verb)?;
                let body = body.trim();
                let source = body.strip_prefix(['\'', '`']).unwrap_or(body).to_string();
                rebis_lang::parse(&source)
                    .map_err(|error| format!("in-plane: not a mystery: {error}"))?;
                // Planned apart here, for the language alone: a type or arity
                // error is refused now, while the mystery can still be repaired,
                // not inside the plane after the turn is over. A refusal about
                // the world is let through — the body may name what only exists
                // in the plane.
                if let (Err(why), _) = self.subplan(&source) {
                    if [
                        "arity mismatch",
                        "type mismatch",
                        "undefined macro",
                        "not Rebis",
                    ]
                    .iter()
                    .any(|kind| why.contains(kind))
                    {
                        return Err(format!("in-plane: {why}"));
                    }
                }
                let known = crate::plane::Plane::find(&plane).is_ok()
                    || self
                        .planner
                        .borrow()
                        .universes
                        .contains(&format!("plane:{plane}"));
                if !known {
                    return Err(format!(
                        "no imaginary plane {plane:?}: open it with (plane {plane:?}) first"
                    ));
                }
                self.planner.borrow_mut().push(Rite::InPlane {
                    plane: plane.clone(),
                    source,
                });
                Ok(plane)
            }
            "wake" => {
                let plane = crate::plane::Plane::id_of(&fields.need("plane", verb)?)?;
                let known = crate::plane::Plane::find(&plane).is_ok()
                    || self
                        .planner
                        .borrow()
                        .universes
                        .contains(&format!("plane:{plane}"));
                if known {
                    self.planner.borrow_mut().push(Rite::Wake {
                        plane: plane.clone(),
                    });
                }
                Ok(plane)
            }
            "pleroma" => {
                let name = fields.get("name").trim().to_string();
                if name.is_empty() {
                    return Err("a new Pleroma needs a name".into());
                }
                // Converges: a Pleroma the catalogue already holds is not
                // brought forth again, and nor is one this mystery already made.
                let exists = crate::multiverse::Catalog::around(&self.officiant.registry.root)
                    .ok()
                    .is_some_and(|(catalog, _)| {
                        catalog
                            .all()
                            .iter()
                            .any(|m| m.name.eq_ignore_ascii_case(&name))
                    });
                let mut planner = self.planner.borrow_mut();
                if exists
                    || !planner
                        .universes
                        .insert(format!("pleroma:{}", name.to_lowercase()))
                {
                    return Ok(name);
                }
                planner.push(Rite::Pleroma { name: name.clone() });
                Ok(name)
            }
            "create" => {
                // Without a purpose, give the new work area a plain role name.
                let name = match fields.get("name") {
                    n if !n.trim().is_empty() => n,
                    _ => naming::universe(),
                };
                let id = Registry::slug(&name);
                let mut planner = self.planner.borrow_mut();
                if !planner.universes.insert(id.clone()) {
                    // Converges: a universe that already exists is not made twice.
                    return Ok(id);
                }
                planner.push(Rite::Create { name });
                Ok(id)
            }
            "bond" => {
                let from = self.universe_named(&fields.need("from", verb)?)?;
                let to = self.universe_named(&fields.need("to", verb)?)?;
                let flows = crate::universes::Flow::parse_set(&fields.get("flows"))?;
                self.planner.borrow_mut().push(Rite::Bond {
                    from,
                    to: to.clone(),
                    flows: flows.iter().map(|flow| flow.label().to_string()).collect(),
                });
                Ok(to)
            }
            "unbond" => {
                let from = self.universe_named(&fields.need("from", verb)?)?;
                let to = self.universe_named(&fields.need("to", verb)?)?;
                self.planner.borrow_mut().push(Rite::Unbond {
                    from,
                    to: to.clone(),
                });
                Ok(to)
            }
            "place" => {
                let god = fields.need("god", verb)?;
                let universe = self.universe_named(&fields.need("universe", verb)?)?;
                let god = self
                    .officiant
                    .cosmos
                    .god(&god, &self.officiant.universe)
                    .map(|found| found.id.clone())
                    .unwrap_or(god);
                self.planner.borrow_mut().push(Rite::Place {
                    god: god.clone(),
                    universe,
                });
                Ok(god)
            }
            "dissolve" => {
                let universe = self.universe_named(&fields.need("universe", verb)?)?;
                // Silence about the Gods means the careful answer: they keep
                // their workspaces. `(dissolve where "unmake")` is the same
                // removal taken one step further, and it is a rite a person
                // has to write on purpose.
                let gods = crate::universes::Gods::parse(&fields.get("gods"));
                self.planner.borrow_mut().push(Rite::Dissolve {
                    universe: universe.clone(),
                    gods,
                });
                Ok(universe)
            }
            "exists" => {
                let address = fields.need("being", verb)?;
                Ok(match self.address(&address) {
                    Ok((god, being)) => yes(self.exists(&god, &being)),
                    Err(_) => yes(false),
                })
            }
            // The chronicle, read back mechanically: the object of the newest
            // fact whose subject/verb (and, when given, object) match. No
            // model fires. `default` answers when nothing matches, so a being
            // with no enrolment reads as "unranked" without a branch.
            "recall" => {
                let subject = fields.get("subject").trim().to_string();
                let verb_of = fields.need("verb", verb)?;
                let object = fields.get("object").trim().to_string();
                let default = fields.get("default");
                let fact = Chronicle::open(&self.officiant.universe)
                    .recent(4096)
                    .into_iter()
                    .find(|fact| {
                        (subject.is_empty() || fact.subject == subject)
                            && fact.verb == verb_of
                            && (object.is_empty() || fact.object == object)
                    });
                Ok(fact.map(|fact| fact.object).unwrap_or(default))
            }
            // The standing gate, mechanical: 1 when `being`'s rank sits at or
            // above `floor` in the ladder the chronicle declares (the newest
            // `ranks-in-order` fact, lowest first) and its group matches, 0
            // otherwise — including when nothing is enrolled or no ladder is
            // declared. No default trust.
            "clearance" => {
                let being = fields.need("being", verb)?;
                let floor = fields.get("floor").trim().to_string();
                let group = fields.get("group").trim().to_string();
                let facts = Chronicle::open(&self.officiant.universe).recent(4096);
                let rank_of = |facts: &[Fact], who: &str| {
                    facts
                        .iter()
                        .rev()
                        .find(|fact| fact.subject == who && fact.verb == "is-of-rank")
                        .map(|fact| fact.object.clone())
                        .unwrap_or_else(|| "unranked".into())
                };
                let group_of = |facts: &[Fact], who: &str| {
                    facts
                        .iter()
                        .rev()
                        .find(|fact| fact.subject == who && fact.verb == "belongs-to")
                        .map(|fact| fact.object.clone())
                        .unwrap_or_else(|| "ungrouped".into())
                };
                let ladder: Vec<String> = facts
                    .iter()
                    .rev()
                    .find(|fact| fact.subject == "ranks" && fact.verb == "in-order")
                    .map(|fact| fact.object.split_whitespace().map(String::from).collect())
                    .unwrap_or_default();
                let rank = rank_of(&facts, &being);
                let gate = match ladder.iter().position(|step| *step == floor) {
                    Some(low) => match ladder.iter().position(|step| *step == rank) {
                        Some(at) => at >= low,
                        None => false,
                    },
                    None => false,
                };
                Ok(yes(gate && group_of(&facts, &being) == group))
            }
            "vigilant" => {
                let address = fields.need("being", verb)?;
                Ok(match self.address(&address) {
                    Ok((god, being)) => yes(self
                        .planner
                        .borrow()
                        .vigils
                        .contains(&format!("{god}/{being}"))),
                    Err(_) => yes(false),
                })
            }
            "linked" => {
                let (god, a) = self.address(&fields.need("a", verb)?)?;
                let (other, b) = self.address(&fields.need("b", verb)?)?;
                if god != other {
                    return Ok(yes(false));
                }
                let planned = self.planner.borrow().rites.iter().any(|rite| {
                    matches!(rite, Rite::Bind { god: at, a: x, b: y }
                        if *at == god && ((x == &a && y == &b) || (x == &b && y == &a)))
                });
                let on_disk = match (self.on_disk(&god, &a), self.on_disk(&god, &b)) {
                    (Some(x), Some(y)) => self
                        .officiant
                        .cosmos
                        .gods
                        .iter()
                        .find(|candidate| candidate.id == god)
                        .is_some_and(|candidate| {
                            candidate.links.contains(&(x.id.min(y.id), x.id.max(y.id)))
                        }),
                    _ => false,
                };
                Ok(yes(planned || on_disk))
            }
            "lawful" => Ok(yes(self
                .planner
                .borrow()
                .laws
                .contains(&fields.need("name", verb)?))),
            "sense" => self.sense(&fields.need("of", verb)?, &fields.get("than")),
            other => Err(format!(
                "unknown rite {other:?}; the Pleroma's rites are in `kaos pleroma guide`"
            )),
        }
    }

    /// The gates a genesis is written from: counts over what actually exists.
    fn sense(&self, of: &str, than: &str) -> Result<String, String> {
        let than: u64 = than.trim().parse().unwrap_or(0);
        let gods = self.officiant.cosmos.in_universe(&self.officiant.universe);
        let founding = self
            .planner
            .borrow()
            .rites
            .iter()
            .filter(|rite| matches!(rite, Rite::Found { .. }))
            .count();
        Ok(match of.trim() {
            "godless" | "archonless" => yes(gods.is_empty() && founding == 0),
            // Both read the plan as well as the disk: a ritual that has just
            // summoned five beings is crowded by them, and one that has just
            // decreed a law is not lawless, before either is applied.
            "crowded" => {
                let planned = self
                    .planner
                    .borrow()
                    .rites
                    .iter()
                    .filter(|rite| matches!(rite, Rite::Invoke { .. }))
                    .count();
                yes((gods.iter().map(|god| god.active()).sum::<usize>() + planned) as u64 > than)
            }
            "lawless" | "fateless" => yes(self.planner.borrow().laws.len() as u64 <= than),
            "quiet" => {
                let last = Chronicle::open(&self.officiant.universe)
                    .recent(1)
                    .first()
                    .map(|fact| fact.at)
                    .unwrap_or(0);
                yes(crate::stamp().saturating_sub(last) / 1000 >= than.max(1))
            }
            motif if motif.starts_with("recurs:") => {
                let mut parts = motif.splitn(3, ':');
                parts.next();
                let verb = parts.next().unwrap_or_default().to_string();
                let object = parts.next().unwrap_or_default().to_string();
                let memory = self.officiant.memory();
                let count = memory
                    .motifs
                    .get(&(verb, object))
                    .copied()
                    .unwrap_or_default() as u64;
                yes(count >= than.max(1))
            }
            other => {
                return Err(format!(
                    "unknown sense {other:?}; senses are archonless, crowded, fateless, quiet, recurs:<verb>:<object>"
                ))
            }
        })
    }
}

/// The items of a woven list of quoted rituals — `('(a) '(b))` — each as
/// source. What `choose` reads its alternatives from.
fn quoted_items(text: &str) -> Vec<String> {
    let Ok(expr) = rebis_lang::parse(text.trim()) else {
        return Vec::new();
    };
    let items = match expr {
        rebis_lang::Expr::Program(items) | rebis_lang::Expr::Compose(items) => items,
        other => vec![other],
    };
    items
        .iter()
        .map(|item| match item {
            rebis_lang::Expr::Quote(inner) => rebis_lang::format(inner),
            other => rebis_lang::format(other),
        })
        .collect()
}

/// Whether a prompt is a name — "Ledger", "Build Warden", "a1b2/Scribe" —
/// rather than a request: one short line of at most three words, with no
/// sentence punctuation. "just ask a model" is a request, and is refused.
fn name_like(prompt: &str) -> bool {
    let text = prompt.trim();
    !text.is_empty()
        && text.len() <= 48
        && !text.contains('\n')
        && !text.contains(OPEN)
        && text.split_whitespace().count() <= 3
        && !text.ends_with(['.', '?', '!', ':', ';', ','])
}

/// Whether a woven list — `()`, `("A" "B")` or nothing at all — has no items.
fn empty_list(text: &str) -> bool {
    let text = text.trim();
    text.is_empty() || text == "()" || text == "'()"
}

fn yes(value: bool) -> String {
    if value { "1" } else { "0" }.to_string()
}

/// A name for a thing whose name is its text: the first few words of the
/// first line, slug-cased. A law decreed without a name is repealed by the
/// words it opens with, so those words have to be a name a person can type.
fn title_from_text(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    let words: Vec<String> = line
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .take(3)
        .map(str::to_lowercase)
        .collect();
    if words.is_empty() {
        "unnamed".into()
    } else {
        words.join("-")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cosmos::Cosmos;

    fn scratch(name: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("kaos-ritual-{name}-{}", crate::stamp()));
        std::fs::create_dir_all(path.join("store")).unwrap();
        path
    }

    #[test]
    fn live_images_reuse_checks_and_refresh_edited_ritual_modules() {
        let (root, registry, universe) = world("live-image", &[("God", 0)]);
        let cosmos = Cosmos::read_in(&root.join("store"), &registry);
        let officiant = Officiant {
            registry: &registry,
            cosmos: &cosmos,
            universe: universe.clone(),
            god: "a1b2".into(),
            by: "test".into(),
        };
        crate::library::save(
            &universe,
            "shared",
            r#"(~ probe () (emanate "Ana" "first objective"))"#,
        )
        .unwrap();
        let source = "((# rituals/shared) (probe))";
        let first = plan(source, &officiant).unwrap();
        let image = image_for(&universe);
        let stats = image.stats();
        let warm = plan(source, &officiant).unwrap();
        assert_eq!(first.describe(), warm.describe());
        assert_eq!(image.stats().modules_compiled, stats.modules_compiled);
        assert!(image.stats().checks_reused > stats.checks_reused);
        crate::library::save(
            &universe,
            "shared",
            r#"(~ probe () (emanate "Bo" "revised objective, freshly compiled"))"#,
        )
        .unwrap();
        let edited = plan(source, &officiant).unwrap();
        assert!(edited.describe().contains("Bo"), "{}", edited.describe());
        assert!(image.stats().modules_compiled > stats.modules_compiled);
        assert!(std::sync::Arc::ptr_eq(&image, &image_for(&universe)));
        let (other_root, _, other) = world("live-image-other", &[("God", 0)]);
        assert!(!std::sync::Arc::ptr_eq(&image, &image_for(&other)));
        std::fs::remove_dir_all(root).unwrap();
        std::fs::remove_dir_all(other_root).unwrap();
    }

    /// A God on disk, exactly as the visual workspace writes one.
    fn write_god(store: &std::path::Path, id: &str, beings: &[(&str, u64)]) {
        let agents: Vec<Value> = beings
            .iter()
            .map(|(name, id)| json!({"id":id,"name":name,"role":if *id==0 {"manager"} else {"worker"},
                "manager":if *id==0 {Value::Null} else {json!(0)},"status":"idle","task":"","queue":[]}))
            .collect();
        let root = store.join(id);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("workspace.json"),
            json!({"version":1,"cwd":"/tmp","agents":agents}).to_string(),
        )
        .unwrap();
        std::fs::write(root.join("meta.json"), json!({"name":id}).to_string()).unwrap();
    }

    fn world(name: &str, beings: &[(&str, u64)]) -> (std::path::PathBuf, Registry, Universe) {
        let root = scratch(name);
        let store = root.join("store");
        write_god(&store, "a1b2", beings);
        let mut registry = Registry::open_in(&root.join(".universe")).unwrap();
        let universe = registry.create("test", "Test").unwrap();
        registry.place("a1b2", &universe).unwrap();
        (root, registry, universe)
    }

    fn kinds(casting: &Casting) -> Vec<String> {
        casting
            .rites
            .iter()
            .map(|rite| {
                rite.saved()["rite"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string()
            })
            .collect()
    }

    /// A mystery can bring forth a whole Pleroma, once: the same name twice
    /// in one mystery is one rite, and a name the catalogue already holds is
    /// none.
    #[test]
    fn a_mystery_brings_forth_a_pleroma_once() {
        let (root, registry, universe) = world("pleroma-rite", &[("God", 0)]);
        let cosmos = Cosmos::read_in(&root.join("store"), &registry);
        let officiant = Officiant {
            registry: &registry,
            cosmos: &cosmos,
            universe,
            god: "a1b2".into(),
            by: "test".into(),
        };
        let casting = plan(
            "((new-pleroma \"Showcase\") (new-pleroma \"Showcase\") (aeon \"Forge\"))",
            &officiant,
        )
        .unwrap();
        assert_eq!(
            kinds(&casting),
            ["pleroma", "create"],
            "{}",
            casting.describe()
        );
        assert!(casting
            .describe()
            .contains("bring forth the Pleroma \"Showcase\""));
        let (mut catalog, _) = crate::multiverse::Catalog::around(&registry.root).unwrap();
        catalog.create("Showcase").unwrap();
        let again = plan("((new-pleroma \"Showcase\"))", &officiant).unwrap();
        assert!(again.rites.is_empty(), "it converges: {}", again.describe());
        let refused = plan("((new-pleroma \"\"))", &officiant).unwrap_err();
        assert!(refused.contains("needs a name"), "{refused}");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_ritual_plans_whole_households_without_firing_a_model() {
        let (root, registry, universe) = world("households", &[("God", 0)]);
        let cosmos = Cosmos::read_in(&root.join("store"), &registry);
        let officiant = Officiant {
            registry: &registry,
            cosmos: &cosmos,
            universe: universe.clone(),
            god: "a1b2".into(),
            by: "test".into(),
        };
        let casting = plan(
            "((constitution)\n (in-archon (pantheon \"Ledger\" \"Make billing trustworthy.\")\n   (guardian \"Warden\" \"900\" \"tested\" \"Ship tests.\")))",
            &officiant,
        )
        .unwrap();
        let kinds = kinds(&casting);
        assert_eq!(
            kinds.iter().filter(|k| *k == "found").count(),
            1,
            "{}",
            casting.describe()
        );
        assert_eq!(
            kinds.iter().filter(|k| *k == "invoke").count(),
            4,
            "three aspects and the warden"
        );
        assert_eq!(
            kinds.iter().filter(|k| *k == "decree").count(),
            5,
            "four constitutional laws and the guardian's"
        );
        assert!(kinds.contains(&"consecrate".to_string()));
        // Everything the pantheon planned belongs to the God it founded, and
        // so does the warden written inside it.
        assert!(
            casting.rites.iter().all(|rite| match rite {
                Rite::Invoke { god, .. } => god == "name:Ledger",
                _ => true,
            }),
            "{}",
            casting.describe()
        );
        assert!(!casting.destructive());
        let restored = Casting::restored(&casting.saved()).unwrap();
        assert_eq!(restored.rites, casting.rites);
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn rites_nest_as_typed_arguments_and_a_mismatch_is_refused_before_any_rite() {
        let (root, registry, universe) = world("typed", &[("God", 0)]);
        let cosmos = Cosmos::read_in(&root.join("store"), &registry);
        let officiant = Officiant {
            registry: &registry,
            cosmos: &cosmos,
            universe,
            god: "a1b2".into(),
            by: "test".into(),
        };
        let nested = plan(
            "((set-watch (emanate \"Warden\" \"Keep CI green.\") \"600\" \"Check CI.\"))",
            &officiant,
        )
        .unwrap();
        assert_eq!(
            kinds(&nested),
            ["invoke", "consecrate"],
            "inner first, then outer"
        );
        assert!(
            matches!(&nested.rites[1], Rite::Consecrate { being, god, .. } if being == "Warden" && god == "a1b2")
        );

        let mismatch = plan(
            "((set-watch (decree \"tested\" \"Ship tests.\") \"600\" \"Check.\"))",
            &officiant,
        )
        .unwrap_err();
        assert!(
            mismatch.contains("type mismatch") && mismatch.contains("Angel"),
            "{mismatch}"
        );
        // Removed aliases fail clearly rather than changing their meaning.
        let old = plan("((keep-watch \"Warden\" \"600\" \"Check.\"))", &officiant).unwrap_err();
        assert!(old.contains("undefined macro `keep-watch`"), "{old}");

        // `the` performs a rite argument once, however often it is used.
        let covenant = plan(
            "((covenant (emanate \"Lead\" \"Lead.\") (emanate \"Deputy\" \"Assist.\") \"Share on-call.\"))",
            &officiant,
        )
        .unwrap();
        assert_eq!(
            kinds(&covenant),
            ["invoke", "invoke", "charge", "charge", "bind"],
            "{}",
            covenant.describe()
        );

        // Recursion over names, and a gate that reads the plan.
        let team = plan("((choir \"Triage.\" \"Ana\" \"Bo\" \"Cy\") (once \"Ana\" (emanate \"Ana\" \"again\")))", &officiant).unwrap();
        assert_eq!(
            kinds(&team),
            ["invoke", "invoke", "invoke"],
            "{}",
            team.describe()
        );
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn plans_are_chosen_bounded_and_fenced() {
        let (root, registry, universe) = world("choose", &[("God", 0), ("Scout", 1)]);
        let cosmos = Cosmos::read_in(&root.join("store"), &registry);
        let officiant = Officiant {
            registry: &registry,
            cosmos: &cosmos,
            universe,
            god: "a1b2".into(),
            by: "test".into(),
        };
        let fewest = plan(
            "((choose-fewest '(pantheon \"Docs\" \"Keep the docs true.\") '(crew \"Docs\" \"Keep the docs true.\")))",
            &officiant,
        )
        .unwrap();
        assert_eq!(
            fewest.rites.len(),
            4,
            "the crew, not the pantheon: {}",
            fewest.describe()
        );
        let fallback = plan(
            "((first-that-plans '(command \"Nobody\" \"hi\") '(command \"Scout\" \"hi\")))",
            &officiant,
        )
        .unwrap();
        assert!(matches!(&fallback.rites[0], Rite::Charge { being, .. } if being == "Scout"));
        let safe = plan(
            "((first-reversible '(cast-down \"Scout\") '(command \"Scout\" \"Stand down.\")))",
            &officiant,
        )
        .unwrap();
        assert!(!safe.destructive());

        assert!(plan("((bounded \"4\" (crew \"Tiny\" \"small\")))", &officiant).is_ok());
        let over = plan("((bounded \"3\" (crew \"Tiny\" \"small\")))", &officiant).unwrap_err();
        assert!(over.contains("bounded to 3"), "{over}");
        let destructive = plan(
            "((reversibly ((command \"Scout\" \"Last task.\") (cast-down \"Scout\"))))",
            &officiant,
        )
        .unwrap_err();
        assert!(destructive.contains("reversible"), "{destructive}");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_test_plans_apart_and_judges_what_would_happen() {
        let (root, registry, universe) = world("tests", &[("God", 0)]);
        let cosmos = Cosmos::read_in(&root.join("store"), &registry);
        let officiant = Officiant {
            registry: &registry,
            cosmos: &cosmos,
            universe,
            god: String::new(),
            by: "test".into(),
        };
        let outcomes = test(
            "((# pleroma/test)\n\
              (test \"a crew\" '(crew \"Ledger\" \"x\") '((expect-rites \"found\" \"1\") (expect-at-most \"4\") (expect-reversible) (expect-being \"Builder\")))\n\
              (test \"wrong on purpose\" '(crew \"Ledger\" \"x\") '((expect-rites \"found\" \"2\") (expect-law \"nope\")))\n\
              (test \"a refusal\" '(yoke \"a1b2/God\" \"Nobody\") '((expect-refusal \"does not say which Archon\"))))",
            &officiant,
        )
        .unwrap();
        assert_eq!(outcomes.len(), 3);
        assert!(outcomes[0].passed(), "{:?}", outcomes[0]);
        assert!(!outcomes[1].passed());
        assert_eq!(outcomes[1].failures.len(), 2, "{:?}", outcomes[1].failures);
        assert!(
            outcomes[1].failures[0].contains("expected 2 found"),
            "{:?}",
            outcomes[1].failures
        );
        assert!(outcomes[2].passed(), "{:?}", outcomes[2]);
        // A test plans nothing into the program around it.
        assert!(plan(
            "((# pleroma/test) (test \"t\" '(crew \"A\" \"x\") '()))",
            &officiant
        )
        .unwrap()
        .rites
        .is_empty());
        std::fs::remove_dir_all(&root).ok();
    }

    /// The imaginary space: a `{ ... }` block in a mystery is a design note
    /// the planner reads and never casts — prose, a rite, even a question to
    /// a model plan to zero rites and are not refused.
    #[test]
    fn an_imaginary_block_plans_to_zero_rites() {
        let (root, registry, universe) = world("imaginary", &[("God", 0)]);
        let cosmos = Cosmos::read_in(&root.join("store"), &registry);
        let officiant = Officiant {
            registry: &registry,
            cosmos: &cosmos,
            universe,
            god: "a1b2".into(),
            by: "test".into(),
        };
        for block in [
            "{ \"speak to the shop about the fee schedule\" }",
            "{ (ask \"why should the champion change?\") }",
            "{ (crew \"Ledger\" \"Make billing honest.\") }",
            "((reveal \"before\") { (crew \"Ledger\" \"x\") (cast-down \"God\") })",
        ] {
            let casting =
                plan(block, &officiant).unwrap_or_else(|error| panic!("{block}: {error}"));
            let cast: Vec<String> = kinds(&casting)
                .into_iter()
                .filter(|kind| kind != "proclaim")
                .collect();
            assert!(cast.is_empty(), "{block} cast {cast:?}");
            assert!(
                kinds(&casting).len() <= 1,
                "only the reveal outside the block"
            );
        }
        assert!(
            !thinks("{ (ask \"why?\") }"),
            "a question in a block asks nothing"
        );
        assert!(
            thinks("((ask \"why?\") { \"a note\" })"),
            "outside the block it still thinks"
        );
        // A brace inside a string is text, not a block.
        assert!(thinks("(ask \"what is {x}?\")"));
        // A test whose whole mystery is a block expects no rites at all.
        let outcomes = test(
            "((# pleroma/test)\n\
              (test \"a block never executes\" '({ (crew \"Ledger\" \"x\") (ask \"why?\") }) '((expect-at-most \"0\"))))",
            &officiant,
        )
        .unwrap();
        assert!(outcomes[0].passed(), "{:?}", outcomes[0]);
        std::fs::remove_dir_all(&root).ok();
    }

    /// `(imagine mystery)` is the dry run: it plans the draft and reports the
    /// rites it would cast, and casts none of them.
    #[test]
    fn imagine_reports_the_rites_and_casts_nothing() {
        let (root, registry, universe) = world("imagine", &[("God", 0)]);
        let cosmos = Cosmos::read_in(&root.join("store"), &registry);
        let officiant = Officiant {
            registry: &registry,
            cosmos: &cosmos,
            universe,
            god: "a1b2".into(),
            by: "test".into(),
        };
        let (casting, report) = planned(
            "(imagine (crew \"Ledger\" \"Make billing honest.\"))",
            &officiant,
        )
        .unwrap();
        assert!(
            casting.rites.is_empty(),
            "imagine cast {:?}",
            kinds(&casting)
        );
        let report = report.unwrap_or_default();
        let drafted = plan("(crew \"Ledger\" \"Make billing honest.\")", &officiant).unwrap();
        assert!(
            report.contains(&format!("{} rite(s)", drafted.rites.len())),
            "{report}"
        );
        assert!(report.contains(&drafted.rites[0].describe()), "{report}");
        assert!(report.contains("nothing applied"), "{report}");
        // The quoted form reads the same.
        let (quoted, again) = planned(
            "(imagine '(crew \"Ledger\" \"Make billing honest.\"))",
            &officiant,
        )
        .unwrap();
        assert!(quoted.rites.is_empty());
        assert_eq!(again.unwrap_or_default(), report);
        // A refused draft is reported, not raised: the dry run is how you find out.
        let (_, refused) = planned("(imagine (yoke \"a1b2/God\" \"Nobody\"))", &officiant).unwrap();
        assert!(refused.unwrap_or_default().contains("refused"));
        // In a test: the draft is reported while the applied count stays zero.
        let outcomes = test(
            "((# pleroma/test)\n\
              (test \"imagine casts nothing\" '(imagine (crew \"Ledger\" \"x\")) '((expect-at-most \"0\"))))",
            &officiant,
        )
        .unwrap();
        assert!(outcomes[0].passed(), "{:?}", outcomes[0]);
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn planning_is_total_transactional_and_refuses_to_fire_a_model() {
        let (root, registry, universe) = world("refusal", &[("God", 0), ("Scribe", 1)]);
        let cosmos = Cosmos::read_in(&root.join("store"), &registry);
        let officiant = Officiant {
            registry: &registry,
            cosmos: &cosmos,
            universe: universe.clone(),
            god: "a1b2".into(),
            by: "test".into(),
        };

        let error = plan("\"Write me a nice ritual.\"", &officiant).unwrap_err();
        assert!(error.contains("fires no models"), "{error}");
        assert!(
            plan("((command \"Nobody\" \"hi\"))", &officiant)
                .unwrap_err()
                .contains("Nobody"),
            "a rite addressed to nobody is refused before anything is applied"
        );
        assert!(
            plan(
                "((emanate \"Nobody\" \"work\") (command \"Nobody\" \"hi\"))",
                &officiant
            )
            .is_ok(),
            "unless this same ritual summons it first"
        );
        assert!(
            plan(
                "((emanate-under \"Nobody\" \"Docker\" \"work\"))",
                &officiant
            )
            .unwrap_err()
            .contains("Nobody"),
            "a lord nothing answers to is refused at planning, not by the God"
        );
        let under_god = plan("((emanate-under \"a1b2\" \"Docker\" \"work\"))", &officiant).unwrap();
        assert!(
            matches!(&under_god.rites[0], Rite::Invoke { under, .. } if under.is_empty()),
            "naming the God as lord puts the being directly under it"
        );
        let resumed = plan("((raise \"Scribe\"))", &officiant).unwrap();
        assert!(matches!(&resumed.rites[0], Rite::Resume { being, .. } if being == "Scribe"));
        assert!(plan("((raise \"Nobody\"))", &officiant)
            .unwrap_err()
            .contains("Nobody"));

        // `ordain` binds the God in scope — including one this ritual founds.
        let ordained = plan("((ordain \"quiet\" \"Report only failures.\"))", &officiant).unwrap();
        assert!(matches!(&ordained.rites[0], Rite::Decree { law, .. } if law.god == "a1b2"));
        let founded = plan(
            "((in-archon (enthrone \"Fresh\" \"x\") (ordain \"quiet\" \"Report only failures.\")))",
            &officiant,
        )
        .unwrap();
        assert!(
            matches!(&founded.rites[1], Rite::Decree { law, .. } if law.god == "name:Fresh"),
            "{}",
            founded.describe()
        );
        assert!(plan("((repeal \"never-decreed\"))", &officiant)
            .unwrap_err()
            .contains("no Fate"));
        assert!(plan("((decree \"x\" \"y\") (repeal \"x\"))", &officiant).is_ok());

        let granted = plan(
            "((grant-sophia \"3\" \"20\") (grant-sophia-from \"2\" \"9\" \"openrouter:oracle\") (bestow-sophia \"5\" \"8\") (withhold-archon-sophia))",
            &officiant,
        )
        .unwrap();
        assert_eq!(granted.rites.len(), 4, "{}", granted.describe());
        assert!(matches!(&granted.rites[0], Rite::Grant { grant, .. }
            if grant.shots == 3 && grant.every == 20 && grant.god.is_empty() && grant.oracle.is_empty()));
        assert!(matches!(&granted.rites[2], Rite::Grant { grant, .. } if grant.god == "a1b2"));
        assert!(matches!(&granted.rites[3], Rite::Withhold { god, .. } if god == "a1b2"));
        assert!(plan("((grant-sophia \"0\" \"20\"))", &officiant).is_err());

        let razing = plan(
            "((annihilate \"Scribe\") (dethrone \"a1b2\") (forget \".\"))",
            &officiant,
        )
        .unwrap();
        assert_eq!(razing.rites.len(), 3, "{}", razing.describe());
        assert!(razing.destructive());
        assert!(plan("((annihilate \"Nobody\"))", &officiant).is_err());

        let attuned = plan(
            "((ensoul \"Scribe\" \"claude:opus\") (ensoul \".\" \"ollama:qwen3\"))",
            &officiant,
        )
        .unwrap();
        assert!(
            matches!(&attuned.rites[0], Rite::Attune { being, model, .. } if being == "Scribe" && model == "claude:opus")
        );
        assert!(matches!(&attuned.rites[1], Rite::Attune { being, .. } if being == "0"));
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn omitted_names_describe_work_and_can_be_addressed_later_in_the_plan() {
        let (root, registry, universe) = world("purpose-names", &[("God", 0)]);
        let cosmos = Cosmos::read_in(&root.join("store"), &registry);
        let officiant = Officiant {
            registry: &registry,
            cosmos: &cosmos,
            universe,
            god: "a1b2".into(),
            by: "test".into(),
        };
        let casting = plan(
            r#"((in-archon (enthrone "" "Coordinate software delivery")
            (= worker (emanate "" "Review API changes") (command worker "Begin"))))"#,
            &officiant,
        )
        .unwrap();
        let Rite::Found {
            name, objective, ..
        } = &casting.rites[0]
        else {
            panic!("{}", casting.describe());
        };
        assert!(name.starts_with("Coordinate software delivery-"));
        assert_eq!(objective, "Coordinate software delivery");
        let Rite::Invoke { name, .. } = &casting.rites[1] else {
            panic!("{}", casting.describe());
        };
        assert!(name.starts_with("Review API changes-"));
        assert!(name_like(name));
        assert!(matches!(&casting.rites[2], Rite::Charge { being, .. } if being == name));
        let named = plan(r#"((emanate "Hermes" "Review API changes"))"#, &officiant).unwrap();
        assert!(matches!(&named.rites[0], Rite::Invoke { name, .. } if name == "Hermes"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_name_is_itself_and_a_sentence_is_a_model_call() {
        for name in [
            "Ledger",
            "Build Warden",
            "a1b2/Scribe",
            "INC-42",
            "name:Ledger",
        ] {
            assert!(name_like(name), "{name}");
        }
        for request in [
            "just ask a model",
            "Write me a nice ritual.",
            "What should happen next?",
            "Line one\nline two",
        ] {
            assert!(!name_like(request), "{request}");
        }
    }

    #[test]
    fn a_rite_that_changes_nothing_plans_nothing() {
        let (root, registry, universe) = world("noop", &[("God", 0)]);
        let store = root.join("store");
        // A being with a task and a watch, a law, a link: all already so.
        std::fs::write(
            store.join("a1b2/workspace.json"),
            json!({"version":1,"cwd":"/tmp","agents":[
                {"id":0,"name":"God","role":"manager","manager":null,"status":"idle","task":"","queue":[]},
                {"id":1,"name":"Builder","role":"worker","manager":0,"status":"idle","task":"Build.","queue":[],
                 "vigil":{"every":600,"charge":"Check.","last":0}},
                {"id":2,"name":"Reviewer","role":"worker","manager":0,"status":"idle","task":"Review.","queue":[]}],
              "network":{"links":[[1,2]]}}).to_string(),
        )
        .unwrap();
        law::decree(&universe, &Law::new("tested", "Ship tests.", &universe.id)).unwrap();
        let cosmos = Cosmos::read_in(&store, &registry);
        let officiant = Officiant {
            registry: &registry,
            cosmos: &cosmos,
            universe,
            god: "a1b2".into(),
            by: "test".into(),
        };
        let same = plan(
            "((emanate \"Builder\" \"Build.\") (set-watch \"Builder\" \"600\" \"Check.\") (yoke \"Builder\" \"Reviewer\") (decree \"tested\" \"Ship tests.\"))",
            &officiant,
        )
        .unwrap();
        assert!(
            same.rites.is_empty(),
            "nothing drifted: {}",
            same.describe()
        );
        let drifted = plan(
            "((emanate \"Builder\" \"Build faster.\") (decree \"tested\" \"Ship more tests.\"))",
            &officiant,
        )
        .unwrap();
        assert_eq!(drifted.rites.len(), 2, "{}", drifted.describe());
        std::fs::remove_dir_all(&root).ok();
    }

    /// The one rite whose effect is a whole workspace converges on a name like
    /// every other one, because a gate that stays open fires again: a genesis
    /// ticked by every window holding the universe open, every two minutes,
    /// forever. A hundred Gods named Coordinator is what that looks like.
    #[test]
    fn found_gods_converge_on_a_name_so_a_repeated_ritual_builds_one_god() {
        let root = scratch("converge");
        let store = root.join("store");
        let mut registry = Registry::open_in(&root.join(".universe")).unwrap();
        let books = registry.create("books", "Books").unwrap();
        write_god(&store, "a1b2", &[("God", 0)]);
        std::fs::write(
            store.join("a1b2").join("meta.json"),
            json!({"name":"Coordinator"}).to_string(),
        )
        .unwrap();
        registry.place("a1b2", &books).unwrap();
        let cosmos = Cosmos::read_in(&store, &registry);
        let officiant = Officiant {
            registry: &registry,
            cosmos: &cosmos,
            universe: books.clone(),
            god: String::new(),
            by: "genesis".into(),
        };

        let rite =
            "((# pleroma/core) (enthrone \"Coordinator\" \"Collapse the duplicated work.\"))";
        // A God of that name already lives here: nothing is founded, and
        // nothing is charged either — its objective was given when it was made.
        let again = plan(rite, &officiant).unwrap();
        assert!(again.rites.is_empty(), "{}", again.describe());

        // The same rite where no such God exists is a whole God.
        let sandbox = registry.create("sandbox", "Sandbox").unwrap();
        let cosmos = Cosmos::read_in(&store, &registry);
        let elsewhere = Officiant {
            universe: sandbox,
            cosmos: &cosmos,
            god: String::new(),
            by: "genesis".into(),
            registry: &registry,
        };
        let fresh = plan(
            "((# pleroma/core) (enthrone \"Coordinator\" \"Collapse the duplicated work.\"))",
            &elsewhere,
        )
        .unwrap();
        assert!(
            matches!(&fresh.rites[0], Rite::Found { name, .. } if name == "Coordinator"),
            "{}",
            fresh.describe()
        );

        // And a ritual that founds a God and then works on it still reaches it,
        // whether it is written twice in one plan or addressed by its name.
        let twice = plan(
            "((# pleroma/core) (enthrone \"Ledger\" \"Keep the books.\") (enthrone \"Ledger\" \"Keep the books.\") (emanate-under \"Ledger\" \"Clerk\" \"Write it down\"))",
            &elsewhere,
        )
        .unwrap();
        assert_eq!(
            twice
                .rites
                .iter()
                .filter(|rite| matches!(rite, Rite::Found { .. }))
                .count(),
            1,
            "{}",
            twice.describe()
        );
        assert!(
            matches!(&twice.rites[1], Rite::Invoke { god, name, .. } if god == "name:Ledger" && name == "Clerk")
        );
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_genesis_founds_a_god_only_when_the_universe_senses_one_is_missing() {
        let root = scratch("genesis");
        let store = root.join("store");
        let mut registry = Registry::open_in(&root.join(".universe")).unwrap();
        let empty = registry.create("empty", "Empty").unwrap();
        let cosmos = Cosmos::read_in(&store, &registry);
        let officiant = Officiant {
            registry: &registry,
            cosmos: &cosmos,
            universe: empty.clone(),
            god: String::new(),
            by: "genesis".into(),
        };
        let source = "((# pleroma/emanation) (seeded-aeon))";
        let casting = plan(source, &officiant).unwrap();
        assert_eq!(
            casting.rites.len(),
            2,
            "godless and quiet both fire: {}",
            casting.describe()
        );
        assert!(casting
            .rites
            .iter()
            .all(|rite| matches!(rite, Rite::Found { .. })));

        // With a God in it, the godless rule closes and costs nothing.
        write_god(&store, "beef", &[("God", 0)]);
        registry.place("beef", &empty).unwrap();
        let cosmos = Cosmos::read_in(&store, &registry);
        let officiant = Officiant {
            registry: &registry,
            cosmos: &cosmos,
            universe: empty.clone(),
            god: "beef".into(),
            by: "genesis".into(),
        };
        let casting = plan(source, &officiant).unwrap();
        assert_eq!(casting.rites.len(), 1);
        // A fact silences the quiet rule too, leaving a genesis that does nothing.
        Chronicle::open(&empty)
            .remember(&crate::Fact::new(&empty.id, "God", "did", "work", ""))
            .unwrap();
        assert!(plan(source, &officiant).unwrap().rites.is_empty());
        std::fs::remove_dir_all(&root).ok();
    }
}
