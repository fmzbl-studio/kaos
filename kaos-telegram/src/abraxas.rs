//! Abraxas, reached from Telegram: the same mind, conversation, turn lock,
//! inbox, schedules and auto-accept flag as the window and `kaos abraxas`.
//!
//! A turn runs through `kaos_universe::abraxas::worker::run`, the supervisor
//! the window and the scheduler use, so a Telegram message is an ordinary
//! Abraxas turn: other surfaces see it, and Stop means the same thing.

use crate::draw::{self, Chart, Dashboard, Kind, Row, Tone, Visual};
use kaos_universe::{
    abraxas::{self, schedule, worker, Vision},
    attention::{self, Change, Item},
    cosmos::Cosmos,
    multiverse::Catalog,
    ritual::Casting,
    root::Root,
    universes::{Registry, Universe},
};
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    sync::{atomic::AtomicBool, mpsc, Arc},
    thread,
};

/// Where Abraxas lives right now: the open multiverse, the Aeon a turn
/// addresses, the person's inbox and the conversation's store.
pub struct Place {
    pub catalogue: PathBuf,
    pub multiverse: String,
    pub multiverse_id: String,
    pub registry: Registry,
    pub universe: Universe,
    pub sessions: PathBuf,
}

impl Place {
    /// `aeon` empty addresses the active Aeon, as `kaos abraxas` does.
    pub fn find(aeon: &str) -> Result<Self, String> {
        let catalog = Catalog::open()?;
        let open = catalog.open_one();
        let registry = open.registry()?;
        let universe = if aeon.trim().is_empty() {
            registry.active()
        } else {
            registry.resolve(aeon)?
        };
        Ok(Self {
            catalogue: catalog.root.clone(),
            multiverse: open.name.clone(),
            multiverse_id: open.id.clone(),
            registry,
            universe,
            sessions: Root::active().sessions(),
        })
    }

    pub fn cosmos(&self) -> Cosmos {
        Cosmos::read(&self.registry)
    }
}

/// The flag every window ticks for Auto-accept: one answer for all surfaces.
fn auto_accept_flag(catalogue: &Path) -> PathBuf {
    catalogue.join("abraxas.auto-accept")
}

pub fn auto_accept(place: &Place) -> bool {
    auto_accept_flag(&place.catalogue).exists()
}

pub fn set_auto_accept(place: &Place, on: bool) -> Result<(), String> {
    let path = auto_accept_flag(&place.catalogue);
    if on {
        std::fs::write(path, "").map_err(|e| e.to_string())
    } else {
        match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        }
    }
}

pub fn sovereign(place: &Place) -> bool {
    abraxas::sovereign::granted(&place.catalogue)
}

/// A turn in flight: its progress, its outcome, and the means to stop it or
/// say more to it mid-turn.
pub struct Turn {
    pub progress: mpsc::Receiver<Value>,
    pub done: mpsc::Receiver<Result<Vision, String>>,
    pub cancel: Arc<AtomicBool>,
    pub inbox: PathBuf,
    pub registry: PathBuf,
    pub universe: String,
}

/// Start an Abraxas turn on its own thread. `model` empty follows Kaos's
/// configured model, as the window's Abraxas does.
pub fn start(
    place: &Place,
    request: &str,
    model: &str,
    cwd: &Path,
    executable: &Path,
) -> Result<Turn, String> {
    let model = if model.trim().is_empty() {
        kaos_agent::provider::Spec::parse(&kaos_agent::provider::global_model()).canonical()
    } else {
        model.trim().to_string()
    };
    let stamp = kaos_universe::stamp();
    let dir = place.catalogue.join("telegram");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let inbox = dir.join(format!("abraxas-{stamp}-{}.inbox", std::process::id()));
    // In an imaginary plane nothing is kept, so what Abraxas plans is cast.
    let auto = auto_accept(place)
        || sovereign(place)
        || kaos_universe::plane::Plane::of_registry(&place.registry.root).is_some();
    let input = json!({
        "request": request, "registry": place.registry.root, "universe": place.universe.id,
        "model": model, "cwd": cwd, "executable": executable,
        "session_dir": place.sessions, "attention_root": place.catalogue,
        "inbox": inbox, "result": inbox.with_extension("result"),
        // The bot is a headless host: its turns are not tied to a window.
        "background": true, "visual": false, "multiverse": place.multiverse_id,
        "auto_accept": auto, "surface": "telegram",
        // Behind a window's turn, wait rather than fail: one Abraxas, one
        // turn at a time, every surface in line.
        "wait": true,
    });
    let (progress_tx, progress) = mpsc::channel();
    let (done_tx, done) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let stop = cancel.clone();
    thread::spawn(move || {
        let result = worker::run(input, stop, |event| {
            let _ = progress_tx.send(event);
        });
        let _ = done_tx.send(result);
    });
    Ok(Turn {
        progress,
        done,
        cancel,
        inbox,
        registry: place.registry.root.clone(),
        universe: place.universe.id.clone(),
    })
}

/// Say more to a turn already working; it reads this between steps.
pub fn tell(turn: &Turn, message: &str) -> Result<(), String> {
    kaos_core::inbox::send(&turn.inbox, message).map_err(|e| e.to_string())?;
    kaos_universe::append_line(
        &turn.inbox.with_extension("history"),
        &serde_json::to_string(message).unwrap_or_default(),
    )
}

/// What a worker event says Abraxas is doing, for the live status line.
pub fn follow(status: &mut kaos_agent::progress::Status, event: &Value) -> Option<String> {
    let narrated = event["step"]
        .as_str()
        .and_then(kaos_agent::progress::narration)
        .or_else(|| {
            let text = kaos_agent::progress::paragraph(event["act"]["say"]["why"].as_str()?);
            (!text.is_empty()).then_some(text)
        });
    if let Some(paragraph) = narrated {
        status.said(&paragraph);
    } else if let Some(text) = event["step"].as_str() {
        status.line(text.lines().next().unwrap_or_default());
    }
    Some(status.text().to_string()).filter(|text| !text.is_empty())
}

/// Apply a saved plan the way the window's Apply button does.
pub fn apply(registry: &Path, casting: &Value) -> Result<String, String> {
    let casting = Casting::restored(casting)?;
    let outcome = kaos_universe::host::apply_casting(registry, &casting)?;
    let mut lines = vec![format!("Rites: {}", outcome.summary())];
    for (rite, answer) in outcome.applied.iter().chain(&outcome.queued) {
        lines.push(format!("✓ {rite} — {answer}"));
    }
    for (rite, error) in &outcome.failed {
        lines.push(format!("✗ {rite} — {error}"));
    }
    Ok(lines.join("\n"))
}

/// Every rite in full: its one-line reading, then each field it carries,
/// whole. `describe` cuts long charges and domains to an excerpt; the person
/// deciding on a plan reads exactly what will be done.
pub fn rites_in_full(casting: &Casting) -> String {
    if casting.rites.is_empty() {
        return casting.describe();
    }
    let mut out = String::new();
    for (index, rite) in casting.rites.iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        out.push_str(&format!("{:>2}. {}\n", index + 1, rite.describe()));
        let saved = rite.saved();
        let Some(fields) = saved.as_object() else {
            continue;
        };
        for (key, value) in fields {
            let text = match value {
                Value::Null => continue,
                Value::String(text) if text.trim().is_empty() => continue,
                Value::String(text) => text.clone(),
                Value::Array(items) if items.is_empty() => continue,
                Value::Array(items) if items.iter().all(Value::is_string) => items
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(", "),
                other => other.to_string(),
            };
            let mut lines = text.lines();
            out.push_str(&format!(
                "    {key}: {}\n",
                lines.next().unwrap_or_default()
            ));
            for line in lines {
                out.push_str(&format!("      {line}\n"));
            }
        }
    }
    out.trim_end().to_string()
}

/// Whether the host may apply this plan without a person: auto-accept on
/// and nothing destructive, or Abraxas sovereign.
pub fn applies_itself(place: &Place, casting: &Casting) -> bool {
    casting.imaginary() || sovereign(place) || (auto_accept(place) && !casting.destructive())
}

pub fn forget() -> Result<(), String> {
    abraxas::Chat::open().forget()
}

/// Stop automatic follow-ups too, as the window's Stop does.
pub fn pause(place: &Place) -> Result<(), String> {
    abraxas::pause_followups(&place.sessions, true)
}

pub fn resume(place: &Place) -> Result<(), String> {
    abraxas::pause_followups(&place.sessions, false)
}

pub fn busy(place: &Place) -> bool {
    schedule::turn_holder(&place.sessions).is_some()
}

/// The last `count` exchanges of the one conversation, oldest first.
pub fn history(count: usize) -> Vec<(bool, String, u64)> {
    let chat = abraxas::Chat::open();
    let turns = chat.turns();
    turns[turns.len().saturating_sub(count)..]
        .iter()
        .map(|turn| {
            (
                matches!(turn.role, kaos_core::sessions::Role::User),
                turn.text.clone(),
                turn.at,
            )
        })
        .collect()
}

/// Model turns in the conversation, for following other surfaces.
pub fn conversation_len(place: &Place) -> u64 {
    std::fs::metadata(place.sessions.join(format!("{}.jsonl", abraxas::CHAT_ID)))
        .map_or(0, |m| m.len())
}

pub fn needs_you(place: &Place) -> Vec<Item> {
    let mut items: Vec<Item> = attention::list(&place.catalogue)
        .into_iter()
        .filter(Item::needs_you)
        .collect();
    attention::sort_items(&mut items);
    items
}

/// Record the person's answer and return the turn request that carries it.
/// Marked delivered at once so an open window does not send it a second time.
pub fn reply(place: &Place, id: &str, text: &str) -> Result<String, String> {
    let item = attention::change(&place.catalogue, id, Change::Reply(text))?;
    let index = item.replies.len().saturating_sub(1);
    attention::change(&place.catalogue, id, Change::ReplyDelivered(index))?;
    Ok(format!(
        "[KAOS INBOX REPLY]\nInbox reply {}:{index}\n{}",
        item.id,
        item.reply_request(text)
    ))
}

pub fn done(place: &Place, id: &str) -> Result<Item, String> {
    attention::change(&place.catalogue, id, Change::Done)
}

pub fn schedules(args: &[String], executable: &Path, cwd: &Path) -> Result<String, String> {
    schedule::command(args, executable, cwd)
}

/// Results of scheduled runs, oldest first, with their files.
pub fn events(place: &Place) -> Vec<(PathBuf, Value)> {
    schedule::events(&place.sessions, &place.catalogue)
}

pub fn acknowledge(place: &Place, event: &Path) -> Result<(), String> {
    schedule::acknowledge(&place.sessions, event)
}

pub fn decode(value: &Value) -> Result<Vision, String> {
    worker::decode(value)
}

// ------------------------------------------------------------ what it sees

fn being_state(being: &kaos_universe::cosmos::Being) -> &'static str {
    if being.working() {
        "working"
    } else if being.held {
        "held"
    } else if being.paused {
        "paused"
    } else if being.busy() {
        "queued"
    } else {
        "idle"
    }
}

/// Pleroma → Aeons → Archons → beings, as text and as a picture.
pub fn roster(place: &Place) -> (String, Visual) {
    let cosmos = place.cosmos();
    let mut text = format!("**{}** · Pleroma\n", place.multiverse);
    let mut nodes = vec![(0, format!("{} (Pleroma)", place.multiverse))];
    for universe in place.registry.all() {
        let gods = cosmos.in_universe(&universe);
        let marker = if universe.id == place.universe.id {
            " ◀ addressed"
        } else {
            ""
        };
        text.push_str(&format!(
            "\n**{}** · Aeon · {} Archon(s){marker}\n",
            universe.name,
            gods.len()
        ));
        nodes.push((1, format!("{} · {} Archons", universe.name, gods.len())));
        for god in gods {
            let working = god.working();
            text.push_str(&format!(
                "- **{}** · {} being(s), {working} working{}\n",
                god.name,
                god.beings.len(),
                if god.held { " · held" } else { "" }
            ));
            nodes.push((
                2,
                format!("{} · {}/{} working", god.name, working, god.beings.len()),
            ));
            for being in god.beings.iter().take(12) {
                let queued = if being.queued > 0 {
                    format!(" · {} queued", being.queued)
                } else {
                    String::new()
                };
                text.push_str(&format!(
                    "  - {} · {}{queued}\n",
                    being.name,
                    being_state(being)
                ));
                nodes.push((
                    3,
                    format!("{} · {}{queued}", being.name, being_state(being)),
                ));
            }
            if god.beings.len() > 12 {
                text.push_str(&format!("  - … {} more\n", god.beings.len() - 12));
            }
        }
    }
    let title = format!("{} — who is where", place.multiverse);
    (text, Visual::Tree { title, nodes })
}

/// Who manages whom in each Archon, and Abraxas over the stewards.
pub fn map(place: &Place) -> Visual {
    let cosmos = place.cosmos();
    let mut edges = Vec::new();
    for god in cosmos.in_universe(&place.universe) {
        edges.push(("Abraxas".to_string(), god.name.clone(), String::new()));
        for being in &god.beings {
            if let Some(manager) = being
                .manager
                .and_then(|id| god.beings.iter().find(|b| b.id == id))
            {
                let from = if manager.id == 0 {
                    god.name.clone()
                } else {
                    manager.name.clone()
                };
                edges.push((from, being.name.clone(), String::new()));
            }
        }
        for (a, b) in &god.links {
            let name = |id: &u64| {
                god.beings
                    .iter()
                    .find(|x| x.id == *id)
                    .map(|x| x.name.clone())
            };
            if let (Some(a), Some(b)) = (name(a), name(b)) {
                edges.push((a, b, "link".into()));
            }
        }
    }
    Visual::Flow {
        title: format!("{} · {}", place.multiverse, place.universe.name),
        edges,
    }
}

pub fn tokens(place: &Place) -> Visual {
    let cosmos = place.cosmos();
    let mut data: Vec<(String, f64)> = cosmos
        .gods
        .iter()
        .map(|god| {
            let usage = god.tokens();
            (god.name.clone(), (usage.prompt + usage.output) as f64)
        })
        .filter(|(_, n)| *n > 0.0)
        .collect();
    data.sort_by(|a, b| b.1.total_cmp(&a.1));
    Visual::Chart(Chart {
        kind: Kind::Bar,
        title: "Tokens by Archon".into(),
        unit: "tok".into(),
        data,
    })
}

/// Civil date of a Unix day, without a calendar crate.
fn civil(day: i64) -> (i64, u32, u32) {
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// Abraxas's answers a day over `days`, from the conversation itself.
pub fn activity(days: i64, now: u64) -> (Visual, String) {
    let chat = abraxas::Chat::open();
    let today = (now / 86_400) as i64;
    let mut counts = vec![0f64; days as usize];
    let mut took = vec![0u64; days as usize];
    for turn in chat.turns() {
        if !matches!(turn.role, kaos_core::sessions::Role::Model) || turn.at == 0 {
            continue;
        }
        let age = today - (turn.at / 86_400) as i64;
        if (0..days).contains(&age) {
            let slot = (days - 1 - age) as usize;
            counts[slot] += 1.0;
            took[slot] += turn.took;
        }
    }
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let data = (0..days)
        .map(|k| {
            let (_, m, d) = civil(today - (days - 1 - k));
            (
                format!("{} {d}", MONTHS[(m - 1) as usize]),
                counts[k as usize],
            )
        })
        .collect();
    let total: f64 = counts.iter().sum();
    let seconds: u64 = took.iter().sum();
    let summary = format!(
        "{total:.0} answers in {days} days · {} on average",
        if total > 0.0 {
            kaos_core::run_model::clock(std::time::Duration::from_secs(seconds / total as u64))
        } else {
            "—".into()
        }
    );
    (
        Visual::Chart(Chart {
            kind: Kind::Line,
            title: "Abraxas answers a day".into(),
            unit: String::new(),
            data,
        }),
        summary,
    )
}

/// The whole picture on one card.
pub fn dashboard(place: &Place, working: bool) -> Visual {
    let cosmos = place.cosmos();
    let gods: Vec<_> = cosmos.gods.iter().collect();
    let beings: usize = gods.iter().map(|g| g.beings.len()).sum();
    let active: usize = gods.iter().map(|g| g.working()).sum();
    let queued: usize = gods
        .iter()
        .flat_map(|g| g.beings.iter())
        .map(|b| b.queued)
        .sum();
    let tokens: u64 = gods
        .iter()
        .map(|g| {
            let u = g.tokens();
            u.prompt + u.output
        })
        .sum();
    let inbox = needs_you(place).len();
    let jobs = schedule::list(&place.sessions)
        .into_iter()
        .filter(|job| {
            matches!(
                job["status"].as_str(),
                Some("pending" | "running" | "awaiting_acceptance")
            )
        })
        .count();
    let state = if working || busy(place) {
        ("Working".to_string(), Tone::Amber)
    } else if abraxas::followups_paused(&place.sessions) {
        ("Paused".to_string(), Tone::Accent)
    } else {
        ("Listening".to_string(), Tone::Moss)
    };
    let mut flags = Vec::new();
    if sovereign(place) {
        flags.push("sovereign");
    } else if auto_accept(place) {
        flags.push("auto-accept");
    }
    let subtitle = std::iter::once(format!("{} · {}", place.multiverse, place.universe.name))
        .chain(flags.iter().map(|f| f.to_string()))
        .collect::<Vec<_>>()
        .join(" · ");
    let mut rows: Vec<Row> = gods
        .iter()
        .map(|god| {
            let working = god.working();
            let queued: usize = god.beings.iter().map(|b| b.queued).sum();
            let total = god.beings.len().max(1);
            let mut detail = format!("{working}/{} working", god.beings.len());
            if queued > 0 {
                detail.push_str(&format!(" · {queued} queued"));
            }
            if god.held {
                detail.push_str(" · held");
            }
            Row {
                name: god.name.clone(),
                detail,
                share: working as f32 / total as f32,
                tone: if god.held {
                    Tone::Accent
                } else if working > 0 {
                    Tone::Moss
                } else if queued > 0 {
                    Tone::Amber
                } else {
                    Tone::Info
                },
            }
        })
        .collect();
    rows.sort_by(|a, b| {
        b.share
            .total_cmp(&a.share)
            .then_with(|| a.name.cmp(&b.name))
    });
    Visual::Dashboard(Dashboard {
        title: "Abraxas".into(),
        subtitle,
        state,
        tiles: vec![
            (
                place.registry.all().len().to_string(),
                "Aeons".into(),
                Tone::Info,
            ),
            (gods.len().to_string(), "Archons".into(), Tone::Info),
            (
                format!("{active}/{beings}"),
                "Beings working".into(),
                Tone::Moss,
            ),
            (
                queued.to_string(),
                "Queued".into(),
                if queued > 0 { Tone::Amber } else { Tone::Ink },
            ),
            (
                inbox.to_string(),
                "Needs you".into(),
                if inbox > 0 { Tone::Accent } else { Tone::Ink },
            ),
            (jobs.to_string(), "Schedules".into(), Tone::Info),
            (
                draw::amount(tokens as f64, ""),
                "Tokens spent".into(),
                Tone::Ink,
            ),
            (
                history(400)
                    .iter()
                    .filter(|(user, _, at)| !user && *at + 86_400 >= kaos_universe::stamp() / 1000)
                    .count()
                    .to_string(),
                "Answers today".into(),
                Tone::Ink,
            ),
        ],
        heading: "Archons".into(),
        rows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rites_read_in_full() {
        let message = format!(
            "Ship the release.\n{}\nReport the tag you pushed.",
            "Check every test. ".repeat(40)
        );
        let casting = Casting::restored(
            &json!({"source":"(charge ...)","universe":"origin","god":"","by":"abraxas","at":1,
            "rites":[{"rite":"charge","god":"g1","being":"Hub","message":message}]}),
        )
        .unwrap();
        let full = rites_in_full(&casting);
        assert!(full.starts_with(" 1. command Hub"), "{full}");
        assert!(
            full.contains("Report the tag you pushed."),
            "the excerpt's cut-off end is there"
        );
        assert!(
            full.contains("      Report the tag"),
            "continuation lines stay under their field"
        );
        assert!(casting.describe().len() < full.len());
    }

    #[test]
    fn calendar_days_are_civil() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(20_368), (2025, 10, 7));
        assert_eq!(civil(11_016), (2000, 2, 29));
    }

    #[test]
    fn worker_events_become_one_status_line() {
        let mut status = kaos_agent::progress::Status::default();
        assert!(
            follow(
                &mut status,
                &json!({"step":"Waiting for the current Abraxas turn to finish"})
            )
            .is_none()
                || status.text().contains("Waiting")
        );
        let said = follow(
            &mut status,
            &json!({"step":"Completed bash · 0.2s","act":{"say":{"why":"Reading the roster before charging the steward."}}}),
        );
        assert_eq!(
            said.as_deref(),
            Some("Reading the roster before charging the steward.")
        );
    }
}
