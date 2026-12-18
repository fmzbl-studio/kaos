//! Bounded detached-log I/O, performed away from the window thread.
use super::{Run, State};
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;

pub(super) const SLICE: u64 = 64 * 1024;
pub(super) const BATCH: usize = 4;

pub(super) struct Request {
    pub id: u64,
    pub process: String,
    pub offset: u64,
    pub state: State,
    pub paused: bool,
    path: PathBuf,
}

impl Request {
    pub fn new(run: &Run) -> Option<Self> {
        let process = run.detached.clone()?;
        Some(Self {
            id: run.id,
            path: kaos_core::processes::log_path(&process),
            process,
            offset: run.log_read,
            state: run.state,
            paused: run.paused,
        })
    }

    pub fn matches(&self, run: &Run) -> bool {
        run.id == self.id
            && run.detached.as_deref() == Some(&self.process)
            && run.log_read == self.offset
            && run.state == self.state
            && run.paused == self.paused
    }

    pub fn read(self) -> Readout {
        let alive = kaos_core::processes::get(&self.process).is_some_and(|record| record.alive());
        let mut bytes = Vec::new();
        let mut drained = false;
        match std::fs::File::open(&self.path) {
            Ok(mut file) => {
                if file.seek(SeekFrom::Start(self.offset)).is_ok() {
                    match (&mut file).take(SLICE).read_to_end(&mut bytes) {
                        Ok(n) => {
                            drained = (n as u64) < SLICE;
                            // Tiny lines need a work budget too: 64 KiB can
                            // otherwise contain tens of thousands of records.
                            if let Some(end) = bytes
                                .iter()
                                .enumerate()
                                .filter(|(_, b)| **b == b'\n')
                                .nth(255)
                                .map(|(at, _)| at + 1)
                            {
                                if end < bytes.len() {
                                    bytes.truncate(end);
                                    drained = false;
                                }
                            }
                            // Leave incomplete live records for the next read. A
                            // full newline-free slice still advances, bounding
                            // both memory and work for pathological output.
                            if !drained || alive {
                                if let Some(last) = bytes.iter().rposition(|b| *b == b'\n') {
                                    bytes.truncate(last + 1);
                                } else if drained {
                                    bytes.clear();
                                }
                            }
                        }
                        Err(_) => bytes.clear(),
                    }
                }
            }
            Err(error) => drained = error.kind() == std::io::ErrorKind::NotFound,
        }
        Readout {
            request: self,
            bytes,
            drained,
            alive,
        }
    }
}

pub(super) struct Readout {
    pub request: Request,
    pub bytes: Vec<u8>,
    pub drained: bool,
    pub alive: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_are_bounded_and_keep_utf8_lines_whole() {
        let path =
            std::env::temp_dir().join(format!("kaos-focus-log-slice-{}", std::process::id()));
        let line = "日本語".repeat(90) + "\n";
        std::fs::write(&path, line.repeat(1000)).unwrap();
        let request = Request {
            id: 1,
            process: "no-such-focus-test-record".into(),
            offset: 0,
            state: State::Running,
            paused: false,
            path: path.clone(),
        };
        let read = request.read();
        assert!(read.bytes.len() <= SLICE as usize);
        assert!(!read.drained);
        let text = std::str::from_utf8(&read.bytes).unwrap();
        assert!(text.lines().all(|got| got == line.trim_end()));
        let _ = std::fs::remove_file(path);
    }
}
