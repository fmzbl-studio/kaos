//! Append-only histories, committed by the small atomic workspace snapshot.
//!
//! A command must be saved before its receipt is delivered, but saving it must
//! not rewrite every previous receipt. Byte lengths in workspace.json commit
//! exact prefixes of these logs; an interrupted append is ignored on reopen
//! and replaced on the next write. The workspace writer lock covers both.
use super::*;
use std::io::{BufRead, Read, Seek, SeekFrom, Write};

const NAMES: [&str; 3] = ["messages", "controls", "executions"];

#[derive(Clone, Copy, Default)]
pub(super) struct Mark {
    generation: u64,
    bytes: u64,
    entries: usize,
}

#[derive(Default)]
pub(super) struct History([Mark; 3]);

impl Mark {
    pub(super) fn next_generation(self) -> Result<Self, String> {
        Ok(Self {
            generation: self
                .generation
                .checked_add(1)
                .ok_or("history generation exhausted")?,
            ..Self::default()
        })
    }

    pub(super) fn header(self) -> Value {
        json!({"generation":self.generation,"bytes":self.bytes,"entries":self.entries})
    }

    fn path(root: &Path, name: &str, mark: Mark) -> PathBuf {
        root.join("history")
            .join(format!("{name}-{}.jsonl", mark.generation))
    }

    pub(super) fn read(
        root: &Path,
        name: &str,
        saved: &Value,
        mut visit: impl FnMut(Value) -> Result<(), String>,
    ) -> Result<Self, String> {
        let mark = Mark {
            generation: saved["generation"]
                .as_u64()
                .ok_or("missing history generation")?,
            bytes: saved["bytes"].as_u64().ok_or("missing history length")?,
            entries: saved["entries"]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .ok_or("invalid history count")?,
        };
        let path = Self::path(root, name, mark);
        let mut count = 0;
        if mark.bytes > 0 {
            let file =
                std::fs::File::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            if file.metadata().map_err(|e| e.to_string())?.len() < mark.bytes {
                return Err(format!(
                    "{}: committed history is truncated",
                    path.display()
                ));
            }
            for line in std::io::BufReader::new(file.take(mark.bytes)).lines() {
                let line = line.map_err(|e| e.to_string())?;
                visit(
                    serde_json::from_str(&line).map_err(|e| format!("{}: {e}", path.display()))?,
                )?;
                count += 1;
            }
        }
        if count != mark.entries {
            return Err(format!(
                "{}: committed history count does not match",
                path.display()
            ));
        }
        Ok(mark)
    }

    pub(super) fn append<T: std::borrow::Borrow<Value>>(
        &mut self,
        root: &Path,
        name: &str,
        entries: impl ExactSizeIterator<Item = T>,
    ) -> Result<(), String> {
        let mut next = *self;
        next.entries = next
            .entries
            .checked_add(entries.len())
            .ok_or("history count exhausted")?;
        if entries.len() > 0 {
            std::fs::create_dir_all(root.join("history")).map_err(|e| e.to_string())?;
            let path = Self::path(root, name, next);
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .open(&path)
                .map_err(|e| e.to_string())?;
            if file.metadata().map_err(|e| e.to_string())?.len() < next.bytes {
                return Err(format!(
                    "{}: committed history is truncated",
                    path.display()
                ));
            }
            file.set_len(next.bytes).map_err(|e| e.to_string())?;
            file.seek(SeekFrom::Start(next.bytes))
                .map_err(|e| e.to_string())?;
            let mut writer = std::io::BufWriter::new(file);
            for entry in entries {
                serde_json::to_writer(&mut writer, entry.borrow()).map_err(|e| e.to_string())?;
                writer.write_all(b"\n").map_err(|e| e.to_string())?;
            }
            writer.flush().map_err(|e| e.to_string())?;
            next.bytes = writer.stream_position().map_err(|e| e.to_string())?;
        }
        *self = next;
        Ok(())
    }
}

impl History {
    pub(super) fn clear(&mut self) -> Result<(), String> {
        let mut next = Self::default();
        for (old, new) in self.0.iter().zip(&mut next.0) {
            new.generation = old
                .generation
                .checked_add(1)
                .ok_or("history generation exhausted")?;
        }
        *self = next;
        Ok(())
    }

    pub(super) fn restore(root: &Path, state: &mut Value) -> Result<Self, String> {
        if state["version"] != 2 {
            return Ok(Self::default());
        }
        let mut history = Self::default();
        for (index, name) in NAMES.iter().enumerate() {
            let saved = &state["history"][name];
            let mut entries = Vec::new();
            let mark = Mark::read(root, name, saved, |item| {
                entries.push(item);
                Ok(())
            })?;
            if *name == "executions" {
                state["orchestration"] = json!({"executions": entries});
            } else {
                state[name] = Value::Array(entries);
            }
            history.0[index] = mark;
        }
        Ok(history)
    }

    pub(super) fn save(&mut self, root: &Path, logs: [&[Value]; 3]) -> Result<Value, String> {
        let mut saved = json!({});
        for ((mark, entries), name) in self.0.iter_mut().zip(logs).zip(NAMES) {
            let mut next = *mark;
            if entries.len() < next.entries {
                // Clearing a workspace must leave the old committed generation
                // intact until the new workspace snapshot has been installed.
                next = next.next_generation()?;
            }
            next.append(root, name, entries[next.entries..].iter())?;
            *mark = next;
            saved[name] = mark.header();
        }
        Ok(saved)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn committed_prefix_survives_interrupted_append_retry_and_clear() {
        let temp = super::super::tests::Temp::new("history-commit");
        let root = &temp.0;
        let mut history = History::default();
        let first = vec![json!({"receipt":"first"})];
        let marker = history.save(root, [&[], &first, &[]]).unwrap();
        let mut checkpoint = json!({"version":2,"history":marker});
        let path = root.join("history/controls-0.jsonl");
        let original = std::fs::read(&path).unwrap();
        std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(b"{interrupted append")
            .unwrap();
        let mut restored = History::restore(root, &mut checkpoint).unwrap();
        assert_eq!(checkpoint["controls"], json!(first));
        let second = vec![first[0].clone(), json!({"receipt":"second"})];
        let marker = restored.save(root, [&[], &second, &[]]).unwrap();
        let mut checkpoint = json!({"version":2,"history":marker});
        History::restore(root, &mut checkpoint).unwrap();
        assert_eq!(checkpoint["controls"], json!(second));
        assert!(std::fs::read(&path).unwrap().starts_with(&original));
        let cleared = restored.save(root, [&[], &[], &[]]).unwrap();
        let mut empty = json!({"version":2,"history":cleared});
        History::restore(root, &mut empty).unwrap();
        assert_eq!(empty["controls"], json!([]));
        // Clearing cannot damage the snapshot that was committed before it.
        History::restore(root, &mut checkpoint).unwrap();
        assert_eq!(checkpoint["controls"], json!(second));
        std::fs::write(&path, b"").unwrap();
        assert!(History::restore(root, &mut checkpoint).is_err());
    }
}
