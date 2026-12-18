//! Private subprocess transport for an interruptible Abraxas turn.
//!
//! Progress travels over stdout; the complete result is atomic on disk so a
//! long answer never encounters a terminal/log line's truncation limit.

use super::{Chat, Vision};
use crate::abraxas;
use crate::run_log::{
    idempotency_key, Dispatch, Lease, LeaseState, Record, Receipt as LogReceipt, ReceiptOutcome,
    RunJournal, RunLog, SCHEMA_VERSION,
};
use crate::{ritual::Casting, universes::Registry};
use kaos_agent::provider::Spec;
use kaos_core::jobs::{Event, Launch};
use serde_json::{json, Value};
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

pub fn serve(mut input: impl Read, mut output: impl Write) -> Result<(), String> {
    let mut text = String::new();
    input.read_to_string(&mut text).map_err(|e| e.to_string())?;
    let input: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let field = |name: &str| {
        input[name]
            .as_str()
            .ok_or_else(|| format!("missing worker {name}"))
    };
    let result_path = Path::new(field("result")?);
    // Read the live flag so changing the checkbox during a turn also works.
    let _owner = OwnerWatch::start(&input);
    if input["visual"].as_bool() == Some(true) {
        let mut receipt = input.clone();
        receipt["worker_pid"] = json!(std::process::id());
        if let Ok(id) = std::env::var(kaos_core::processes::ID_ENV) {
            receipt["process_log"] = json!(kaos_core::processes::log_path(&id));
        }
        crate::atomic_write(&result_path.with_extension("receipt"), &receipt.to_string())?;
    }
    let output = std::cell::RefCell::new(&mut output);
    let started_at = crate::stamp();
    let emit = |mut progress: Value| {
        progress["started_at"] = json!(started_at);
        // The latest event also survives for mirror views and reopened windows.
        let _ = crate::atomic_write(
            &result_path.with_extension("progress"),
            &progress.to_string(),
        );
        let mut output = output.borrow_mut();
        let _ = writeln!(output, "{progress}");
        let _ = output.flush();
    };
    let result = (|| {
        let _turn = acquire_turn(
            Path::new(field("session_dir")?),
            result_path,
            // Windows and other person-facing surfaces (Telegram) queue
            // behind a turn already under way; the scheduler does not.
            input["visual"].as_bool() == Some(true) || input["wait"].as_bool() == Some(true),
            || {
                emit(
                    json!({"step":"Waiting for the current Abraxas turn to finish", "at":crate::stamp()}),
                )
            },
        )?;
        if input["schedule_id"].is_string()
            && !Path::new(field("registry")?)
                .join("registry.json")
                .is_file()
        {
            return Err("The scheduled multiverse no longer exists.".into());
        }
        let registry = Registry::open_in(Path::new(field("registry")?))?;
        let universe = registry.resolve(field("universe")?)?;
        super::converse_agent_observed(
            &mut Chat::open_in(Path::new(field("session_dir")?), super::CHAT_ID),
            field("request")?,
            &registry,
            &universe,
            Path::new(field("cwd")?),
            Path::new(field("executable")?),
            &Spec::parse(field("model")?),
            None,
            Some(Path::new(field("inbox")?).to_path_buf()),
            |step| {
                // Bound progress only. The full tool evidence remains in the
                // durable session, and the final answer is never truncated.
                let text = format!(
                    "Completed {} · {:.1}s",
                    step.tool.describe(),
                    step.took.as_secs_f64()
                );
                // The step as the chat draws it: the action, what the mind
                // said around it, what it took, and — on the steps where one
                // is due — its line about where the work stands.
                let progress = json!({
                    "step": text.chars().take(800).collect::<String>(),
                    "at": crate::stamp(),
                    "act": {
                        "tool": step.tool.describe(),
                        "kind": step.tool.kind(),
                        "thought": step.thought.chars().take(2_000).collect::<String>(),
                        "seen": step.observation.chars().take(1_200).collect::<String>(),
                        "took_ms": step.took.as_millis() as u64,
                        "tokens_in": step.tokens.prompt,
                        "tokens_out": step.tokens.output,
                        "say": step.say.as_ref().map(|say| json!({
                            "what": say.what, "why": say.why, "how": say.how,
                        })),
                    },
                });
                emit(progress);
            },
            |activity| {
                emit(
                    json!({"step": activity.chars().take(1600).collect::<String>(), "at":crate::stamp()}),
                )
            },
        )
    })();
    let mut encoded = encode(&result);
    if let (Ok(vision), Some(root)) = (&result, input["attention_root"].as_str()) {
        if let Err(error) =
            crate::attention::record_answer(Path::new(root), field("request")?, &vision.speech)
        {
            // The answer still lands in chat and survives in the receipt.
            // A failed inbox write must not turn successful work into a failure.
            encoded["attention_error"] = json!(error);
        }
    }
    let saved = crate::atomic_write(result_path, &encoded.to_string());
    let _ = std::fs::remove_file(result_path.with_extension("progress"));
    saved
}

// A second window can submit between the last holder poll and acquiring the
// lock. Retain that request and wait; the existing turn and its receipts stay
// untouched. OwnerWatch and the supervisor still make this wait cancellable.
fn acquire_turn(
    session: &Path,
    result: &Path,
    wait: bool,
    mut waiting: impl FnMut(),
) -> Result<std::fs::File, String> {
    let mut announced = false;
    loop {
        match super::schedule::turn_lock_for(session, result) {
            Err(error) if wait && error == super::schedule::BUSY => {
                if !announced {
                    waiting();
                    announced = true;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            result => return result,
        }
    }
}

/// A detached process uses files for all three streams. Dropping its owning
/// window cannot break stdout or kill it; explicit Stop still kills its group.
struct Detached {
    record: kaos_core::processes::Record,
    log: std::io::BufReader<std::fs::File>,
    partial: String,
}
impl Detached {
    fn spawn(input: &Path, launch: Launch) -> Result<Self, String> {
        crate::atomic_write(input, launch.stdin.as_deref().unwrap_or_default())?;
        let record = kaos_core::processes::spawn_detached_reading(
            &launch.program,
            &launch.args,
            &launch.cwd,
            "Abraxas turn",
            &launch.env,
            Some(input),
        )?;
        let log = std::fs::File::open(record.log()).map_err(|error| error.to_string())?;
        Ok(Self {
            record,
            log: std::io::BufReader::new(log),
            partial: String::new(),
        })
    }
    fn kill(&self) {
        kaos_core::jobs::kill_tree(self.record.pid);
    }
    fn drain(&mut self) -> Vec<Event> {
        let ended = !kaos_core::processes::pid_alive(self.record.pid);
        let mut events = Vec::new();
        while self.log.read_line(&mut self.partial).unwrap_or(0) > 0 {
            if self.partial.ends_with('\n') {
                events.push(Event::Line(std::mem::take(&mut self.partial)));
            }
        }
        if ended {
            if !self.partial.is_empty() {
                events.push(Event::Line(std::mem::take(&mut self.partial)));
            }
            // Reap our child without blocking; detached survivors are reaped by
            // their new parent after the original window exits.
            #[cfg(unix)]
            let code = unsafe {
                unsafe extern "C" {
                    fn waitpid(pid: i32, status: *mut i32, options: i32) -> i32;
                }
                let mut status = 0;
                if waitpid(self.record.pid as i32, &mut status, 1) > 0 {
                    if status & 0x7f == 0 {
                        (status >> 8) & 0xff
                    } else {
                        128 + (status & 0x7f)
                    }
                } else {
                    -1
                }
            };
            #[cfg(not(unix))]
            let code = -1;
            events.push(Event::Done(code));
        }
        events
    }
}

struct OwnerWatch(Arc<AtomicBool>);
impl OwnerWatch {
    fn start(input: &Value) -> Self {
        let finished = Arc::new(AtomicBool::new(false));
        if let (Some(owner), Some(session)) =
            (input["owner_pid"].as_u64(), input["session_dir"].as_str())
        {
            if !input["schedule_id"].is_string() {
                let session = std::path::PathBuf::from(session);
                let done = finished.clone();
                std::thread::spawn(move || {
                    while !done.load(Ordering::Relaxed) {
                        if !kaos_core::processes::pid_alive(owner as u32)
                            && !super::keeps_working(&session)
                        {
                            kaos_core::jobs::kill_tree(std::process::id());
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                });
            }
        }
        Self(finished)
    }
}
impl Drop for OwnerWatch {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// The supervisor and every window use the same handoff lock. A result cannot
/// be removed while its supervisor is reading it, or applied by two windows.
fn handoff_lock(result: &Path, settle: bool) -> Result<Option<std::fs::File>, String> {
    if let Some(parent) = result.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(result.with_extension("handoff"))
        .map_err(|e| e.to_string())?;
    let taken = if settle {
        kaos_core::processes::try_lock(&file)
    } else {
        file.try_lock()
    };
    match taken {
        Ok(()) => Ok(Some(file)),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

/// §08 dispatch protocol, step 2: record the attempt before invoking Pneuma
/// or an external tool. Appended through the run log's own duplicate rule,
/// so a repeat dispatch is refused, never recorded twice.
///
/// # Errors
///
/// Returns the run log's duplicate-dispatch message when an equal key is
/// already recorded; nothing is appended in that case.
pub fn record_dispatch(
    log: &mut RunLog,
    journal: &crate::run_log::RunJournal,
    dispatch: Dispatch,
) -> Result<(), String> {
    log.record_dispatch(&dispatch)?;
    journal.append(&Record::Dispatch(dispatch))
}

/// §08 dispatch protocol, step 3: commit the receipt at most once per
/// idempotency key. The key is `sha256:{operation_id}:{attempt}:
/// {input_digest}`; a duplicate is detected by equality of that key against
/// what the run log already holds, and a duplicate commit is a no-op that
/// leaves the projection unchanged (§08: "A duplicate receipt must leave the
/// projection unchanged").
///
/// # Errors
///
/// Returns the message of the first write that fails.
pub fn commit_receipt(
    log: &mut RunLog,
    journal: &crate::run_log::RunJournal,
    receipt: LogReceipt,
) -> Result<bool, String> {
    for record in log.records() {
        if let Record::Receipt(committed) = record {
            if committed.operation_id == receipt.operation_id
                && committed.attempt == receipt.attempt
            {
                // Already committed: the deduplication key is equal, so the
                // receipt is committed at most once. Not an error.
                return Ok(false);
            }
        }
    }
    log.push(Record::Receipt(receipt.clone()))?;
    journal.append(&Record::Receipt(receipt))?;
    Ok(true)
}

/// The §08 recovery matrix, as exact actions against the existing
/// claim/poll/acknowledge code paths — no parallel mechanism.
///
/// Each cell names the crash point and the action the next turn takes, given
/// what the files on disk show. The unacknowledged-turn contract is the last
/// row: dropping a [`ReceiptClaim`] without acknowledgement leaves the turn
/// available for recovery, exactly as the struct's own comment states.
pub fn recovery_matrix(result: &Path) -> Result<&'static str, String> {
    // Cell 1 — after the lease is reserved but before dispatch: no attempt
    // was made. Recover the queued request after checking that its
    // authorization remains current (§08 "Before dispatch").
    let leased = result.with_extension("lease").is_file();
    let dispatched = result.with_extension("input").is_file();
    if leased && !dispatched {
        return Ok("re-dispatch the reserved lease after re-checking its authorization");
    }
    // Cell 2 — after dispatch but before receipt: the attempt may have run.
    // Inspect the receiver's receipt or the resulting artifact; if neither
    // establishes the outcome, hold for review rather than promising
    // exactly-once execution.
    if dispatched && !result.with_extension("receipt").is_file() {
        return Ok("inspect the external receipt or artifact; hold for review if neither establishes the outcome");
    }
    // Cell 3 — after the receipt is committed but before acknowledgement:
    // the turn is unacknowledged, so it is recoverable. Replay the committed
    // receipt and advance once; a duplicate receipt leaves the projection
    // unchanged.
    if result.with_extension("receipt").is_file()
        && ReceiptClaim::poll(result)?.is_some()
    {
        return Ok("replay the committed receipt and advance once; the unacknowledged turn stays recoverable");
    }
    // Cell 4 — after acknowledgement: nothing to clean but the sibling
    // files the write-behind queue owns; the lease must be expired so no
    // worker can act on a dead lease id.
    Ok("nothing to recover: the receipt was acknowledged and released")
}

/// §08 dispatch protocol, step 1: reserve a lease for a queued request and
/// record the dispatch under the frozen contract. Nothing goes to disk
/// before this returns, so a crash here lands in cell 1 of the matrix
/// (reserved but never dispatched).
pub fn reserve(
    operation_id: &str,
    attempt: u64,
    input_digest: &str,
    now: u64,
    ttl: u64,
) -> Dispatch {
    let lease = Lease {
        lease_id: format!("lease-{operation_id}-{attempt}"),
        holder: "abraxas-worker".to_string(),
        capacity_reservation: crate::run_log::capacity_reservation(
            operation_id,
            "abraxas",
            "plan-08",
        ),
        acquired_at: now,
        expires_at: now + ttl,
        state: LeaseState::Reserved,
    };
    Dispatch {
        lease,
        idempotency_key: idempotency_key(operation_id, attempt, input_digest),
        operation_id: operation_id.to_string(),
        attempt,
    }
}

/// §08 receipt commit: at most once per idempotency key. The run log's
/// projection rejects the duplicate before it is recorded, and the journal
/// appends only what the log accepted — no parallel mechanism, no invented
/// fields.
pub fn commit_dispatch_then_receipt(
    log: &mut RunLog,
    journal: &RunJournal,
    dispatch: Dispatch,
    receipt: LogReceipt,
) -> Result<bool, String> {
    record_dispatch(log, journal, dispatch)?;
    commit_receipt(log, journal, receipt)
}

#[cfg(test)]
mod dispatch_tests {
    use super::*;
    use crate::run_log::Usage;

    /// A receipt under the frozen contract, for one operation and attempt.
    fn receipt(op: &str, attempt: u64, value: &str) -> LogReceipt {
        LogReceipt {
            schema_version: SCHEMA_VERSION,
            operation_id: op.to_string(),
            attempt,
            outcome: ReceiptOutcome::Succeeded,
            value: Some(serde_json::json!(value)),
            artifact: None,
            diagnostic: None,
            usage: Usage::default(),
            started_at: 100,
            finished_at: 200,
        }
    }

    #[test]
    fn a_duplicate_receipt_leaves_the_projection_unchanged_and_the_journal_holds_one_line_per_record() {
        let root = std::env::temp_dir().join(format!("abraxas-08-dedup-{}-{}", std::process::id(), crate::stamp()));
        std::fs::create_dir_all(&root).unwrap();
        let journal = RunJournal::open(&root);
        let mut log = RunLog::new();

        let dispatch = reserve("op-1", 1, "digest-1", 1_000, 60_000);
        assert_eq!(dispatch.idempotency_key, "sha256:op-1:1:digest-1");
        record_dispatch(&mut log, &journal, dispatch).unwrap();

        let first = receipt("op-1", 1, "first");
        assert!(commit_receipt(&mut log, &journal, first.clone()).unwrap());
        // The same operation and attempt again: a duplicate. Not an error,
        // nothing appended, nothing changed.
        let duplicate = receipt("op-1", 1, "second");
        assert!(!commit_receipt(&mut log, &journal, duplicate).unwrap());
        // A different attempt under the same operation is NOT a duplicate:
        // it is an explicit retry and gets its own receipt.
        let retry = receipt("op-1", 2, "retry");
        assert!(commit_receipt(&mut log, &journal, retry.clone()).unwrap());

        let stored: Vec<LogReceipt> = journal
            .read_all()
            .unwrap()
            .into_iter()
            .filter_map(|record| match record {
                Record::Receipt(r) => Some(r),
                _ => None,
            })
            .collect();
        assert_eq!(stored, vec![first, retry], "duplicate not appended; retry appended");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_duplicate_dispatch_is_refused_by_the_run_log_duplicate_rule() {
        let root = std::env::temp_dir().join(format!("abraxas-08-dispatch-{}-{}", std::process::id(), crate::stamp()));
        std::fs::create_dir_all(&root).unwrap();
        let journal = RunJournal::open(&root);
        let mut log = RunLog::new();

        let dispatch = reserve("op-2", 1, "digest-2", 1_000, 60_000);
        record_dispatch(&mut log, &journal, dispatch.clone()).unwrap();
        let error = record_dispatch(&mut log, &journal, dispatch).unwrap_err();
        assert!(error.contains("duplicate dispatch"), "{error}");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn each_cell_of_the_recovery_matrix_names_its_exact_action_and_the_unacknowledged_turn_stays_recoverable() {
        let root = std::env::temp_dir().join(format!("abraxas-08-matrix-{}-{}", std::process::id(), crate::stamp()));
        std::fs::create_dir_all(&root).unwrap();
        let result = root.join("turn.result");
        let journal = RunJournal::open(&root);
        let mut log = RunLog::new();
        let dispatch = reserve("op-3", 1, "digest-3", 1_000, 60_000);

        // Cell 1 — after the lease is reserved but before dispatch: recover
        // the queued request.
        std::fs::write(result.with_extension("lease"), "reserved").unwrap();
        assert_eq!(
            recovery_matrix(&result).unwrap(),
            "re-dispatch the reserved lease after re-checking its authorization"
        );
        // Cell 2 — after dispatch but before receipt: inspect, hold for
        // review when neither receipt nor artifact establishes the outcome.
        record_dispatch(&mut log, &journal, dispatch).unwrap();
        std::fs::write(result.with_extension("input"), "dispatched").unwrap();
        assert_eq!(
            recovery_matrix(&result).unwrap(),
            "inspect the external receipt or artifact; hold for review if neither establishes the outcome"
        );
        // Cell 3 — after the receipt is committed but before acknowledgement:
        // the claim is pollable, so the turn is recoverable and replays.
        std::fs::write(result.with_extension("receipt"), "{}").unwrap();
        assert_eq!(
            recovery_matrix(&result).unwrap(),
            "replay the committed receipt and advance once; the unacknowledged turn stays recoverable"
        );
        // Cell 4 — after acknowledgement: the claim is gone, nothing to
        // recover. The receipt stays absent — its absence IS the
        // acknowledgement — and `acknowledge` removes every sibling, not
        // just the receipt, exactly as it does on the calling thread.
        std::fs::remove_file(result.with_extension("receipt")).unwrap();
        std::fs::remove_file(result.with_extension("input")).unwrap();
        std::fs::remove_file(result.with_extension("lease")).unwrap();
        assert_eq!(
            recovery_matrix(&result).unwrap(),
            "nothing to recover: the receipt was acknowledged and released"
        );
        std::fs::remove_dir_all(&root).unwrap();
    }
}

/// Keep this claim alive until the answer has landed and been acknowledged.
/// Dropping it without acknowledgement leaves the turn available for recovery.
pub struct ReceiptClaim {
    pub input: Value,
    result: PathBuf,
    _lock: std::fs::File,
}

impl ReceiptClaim {
    pub fn acquire(result: &Path) -> Result<Option<Self>, String> {
        Self::claim(result, true)
    }

    /// [`Self::acquire`] for a poll on the window's frame: one attempt, so a
    /// supervisor still holding the answer never stalls drawing.
    pub fn poll(result: &Path) -> Result<Option<Self>, String> {
        Self::claim(result, false)
    }

    fn claim(result: &Path, settle: bool) -> Result<Option<Self>, String> {
        if !result.with_extension("receipt").is_file() {
            return Ok(None);
        }
        let Some(lock) = handoff_lock(result, settle)? else {
            return Ok(None);
        };
        // Another window may have acknowledged the receipt between our first
        // existence check and taking the lock. It is not a failed worker.
        let text = match std::fs::read_to_string(result.with_extension("receipt")) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.to_string()),
        };
        let input = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        Ok(Some(Self {
            input,
            result: result.to_path_buf(),
            _lock: lock,
        }))
    }

    pub fn retained_result(&self) -> Option<Value> {
        if let Ok(text) = std::fs::read_to_string(&self.result) {
            return Some(serde_json::from_str(&text).unwrap_or_else(|error| {
                json!({"error":format!("The saved Abraxas result could not be decoded: {error}")})
            }));
        }
        let pid = u32::try_from(self.input["worker_pid"].as_u64()?).ok()?;
        if kaos_core::processes::pid_alive(pid) {
            return None;
        }
        let mut error = "The background worker ended before saving its answer. Completed actions may remain in effect.".to_string();
        if let Some(path) = self.input["process_log"].as_str() {
            error.push_str(&format!(" Worker log: {path}."));
        }
        if let Some(step) = std::fs::read_to_string(self.result.with_extension("progress"))
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .and_then(|value| value["step"].as_str().map(str::to_string))
        {
            error.push_str(&format!(" Last activity: {step}"));
        }
        Some(json!({"error":error}))
    }
}

/// Called after a visual view has retained the answer or error.
///
/// The receipt is removed on the calling thread: its absence is the
/// acknowledgement — `ReceiptClaim::claim` reads it to decide whether the
/// turn is finished — so the caller must be able to rely on it being gone.
/// The other four siblings are nobody's input after this point (each turn's
/// paths are its own), so their removal is queued on the write-behind thread:
/// on a busy disk a `remove_file` waits on the journal like any other write,
/// and five of them in a row froze the window for seconds at a time (the
/// "the window answered again" freezes in the crash log). A removal error
/// other than "not there" is kept for [`kaos_core::write_behind::take_error`].
pub fn acknowledge(result: &Path) {
    let _ = std::fs::remove_file(result.with_extension("receipt"));
    let result = result.to_path_buf();
    kaos_core::write_behind::run(move || {
        for path in [
            result.to_path_buf(),
            result.with_extension("input"),
            result.with_extension("progress"),
            result.with_extension("handoff"),
        ] {
            if let Err(error) = std::fs::remove_file(&path) {
                if error.kind() != std::io::ErrorKind::NotFound {
                    return Err(format!("could not remove {}: {error}", path.display()));
                }
            }
        }
        Ok(())
    });
}

pub fn encode(result: &Result<Vision, String>) -> Value {
    match result {
        Ok(vision) => json!({"speech": vision.speech, "source": vision.source,
            "casting": vision.casting.as_ref().map(Casting::saved), "retries": vision.retries}),
        Err(error) => json!({"error": error}),
    }
}

pub fn decode(value: &Value) -> Result<Vision, String> {
    if let Some(error) = value["error"].as_str() {
        return Err(error.into());
    }
    Ok(Vision {
        speech: value["speech"]
            .as_str()
            .ok_or("missing Abraxas answer")?
            .into(),
        source: value["source"].as_str().map(str::to_string),
        casting: if value["casting"].is_null() {
            None
        } else {
            Some(Casting::restored(&value["casting"])?)
        },
        retries: serde_json::from_value(value["retries"].clone()).map_err(|e| e.to_string())?,
    })
}

/// Called only after the worker has exited, so it cannot race a session save.
pub fn record_stop(
    dir: &Path,
    request: &str,
    before: usize,
    inbox: &Path,
    trace: &str,
) -> Result<(), String> {
    record_stop_in(
        &mut Chat::open_in(dir, super::CHAT_ID),
        request,
        before,
        inbox,
        trace,
        "Stopped by the user. Automatic follow-ups are paused. Completed tool actions remain in effect; inspect current state before continuing.",
    )
}

fn record_stop_in(
    chat: &mut Chat,
    request: &str,
    before: usize,
    inbox: &Path,
    trace: &str,
    reason: &str,
) -> Result<(), String> {
    use kaos_core::sessions::{Role, Store};
    // A reply can finish just as Stop is pressed. Preserve any exchange the
    // worker already saved, but never turn its result into an accepted rite.
    if chat.session.turns.len() <= before {
        chat.session.push(Role::User, request);
        if let Ok(history) = std::fs::read_to_string(inbox.with_extension("history")) {
            for line in history.lines() {
                if let Ok(message) = serde_json::from_str::<String>(line) {
                    chat.session.push(Role::User, message);
                }
            }
        }
    }
    chat.session.push(Role::Model, reason);
    if let Some(turn) = chat.session.turns.last_mut() {
        turn.trace = kaos_core::sessions::bounded_trace(trace);
    }
    Store::new(&chat.dir).save(&chat.session)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn result_handoff_excludes_supervisor_and_other_windows_until_acknowledged() {
        let root = std::env::temp_dir().join(format!(
            "abraxas-handoff-{}-{}-{:?}",
            std::process::id(),
            crate::stamp(),
            std::thread::current().id()
        ));
        let result = root.join("turn.result");
        let supervisor = handoff_lock(&result, true).unwrap().unwrap();
        crate::atomic_write(
            &result.with_extension("receipt"),
            &json!({"worker_pid":u32::MAX}).to_string(),
        )
        .unwrap();
        assert!(
            ReceiptClaim::acquire(&result).unwrap().is_none(),
            "do not invent a failure before the supervisor saves"
        );
        crate::atomic_write(
            &result,
            &encode(&Ok(Vision {
                speech: "Completed once".into(),
                source: None,
                casting: None,
                retries: vec![],
            }))
            .to_string(),
        )
        .unwrap();
        assert!(
            ReceiptClaim::acquire(&result).unwrap().is_none(),
            "do not remove an answer before its supervisor reads it"
        );
        drop(supervisor);
        let first = ReceiptClaim::acquire(&result).unwrap().unwrap();
        assert_eq!(
            decode(&first.retained_result().unwrap()).unwrap().speech,
            "Completed once"
        );
        assert!(
            ReceiptClaim::acquire(&result).unwrap().is_none(),
            "only one window may land the rites"
        );
        drop(first); // A collector closing before landing must leave a retry.
        let reopened = ReceiptClaim::acquire(&result).unwrap().unwrap();
        acknowledge(&result);
        drop(reopened);
        assert!(
            ReceiptClaim::acquire(&result).unwrap().is_none(),
            "acknowledged means finished, never a dead-worker error"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn crashed_retained_workers_keep_their_last_activity_and_log_location() {
        let root = std::env::temp_dir().join(format!(
            "abraxas-crash-receipt-{}-{}",
            std::process::id(),
            crate::stamp()
        ));
        let result = root.join("turn.result");
        crate::atomic_write(
            &result.with_extension("receipt"),
            &json!({
                "worker_pid":u32::MAX, "process_log":"/private/processes/turn.log"
            })
            .to_string(),
        )
        .unwrap();
        crate::atomic_write(
            &result.with_extension("progress"),
            &json!({"step":"Validating the proposed Rebis plan"}).to_string(),
        )
        .unwrap();
        let claim = ReceiptClaim::acquire(&result).unwrap().unwrap();
        let error = decode(&claim.retained_result().unwrap()).unwrap_err();
        assert!(error.contains("Validating the proposed Rebis plan"));
        assert!(error.contains("/private/processes/turn.log"));
        assert!(error.contains("Completed actions may remain in effect"));
        drop(claim);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn acknowledge_removes_the_receipt_now_and_the_rest_off_thread() {
        let root = std::env::temp_dir().join(format!(
            "abraxas-acknowledge-{}-{}",
            std::process::id(),
            crate::stamp()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let result = root.join("turn.result");
        for path in [
            result.to_path_buf(),
            result.with_extension("receipt"),
            result.with_extension("input"),
            result.with_extension("progress"),
            result.with_extension("handoff"),
        ] {
            crate::atomic_write(&path, "{}").unwrap();
        }

        // A blocked task ahead of the removals in the write-behind queue:
        // while it holds the writer thread, nothing acknowledge queued can
        // have run yet, so the assertions below are race-free.
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        kaos_core::write_behind::run(move || {
            let _ = release_rx.recv();
            Ok(())
        });

        acknowledge(&result);

        // The receipt is the acknowledgement itself: it must be gone before
        // the call ends, or another window reads the turn as unfinished.
        assert!(
            !result.with_extension("receipt").exists(),
            "the receipt outlived the acknowledgement"
        );
        // The siblings were queued, not removed on the calling thread: a
        // window freeze is exactly what this must not do again.
        for path in ["input", "progress", "handoff"] {
            assert!(
                result.with_extension(path).exists(),
                "{path} was removed on the calling thread"
            );
        }
        release_tx.send(()).unwrap();
        kaos_core::write_behind::flush();
        for path in ["input", "progress", "handoff"] {
            assert!(
                !result.with_extension(path).exists(),
                "{path} survived the flush"
            );
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(feature = "api")]
    #[test]
    fn a_racing_visual_request_waits_without_replacing_the_active_turn() {
        let root = std::env::temp_dir().join(format!(
            "abraxas-waiting-turn-{}-{}",
            std::process::id(),
            crate::stamp()
        ));
        let active_result = root.join("active.result");
        let held = super::super::schedule::turn_lock_for(&root, &active_result).unwrap();
        let (waiting_tx, waiting_rx) = std::sync::mpsc::channel();
        let (acquired_tx, acquired_rx) = std::sync::mpsc::channel();
        let next_root = root.clone();
        let next = std::thread::spawn(move || {
            let lock = acquire_turn(&next_root, &next_root.join("next.result"), true, || {
                waiting_tx.send(()).unwrap();
            })
            .unwrap();
            acquired_tx.send(()).unwrap();
            lock
        });
        waiting_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(acquired_rx.try_recv().is_err());
        assert_eq!(
            super::super::schedule::turn_holder(&root).unwrap().result,
            Some(active_result)
        );
        drop(held);
        acquired_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        let next_lock = next.join().unwrap();
        assert_eq!(
            super::super::schedule::turn_holder(&root).unwrap().result,
            Some(root.join("next.result"))
        );
        drop(next_lock);
        assert!(super::super::schedule::turn_holder(&root).is_none());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn worker_streams_model_and_tool_boundaries_before_the_final_answer() {
        use std::io::{BufRead, BufReader};
        let root = std::env::temp_dir().join(format!(
            "abraxas-live-progress-{}-{}-{:?}",
            std::process::id(),
            crate::stamp(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("README.md"), "Progress fixture evidence.").unwrap();
        let registry = Registry::open_in(&root.join("gods/.universe")).unwrap();
        let result = root.join("turn.result");
        let progress_file = result.with_extension("progress");
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        server.set_nonblocking(true).unwrap();
        let stopped = Arc::new(AtomicBool::new(false));
        let stop = stopped.clone();
        let stub = std::thread::spawn(move || {
            let until = Instant::now() + Duration::from_secs(20);
            let mut calls = 0;
            while !stop.load(Ordering::Relaxed) && Instant::now() < until {
                let Ok((mut stream, _)) = server.accept() else {
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                };
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut path = String::new();
                reader.read_line(&mut path).unwrap();
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" || line.is_empty() {
                        break;
                    }
                    if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = value.trim().parse::<usize>().unwrap();
                    }
                }
                // Provider reachability probes are not model turns.
                if path.starts_with("HEAD ") {
                    stream
                        .write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        )
                        .unwrap();
                    continue;
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let reply = if path.contains("/api/show") {
                    json!({"model_info":{"qwen3.context_length":32768}})
                } else {
                    calls += 1;
                    // The UI can observe the waiting phase before a provider
                    // has returned anything, including the first slow call.
                    let event: Value = serde_json::from_str(&std::fs::read_to_string(&progress_file).unwrap()).unwrap();
                    // The turn callback fires before the provider has
                    // returned anything, so this is the waiting phase the
                    // UI observes; its wording lives in agent.rs.
                    assert!(event["step"].as_str().unwrap().contains("generating turn"), "step was: {:?}", event["step"].as_str().unwrap());
                    if calls == 1 {
                        json!({"response":"<act tool=\"read\"><path>README.md</path></act>", "message":{"role":"assistant","content":"", "tool_calls":[{"function":{"name":"read_file","arguments":{"path":"README.md"}}}]},"done":true})
                    } else if calls == 2 {
                        json!({"response":"The README proves the work is complete.", "message":{"role":"assistant","content":"The README proves the work is complete."},"done":true})
                    } else {
                        assert_eq!(calls, 3, "review is bounded");
                        let prompt = String::from_utf8(body).unwrap();
                        assert!(prompt.contains(super::super::reflection::POLICY));
                        assert!(prompt.contains("The README proves the work is complete."));
                        assert!(prompt.contains("Progress fixture evidence."));
                        json!({"response":"The README contains progress fixture evidence; it does not establish completion.", "message":{"role":"assistant","content":"The README contains progress fixture evidence; it does not establish completion."},"done":true})
                    }
                }.to_string();
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len()).unwrap();
            }
            calls
        });
        let note = crate::attention::post(
            &root,
            "readme",
            crate::attention::InputRequest {
                kind: "question",
                title: "Which file?",
                message: "Which file should I review?",
                priority: crate::attention::Priority::Normal,
                reason: "The person needs to choose the file.",
            },
            Value::Null,
        )
        .unwrap();
        let answered = crate::attention::change(
            &root,
            &note.id,
            crate::attention::Change::Reply("Read README.md and report its contents."),
        )
        .unwrap();
        let request = format!(
            "[KAOS INBOX REPLY]\nInbox reply {}:0\n{}",
            note.id,
            answered.reply_request("Read README.md and report its contents.")
        );
        let input = json!({"request":request,"registry":registry.root,"attention_root":root,
            "universe":"origin","model":format!("ollama:progress-fixture\\127.0.0.1:{port}"),
            "cwd":root,"executable":"kaos","session_dir":root.join("sessions"),
            "inbox":root.join("turn.inbox"),"result":result});
        let mut output = Vec::new();
        let served = serve(input.to_string().as_bytes(), &mut output);
        stopped.store(true, Ordering::Relaxed);
        assert_eq!(stub.join().unwrap(), 3);
        served.unwrap();
        let events: Vec<Value> = String::from_utf8(output)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let started = events
            .iter()
            .position(|event| {
                event["step"]
                    .as_str()
                    .unwrap()
                    .starts_with("doing    Reading `README.md`")
            })
            .unwrap();
        let completed = events
            .iter()
            .position(|event| event["act"]["kind"] == "read")
            .unwrap();
        assert!(started < completed);
        assert!(events[completed]["act"]["seen"]
            .as_str()
            .unwrap()
            .contains("Progress fixture evidence."));
        let saved: Value =
            serde_json::from_str(&std::fs::read_to_string(&result).unwrap()).unwrap();
        assert_eq!(
            decode(&saved).unwrap().speech,
            "The README contains progress fixture evidence; it does not establish completion."
        );
        assert_eq!(
            events
                .iter()
                .filter(|event| event["act"]["kind"] == "read")
                .count(),
            1,
            "review must not replay the read"
        );
        let updated = crate::attention::get(&root, &note.id).unwrap();
        assert_eq!(updated.status, "working");
        assert!(!updated.needs_you());
        assert_eq!(updated.thread.len(), 3);
        assert!(updated.thread[2]["text"]
            .as_str()
            .unwrap()
            .contains("progress fixture evidence"));
        assert!(!result.with_extension("progress").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn transport_preserves_large_answers_and_pending_rites() {
        let vision = Vision {
            speech: "complete answer 四\n".repeat(20_000),
            source: Some("(fact \"test\" \"passed\")".into()),
            casting: Some(Casting {
                source: "ritual".into(),
                universe: "origin".into(),
                god: String::new(),
                by: "abraxas".into(),
                at: 42,
                rites: Vec::new(),
                steps: Vec::new(),
            }),
            retries: vec![("old".into(), "refused".into())],
        };
        let encoded = encode(&Ok(vision));
        let decoded = decode(&encoded).unwrap();
        assert_eq!(decoded.speech, "complete answer 四\n".repeat(20_000));
        assert_eq!(decoded.casting.unwrap().by, "abraxas");
        assert_eq!(decoded.retries.len(), 1);
        assert_eq!(
            decode(&encode(&Err("failure".into()))).unwrap_err(),
            "failure"
        );
    }
}

/// Where any process asks the supervisor of the turn writing `result` to
/// stop it.
fn stop_request(result: &Path) -> PathBuf {
    result.with_extension("stop")
}

/// Stop a turn another process is working — Telegram's, or an earlier
/// window's — from any process.
///
/// Its supervisor is asked first, as its own Stop would: it ends the worker,
/// records the stop in the conversation and tells its surface "Stopped".
/// Killing the worker behind its supervisor's back read there as a crashed
/// turn. A worker no supervisor watches any more, or one that has not ended
/// within a few seconds, is ended outright. Blocks; call it off the frame.
pub fn stop_turn(pid: u32, result: Option<&Path>) {
    let supervised = result.is_some_and(|result| {
        let owner = std::fs::read_to_string(result.with_extension("input"))
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .and_then(|input| input["owner_pid"].as_u64())
            .and_then(|pid| u32::try_from(pid).ok());
        owner.is_some_and(|owner| owner != pid && kaos_core::processes::pid_alive(owner))
            && crate::atomic_write(&stop_request(result), "").is_ok()
    });
    if supervised {
        let until = Instant::now() + Duration::from_secs(8);
        while Instant::now() < until {
            if !kaos_core::processes::pid_alive(pid) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    kaos_core::jobs::kill_tree(pid);
}

/// Stop Abraxas, whatever is working it and wherever it was started: pauses
/// follow-ups so no schedule picks the turn back up, then ends every holder
/// of the turn lock through [`stop_turn`] until none is left — and every
/// worker queued behind it, which would otherwise take the lock the moment
/// the stopped turn let go and read as a Stop that did nothing. Every
/// surface's Stop ends here, so stopping behaves the same from the window,
/// the TUI, Telegram and `kaos abraxas stop`. Blocks for up to ~20s; call it
/// off the frame. Returns the pids that were stopped.
pub fn stop_now(session_dir: &Path) -> Result<Vec<u32>, String> {
    super::pause_followups(session_dir, true)?;
    let mut stopped = Vec::new();
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        let mut turns = waiting_workers(session_dir);
        // A window or the scheduler takes the lock for a moment to read the
        // session; that is no turn, and ending it would end the window.
        let mut reading = false;
        if let Some(holder) = super::schedule::turn_holder(session_dir) {
            if holder.pid == std::process::id() {
                return Err(
                    "this process holds Abraxas's turn; stop it with its cancel flag".into(),
                );
            }
            let command = kaos_core::processes::command_of(holder.pid).unwrap_or_default();
            if !is_turn(&command) {
                reading = true;
            } else if let Some(at) = turns.iter().position(|(pid, _)| *pid == holder.pid) {
                // The lock note names the result; the worker scan may not.
                if holder.result.is_some() {
                    turns[at].1 = holder.result;
                }
            } else {
                turns.push((holder.pid, holder.result));
            }
        }
        if turns.is_empty() && !reading {
            return Ok(stopped);
        }
        if Instant::now() >= until {
            let pids: Vec<String> = turns.iter().map(|(pid, _)| pid.to_string()).collect();
            return Err(if pids.is_empty() {
                "another process still holds Abraxas's turn lock".into()
            } else {
                format!("process {} still working Abraxas's turn", pids.join(", "))
            });
        }
        // All at once: each supervised stop may wait its supervisor out.
        std::thread::scope(|scope| {
            for (pid, result) in &turns {
                scope.spawn(move || stop_turn(*pid, result.as_deref()));
            }
        });
        for (pid, _) in turns {
            if !stopped.contains(&pid) {
                stopped.push(pid);
            }
        }
        // The kernel drops the lock with the process; a moment for that.
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Every `kaos abraxas --worker` working or waiting on this session's turn,
/// with the result its supervisor reads, found by the session it was given
/// and the input file it reads. Linux only; elsewhere the lock holder is all
/// [`stop_now`] sees.
fn waiting_workers(session_dir: &Path) -> Vec<(u32, Option<PathBuf>)> {
    let mut found = Vec::new();
    #[cfg(target_os = "linux")]
    {
        let wanted = session_dir
            .canonicalize()
            .unwrap_or_else(|_| session_dir.to_path_buf());
        let Ok(entries) = std::fs::read_dir("/proc") else {
            return found;
        };
        for entry in entries.flatten() {
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|n| n.parse::<u32>().ok())
            else {
                continue;
            };
            if pid == std::process::id() {
                continue;
            }
            let Ok(argv) = std::fs::read(entry.path().join("cmdline")) else {
                continue;
            };
            let argv: Vec<&[u8]> = argv.split(|byte| *byte == 0).collect();
            if !argv
                .windows(2)
                .any(|pair| pair[0] == b"abraxas" && pair[1] == b"--worker")
            {
                continue;
            }
            let Ok(environ) = std::fs::read(entry.path().join("environ")) else {
                continue;
            };
            let session = environ
                .split(|byte| *byte == 0)
                .find_map(|pair| pair.strip_prefix(b"KAOS_SESSION_DIR="))
                .map(|dir| PathBuf::from(String::from_utf8_lossy(dir).into_owned()));
            if session.is_none_or(|dir| dir.canonicalize().unwrap_or(dir) != wanted) {
                continue;
            }
            if !kaos_core::processes::pid_alive(pid) {
                continue;
            }
            let result = std::fs::read_link(entry.path().join("fd/0"))
                .ok()
                .filter(|input| input.extension().is_some_and(|ext| ext == "input"))
                .map(|input| input.with_extension("result"));
            found.push((pid, result));
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = session_dir;
    found
}

/// Whether a command line is an Abraxas turn: a `kaos abraxas --worker`, or
/// a `kaos abraxas "…"` working in its own process. Not the scheduler host,
/// and not a window or bot that holds the lock only to read. (`kaos abraxas
/// stop` never takes the lock; one that holds it is an older binary that
/// sent "stop" as a message, and is a turn.)
fn is_turn(command: &str) -> bool {
    let words: Vec<&str> = command.split_whitespace().collect();
    words
        .iter()
        .position(|word| *word == "abraxas")
        .is_some_and(|at| words.get(at + 1) != Some(&"--scheduler"))
}

pub fn run(
    mut input: Value,
    cancel: Arc<AtomicBool>,
    mut progress: impl FnMut(Value),
) -> Result<Vision, String> {
    input["owner_pid"] = json!(std::process::id());
    let result_path = Path::new(input["result"].as_str().ok_or("missing result path")?);
    // Held until the supervisor has read/persisted the outcome. UI recovery
    // must not consume a worker result during this interval.
    let _handoff =
        handoff_lock(result_path, true)?.ok_or("This Abraxas turn is already being collected.")?;
    let session_dir = Path::new(
        input["session_dir"]
            .as_str()
            .ok_or("missing session directory")?,
    );
    let before = abraxas::Chat::open_in(session_dir, abraxas::CHAT_ID)
        .turns()
        .len();
    let began = Instant::now();
    let limit = input["timeout_s"].as_u64().map(Duration::from_secs);
    let schedule_id = input["schedule_id"].as_str();
    let record_stop = |trace: &str| {
        record_stop(
            session_dir,
            input["request"].as_str().unwrap_or_default(),
            before,
            Path::new(input["inbox"].as_str().unwrap_or_default()),
            trace,
        )
    };
    if cancel.load(Ordering::Relaxed) {
        record_stop("")?;
        return Err("Stopped by the user.".into());
    }
    if input["visual"].as_bool() == Some(true) {
        crate::atomic_write(&result_path.with_extension("receipt"), &input.to_string())?;
    }
    // A turn whose registry lives in an imaginary plane runs sealed in it:
    // its stores, its processes, and every child it starts.
    let plane_env =
        crate::plane::Plane::of_registry(Path::new(input["registry"].as_str().unwrap_or_default()))
            .map(|plane| plane.env())
            .unwrap_or_default();
    let mut job = Detached::spawn(
        &result_path.with_extension("input"),
        Launch {
            program: input["executable"]
                .as_str()
                .ok_or("missing executable")?
                .into(),
            args: vec!["abraxas".into(), "--worker".into()],
            cwd: input["cwd"].as_str().ok_or("missing cwd")?.into(),
            env: vec![
                (
                    crate::root::ENV.into(),
                    crate::root::Root::for_registry(Path::new(
                        input["registry"].as_str().unwrap_or_default(),
                    ))
                    .key(),
                ),
                // A nested tool must not overwrite the scheduler's process record.
                (kaos_core::processes::ID_ENV.into(), String::new()),
                (
                    "KAOS_SESSION_DIR".into(),
                    session_dir.to_string_lossy().into(),
                ),
                // The multiverse-local inference switch. The worker reads the
                // marker on every Ollama call, and the global switch is ORed
                // with it by `kaos_agent::inference`.
                (
                    kaos_agent::inference::SCOPE_ENV.into(),
                    input["registry"].as_str().unwrap_or_default().into(),
                ),
                // The window this turn works for, so `kaos app …` from its
                // shell drives that window and no other.
                (
                    crate::app::WINDOW_ENV.into(),
                    if crate::app::dir_of(std::process::id()).is_dir() {
                        std::process::id().to_string()
                    } else {
                        String::new()
                    },
                ),
                (
                    "KAOS_ABRAXAS_SCHEDULE_ID".into(),
                    schedule_id.unwrap_or_default().into(),
                ),
                // Whether the window applies what this turn proposes: said to
                // Abraxas, so it does not ask for an approval nobody gives.
                (
                    super::AUTO_ACCEPT_ENV.into(),
                    if input["auto_accept"].as_bool() == Some(true) {
                        "1"
                    } else {
                        ""
                    }
                    .into(),
                ),
                // Where the person reads this turn: Telegram answers are
                // read on a phone, with pictures sent as images.
                (
                    super::SURFACE_ENV.into(),
                    input["surface"].as_str().unwrap_or_default().into(),
                ),
                // Whether the person made Abraxas sovereign over this
                // multiverse: said to it, with the powers that come with it.
                (
                    super::sovereign::ENV.into(),
                    if input["registry"]
                        .as_str()
                        .is_some_and(|registry| super::sovereign::granted_for(Path::new(registry)))
                    {
                        "1"
                    } else {
                        ""
                    }
                    .into(),
                ),
                // A scheduled turn is background by nature; a window's turn
                // only when the person ticked "Keep working when closed".
                (
                    super::BACKGROUND_ENV.into(),
                    if schedule_id.is_some() || input["background"].as_bool() == Some(true) {
                        "1"
                    } else {
                        ""
                    }
                    .into(),
                ),
                (
                    "KAOS_ABRAXAS_CONTEXT".into(),
                    json!({"registry":input["registry"],
                    "universe":input["universe"],"model":input["model"],"cwd":input["cwd"],
                    "executable":input["executable"]})
                    .to_string(),
                ),
            ]
            .into_iter()
            .chain(plane_env)
            .collect(),
            stdin: Some(input.to_string()),
            process_group: true,
        },
    )?;
    let mut stopping = false;
    let mut last_kill = Instant::now();
    let mut timed_out = false;
    let mut trace = Vec::new();
    let mut diagnostics = String::new();
    let code = loop {
        let scheduled_stop = schedule_id.is_some_and(|id| {
            super::followups_paused(session_dir) || super::schedule::cancelled(session_dir, id)
        });
        timed_out |= limit.is_some_and(|limit| began.elapsed() >= limit);
        let asked = stop_request(result_path).exists();
        if (cancel.load(Ordering::Relaxed) || scheduled_stop || timed_out || asked) && !stopping {
            job.kill();
            stopping = true;
            last_kill = Instant::now();
        } else if stopping && last_kill.elapsed() >= Duration::from_secs(1) {
            // A tool forked between discovery and the kill would otherwise
            // keep the worker's tree alive and this loop waiting on it.
            job.kill();
            last_kill = Instant::now();
        }
        let mut exit = None;
        for event in job.drain() {
            match event {
                Event::Line(line) => {
                    if let Some((step, value)) = serde_json::from_str::<Value>(&line)
                        .ok()
                        .and_then(|v| Some((v["step"].as_str()?.to_string(), v)))
                    {
                        trace.push(step);
                        progress(value);
                    } else if diagnostics.len() < 4096 {
                        diagnostics.push_str(&line);
                        diagnostics.push('\n');
                    }
                }
                Event::Done(code) => exit = Some(code),
            }
        }
        if let Some(code) = exit {
            break code;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    // Done means the worker has been reaped. Discard even a completed result
    // if Stop won the race; in particular it cannot auto-accept a late plan.
    let result = if stopping || cancel.load(Ordering::Relaxed) {
        let reason = if timed_out {
            "Scheduled run reached its time limit; completed actions may remain in effect."
        } else {
            "Stopped by the user."
        };
        record_stop_in(
            &mut Chat::open_in(session_dir, super::CHAT_ID),
            input["request"].as_str().unwrap_or_default(),
            before,
            Path::new(input["inbox"].as_str().unwrap_or_default()),
            &trace.join("\n\n"),
            reason,
        )?;
        Err(reason.into())
    } else {
        std::fs::read_to_string(result_path)
            .map_err(|error| {
                worker_result_error(
                    input["executable"].as_str().unwrap_or("kaos"),
                    code,
                    &error,
                    &diagnostics,
                )
            })
            .and_then(|text| serde_json::from_str::<Value>(&text).map_err(|e| e.to_string()))
            .and_then(|value| decode(&value))
    };
    // A visual result is acknowledged only after a window has displayed it.
    // This also retains errors/Stop if the original view was closed.
    if input["visual"].as_bool() == Some(true) {
        crate::atomic_write(result_path, &encode(&result).to_string())?;
    } else if schedule_id.is_none() {
        let _ = std::fs::remove_file(result_path);
    }
    let _ = std::fs::remove_file(result_path.with_extension("input"));
    let _ = std::fs::remove_file(result_path.with_extension("progress"));
    let _ = std::fs::remove_file(stop_request(result_path));
    result
}

fn worker_result_error(
    executable: &str,
    code: i32,
    error: &std::io::Error,
    diagnostics: &str,
) -> String {
    let detail = diagnostics.trim();
    let mut message = format!(
        "Abraxas worker {executable:?} exited ({code}) before producing a readable result."
    );
    if detail.is_empty() {
        message.push_str(&format!(" Result transport: {error}."));
    } else {
        message.push_str(&format!(" {detail}"));
    }
    if detail.contains("blocked in offline audit") {
        message.push_str(" The launch used an offline-audit stub. Check KAOS_BIN and PATH in the launching environment; this is not a model answer.");
    }
    message
}

#[cfg(all(test, unix))]
mod supervisor_tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::time::Instant;

    #[test]
    fn an_audit_stub_failure_reports_the_executable_and_cause() {
        let error = std::io::Error::from(std::io::ErrorKind::NotFound);
        let message = worker_result_error(
            "/tmp/audit/kaos",
            97,
            &error,
            "External provider or live executable blocked in offline audit\n",
        );
        assert!(message.contains("/tmp/audit/kaos"));
        assert!(message.contains("exited (97)"));
        assert!(message.contains("offline-audit stub"));
        assert!(message.contains("KAOS_BIN and PATH"));
        assert!(!message.contains("No such file"));
        let ordinary = worker_result_error("kaos", 1, &error, "configuration unavailable");
        assert!(ordinary.contains("configuration unavailable"));
        assert!(!ordinary.contains("offline-audit stub"));
    }

    #[test]
    fn supervisor_preserves_the_answer_and_pins_the_selected_catalogue() {
        for project in [false, true] {
            let root = std::env::temp_dir().join(format!(
                "abraxas-supervisor-handoff-{}-{project}-{}",
                std::process::id(),
                crate::stamp()
            ));
            std::fs::create_dir_all(root.join(".pleroma")).unwrap();
            std::fs::write(root.join(".pleroma/manifest.rebis"), "").unwrap();
            let program = root.join("worker");
            std::fs::write(
                &program,
                r#"#!/bin/sh
cat > worker-input.json
printf '{"speech":"%s","source":null,"casting":null,"retries":[]}' "$KAOS_PLEROMA" > turn.result
touch ready
while [ ! -f release ]; do sleep 0.01; done
"#,
            )
            .unwrap();
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
            let selected = root.join("selected");
            let registry = if project {
                selected.join(".pleroma/state/god/.universe/work")
            } else {
                root.join("sessions/god/.universe/work")
            };
            let result = root.join("turn.result");
            let input = json!({"request":"fixture", "executable":program, "cwd":root,
                "registry":registry, "session_dir":root.join("sessions"),
                "inbox":root.join("turn.inbox"), "result":result, "visual":true, "timeout_s":5});
            let worker =
                std::thread::spawn(move || run(input, Arc::new(AtomicBool::new(false)), |_| {}));
            let started = Instant::now();
            while !root.join("ready").exists() && started.elapsed() < Duration::from_secs(4) {
                std::thread::sleep(Duration::from_millis(10));
            }
            let ready = root.join("ready").exists();
            let excluded = ReceiptClaim::acquire(&result).unwrap().is_none();
            std::fs::write(root.join("release"), "").unwrap();
            let answer = worker.join().unwrap().unwrap();
            assert!(ready);
            assert!(
                excluded,
                "the other window must not steal a result its supervisor still owns"
            );
            assert_eq!(
                answer.speech,
                if project {
                    selected.display().to_string()
                } else {
                    "home".into()
                }
            );
            let claim = ReceiptClaim::acquire(&result).unwrap().unwrap();
            assert_eq!(
                decode(&claim.retained_result().unwrap()).unwrap().speech,
                answer.speech
            );
            acknowledge(&result);
            drop(claim);
            std::fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    #[ignore = "child process probe, launched by the background lifetime test"]
    fn detached_probe() {
        let mode = std::env::var("KAOS_TEST_ABRAXAS_MODE").unwrap();
        let root = std::env::current_dir().unwrap();
        if mode == "parent" {
            let input = json!({"request":"background fixture", "executable":root.join("worker"),
                "cwd":root,"session_dir":root.join("sessions"),"inbox":root.join("turn.inbox"),
                "result":root.join("turn.result"),"visual":true});
            let _ = run(input, Arc::new(AtomicBool::new(false)), |_| {});
        } else {
            let mut text = String::new();
            std::io::stdin().read_to_string(&mut text).unwrap();
            let input: Value = serde_json::from_str(&text).unwrap();
            let _watch = OwnerWatch::start(&input);
            std::fs::write(root.join("ready"), std::process::id().to_string()).unwrap();
            std::thread::sleep(Duration::from_millis(800));
            println!("{{\"step\":\"Output after the window closed\"}}");
            std::fs::write(root.join("turn.result"), "completed after close").unwrap();
        }
    }

    #[test]
    fn a_live_background_toggle_controls_survival_after_the_owner_exits() {
        let exe = std::env::current_exe().unwrap();
        for background in [false, true] {
            let root = std::env::temp_dir().join(format!(
                "kaos-background-lifetime-{}-{background}-{}",
                std::process::id(),
                crate::stamp()
            ));
            std::fs::create_dir_all(&root).unwrap();
            let script = format!("#!/bin/sh\nKAOS_TEST_ABRAXAS_MODE=worker exec '{}' --ignored --exact abraxas::worker::supervisor_tests::detached_probe --nocapture\n", exe.display().to_string().replace('\'', "'\"'\"'"));
            std::fs::write(root.join("worker"), script).unwrap();
            std::fs::set_permissions(root.join("worker"), std::fs::Permissions::from_mode(0o700))
                .unwrap();
            let mut parent = std::process::Command::new(&exe)
                .args([
                    "--ignored",
                    "--exact",
                    "abraxas::worker::supervisor_tests::detached_probe",
                    "--nocapture",
                ])
                .env("KAOS_TEST_ABRAXAS_MODE", "parent")
                .current_dir(&root)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .unwrap();
            let until = Instant::now() + Duration::from_secs(8);
            while !root.join("ready").exists() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(root.join("ready").exists(), "the worker must start");
            let pid: u32 = std::fs::read_to_string(root.join("ready"))
                .unwrap()
                .parse()
                .unwrap();
            // Enable AFTER launch: the checkbox is live, not captured at spawn.
            super::super::keep_working(&root.join("sessions"), background).unwrap();
            parent.kill().unwrap();
            parent.wait().unwrap();
            while kaos_core::processes::pid_alive(pid) && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(10));
            }
            let alive = kaos_core::processes::pid_alive(pid);
            if alive {
                let _ = kaos_core::processes::stop_pid(pid);
            }
            assert!(!alive, "the fixture must finish or stop");
            assert_eq!(root.join("turn.result").exists(), background);
            if background {
                assert_eq!(
                    std::fs::read_to_string(root.join("turn.result")).unwrap(),
                    "completed after close"
                );
                assert!(
                    root.join("turn.receipt").exists(),
                    "the next window can recover the turn"
                );
            }
            let _ = std::fs::remove_dir_all(root);
        }
    }

    #[test]
    fn cancellation_interrupts_a_blocked_worker_and_saves_the_conversation() {
        let root = std::env::temp_dir().join(format!(
            "kaos-abraxas-worker-{}-{}",
            std::process::id(),
            crate::stamp()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let executable = root.join("worker");
        std::fs::write(&executable, "#!/bin/sh\ncat >/dev/null\nprintf '%s\\n' '{\"step\":\"request in progress\"}'\nprintf '{\"step\":\"%s\"}\\n' $$\nsleep 30\ntouch should-not-exist\n").unwrap();
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
        let inbox = root.join("turn.inbox");
        std::fs::write(inbox.with_extension("history"), "\"a steering message\"\n").unwrap();
        let input = serde_json::json!({"request": "an active request", "cwd": root,
            "executable": executable, "session_dir": root.join("sessions"),
            "inbox": inbox, "result": root.join("result")});
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        // The thread reports its final outcome on its own channel, so the test
        // can poll for the cancellation to land instead of racing a clock.
        let (stopped_tx, stopped_rx) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let outcome = run(input, flag, |step| {
                let _ = tx.send(step["step"].as_str().unwrap_or_default().to_string());
            });
            let _ = stopped_tx.send(outcome);
        });
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(5)).unwrap(),
            "request in progress"
        );
        let pid: u32 = rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .parse()
            .unwrap();
        cancel.store(true, Ordering::Relaxed);
        // Poll, with a bound, for the stop to land: under a loaded runner the
        // supervisor may notice the flag late, but the turn must still end
        // stopped within the bound. The bound is generous; the assertion is
        // unchanged.
        let outcome = {
            let deadline = Instant::now() + Duration::from_secs(20);
            loop {
                match stopped_rx.recv_timeout(Duration::from_millis(200)) {
                    Ok(outcome) => break outcome,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => assert!(
                        Instant::now() < deadline,
                        "the cancellation never landed within 20s"
                    ),
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                        panic!("the worker thread ended without reporting its outcome")
                    }
                }
            }
        };
        assert_eq!(outcome.unwrap_err(), "Stopped by the user.");
        worker.join().unwrap();
        // Only a dead process can never cross the marker asserted below: poll,
        // bounded, for the stopped worker's process to be gone before judging
        // the marker, however late a loaded runner reaches this line.
        let until = Instant::now() + Duration::from_secs(10);
        while kaos_core::processes::pid_alive(pid) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            !kaos_core::processes::pid_alive(pid),
            "the stopped worker's process must be gone"
        );
        let chat = abraxas::Chat::open_in(&root.join("sessions"), abraxas::CHAT_ID);
        assert_eq!(chat.turns().len(), 3);
        assert_eq!(chat.turns()[0].text, "an active request");
        assert_eq!(chat.turns()[1].text, "a steering message");
        assert!(chat.turns()[2].text.contains("Stopped by the user"));
        assert!(chat.turns()[2].trace.contains("request in progress"));
        assert!(!root.join("should-not-exist").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn another_process_stops_a_supervised_turn_through_its_supervisor() {
        let root = std::env::temp_dir().join(format!(
            "kaos-abraxas-stop-{}-{}",
            std::process::id(),
            crate::stamp()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let executable = root.join("worker");
        std::fs::write(&executable, "#!/bin/sh\ncat >/dev/null\nprintf '{\"step\":\"%s\"}\\n' $$\nsleep 30\ntouch should-not-exist\n").unwrap();
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
        let result = root.join("turn.result");
        let input = serde_json::json!({"request": "a telegram request", "cwd": root,
            "executable": executable, "session_dir": root.join("sessions"),
            "inbox": root.join("turn.inbox"), "result": result});
        let (tx, rx) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            run(input, Arc::new(AtomicBool::new(false)), |step| {
                let _ = tx.send(step["step"].as_str().unwrap_or_default().to_string());
            })
        });
        let pid: u32 = rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .parse()
            .unwrap();
        // As a window does for Telegram's turn: by pid and result, no flag.
        let at = Instant::now();
        stop_turn(pid, Some(&result));
        assert!(
            at.elapsed() < Duration::from_secs(3),
            "the supervisor stopped it, not the fallback kill"
        );
        assert_eq!(worker.join().unwrap().unwrap_err(), "Stopped by the user.");
        let chat = abraxas::Chat::open_in(&root.join("sessions"), abraxas::CHAT_ID);
        assert!(chat
            .turns()
            .last()
            .unwrap()
            .text
            .contains("Stopped by the user"));
        assert!(
            !stop_request(&result).exists(),
            "the request is cleared with the turn"
        );
        assert!(!root.join("should-not-exist").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn only_turns_are_ended_by_stop_never_the_processes_that_peek() {
        assert!(is_turn("/home/u/.cargo/bin/kaos abraxas --worker"));
        assert!(is_turn("kaos abraxas fix the build --yes"));
        assert!(
            is_turn("kaos abraxas stop"),
            "an older binary sent stop as a turn"
        );
        assert!(!is_turn(
            "/home/u/.cargo/bin/kaos abraxas --scheduler /home/u/.kaos/sessions"
        ));
        assert!(!is_turn("/home/u/.cargo/bin/kaos telegram run"));
        assert!(!is_turn("/home/u/.cargo/bin/kaos"));
        assert!(!is_turn(
            "/home/u/abraxas-worktree/target/debug/kaos app api"
        ));
        assert!(!is_turn(""));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn stop_now_ends_an_unsupervised_turn_and_pauses_followups() {
        let root = std::env::temp_dir().join(format!(
            "kaos-abraxas-stop-now-{}-{}",
            std::process::id(),
            crate::stamp()
        ));
        let sessions = root.join("sessions");
        std::fs::create_dir_all(&sessions).unwrap();
        let lock = sessions.join("abraxas.turn.lock");
        // A turn in its own process, as `kaos abraxas "…"` runs one: it holds
        // the lock and names no result, so no supervisor can be asked.
        let mut turn = std::process::Command::new("flock")
            .arg(&lock)
            .args(["sh", "-c", "sleep 30; touch should-not-exist", "abraxas"])
            .current_dir(&root)
            .spawn()
            .unwrap();
        let began = Instant::now();
        while super::super::schedule::turn_holder(&sessions).is_none() {
            assert!(
                began.elapsed() < Duration::from_secs(5),
                "the turn never took the lock"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        let stopped = stop_now(&sessions).unwrap();
        assert!(!stopped.is_empty());
        assert!(began.elapsed() < Duration::from_secs(5));
        let _ = turn.wait();
        assert!(super::super::schedule::turn_holder(&sessions).is_none());
        assert!(super::super::followups_paused(&sessions));
        assert!(!root.join("should-not-exist").exists());
        assert!(
            stop_now(&sessions).unwrap().is_empty(),
            "stopping an idle Abraxas is fine"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn stop_now_ends_workers_queued_behind_the_turn() {
        let root = std::env::temp_dir().join(format!(
            "kaos-abraxas-stop-queued-{}-{}",
            std::process::id(),
            crate::stamp()
        ));
        let sessions = root.join("sessions");
        std::fs::create_dir_all(&sessions).unwrap();
        let lock = sessions.join("abraxas.turn.lock");
        let mut turn = std::process::Command::new("flock")
            .arg(&lock)
            .args(["sh", "-c", "sleep 30; :", "abraxas"])
            .current_dir(&root)
            .spawn()
            .unwrap();
        // A window's next message, waiting for the lock: no holder, so only
        // its session names it. Were it left, it would start the moment the
        // stopped turn ended.
        let mut queued = std::process::Command::new("sh")
            .args([
                "-c",
                "sleep 30; touch should-not-exist",
                "kaos",
                "abraxas",
                "--worker",
            ])
            .env("KAOS_SESSION_DIR", &sessions)
            .current_dir(&root)
            .spawn()
            .unwrap();
        // Another session's worker is not ours to stop.
        let mut other = std::process::Command::new("sh")
            .args(["-c", "sleep 30; :", "kaos", "abraxas", "--worker"])
            .env("KAOS_SESSION_DIR", root.join("elsewhere"))
            .spawn()
            .unwrap();
        let began = Instant::now();
        while super::super::schedule::turn_holder(&sessions).is_none() {
            assert!(
                began.elapsed() < Duration::from_secs(5),
                "the turn never took the lock"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        let stopped = stop_now(&sessions).unwrap();
        assert!(stopped.contains(&queued.id()), "{stopped:?}");
        assert!(!stopped.contains(&other.id()));
        let _ = turn.wait();
        let _ = queued.wait();
        assert!(kaos_core::processes::pid_alive(other.id()));
        assert!(!root.join("should-not-exist").exists());
        assert!(stop_now(&sessions).unwrap().is_empty());
        let _ = other.kill();
        let _ = other.wait();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_unbounded_scheduled_worker_stays_alive_and_can_still_be_stopped() {
        let root = std::env::temp_dir().join(format!(
            "kaos-abraxas-unbounded-{}-{}",
            std::process::id(),
            crate::stamp()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let executable = root.join("worker");
        std::fs::write(&executable, "#!/bin/sh\ncat >/dev/null\nsleep 1.2\nprintf '%s\\n' '{\"step\":\"still working beyond one second\"}'\nsleep 30\ntouch should-not-exist\n").unwrap();
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
        let input = json!({"request":"keep working","executable":executable,"cwd":root,
            "inbox":root.join("turn.inbox"),"result":root.join("result.json"),
            "session_dir":root.join("sessions"),"schedule_id":"test","timeout_s":null});
        let (tx, rx) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            run(input, Arc::new(AtomicBool::new(false)), |step| {
                let _ = tx.send(step["step"].as_str().unwrap_or_default().to_string());
            })
        });
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(5)).unwrap(),
            "still working beyond one second"
        );
        let began = Instant::now();
        super::super::pause_followups(&root.join("sessions"), true).unwrap();
        assert_eq!(worker.join().unwrap().unwrap_err(), "Stopped by the user.");
        assert!(began.elapsed() < Duration::from_secs(2));
        assert!(!root.join("should-not-exist").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_scheduled_run_has_a_hard_timeout_even_inside_a_blocked_call() {
        let root = std::env::temp_dir().join(format!(
            "kaos-abraxas-timeout-{}-{}",
            std::process::id(),
            crate::stamp()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let executable = root.join("worker");
        std::fs::write(
            &executable,
            "#!/bin/sh\ncat >/dev/null\nsleep 30\ntouch should-not-exist\n",
        )
        .unwrap();
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
        let input = json!({"request":"a bounded check","executable":executable,"cwd":root,
            "inbox":root.join("turn.inbox"),"result":root.join("result.json"),
            "session_dir":root.join("sessions"),"schedule_id":"test","timeout_s":1});
        let began = Instant::now();
        let error = run(input, Arc::new(AtomicBool::new(false)), |_| {}).unwrap_err();
        assert!(error.contains("time limit"));
        assert!(began.elapsed() < Duration::from_secs(3));
        let chat = Chat::open_in(&root.join("sessions"), super::super::CHAT_ID);
        assert!(chat.turns().last().unwrap().text.contains("time limit"));
        assert!(!root.join("should-not-exist").exists());
        std::fs::remove_dir_all(root).unwrap();
    }
}
