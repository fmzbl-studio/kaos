//! Sessions: a floor and the conversation that built it, kept together.
//!
//! A system without its conversation is a diagram nobody remembers the
//! reason for, and a conversation without its system is a transcript that
//! refers to something that no longer exists. They are one thing here, so
//! resuming gives you back the room as you left it: the elements where
//! you put them, what the agent said about them, and every take the
//! recorder kept.
//!
//! # Where they live
//!
//! Beside kaos's own, under the host's directory, so a session is findable
//! by the same means everything else is and nothing is hidden in a place
//! only this application knows about.

use crate::spec::{Graph, System};
use crate::takes::Takes;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Session {
    /// A short name, taken from the first thing asked, so a list of
    /// sessions reads as a list of jobs rather than of timestamps.
    pub title: String,
    /// Seconds since the epoch, when it was last written.
    pub touched: u64,
    /// Stable file identity. Older session files do not have this field;
    /// [`load`](Self::load) adopts their existing filename when reading
    /// them, so an autosave updates the old file instead of making a copy.
    #[serde(default)]
    pub id: String,
    /// The directory it was opened in.
    ///
    /// Sessions are kept in one place globally rather than scattered as
    /// dotfiles through every project — you should be able to find work
    /// you did without remembering where you were standing. But WHERE you
    /// were is most of what tells one session from another, so it is
    /// recorded, and a floor opened in a project shows that project's work
    /// first. Global storage, local relevance.
    #[serde(default)]
    pub folder: String,
    /// The system as it stood. The whole artifact — name, contract,
    /// ceiling and program — not just the drawing, so resuming gives back
    /// what the work *was* and not only what it looked like.
    #[serde(default)]
    pub system: System,
    /// What sessions held before the framework kept a whole system.
    /// Read on load, migrated into `system`, and never written again.
    #[serde(default, skip_serializing)]
    patch: Option<Graph>,
    pub takes: Takes,
    /// The transcript, as `(voice, text)` — the voice as a word rather than
    /// as a number, so an old session stays readable if the enum changes.
    pub said: Vec<(String, String)>,
}

impl Session {
    /// Where sessions are kept.
    #[must_use]
    pub fn dir() -> std::path::PathBuf {
        system_home().join("systems").join("sessions")
    }

    /// Where the studio kept sessions before it was part of Kaos.
    ///
    /// Read as a migration source and never written to. The name is the old
    /// application's and stays that way on purpose: it has to match what is
    /// actually on somebody's disk, and renaming it here would not rename it
    /// there — it would only stop finding it.
    fn legacy_dir() -> std::path::PathBuf {
        system_home().join("loki").join("sessions")
    }

    fn session_dirs() -> [std::path::PathBuf; 2] {
        [Self::dir(), Self::legacy_dir()]
    }
}

/// One root for everything this crate keeps — sessions here, components in
/// [`crate::spec::Components`] — so a portable `KAOS_HOME` moves all of it
/// together rather than splitting a person's work across two places
/// depending on which part wrote it.
fn system_home() -> std::path::PathBuf {
    crate::kaos_home()
}

impl Session {
    /// Where this was opened, shortened for a list.
    ///
    /// A home-relative path with `~`, and only the last two parts, because
    /// a list of full paths is a list nobody can scan.
    #[must_use]
    pub fn place(&self) -> String {
        if self.folder.is_empty() {
            return "somewhere".into();
        }
        let path = std::path::Path::new(&self.folder);
        let parts: Vec<_> = path
            .components()
            .rev()
            .take(2)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .map(|c| c.as_os_str().to_string_lossy().to_string())
            .collect();
        parts.join("/")
    }

    /// Whether this belongs to a directory.
    #[must_use]
    pub fn belongs_to(&self, dir: &std::path::Path) -> bool {
        !self.folder.is_empty() && std::path::Path::new(&self.folder) == dir
    }

    /// When it was touched, the way a person reads a clock.
    ///
    /// Recent things get "how long ago", because that is what you want
    /// when the answer is minutes; older things get a date, because "sixty
    /// thousand minutes ago" is not an answer. The changeover is a day.
    #[must_use]
    pub fn when(&self) -> String {
        let now = now();
        let ago = now.saturating_sub(self.touched);
        match ago {
            0..=45 => "just now".into(),
            46..=5400 => format!("{} min ago", (ago + 30) / 60),
            5401..=86_399 => format!("{}h ago", (ago + 1800) / 3600),
            _ => clock(self.touched),
        }
    }

    /// A file name from a title: readable, and safe on every filesystem.
    #[must_use]
    pub fn slug(&self) -> String {
        let mut out = String::new();
        for c in self.title.chars().take(48) {
            if c.is_ascii_alphanumeric() {
                out.push(c.to_ascii_lowercase());
            } else if !out.ends_with('-') {
                out.push('-');
            }
        }
        let trimmed = out.trim_matches('-').to_string();
        if trimmed.is_empty() {
            format!("session-{}", self.touched)
        } else {
            format!("{trimmed}-{}", self.touched)
        }
    }

    /// Write it. Returns where it went.
    pub fn save(&mut self) -> Result<std::path::PathBuf, String> {
        self.touched = now();
        if self.folder.is_empty() {
            self.folder = std::env::current_dir()
                .map(|d| d.to_string_lossy().to_string())
                .unwrap_or_default();
        }
        // `touched` is intentionally seconds-resolution because that is
        // what the picker displays. A separate identity keeps repeated
        // autosaves on one file, while the nonce prevents two new sessions
        // with the same title created in the same instant from colliding.
        if !safe_id(&self.id) {
            self.id.clear();
        }
        if self.id.is_empty() {
            static NEXT_ID: AtomicU64 = AtomicU64::new(0);
            let nonce = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0);
            self.id = format!("{}-{}-{}", self.slug(), nanos, nonce);
        }
        let dir = Session::dir();
        std::fs::create_dir_all(&dir).map_err(|e| format!("could not make room: {e}"))?;
        let path = dir.join(format!("{}.json", self.id));
        let body =
            serde_json::to_string_pretty(self).map_err(|e| format!("could not write: {e}"))?;
        // Autosaved after every turn, so this is the write most likely to be
        // interrupted — and the one whose loss costs the most. Staged and
        // renamed so an interrupted save leaves the previous session intact
        // rather than an empty file where the afternoon's work was.
        crate::spec::system::write_atomically(&path, body.as_bytes())
            .map_err(|e| format!("could not write: {e}"))?;
        Ok(path)
    }

    /// Read one back.
    pub fn load(path: &std::path::Path) -> Result<Session, String> {
        let body = std::fs::read_to_string(path).map_err(|e| format!("could not read: {e}"))?;
        let mut session: Session =
            serde_json::from_str(&body).map_err(|e| format!("that is not a session: {e}"))?;
        // `id` was added after sessions were first shipped. Use the file's
        // stem as its identity so the first save after an upgrade remains
        // an in-place update.
        // The filename is authoritative: users can move a session file,
        // and a stale or hand-edited JSON id must not make the next save
        // create a second copy (or escape the sessions directory).
        if let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) {
            if safe_id(stem) {
                session.id = stem.to_string();
            }
        }
        if !safe_id(&session.id) {
            session.id.clear();
        }
        // A session written before systems carried an envelope holds only a
        // graph. Wrap it rather than discard it: someone's work is in there,
        // and the parts it does not have are exactly the parts that default
        // harmlessly.
        if let Some(graph) = session.patch.take() {
            if session.system.graph().is_none_or(|g| g.nodes.is_empty()) {
                session.system = System::from_graph(graph);
            }
        }
        Ok(session)
    }

    /// Every session, newest first.
    ///
    /// A session that will not parse is skipped rather than fatal: one bad
    /// file must not make the rest unreachable, which is the failure that
    /// turns "resume" into "start again".
    #[must_use]
    pub fn all() -> Vec<(std::path::PathBuf, Session)> {
        let mut out = Vec::new();
        for dir in Self::session_dirs() {
            let Ok(entries) = std::fs::read_dir(dir) else {
                continue;
            };
            out.extend(
                entries
                    .filter_map(Result::ok)
                    .map(|entry| entry.path())
                    .filter(|path| {
                        path.extension()
                            .is_some_and(|extension| extension == "json")
                    })
                    .filter_map(|path| Self::load(&path).ok().map(|session| (path, session))),
            );
        }
        out.sort_by(|a, b| b.1.touched.cmp(&a.1.touched));
        out
    }

    /// Remove every saved session in the global system store.
    ///
    /// Only JSON files inside the session directory are considered. The
    /// directory itself and all other Kaos data remain untouched.
    pub fn clear_all() -> Result<usize, String> {
        let mut removed = 0;
        let mut first_error = None;
        for dir in Self::session_dirs() {
            let entries = match std::fs::read_dir(&dir) {
                Ok(entries) => entries,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => {
                    if first_error.is_none() {
                        first_error = Some(format!("could not open {}: {error}", dir.display()));
                    }
                    continue;
                }
            };
            for entry in entries {
                let Ok(entry) = entry else {
                    if first_error.is_none() {
                        first_error = Some("could not inspect a session file".to_string());
                    }
                    continue;
                };
                let path = entry.path();
                if path.extension().is_none_or(|extension| extension != "json") {
                    continue;
                }
                match std::fs::remove_file(&path) {
                    Ok(()) => {
                        if let Some(id) = path.file_stem().and_then(|s| s.to_str()) {
                            Self::forget_chat(id);
                        }
                        removed += 1;
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(error) => {
                        if first_error.is_none() {
                            first_error =
                                Some(format!("could not remove {}: {error}", path.display()));
                        }
                    }
                }
            }
        }

        match first_error {
            Some(error) => Err(format!("removed {removed} sessions, but {error}")),
            None => Ok(removed),
        }
    }

    /// The model's searchable projection belongs to this studio session and
    /// is removed with it, rather than appearing as an unrelated normal chat.
    pub(crate) fn forget_chat(id: &str) {
        let dir = Self::dir().join("memory");
        let id = format!("system-{id}");
        let _ = kaos_core::sessions::Store::new(&dir).delete(&id);
        let _ = std::fs::remove_file(kaos_core::recall::keeps_path(&dir, &id));
    }

    /// Everything, with this directory's work first.
    ///
    /// The ordering is the whole point of recording a folder: opening a
    /// studio in a project should put that project's sessions on top,
    /// while still letting you reach everything else. Within each group,
    /// newest first.
    #[must_use]
    pub fn sorted_for(dir: &std::path::Path) -> Vec<(std::path::PathBuf, Session)> {
        let mut all = Session::all();
        all.sort_by(|a, b| {
            b.1.belongs_to(dir)
                .cmp(&a.1.belongs_to(dir))
                .then(b.1.touched.cmp(&a.1.touched))
        });
        all
    }

    /// The most recent, for `--resume` with no name.
    ///
    /// Prefers this directory's work: a person typing `--resume` in a
    /// project almost always means the thing they were doing there, not
    /// whatever they touched last somewhere else.
    #[must_use]
    pub fn latest() -> Option<(std::path::PathBuf, Session)> {
        let here = std::env::current_dir().unwrap_or_default();
        Session::sorted_for(&here).into_iter().next()
    }

    /// The one whose name or file matches, for `--resume <name>`.
    ///
    /// Matched loosely on purpose: a person resuming types a word they
    /// remember, not a slug with a timestamp on the end.
    #[must_use]
    pub fn find(name: &str) -> Option<(std::path::PathBuf, Session)> {
        let want = name.trim().to_lowercase();
        let here = std::env::current_dir().unwrap_or_default();
        Session::sorted_for(&here).into_iter().find(|(path, s)| {
            s.title.to_lowercase().contains(&want)
                || path
                    .file_stem()
                    .and_then(|f| f.to_str())
                    .is_some_and(|f| f.to_lowercase().contains(&want))
        })
    }

    /// Name it from the first thing asked, if it has no name yet.
    pub fn title_from(&mut self, first_ask: &str) {
        if !self.title.trim().is_empty() {
            return;
        }
        let words: Vec<&str> = first_ask.split_whitespace().take(7).collect();
        self.title = words.join(" ");
    }

    /// A line for a list of sessions.
    #[must_use]
    pub fn summary(&self) -> String {
        let elements = self.system.graph().map_or(0, |graph| graph.nodes.len());
        format!(
            "{}  ·  {elements} element{}, {} take{}",
            if self.title.is_empty() {
                "untitled".into()
            } else {
                self.title.clone()
            },
            if elements == 1 { "" } else { "s" },
            self.takes.kept.len(),
            if self.takes.kept.len() == 1 { "" } else { "s" }
        )
    }
}

/// A date and time from seconds since the epoch, in local-ish terms.
///
/// Written out rather than pulled in: the studio needs one date on one
/// line, and a calendar crate is a dependency, a version to track and a
/// build to slow down for that. The civil-from-days arithmetic is Howard
/// Hinnant's, which is exact for every date this will ever see.
#[must_use]
pub fn clock(epoch: u64) -> String {
    let days = (epoch / 86_400) as i64;
    let secs = epoch % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    format!(
        "{d} {} {y}, {:02}:{:02}",
        MONTHS[(m as usize).saturating_sub(1).min(11)],
        secs / 3600,
        (secs % 3600) / 60
    )
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn safe_id(id: &str) -> bool {
    !id.is_empty()
        && id != "."
        && id != ".."
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::{Effort, Element};

    fn a_session() -> Session {
        let mut graph = Graph::new();
        let s = graph.place(
            Element::Source {
                text: "review the retry queue".into(),
            },
            0.0,
            0.0,
        );
        let e = graph.place(
            Element::Escalate {
                brief: "Review it.".into(),
                effort: Effort::Low,
            },
            0.0,
            0.0,
        );
        graph.connect(s, 0, e, 0);
        let mut system = System::from_graph(graph);
        system.manifest = crate::spec::Manifest::named("retry-review", "Retry review");
        let mut session = Session {
            system,
            ..Session::default()
        };
        session.title_from("review the retry queue and say what is wrong");
        session
    }

    /// A session survives the round trip whole — the system, the takes and
    /// what was said. Resuming with anything missing is worse than not
    /// resuming, because you would not know what you had lost.
    #[test]
    fn a_session_comes_back_the_way_it_went_in() {
        let mut before = a_session();
        before
            .said
            .push(("person".into(), "review the retry queue".into()));
        before
            .said
            .push(("agent".into(), "One take, checked.".into()));
        let json = serde_json::to_string(&before).expect("writes");
        let after: Session = serde_json::from_str(&json).expect("reads");
        assert_eq!(after.title, before.title);
        let graph = after.system.graph().expect("a graph-backed system");
        assert_eq!(graph.nodes.len(), 2);
        assert_eq!(graph.wires.len(), 1);
        assert_eq!(after.said.len(), 2);
        assert_eq!(after.system.manifest.name, "Retry review");
        // and it still compiles and prices to the same thing
        assert_eq!(
            after.system.build().source_hash,
            before.system.build().source_hash
        );
    }

    /// A session written before systems had an envelope still opens, with
    /// its work intact. Someone's afternoon is in that file.
    #[test]
    fn a_session_from_before_the_envelope_still_opens() {
        let legacy = serde_json::json!({
            "title": "an older session",
            "touched": 1,
            "id": "older",
            "folder": "",
            "patch": {
                "nodes": [{
                    "id": 1,
                    "element": { "Source": { "text": "ask" } },
                    "label": "",
                    "x": 0.0,
                    "y": 0.0
                }],
                "wires": [],
                "next": 1
            },
            "takes": { "kept": [] },
            "said": []
        })
        .to_string();
        let dir = std::env::temp_dir().join(format!("kaos-legacy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("room");
        let path = dir.join("older.json");
        std::fs::write(&path, legacy).expect("written");

        let session = Session::load(&path).expect("an old session still loads");
        let graph = session.system.graph().expect("migrated into a system");
        assert_eq!(graph.nodes.len(), 1, "the work survived the migration");
        assert!(session.system.validate().is_ok());

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The title comes from the first thing asked, so a list of sessions
    /// reads as a list of jobs.
    #[test]
    fn a_session_names_itself_after_the_work() {
        let session = a_session();
        assert_eq!(session.title, "review the retry queue and say what");
        assert!(session
            .slug()
            .starts_with("review-the-retry-queue-and-say-what"));
    }

    /// A title is set once. Renaming on every turn would make the same
    /// session unfindable by the name you remembered it under.
    #[test]
    fn a_title_is_not_rewritten_by_later_turns() {
        let mut session = a_session();
        let first = session.title.clone();
        session.title_from("something else entirely");
        assert_eq!(session.title, first);
    }

    /// A slug is safe whatever was typed.
    #[test]
    fn a_slug_survives_punctuation() {
        let session = Session {
            title: "fix: the ../../ retry queue!! (again)".into(),
            ..Session::default()
        };
        let slug = session.slug();
        assert!(
            slug.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'),
            "{slug}"
        );
        assert!(!slug.contains(".."), "{slug}");
    }

    /// An empty title still produces a usable file name.
    #[test]
    fn an_unnamed_session_is_still_saveable() {
        let session = Session::default();
        assert!(session.slug().starts_with("session-"));
    }

    /// Autosaving a session keeps its identity instead of deriving a new
    /// filename from every touched timestamp.
    #[test]
    fn autosaves_update_one_file() {
        use std::sync::{Mutex, OnceLock};
        static ENV_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
        let _guard = ENV_LOCK.get_or_init(|| Mutex::new(())).lock().unwrap();
        let root = std::env::temp_dir().join(format!(
            "kaos-session-save-{}-{}",
            std::process::id(),
            now()
        ));
        let previous = std::env::var_os("KAOS_HOME");
        std::env::set_var("KAOS_HOME", &root);
        let mut session = a_session();
        let first = session.save().expect("first save");
        let second = session.save().expect("autosave");
        assert_eq!(first, second);
        let files: Vec<_> = std::fs::read_dir(Session::dir())
            .expect("session directory")
            .filter_map(Result::ok)
            .collect();
        assert_eq!(files.len(), 1);
        if let Some(value) = previous {
            std::env::set_var("KAOS_HOME", value);
        } else {
            std::env::remove_var("KAOS_HOME");
        }
        std::fs::remove_dir_all(&root).expect("test directory");
    }

    /// Files written before stable identities were introduced adopt their
    /// existing stem on load, preserving in-place autosaves after upgrade.
    #[test]
    fn an_old_file_adopts_its_filename_as_identity() {
        let root = std::env::temp_dir().join(format!(
            "kaos-session-test-{}-{}",
            std::process::id(),
            now()
        ));
        std::fs::create_dir_all(&root).expect("test directory");
        let path = root.join("old-title-10.json");
        let body = serde_json::to_string(&a_session()).expect("session json");
        std::fs::write(&path, body).expect("session file");
        let loaded = Session::load(&path).expect("legacy session loads");
        assert_eq!(loaded.id, "old-title-10");
        std::fs::remove_file(&path).expect("test file");
        std::fs::remove_dir(&root).expect("test directory");
    }
}

#[cfg(test)]
mod folder_tests {
    use super::*;

    fn at(folder: &str, title: &str, touched: u64) -> Session {
        Session {
            title: title.into(),
            touched,
            folder: folder.into(),
            ..Session::default()
        }
    }

    /// This project's work comes first, and everything else is still
    /// reachable underneath — global storage, local relevance.
    #[test]
    fn the_work_you_did_here_sorts_to_the_top() {
        let here = std::path::Path::new("/work/thing");
        let mut all = [
            (
                std::path::PathBuf::from("a"),
                at("/somewhere/else", "older elsewhere", 300),
            ),
            (
                std::path::PathBuf::from("b"),
                at("/work/thing", "here, older", 100),
            ),
            (
                std::path::PathBuf::from("c"),
                at("/somewhere/else", "newest elsewhere", 900),
            ),
            (
                std::path::PathBuf::from("d"),
                at("/work/thing", "here, newer", 200),
            ),
        ];
        all.sort_by(|x, y| {
            y.1.belongs_to(here)
                .cmp(&x.1.belongs_to(here))
                .then(y.1.touched.cmp(&x.1.touched))
        });
        let titles: Vec<&str> = all.iter().map(|(_, s)| s.title.as_str()).collect();
        assert_eq!(
            titles,
            vec![
                "here, newer",
                "here, older",
                "newest elsewhere",
                "older elsewhere"
            ],
            "this folder first, each group newest first"
        );
    }

    /// A clock a person can read: minutes when the answer is minutes, a
    /// date when it is not.
    #[test]
    fn time_is_told_the_way_it_is_asked_about() {
        let now = now();
        assert_eq!(at("", "", now).when(), "just now");
        assert_eq!(at("", "", now - 300).when(), "5 min ago");
        assert_eq!(at("", "", now - 7200).when(), "2h ago");
        let old = at("", "", now - 400_000).when();
        assert!(
            old.contains(',') && old.len() > 10,
            "an old session gets a date, not a count of minutes: {old}"
        );
    }

    /// The date arithmetic is right, checked against days everyone knows.
    #[test]
    fn the_calendar_is_correct() {
        assert!(clock(0).starts_with("1 Jan 1970"), "{}", clock(0));
        // 2000-03-01, the leap-year boundary every naive implementation
        // gets wrong.
        assert!(
            clock(951_868_800).starts_with("1 Mar 2000"),
            "{}",
            clock(951_868_800)
        );
        assert!(
            clock(1_700_000_000).starts_with("14 Nov 2023"),
            "{}",
            clock(1_700_000_000)
        );
    }

    /// A path is shortened to what tells one apart from another.
    #[test]
    fn a_place_is_short_enough_to_scan() {
        assert_eq!(
            at("/Users/me/code/reviewer", "", 0).place(),
            "code/reviewer"
        );
        assert_eq!(at("", "", 0).place(), "somewhere");
    }
}
