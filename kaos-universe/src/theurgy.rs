//! The mind a mystery thinks with when it is enacted: a real model, one
//! question at a time. See `library/theurgy.rebis` for the rites that reach
//! it and [`crate::ritual::enact`] for how an enactment is run.

use std::time::Duration;

use crate::ritual::Mind;

/// What every question a mystery asks is framed by: a short, exact answer,
/// because it is going to be spliced into a seal or read as a verdict.
const SYSTEM: &str = "You are answering one question inside a Pleroma mystery — a program that shapes a system of AI agents. Your answer is used directly: as an agent's task, a name, a piece of text, or a verdict. Answer exactly what is asked, briefly, with no preamble, no quotes and no commentary.";

/// A provider model as a mind. A `/` around a call routes that call to its
/// own model; everything else goes to [`ModelMind::model`].
pub struct ModelMind {
    pub model: String,
    pub timeout: Duration,
}

impl ModelMind {
    /// The mind enactments use unless told otherwise: `KAOS_THEURGY_MODEL`,
    /// else the configured default model.
    #[must_use]
    pub fn configured() -> Self {
        let model = kaos_core::config::setting("KAOS_THEURGY_MODEL")
            .unwrap_or_else(kaos_agent::provider::global_model);
        Self {
            model,
            timeout: Duration::from_secs(180),
        }
    }
}

impl Mind for ModelMind {
    fn ask(&self, prompt: &str, model: Option<&str>) -> Result<String, String> {
        let spec = kaos_agent::provider::Spec::parse(model.unwrap_or(&self.model));
        let answer = spec.complete(SYSTEM, prompt, self.timeout)?;
        let answer = kaos_core::chat::clean_chat_reply(&answer);
        if answer.trim().is_empty() {
            return Err("the mind answered nothing".into());
        }
        Ok(answer)
    }
}

/// A being animated by a program performs it on `charge`: the program runs
/// with `model` as its mind, what it decided is cast into its God's universe
/// like any plan, and the value it ended on is its answer. The one place a
/// performance happens, for the background host and the window alike.
///
/// # Errors
///
/// The performance's refusal, or a registry that cannot be opened.
pub fn perform_being(
    cosmos: &crate::cosmos::Cosmos,
    universe: &crate::universes::Universe,
    god_id: &str,
    being: &str,
    program: &str,
    charge: &str,
    model: &str,
) -> Result<(String, Vec<crate::ritual::Asked>), String> {
    let registry_root = universe
        .root
        .parent()
        .map(std::path::Path::to_path_buf)
        .unwrap_or_else(|| universe.root.clone());
    let mut registry = crate::universes::Registry::open_in(&registry_root)?;
    // A program that has evolved is performed as it now is.
    let current = god_root_of(cosmos, god_id)
        .and_then(|root| evolved(&root, being))
        .map(|evolved| evolved.program);
    let program = current.as_deref().unwrap_or(program);
    let performance = kaos_agent::inference::in_scope(&registry_root, || {
        let officiant = crate::ritual::Officiant {
            registry: &registry,
            cosmos,
            universe: universe.clone(),
            god: god_id.to_string(),
            by: being.to_string(),
        };
        crate::ritual::perform(
            program,
            charge,
            &officiant,
            std::rc::Rc::new(ModelMind {
                model: model.to_string(),
                timeout: Duration::from_secs(300),
            }),
            crate::ritual::ASKS,
        )
    })?;
    record(cosmos, god_id, being, charge, &performance);
    let mut answer = performance.said.clone();
    if !performance.casting.rites.is_empty() {
        let mut host = crate::delivery::Queue {
            cosmos,
            universe: universe.clone(),
        };
        let outcome = crate::delivery::apply(&mut registry, &performance.casting, &mut host);
        answer.push_str(&format!("\n\n(performed: {})", outcome.summary()));
    }
    Ok((answer, performance.asked))
}

/// `kaos perform --universe-root DIR --god ID --model M --program FILE`, the
/// charge on standard input: one performance, its answer printed. How the
/// window runs a program Angel's turn, as a process like any other turn.
///
/// # Errors
///
/// Missing flags, an unreadable program or world, or the performance's refusal.
pub fn perform_command(args: &[String]) -> Result<String, String> {
    let flag = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|at| args.get(at + 1))
            .cloned()
            .ok_or_else(|| format!("kaos perform needs {name}"))
    };
    let universe_root = std::path::PathBuf::from(flag("--universe-root")?);
    let god = flag("--god")?;
    let model = flag("--model")?;
    let program = std::fs::read_to_string(flag("--program")?)
        .map_err(|error| format!("could not read the program: {error}"))?;
    let mut charge = String::new();
    std::io::Read::read_to_string(&mut std::io::stdin(), &mut charge)
        .map_err(|error| error.to_string())?;
    let registry_root = universe_root
        .parent()
        .ok_or("the universe has no registry above it")?;
    let registry = crate::universes::Registry::open_in(registry_root)?;
    let id = universe_root
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("the universe directory has no name")?;
    let universe = registry.resolve(id)?;
    let cosmos = crate::cosmos::Cosmos::read_in(&crate::god_store_of(&registry.root), &registry);
    let being = args
        .iter()
        .position(|a| a == "--being")
        .and_then(|at| args.get(at + 1))
        .cloned()
        .unwrap_or_else(|| "program".into());
    let (answer, asked) = perform_being(
        &cosmos,
        &universe,
        &god,
        &being,
        &program,
        charge.trim(),
        &model,
    )?;
    // What the program asked and heard, folded above its answer: how it
    // decided, for anyone reading the turn.
    let mut out = String::new();
    if !asked.is_empty() {
        out.push_str(&kaos_core::fold::open(&format!(
            "performance · {} question{}",
            asked.len(),
            if asked.len() == 1 { "" } else { "s" }
        )));
        out.push('\n');
        for question in &asked {
            out.push_str(&format!(
                "? {}\n→ {}\n",
                question.prompt.replace('\n', " "),
                question.answer.replace('\n', " ")
            ));
        }
        out.push_str(&kaos_core::fold::close());
        out.push('\n');
    }
    out.push_str(&answer);
    Ok(out)
}

/// How many performances a being keeps, newest last.
const KEPT: usize = 20;

/// Where a being's performances are kept: beside its God, one line each.
#[must_use]
pub fn performances_of(god_root: &std::path::Path, being: &str) -> std::path::PathBuf {
    let file: String = being
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    god_root.join("performances").join(format!("{file}.jsonl"))
}

/// Keep what a performance did — the charge, every question and answer in
/// the order asked, the rites it decided, what it said — so the map can show
/// the path it took through its program.
fn record(
    cosmos: &crate::cosmos::Cosmos,
    god_id: &str,
    being: &str,
    charge: &str,
    performance: &crate::ritual::Performance,
) {
    let Some(god) = cosmos.gods.iter().find(|god| god.id == god_id) else {
        return;
    };
    let path = performances_of(&god.root, being);
    let line = serde_json::json!({
        "at": crate::stamp(),
        "charge": charge,
        "said": performance.said,
        "asked": performance.asked.iter().map(|asked| serde_json::json!({
            "prompt": asked.prompt, "answer": asked.answer, "model": asked.model,
        })).collect::<Vec<_>>(),
        "rites": performance.casting.rites.iter().map(crate::Rite::describe).collect::<Vec<_>>(),
    });
    let mut lines: Vec<String> = std::fs::read_to_string(&path)
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect();
    lines.push(line.to_string());
    let from = lines.len().saturating_sub(KEPT);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(&path, lines[from..].join("\n") + "\n");
}

/// A being's latest performance, as recorded.
#[must_use]
pub fn latest(god_root: &std::path::Path, being: &str) -> Option<serde_json::Value> {
    let text = std::fs::read_to_string(performances_of(god_root, being)).ok()?;
    text.lines()
        .rev()
        .find_map(|line| serde_json::from_str(line).ok())
}

/// How long a genesis that thinks waits between enactments, unless
/// `KAOS_GENESIS_THINK_EVERY_S` says otherwise: an hour. A genesis that only
/// reads the Pleroma is cheap and asked every slow tick; one that asks a model
/// spends on every evaluation, so it is asked far more rarely.
pub const THINK_EVERY: Duration = Duration::from_secs(3600);

/// The interval between a thinking genesis's enactments; zero means it never
/// thinks on its own.
#[must_use]
pub fn think_every() -> Duration {
    kaos_core::config::setting("KAOS_GENESIS_THINK_EVERY_S")
        .and_then(|value| value.parse::<u64>().ok())
        .map_or(THINK_EVERY, Duration::from_secs)
}

/// Where a universe keeps the moment its genesis last thought. On disk, not in
/// a process, so a window and a background host holding the same universe
/// share one budget rather than each spending their own.
#[must_use]
pub fn thought_stamp(universe: &crate::universes::Universe) -> std::path::PathBuf {
    universe.root.join("genesis.thought")
}

/// What a universe's genesis decides this tick, or `None` when it is not due
/// to decide anything.
///
/// A genesis that only reads the Pleroma is planned, as it always was. One
/// that thinks — `(judge …)` on whether the universe needs another God,
/// `(writ …)` for what that God should do — is enacted with the configured
/// mind, and at most once per [`think_every`]: the stamp is claimed before the
/// mind is asked, so a failing model is not retried every tick and two hosts
/// never spend twice for one interval. What it asked stands at the head of the
/// casting's steps, as it does for any enactment.
///
/// # Errors
///
/// The genesis's own refusal: it does not parse, or it spent its budget.
pub fn genesis(
    source: &str,
    officiant: &crate::ritual::Officiant,
) -> Result<Option<crate::ritual::Casting>, String> {
    genesis_with(source, officiant, think_every(), || {
        std::rc::Rc::new(ModelMind::configured())
    })
}

/// [`genesis`] with its interval and mind given, which is what a test holds
/// fixed.
///
/// # Errors
///
/// As [`genesis`].
pub fn genesis_with(
    source: &str,
    officiant: &crate::ritual::Officiant,
    every: Duration,
    mind: impl FnOnce() -> std::rc::Rc<dyn Mind>,
) -> Result<Option<crate::ritual::Casting>, String> {
    if !crate::ritual::thinks(source) {
        return crate::ritual::plan(source, officiant).map(Some);
    }
    if every.is_zero() {
        return Ok(None);
    }
    let stamp = thought_stamp(&officiant.universe);
    let fresh = std::fs::metadata(&stamp)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|at| at.elapsed().ok())
        .is_some_and(|age| age < every);
    if fresh {
        return Ok(None);
    }
    std::fs::write(&stamp, crate::stamp().to_string())
        .map_err(|error| format!("cannot mark the genesis as thought: {error}"))?;
    let enacted = crate::ritual::enact(source, officiant, mind(), crate::ritual::ASKS)?;
    let mut casting = enacted.casting;
    let thought = enacted
        .asked
        .into_iter()
        .map(|asked| (format!("asked · {}", asked.prompt), asked.answer));
    casting.steps.splice(0..0, thought);
    Ok(Some(casting))
}

fn god_root_of(cosmos: &crate::cosmos::Cosmos, god_id: &str) -> Option<std::path::PathBuf> {
    cosmos
        .gods
        .iter()
        .find(|god| god.id == god_id)
        .map(|god| god.root.clone())
}

// ── evolution ───────────────────────────────────────────────────────────

/// A program Angel's program as it has evolved: which generation it is, and
/// its text. The first generation is the program it was animated with, which
/// is kept on the being itself; an evolved one is kept beside its God.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Evolved {
    pub generation: u64,
    pub program: String,
}

/// Where a being's evolution is kept: `evolution/<being>.jsonl`, one line per
/// generation, newest last.
#[must_use]
pub fn lineage_of(god_root: &std::path::Path, being: &str) -> std::path::PathBuf {
    let performances = performances_of(god_root, being);
    let file = performances
        .file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_default();
    god_root.join("evolution").join(file)
}

/// Every generation a being's program has evolved through, oldest first:
/// `{generation, at, program, reason, from}`.
#[must_use]
pub fn lineage(god_root: &std::path::Path, being: &str) -> Vec<serde_json::Value> {
    std::fs::read_to_string(lineage_of(god_root, being))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

/// The program a being performs now, when it has evolved past the one it was
/// animated with.
#[must_use]
pub fn evolved(god_root: &std::path::Path, being: &str) -> Option<Evolved> {
    let last = lineage(god_root, being).pop()?;
    Some(Evolved {
        generation: last["generation"].as_u64()?,
        program: last["program"].as_str()?.to_string(),
    })
}

/// How long a program Angel waits between evolutions, unless
/// `KAOS_EVOLVE_EVERY_S` says otherwise: six hours. Each evolution is one
/// model call and happens only after the program has performed since the last
/// one, so a quiet Angel costs nothing.
pub const EVOLVE_EVERY: Duration = Duration::from_secs(6 * 3600);

/// The interval between evolutions; zero means programs never evolve.
#[must_use]
pub fn evolve_every() -> Duration {
    kaos_core::config::setting("KAOS_EVOLVE_EVERY_S")
        .and_then(|value| value.parse::<u64>().ok())
        .map_or(EVOLVE_EVERY, Duration::from_secs)
}

/// What the mind is shown about the language when it rewrites a program.
const REBIS: &str = "Rebis is a Lisp for programs that think. `\"text\"` is a prompt: performed, it asks the Angel's model and answers its reply. `(-> a b c)` runs stages in order, each receiving the previous answer. `(= name value body)` binds. `($ a b ...)` weaves text. `(% flag then otherwise)` branches — both branches must answer the same type. `(&)` is the charge the Angel was given. `(judge q)` is a 1/0 verdict from a model, `(ask q)` a model's words, `([vote] a b c)` a majority, `(emanate name task)` brings forth a helper Angel. Destructive rites are refused.";

/// The mind a candidate program is rehearsed with before it may replace the
/// one that works: agreeable and free, so a rehearsal proves the program
/// parses, type-checks and runs to an answer without spending anything.
struct Rehearsal;

impl Mind for Rehearsal {
    fn ask(&self, prompt: &str, _model: Option<&str>) -> Result<String, String> {
        Ok(if prompt.contains("1 for yes") {
            "1".into()
        } else {
            "A plain answer.".into()
        })
    }
}

/// What an evolution did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Evolution {
    /// Not due: too soon, nothing performed since, or evolution is off.
    Resting,
    /// A new generation was adopted.
    Adopted { generation: u64, reason: String },
    /// The mind's rewrite failed its rehearsal and the program is unchanged.
    Rejected(String),
}

/// A program Angel's program evolves: the mind reads the program and its
/// recent performances and rewrites it, and the rewrite replaces it only if
/// it passes a rehearsal — it parses, type-checks and performs the last
/// charge to an answer with a free mind, destroying nothing. Otherwise the
/// program is unchanged and the refusal is the answer. At most once per
/// [`evolve_every`], and only when the being has performed since it last
/// evolved.
///
/// # Errors
///
/// When the mind cannot be reached or the lineage cannot be written.
pub fn evolve(
    cosmos: &crate::cosmos::Cosmos,
    registry: &crate::universes::Registry,
    universe: &crate::universes::Universe,
    god: &crate::cosmos::God,
    being: &crate::cosmos::Being,
    mind: &dyn Mind,
    every: Duration,
) -> Result<Evolution, String> {
    if every.is_zero() || being.role != "program" {
        return Ok(Evolution::Resting);
    }
    let lineage_path = lineage_of(&god.root, &being.name);
    let performed = std::fs::read_to_string(performances_of(&god.root, &being.name))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .collect::<Vec<_>>();
    let last_evolved = lineage(&god.root, &being.name)
        .last()
        .and_then(|l| l["at"].as_u64())
        .unwrap_or(0);
    let since: Vec<&serde_json::Value> = performed
        .iter()
        .filter(|p| p["at"].as_u64().unwrap_or(0) > last_evolved)
        .collect();
    if since.is_empty() {
        return Ok(Evolution::Resting);
    }
    let due = std::fs::metadata(&lineage_path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|at| at.elapsed().ok())
        .is_none_or(|age| age >= every);
    if !due {
        return Ok(Evolution::Resting);
    }
    let current = evolved(&god.root, &being.name);
    let generation = current.as_ref().map_or(1, |c| c.generation);
    let program = current.map_or_else(|| being.task.clone(), |c| c.program);
    let mut record = String::new();
    for p in since.iter().rev().take(5).rev() {
        record.push_str(&format!(
            "- charge: {}\n",
            p["charge"].as_str().unwrap_or_default()
        ));
        for asked in p["asked"].as_array().into_iter().flatten() {
            record.push_str(&format!(
                "  asked: {}\n  heard: {}\n",
                asked["prompt"]
                    .as_str()
                    .unwrap_or_default()
                    .replace('\n', " "),
                asked["answer"]
                    .as_str()
                    .unwrap_or_default()
                    .replace('\n', " ")
            ));
        }
        record.push_str(&format!(
            "  said: {}\n",
            p["said"].as_str().unwrap_or_default().replace('\n', " ")
        ));
    }
    let prompt = format!(
        "{REBIS}\n\nThe Angel {name} is animated by this Rebis program:\n\n{program}\n\nIts standing work, as the program was first written, is its job. Here is how it performed lately:\n\n{record}\nRewrite the program so it does its job better on charges like these: sharper prompts, a gate where it guessed, a check where it was wrong. Keep what works. Answer with two parts exactly: first one line starting `WHY:` saying what you changed, then the whole new program and nothing else.",
        name = being.name,
    );
    let answer = mind.ask(&prompt, None)?;
    let (reason, candidate) = split_rewrite(&answer);
    let adopt = |candidate: &str| -> Result<(), String> {
        rebis_lang::parse(candidate).map_err(|e| format!("not Rebis: {e}"))?;
        if candidate.trim() == program.trim() {
            return Err("the rewrite changed nothing".into());
        }
        let charge = since
            .last()
            .and_then(|p| p["charge"].as_str())
            .unwrap_or("a charge");
        let officiant = crate::ritual::Officiant {
            registry,
            cosmos,
            universe: universe.clone(),
            god: god.id.clone(),
            by: being.name.clone(),
        };
        crate::ritual::perform(
            candidate,
            charge,
            &officiant,
            std::rc::Rc::new(Rehearsal),
            crate::ritual::ASKS,
        )
        .map(|_| ())
        .map_err(|e| format!("its rehearsal failed: {e}"))
    };
    // The attempt is stamped either way, so a rewrite that keeps failing is
    // not asked for again every tick.
    let mut lines: Vec<String> = std::fs::read_to_string(&lineage_path)
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect();
    if let Some(dir) = lineage_path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    match adopt(&candidate) {
        Ok(()) => {
            if lines.is_empty() {
                // The first generation, so the lineage can be read whole.
                lines.push(
                    serde_json::json!({"generation":1,"at":0,"program":program,"reason":"as animated"})
                        .to_string(),
                );
            }
            let next = generation + 1;
            lines.push(
                serde_json::json!({"generation":next,"at":crate::stamp(),"program":candidate,"reason":reason})
                    .to_string(),
            );
            crate::atomic_write(&lineage_path, &(lines.join("\n") + "\n"))?;
            Ok(Evolution::Adopted {
                generation: next,
                reason,
            })
        }
        Err(why) => {
            // Touch the lineage so the interval holds; an empty file is a
            // lineage of none.
            crate::atomic_write(
                &lineage_path,
                &(lines.join("\n") + if lines.is_empty() { "" } else { "\n" }),
            )?;
            Ok(Evolution::Rejected(why))
        }
    }
}

/// `WHY: …` then the program, with any code fence taken off.
fn split_rewrite(answer: &str) -> (String, String) {
    let mut reason = String::new();
    let mut body = Vec::new();
    for line in answer.lines() {
        let trimmed = line.trim();
        if reason.is_empty() && trimmed.to_ascii_uppercase().starts_with("WHY:") {
            reason = trimmed[4..].trim().to_string();
        } else if !trimmed.starts_with("```") {
            body.push(line);
        }
    }
    (
        if reason.is_empty() {
            "rewritten".into()
        } else {
            reason
        },
        body.join("\n").trim().to_string(),
    )
}

#[cfg(test)]
mod evolution_tests {
    use super::*;

    #[test]
    fn a_rewrite_is_split_into_its_reason_and_program() {
        let (why, program) =
            split_rewrite("WHY: gate on bugs\n```rebis\n(% (judge \"x\") \"a\" \"b\")\n```");
        assert_eq!(why, "gate on bugs");
        assert_eq!(program, "(% (judge \"x\") \"a\" \"b\")");
    }
}
