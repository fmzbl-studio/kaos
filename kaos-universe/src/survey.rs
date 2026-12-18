//! Read once, reuse many: the survey cache.
//!
//! The failure data counted unread evidence — survey turns whose findings no
//! other being ever saw. The repair is a store, not a policy: a reader that
//! surveys something writes a summary keyed by the path, and every later
//! reader reuses it. Invalidation is by mtime, so a summary is trusted only
//! while the file it describes is unchanged, and a changed file costs exactly
//! one re-read.
//!
//! The store is JSON on disk beside the workspace, so it survives a restart
//! and is inspectable without a model call. A stale entry is never silently
//! returned: [`Survey::get`] reports why it refused, and the caller decides.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// One stored survey of one path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The summary another being may reuse.
    pub summary: String,
    /// Size in bytes when surveyed.
    pub bytes: u64,
    /// Modification time in whole seconds when surveyed.
    pub mtime: u64,
    /// Who surveyed it.
    pub by: String,
    /// When the survey was written, in whole seconds.
    pub at: u64,
}

/// Why a cached summary could not be reused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Miss {
    /// Nothing has surveyed this path.
    Unknown,
    /// The file changed since it was surveyed.
    Changed { was: u64, now: u64 },
    /// The file is gone.
    Gone,
}

impl Miss {
    pub fn line(&self, path: &str) -> String {
        match self {
            Miss::Unknown => format!("no survey of {path} yet"),
            Miss::Changed { was, now } => {
                format!("{path} changed since it was surveyed (mtime {was} -> {now})")
            }
            Miss::Gone => format!("{path} is gone"),
        }
    }
}

/// A read-once survey cache, keyed by path.
#[derive(Clone, Debug, Default)]
pub struct Survey {
    root: PathBuf,
    entries: BTreeMap<String, Entry>,
}

impl Survey {
    /// Open the cache kept at `root/surveys.json`, loading what is there.
    pub fn open(root: &Path) -> Survey {
        let path = root.join("surveys.json");
        let entries = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| parse(&text))
            .unwrap_or_default();
        Survey {
            root: root.to_path_buf(),
            entries,
        }
    }

    /// How many summaries are held.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Read a reusable summary of `path`.
    ///
    /// A hit costs no model call and no disk read of the surveyed file; a miss
    /// says which kind it is, so a caller may choose to survey or to report.
    pub fn get(&self, path: &str) -> Result<&Entry, Miss> {
        let entry = self.entries.get(path).ok_or(Miss::Unknown)?;
        match stat(Path::new(path)) {
            Some((bytes, mtime)) if mtime == entry.mtime && bytes == entry.bytes => Ok(entry),
            Some((_, mtime)) => Err(Miss::Changed {
                was: entry.mtime,
                now: mtime,
            }),
            None => Err(Miss::Gone),
        }
    }

    /// Store a survey of `path`, attributed to `by`.
    pub fn put(&mut self, path: &str, summary: &str, by: &str) {
        let (bytes, mtime) = stat(Path::new(path)).unwrap_or((0, 0));
        self.entries.insert(
            path.to_string(),
            Entry {
                summary: summary.to_string(),
                bytes,
                mtime,
                by: by.to_string(),
                at: now(),
            },
        );
    }

    /// Forget one path, forcing a re-read.
    pub fn forget(&mut self, path: &str) -> bool {
        self.entries.remove(path).is_some()
    }

    /// Drop every entry whose file has changed or gone, reporting the paths
    /// dropped. This is the pass a restart runs before trusting the cache.
    pub fn invalidate(&mut self) -> Vec<String> {
        let stale: Vec<String> = self
            .entries
            .keys()
            .filter(|path| self.get(path).is_err())
            .cloned()
            .collect();
        for path in &stale {
            self.entries.remove(path);
        }
        stale
    }

    /// Write the cache back to disk, atomically enough for a restart.
    pub fn save(&self) -> Result<(), String> {
        let mut out = String::from("{\n");
        for (index, (path, entry)) in self.entries.iter().enumerate() {
            out.push_str(&format!(
                "  {}{}\n",
                serde_json::to_string(path).map_err(|error| error.to_string())?,
                format_args!(
                    ": {{\"summary\":{},\"bytes\":{},\"mtime\":{},\"by\":{},\"at\":{}}}",
                    serde_json::to_string(&entry.summary).map_err(|e| e.to_string())?,
                    entry.bytes,
                    entry.mtime,
                    serde_json::to_string(&entry.by).map_err(|e| e.to_string())?,
                    entry.at
                )
            ));
            if index + 1 != self.entries.len() {
                let last = out.pop() == Some('\n');
                out.push(',');
                if last {
                    out.push('\n');
                }
            }
        }
        out.push_str("}\n");
        let path = self.root.join("surveys.json");
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let temporary = path.with_extension("json.tmp");
        std::fs::write(&temporary, out).map_err(|error| error.to_string())?;
        std::fs::rename(&temporary, &path).map_err(|error| error.to_string())
    }
}

fn parse(text: &str) -> Option<BTreeMap<String, Entry>> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    let object = value.as_object()?;
    let mut entries = BTreeMap::new();
    for (path, raw) in object {
        entries.insert(
            path.clone(),
            Entry {
                summary: raw["summary"].as_str()?.to_string(),
                bytes: raw["bytes"].as_u64()?,
                mtime: raw["mtime"].as_u64()?,
                by: raw["by"].as_str().unwrap_or("").to_string(),
                at: raw["at"].as_u64().unwrap_or(0),
            },
        );
    }
    Some(entries)
}

fn stat(path: &Path) -> Option<(u64, u64)> {
    let metadata = std::fs::metadata(path).ok()?;
    let mtime = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|since| since.as_secs())
        .unwrap_or(0);
    Some((metadata.len(), mtime))
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kaos-survey-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_survey_is_reused_without_reading_the_file_again() {
        let dir = temp("reuse");
        let target = dir.join("source.rs");
        std::fs::write(&target, "fn main() {}\n").unwrap();
        let mut survey = Survey::open(&dir);
        survey.put(target.to_str().unwrap(), "a main function", "Seer");
        let hit = survey.get(target.to_str().unwrap()).unwrap();
        assert_eq!(hit.summary, "a main function");
        assert_eq!(hit.by, "Seer");
    }

    #[test]
    fn a_changed_file_invalidates_its_summary_and_reports_why() {
        let dir = temp("invalidate");
        let target = dir.join("source.rs");
        std::fs::write(&target, "fn main() {}\n").unwrap();
        let mut survey = Survey::open(&dir);
        survey.put(target.to_str().unwrap(), "a main function", "Seer");
        std::thread::sleep(std::time::Duration::from_millis(1100));
        std::fs::write(&target, "fn main() { work(); }\n").unwrap();
        match survey.get(target.to_str().unwrap()) {
            Err(Miss::Changed { was, now }) => assert!(now > was, "{was} -> {now}"),
            other => panic!("expected a change, got {other:?}"),
        }
        assert_eq!(survey.invalidate(), vec![target.to_str().unwrap()]);
        assert!(survey.is_empty());
    }

    #[test]
    fn an_unknown_path_and_a_gone_file_are_distinguished() {
        let dir = temp("misses");
        let missing = dir.join("never-there.rs");
        let survey = Survey::open(&dir);
        assert_eq!(survey.get(missing.to_str().unwrap()), Err(Miss::Unknown));
        let mut survey = survey;
        survey.put(missing.to_str().unwrap(), "nothing", "Seer");
        assert_eq!(survey.get(missing.to_str().unwrap()), Err(Miss::Gone));
        assert!(survey
            .get(missing.to_str().unwrap())
            .unwrap_err()
            .line(missing.to_str().unwrap())
            .contains("gone"));
    }

    #[test]
    fn the_cache_survives_a_restart() {
        let dir = temp("restart");
        let target = dir.join("source.rs");
        std::fs::write(&target, "fn main() {}\n").unwrap();
        let mut survey = Survey::open(&dir);
        survey.put(target.to_str().unwrap(), "a main function", "Seer");
        survey.save().unwrap();
        drop(survey);
        let reopened = Survey::open(&dir);
        assert_eq!(reopened.len(), 1);
        assert_eq!(
            reopened.get(target.to_str().unwrap()).unwrap().summary,
            "a main function",
            "a summary written before the restart is reused after it"
        );
    }
}
