//! A passive panel follows complete records of the window's append-only chat.
use super::{Line, Studio};
use std::io::{self, BufRead, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::mpsc::{channel, Receiver, TryRecvError};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Stamp {
    len: u64,
    modified: Option<std::time::SystemTime>,
    #[cfg(unix)]
    identity: (u64, u64),
}

impl From<std::fs::Metadata> for Stamp {
    fn from(metadata: std::fs::Metadata) -> Self {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Self {
            len: metadata.len(),
            modified: metadata.modified().ok(),
            #[cfg(unix)]
            identity: (metadata.dev(), metadata.ino()),
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Cursor {
    seen: Stamp,
    complete: u64,
}

struct Batch {
    cursor: Cursor,
    replace: bool,
    lines: Vec<Line>,
}

impl Cursor {
    fn read(self, path: &Path) -> io::Result<Batch> {
        let mut file = std::fs::File::open(path)?;
        let seen = Stamp::from(file.metadata()?);
        let mut append = self.complete > 0 && seen.len > self.seen.len;
        #[cfg(unix)]
        {
            append &= self.seen.identity == seen.identity;
        }
        let mut complete = if append { self.complete } else { 0 };
        file.seek(SeekFrom::Start(complete))?;
        let mut reader = io::BufReader::new(file.take(seen.len - complete));
        let mut bytes = Vec::new();
        let mut lines = Vec::new();
        loop {
            bytes.clear();
            reader.read_until(b'\n', &mut bytes)?;
            if bytes.last() != Some(&b'\n') {
                break;
            }
            complete += bytes.len() as u64;
            if let Some(line) = super::decode_line(&bytes) {
                lines.push(line);
            }
        }
        Ok(Batch {
            cursor: Cursor { seen, complete },
            replace: !append,
            lines,
        })
    }
}

#[derive(Default)]
pub(super) struct Mirror {
    cursor: Cursor,
    reading: Option<Receiver<io::Result<Batch>>>,
}

impl Studio {
    pub(super) fn follow_conversation(&mut self) {
        let path = self.root().join("abraxas.jsonl");
        let mirror = &mut self.mirror;
        if let Some(rx) = &mirror.reading {
            match rx.try_recv() {
                Ok(Ok(batch)) => {
                    mirror.cursor = batch.cursor;
                    if batch.replace {
                        self.conversation = batch.lines;
                    } else {
                        self.conversation.extend(batch.lines);
                    }
                }
                Err(TryRecvError::Empty) => return,
                Ok(Err(_)) | Err(TryRecvError::Disconnected) => {}
            }
            mirror.reading = None;
        }
        match std::fs::metadata(&path) {
            Ok(m) if Stamp::from(m.clone()) != mirror.cursor.seen => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                if mirror.cursor.complete > 0 {
                    self.conversation.clear();
                }
                mirror.cursor = Cursor::default();
                return;
            }
            _ => return,
        }
        let cursor = mirror.cursor;
        let wake = self.wake.clone();
        let (tx, rx) = channel();
        if std::thread::Builder::new()
            .name("kaos-chat-mirror".into())
            .spawn(move || {
                let _ = tx.send(cursor.read(&path));
                if let Some(wake) = wake {
                    wake.request_repaint();
                }
            })
            .is_ok()
        {
            mirror.reading = Some(rx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn mirror_only_decodes_appends_and_waits_for_complete_records() {
        let root = super::super::tests::scratch("mirror-append");
        let path = root.join("abraxas.jsonl");
        let line = "{\"user\":true,\"text\":\"archive\"}\n";
        std::fs::write(&path, line.repeat(10_000)).unwrap();
        let first = Cursor::default().read(&path).unwrap();
        assert!(first.replace);
        assert_eq!(first.lines.len(), 10_000);
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        let next = "{\"text\":\"🪐\"}\n".as_bytes();
        file.write_all(&next[..11]).unwrap();
        let partial = first.cursor.read(&path).unwrap();
        assert!(partial.lines.is_empty());
        assert_eq!(partial.cursor.complete, first.cursor.complete);
        file.write_all(&next[11..]).unwrap();
        let added = partial.cursor.read(&path).unwrap();
        assert!(!added.replace);
        assert_eq!(added.lines.len(), 1);
        assert_eq!(added.lines[0].text, "🪐");
        std::fs::write(&path, line).unwrap();
        let reset = added.cursor.read(&path).unwrap();
        assert!(reset.replace);
        assert_eq!(reset.lines.len(), 1);
        let _ = std::fs::remove_dir_all(root);
    }
}
