//! The memdex: memory shown as an index, fetched by key.
//!
//! A prompt used to carry memory as prose — recent turns, a digest, a list of
//! facts — and every surface paid for it again on every turn, whether the model
//! needed it or not. The memdex carries the memory's *index* instead: one short
//! line per memory, a content-addressed key and a few words of gist, the way a
//! hash table shows its keys and keeps its values elsewhere. A model that needs
//! the whole of one asks `recall` for its key and gets exactly that memory,
//! read with one seek; the rest cost it a line each.
//!
//! ```text
//! m:3f9a1c2b #12 user 09-23 "the staging deploy must never touch prod…"
//! m:b71e04d9 ×7 Warden found regression 09-24 "in the payment tests"
//! ```
//!
//! # One store, any memory
//!
//! A store is a directory holding two append-only files: `blob`, every
//! memory's full text, each distinct text once; and `table`, one line per
//! entry (its key, where its text sits in the blob, when, what kind, a gist)
//! and one per repeat sighting. A host's conversations, its chronicles and its
//! agents' observations all index into stores of the same shape, so one
//! `recall` resolves a key wherever the prompt that showed it came from.
//!
//! # Memory first
//!
//! [`observe`](crate::memdex::observe) puts the same store in front of the actions an agent takes to
//! look at the world. A read-only command or file read is sealed with a
//! fingerprint of everything it can read; an identical action whose seal still
//! holds is answered from memory, by key, instead of being run again.
//!
//! # Only the changes
//!
//! Nothing here re-reads a memory to index it. A source records a *cursor* —
//! how far it has been indexed — and [`Store::sync`](crate::memdex::Store::sync) hands the caller only the
//! position it left off at, so only what arrived since is hashed. The table is
//! held in-process between calls and, when it grows, only its appended bytes
//! are read: a second window, the background host and a God agent writing the
//! same store each pay for their own appends and read one another's tails.
//!
//! # Content addressed
//!
//! A key is the FNV-1a hash of a memory's kind and text. The same text
//! arriving twice is one entry seen twice, not two entries — which is itself
//! compression: a fact the chronicle records forty times is one line `×40`.
//! Keys render at eight hex digits and grow only where two keys share them.

use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

/// How a key is written in a prompt: `m:` then hex. The prefix makes a key
/// findable in any text a model writes back, without a schema.
pub const PREFIX: &str = "m:";

/// The fewest hex digits a key is shown with. Eight is 32 bits: a store would
/// need tens of thousands of memories before two shared one, and when two do
/// both grow a digit rather than becoming ambiguous.
pub const SHORT: usize = 8;

/// The longest gist, in characters. Enough to recognise a memory by, never
/// enough to answer from — that is what the key is for.
pub const GIST: usize = 56;

/// The largest memory a store keeps whole. A pasted file is a memory too, but
/// one that would make every fetch of it a prompt's worth; the head stands in,
/// and the source it came from still holds all of it.
pub const MAX_TEXT: usize = 64 * 1024;

/// Environment: extra stores (a path list, like `PATH`) that `recall` also
/// resolves keys in. A host sets it for an agent it spawns so the keys the
/// agent's prompt shows resolve in that agent's process. Hosts with their own
/// variable read it with [`stores_from_env_var`].
pub const STORES_ENV: &str = "REBIS_MEMDEX_STORES";

pub mod observe;

/// One memory arriving to be indexed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// When it happened, in whatever unit its source counts (the chronicle
    /// uses milliseconds, sessions seconds); only compared within a store.
    pub at: u64,
    /// What it is: `user`, `assistant`, `fact`, … Part of the key.
    pub kind: String,
    /// How its own source names it — a turn number, a subject — shown beside
    /// the key so a reader can place it. Not part of the key.
    pub reference: String,
    /// The memory itself.
    pub text: String,
}

/// One indexed memory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Content address: [`key_of`] its kind and text.
    pub key: u64,
    /// When it was first indexed.
    pub first: u64,
    /// When it was last seen.
    pub last: u64,
    /// How many times it has been seen.
    pub count: u64,
    /// What it is; part of the key.
    pub kind: String,
    /// How its source names it; not part of the key.
    pub reference: String,
    /// A few words to recognise it by.
    pub gist: String,
    offset: u64,
    len: u64,
}

/// The table as this process last read it.
#[derive(Default)]
struct Table {
    /// Sequential access for filtered projections. Sightings update in place.
    entries: Vec<Entry>,
    positions: HashMap<u64, usize>,
    /// Keys sorted, for the shortest unambiguous rendering.
    sorted: BTreeSet<u64>,
    cursors: HashMap<String, String>,
    /// How many bytes of the table file this has consumed.
    read: u64,
}

impl Table {
    fn entry(&self, key: u64) -> Option<&Entry> {
        self.positions.get(&key).map(|&i| &self.entries[i])
    }

    /// Take in whatever the table file gained since the last read.
    fn catch_up(&mut self, path: &Path) {
        let Ok(mut file) = File::open(path) else {
            // Gone — forgotten — so nothing it held may still be fetched.
            if self.read > 0 {
                *self = Table::default();
            }
            return;
        };
        let size = file.metadata().map(|meta| meta.len()).unwrap_or(0);
        if size < self.read {
            // Replaced underneath us (deleted and rebuilt): start over.
            *self = Table::default();
        }
        if size == self.read || file.seek(SeekFrom::Start(self.read)).is_err() {
            return;
        }
        let mut tail = Vec::with_capacity(usize::try_from(size - self.read).unwrap_or(0));
        if file.read_to_end(&mut tail).is_err() {
            return;
        }
        // Only whole lines: a writer in another process may be mid-append.
        let Some(end) = tail.iter().rposition(|byte| *byte == b'\n') else {
            return;
        };
        for line in String::from_utf8_lossy(&tail[..=end]).lines() {
            self.apply(line);
        }
        self.read += end as u64 + 1;
    }

    fn apply(&mut self, line: &str) {
        let fields: Vec<&str> = line.split('\t').collect();
        match fields.as_slice() {
            ["E", key, offset, len, at, kind, reference, gist] => {
                let (Ok(key), Ok(offset), Ok(len), Ok(at)) = (
                    u64::from_str_radix(key, 16),
                    offset.parse(),
                    len.parse(),
                    at.parse(),
                ) else {
                    return;
                };
                if self.positions.contains_key(&key) {
                    return;
                }
                self.positions.insert(key, self.entries.len());
                self.sorted.insert(key);
                self.entries.push(Entry {
                    key,
                    first: at,
                    last: at,
                    count: 1,
                    kind: unescape(kind),
                    reference: unescape(reference),
                    gist: unescape(gist),
                    offset,
                    len,
                });
            }
            ["S", key, at] => {
                let (Ok(key), Ok(at)) = (u64::from_str_radix(key, 16), at.parse::<u64>()) else {
                    return;
                };
                if let Some(&position) = self.positions.get(&key) {
                    let entry = &mut self.entries[position];
                    entry.count += 1;
                    entry.last = entry.last.max(at);
                }
            }
            ["C", source, watermark] => {
                self.cursors.insert(unescape(source), unescape(watermark));
            }
            _ => {}
        }
    }
}

type Tables = Mutex<HashMap<PathBuf, Arc<Mutex<Table>>>>;

/// Every store this process has opened, by directory: opening one twice reads
/// its table once.
fn tables() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(|| Mutex::new(HashMap::new()))
}

/// A memdex store: a directory of memories, indexed.
#[derive(Clone)]
pub struct Store {
    dir: PathBuf,
    table: Arc<Mutex<Table>>,
}

impl std::fmt::Debug for Store {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Store")
            .field("dir", &self.dir)
            .finish_non_exhaustive()
    }
}

impl Store {
    /// Open the store at `dir`. Nothing is created until something is indexed,
    /// so opening a store for a conversation that never grows costs nothing.
    #[must_use]
    pub fn open(dir: &Path) -> Store {
        let table = {
            let mut known = tables()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            known
                .entry(dir.to_path_buf())
                .or_insert_with(|| Arc::new(Mutex::new(Table::default())))
                .clone()
        };
        let store = Store {
            dir: dir.to_path_buf(),
            table,
        };
        store.with(|_| ());
        store
    }

    /// Where this store lives.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn table_path(&self) -> PathBuf {
        self.dir.join("table")
    }

    fn blob_path(&self) -> PathBuf {
        self.dir.join("blob")
    }

    /// Run `f` on the table, caught up with the file first.
    fn with<T>(&self, f: impl FnOnce(&mut Table) -> T) -> T {
        let mut table = self
            .table
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        table.catch_up(&self.table_path());
        f(&mut table)
    }

    /// How far `source` has been indexed, as it last said.
    #[must_use]
    pub fn cursor(&self, source: &str) -> Option<String> {
        self.with(|table| table.cursors.get(source).cloned())
    }

    /// Index what `source` gained since its cursor.
    ///
    /// `fetch` is handed the cursor (`None` the first time) and answers the
    /// items that arrived after it, with the cursor that now covers them. It
    /// is called once, and only reads what is new; if it answers the cursor
    /// it was given and nothing else, nothing is written at all.
    ///
    /// # Errors
    ///
    /// The store's directory or files cannot be written.
    pub fn sync(
        &self,
        source: &str,
        fetch: impl FnOnce(Option<&str>) -> (Vec<Item>, String),
    ) -> Result<usize, String> {
        let before = self.cursor(source);
        let (items, after) = fetch(before.as_deref());
        if items.is_empty() && before.as_deref() == Some(after.as_str()) {
            return Ok(0);
        }
        self.ingest(Some((source, &after)), items)
    }

    /// Index `items` now, and — when `cursor` is given — record that the
    /// source it names is indexed up to there, in the same append.
    ///
    /// # Errors
    ///
    /// The store's directory or files cannot be written.
    pub fn ingest(&self, cursor: Option<(&str, &str)>, items: Vec<Item>) -> Result<usize, String> {
        fs::create_dir_all(&self.dir).map_err(|error| error.to_string())?;
        let mut table_file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.table_path())
            .map_err(|error| error.to_string())?;
        // One writer at a time across processes: the blob offset an entry
        // records must be the one its text actually landed at.
        table_file.lock().map_err(|error| error.to_string())?;
        let mut blob = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.blob_path())
            .map_err(|error| error.to_string())?;
        let mut offset = blob.metadata().map(|meta| meta.len()).unwrap_or(0);
        let mut table = self
            .table
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        table.catch_up(&self.table_path());
        let mut lines = String::new();
        let mut texts: Vec<u8> = Vec::new();
        let mut fresh = 0;
        for item in items {
            let text = head(&item.text, MAX_TEXT);
            if text.trim().is_empty() {
                continue;
            }
            let key = key_of(&item.kind, text);
            let line = match table.entry(key) {
                // Seen before: one more sighting, only when it is later than
                // the last — so re-offering a boundary item is idempotent.
                Some(entry) if item.at > entry.last => format!("S\t{key:016x}\t{}\n", item.at),
                Some(_) => continue,
                None => {
                    fresh += 1;
                    let line = format!(
                        "E\t{key:016x}\t{offset}\t{}\t{}\t{}\t{}\t{}\n",
                        text.len(),
                        item.at,
                        escape(&item.kind),
                        escape(&item.reference),
                        escape(&gist(text))
                    );
                    texts.extend_from_slice(text.as_bytes());
                    offset += text.len() as u64;
                    line
                }
            };
            // Applied now so a repeat later in this same batch is a sighting.
            table.apply(line.trim_end_matches('\n'));
            lines.push_str(&line);
        }
        if let Some((source, watermark)) = cursor.filter(|(source, watermark)| {
            table.cursors.get(*source).map(String::as_str) != Some(*watermark)
        }) {
            let line = format!("C\t{}\t{}\n", escape(source), escape(watermark));
            table.apply(line.trim_end_matches('\n'));
            lines.push_str(&line);
        }
        if lines.is_empty() {
            return Ok(0);
        }
        // Blob first: an entry must never point past the blob's end.
        blob.write_all(&texts).map_err(|error| error.to_string())?;
        table_file
            .write_all(lines.as_bytes())
            .map_err(|error| error.to_string())?;
        table.read += lines.len() as u64;
        Ok(fresh)
    }

    /// Every entry, in the order it was first indexed.
    #[must_use]
    pub fn entries(&self) -> Vec<Entry> {
        self.with(|table| table.entries.clone())
    }

    /// The most recently indexed entry that `matches`, if any.
    #[must_use]
    pub fn latest(&self, matches: impl Fn(&Entry) -> bool) -> Option<Entry> {
        self.with(|table| {
            table
                .entries
                .iter()
                .rev()
                .find(|entry| matches(entry))
                .cloned()
        })
    }

    /// The blob's size in bytes: what the store's texts occupy on disk.
    #[must_use]
    pub fn bytes(&self) -> u64 {
        fs::metadata(self.blob_path()).map_or(0, |meta| meta.len())
    }

    /// How many distinct memories the store holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.with(|table| table.entries.len())
    }

    /// Whether it holds none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The entry a key names — written `m:3f9a1c2b` or bare hex, at least six
    /// digits — with its full text.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<(Entry, String)> {
        let hex = key.trim().trim_start_matches(PREFIX).to_ascii_lowercase();
        if hex.len() < 6 || hex.len() > 16 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let low = u64::from_str_radix(&format!("{hex:0<16}"), 16).ok()?;
        let high = u64::from_str_radix(&format!("{hex:f<16}"), 16).ok()?;
        let entry = self.with(|table| {
            let mut found = table.sorted.range(low..=high).copied();
            let first = found.next()?;
            // Ambiguous: two memories answer this prefix, so it names neither.
            if found.next().is_some() {
                return None;
            }
            table.entry(first).cloned()
        })?;
        let text = self.text(&entry)?;
        Some((entry, text))
    }

    /// An entry's full text: one seek, one read.
    #[must_use]
    pub fn text(&self, entry: &Entry) -> Option<String> {
        let mut blob = File::open(self.blob_path()).ok()?;
        blob.seek(SeekFrom::Start(entry.offset)).ok()?;
        let mut bytes = vec![0; usize::try_from(entry.len).ok()?];
        blob.read_exact(&mut bytes).ok()?;
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// The key as a prompt shows it: `m:` and the fewest hex digits — at
    /// least [`SHORT`] — that no other key in this store shares.
    #[must_use]
    pub fn short(&self, key: u64) -> String {
        self.with(|table| short_in(&table.sorted, key))
    }

    /// One index line per entry, newest last, within `budget` bytes.
    ///
    /// The line is a pure function of the entry, so an index over a store that
    /// only grows is itself append-only — the cache-stable shape a provider's
    /// prompt cache rewards. Entries that do not fit are counted, oldest
    /// first, in one line: they are still a `recall` away.
    #[must_use]
    pub fn render(&self, entries: &[Entry], budget: usize) -> String {
        self.with(|table| render_index(&table.sorted, entries.iter().rev(), budget, 0).1)
    }

    /// Render matching entries in first-seen order without cloning the archive.
    /// Returns the total matching count (including omitted entries) and the index.
    /// The predicate runs under the store lock and must not call back into it.
    #[must_use]
    pub fn render_matching(
        &self,
        budget: usize,
        matches: impl Fn(&Entry) -> bool,
    ) -> (usize, String) {
        self.with(|table| {
            let newest = table.entries.iter().rev().filter(|entry| matches(entry));
            render_index(&table.sorted, newest, budget, 0)
        })
    }

    /// Like [`Self::render_matching`], ordered by last sighting. Equal times
    /// retain first-seen order. The predicate must not re-enter the store.
    #[must_use]
    pub fn render_recent_matching(
        &self,
        budget: usize,
        matches: impl Fn(&Entry) -> bool,
    ) -> (usize, String) {
        self.with(|table| {
            // No line is shorter than a key, space, two quotes and newline.
            // Partition borrowed positions and sort only the possible suffix.
            let capacity = budget / (PREFIX.len() + SHORT + 4);
            let mut positions: Vec<_> = table
                .entries
                .iter()
                .enumerate()
                .filter_map(|(i, entry)| matches(entry).then_some(i))
                .collect();
            let omitted = positions.len().saturating_sub(capacity);
            let order = |&i: &usize| (table.entries[i].last, i);
            if omitted > 0 {
                positions.select_nth_unstable_by_key(omitted - 1, order);
            }
            let suffix = &mut positions[omitted..];
            suffix.sort_unstable_by_key(order);
            let newest = suffix.iter().rev().map(|&i| &table.entries[i]);
            render_index(&table.sorted, newest, budget, omitted)
        })
    }

    /// Entries whose gist or text holds the words of `query`, best first.
    ///
    /// Gists are searched from memory; a text is read from the blob only for
    /// an entry whose gist did not already answer, and only up to `limit`
    /// hits.
    #[must_use]
    pub fn search(&self, query: &str, limit: usize) -> Vec<(Entry, String)> {
        let terms: Vec<String> = query
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| word.chars().count() >= 3)
            .map(str::to_lowercase)
            .collect();
        if terms.is_empty() {
            return Vec::new();
        }
        let blob = fs::read(self.blob_path()).unwrap_or_default();
        let mut scored: Vec<(usize, u64, Entry, String)> = self
            .entries()
            .into_iter()
            .filter_map(|entry| {
                let start = usize::try_from(entry.offset).ok()?;
                let end = start.checked_add(usize::try_from(entry.len).ok()?)?;
                let text = String::from_utf8_lossy(blob.get(start..end)?).into_owned();
                let folded = format!("{} {} {}", entry.reference, entry.gist, text).to_lowercase();
                let score = terms.iter().filter(|term| folded.contains(*term)).count();
                (score > 0).then_some((score, entry.last, entry, text))
            })
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
        scored
            .into_iter()
            .take(limit)
            .map(|(_, _, entry, text)| (entry, text))
            .collect()
    }
}

/// The key of a memory: FNV-1a over its kind and its text.
///
/// FNV rather than the standard library's hasher, whose output is allowed to
/// change between releases — a key is written to disk and into prompts, so it
/// must mean the same memory tomorrow.
#[must_use]
pub fn key_of(kind: &str, text: &str) -> u64 {
    const BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut hash = BASIS;
    for byte in kind.bytes().chain([0]).chain(text.bytes()) {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(PRIME);
    }
    // FNV alone lets "chapter 1" and "chapter 2" differ in one hex digit —
    // keys a model can mistype into each other. A finalizer (MurmurHash3's)
    // makes every input bit move every output digit.
    hash ^= hash >> 33;
    hash = hash.wrapping_mul(0xff51_afd7_ed55_8ccd);
    hash ^= hash >> 33;
    hash = hash.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    hash ^ (hash >> 33)
}

/// A few words to recognise a memory by: its first line, whitespace folded,
/// cut at a word.
#[must_use]
pub fn gist(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    let folded = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if folded.chars().count() <= GIST {
        return folded;
    }
    let cut: String = folded.chars().take(GIST).collect();
    let cut = cut.rsplit_once(' ').map_or(cut.as_str(), |(head, _)| head);
    format!("{cut}\u{2026}")
}

/// Every key written in `text`: `m:` and six to sixteen hex digits.
#[must_use]
pub fn keys_in(text: &str) -> Vec<String> {
    let mut keys = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(PREFIX) {
        let after = &rest[at + PREFIX.len()..];
        let hex: String = after
            .chars()
            .take_while(char::is_ascii_hexdigit)
            .take(17)
            .collect();
        let boundary = at == 0 || !rest[..at].ends_with(|c: char| c.is_alphanumeric());
        if boundary && (6..=16).contains(&hex.len()) {
            let key = format!("{PREFIX}{}", hex.to_ascii_lowercase());
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
        rest = &after[hex.len().min(after.len())..];
    }
    keys
}

/// The stores named by [`STORES_ENV`].
#[must_use]
pub fn stores_from_env() -> Vec<PathBuf> {
    stores_from_env_var(STORES_ENV)
}

/// The stores named by the path list in the environment variable `name`.
#[must_use]
pub fn stores_from_env_var(name: &str) -> Vec<PathBuf> {
    std::env::var_os(name)
        .map(|paths| std::env::split_paths(&paths).collect::<Vec<PathBuf>>())
        .unwrap_or_default()
        .into_iter()
        .filter(|path: &PathBuf| !path.as_os_str().is_empty())
        .collect()
}

/// Fetch every key written in `query` from the first store that holds it,
/// rendered for a model: `stores` first, then every store this process has
/// opened — an index a prompt showed was rendered from a store opened here,
/// so its keys resolve without the caller having to know where it lives.
/// `None` when `query` names no key at all, so a caller can fall through to
/// searching by words.
#[must_use]
pub fn resolve(stores: &[PathBuf], query: &str) -> Option<String> {
    let keys = keys_in(query);
    if keys.is_empty() {
        return None;
    }
    let mut dirs: Vec<PathBuf> = stores.to_vec();
    let known: Vec<PathBuf> = tables()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .keys()
        .cloned()
        .collect();
    for dir in known {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    let opened: Vec<Store> = dirs.iter().map(|dir| Store::open(dir)).collect();
    let mut out = Vec::new();
    for key in keys {
        match opened.iter().find_map(|store| store.get(&key)) {
            Some((entry, text)) => {
                let mut head = vec![key.clone()];
                if !entry.kind.is_empty() {
                    head.push(entry.kind.clone());
                }
                if !entry.reference.is_empty() {
                    head.push(entry.reference.clone());
                }
                if entry.count > 1 {
                    head.push(format!("\u{00d7}{}", entry.count));
                }
                out.push(format!("{}\n{}", head.join(" "), text.trim_end()));
            }
            None => out.push(format!(
                "{key} \u{2014} no memory has this key here (it may be from another \
                 conversation, or mistyped)"
            )),
        }
    }
    Some(out.join("\n\n"))
}

// Format only the suffix that can fit. Count the rest without computing
// their short keys or dates. The omission notice shares the same byte budget.
fn render_index<'a>(
    sorted: &BTreeSet<u64>,
    mut newest: impl Iterator<Item = &'a Entry>,
    budget: usize,
    omitted: usize,
) -> (usize, String) {
    let mut lines = Vec::new();
    let mut used = 0;
    let mut total = omitted;
    while let Some(entry) = newest.next() {
        total += 1;
        let line = line_of(&short_in(sorted, entry.key), entry);
        if line.len() >= budget - used {
            total += newest.count();
            break;
        }
        used += line.len() + 1;
        lines.push(line);
    }
    let mut out = String::new();
    while lines.len() < total {
        out.clear();
        let folded = total - lines.len();
        let _ = writeln!(
            out,
            "… {folded} older, not listed — `recall` with words finds them"
        );
        if out.len() <= budget - used {
            break;
        }
        if out.len() > budget {
            out.clear();
            break;
        }
        let Some(line) = lines.pop() else { break };
        used -= line.len() + 1;
    }
    out.reserve(used);
    for line in lines.iter().rev() {
        out.push_str(line);
        out.push('\n');
    }
    (total, out)
}

fn short_in(sorted: &BTreeSet<u64>, key: u64) -> String {
    let full = format!("{key:016x}");
    let neighbours = [
        sorted.range(..key).next_back().copied(),
        sorted
            .range((std::ops::Bound::Excluded(key), std::ops::Bound::Unbounded))
            .next()
            .copied(),
    ];
    let shared = neighbours
        .iter()
        .flatten()
        .map(|other| (key ^ other).leading_zeros() as usize / 4)
        .max()
        .unwrap_or(0);
    let digits = (shared + 1).clamp(SHORT, 16);
    format!("{PREFIX}{}", &full[..digits])
}

/// One index line. The date is absolute — `09-23` — never `2d ago`: a line
/// that changes by itself is a prompt cache that misses for no visible reason.
fn line_of(short: &str, entry: &Entry) -> String {
    let mut line = String::from(short);
    if entry.count > 1 {
        let _ = write!(line, " \u{00d7}{}", entry.count);
    }
    if !entry.reference.is_empty() {
        line.push(' ');
        line.push_str(&entry.reference);
    }
    // A store of one kind of memory says so once, in its heading; the kind
    // on every line would be a word paid for per memory.
    if !entry.kind.is_empty() {
        line.push(' ');
        line.push_str(&entry.kind);
    }
    if let Some(day) = day(entry.last) {
        line.push(' ');
        line.push_str(&day);
    }
    let _ = write!(line, " \"{}\"", entry.gist);
    line
}

/// `MM-DD` of a stamp in seconds or milliseconds.
fn day(at: u64) -> Option<String> {
    if at == 0 {
        return None;
    }
    let seconds = if at > 100_000_000_000 { at / 1000 } else { at };
    let days = i64::try_from(seconds / 86_400).ok()?;
    // Civil-from-days (Howard Hinnant), enough for a month and a day.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    Some(format!("{m:02}-{d:02}"))
}

fn head(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn escape(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('\t', "\\t")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "rebis-memdex-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| since.as_nanos())
        ));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn item(at: u64, kind: &str, reference: &str, text: &str) -> Item {
        Item {
            at,
            kind: kind.into(),
            reference: reference.into(),
            text: text.into(),
        }
    }

    #[test]
    fn a_memory_is_shown_by_key_and_fetched_whole() {
        let dir = scratch("fetch");
        let store = Store::open(&dir);
        let long = format!(
            "Never deploy to production on a Friday.\n{}",
            "detail ".repeat(200)
        );
        store
            .ingest(None, vec![item(1_790_000_000, "user", "#0", &long)])
            .unwrap();
        let entries = store.entries();
        assert_eq!(entries.len(), 1);
        let index = store.render(&entries, 4096);
        assert!(
            index.contains("\"Never deploy to production on a Friday.\""),
            "{index}"
        );
        assert!(
            !index.contains("detail detail"),
            "the index carries no body: {index}"
        );
        let key = keys_in(&index).remove(0);
        assert_eq!(key.len(), PREFIX.len() + SHORT);
        let (entry, text) = store.get(&key).unwrap();
        assert_eq!(text, long);
        assert_eq!(entry.reference, "#0");
        let fetched = resolve(std::slice::from_ref(&dir), &format!("what was {key}?")).unwrap();
        assert!(fetched.contains("detail detail"), "{fetched}");
        assert!(resolve(&[dir], "no keys at all").is_none());
    }

    #[test]
    fn the_same_memory_twice_is_one_entry_seen_twice() {
        let dir = scratch("dedupe");
        let store = Store::open(&dir);
        let fact = "Warden found regression in the payment tests";
        store
            .ingest(
                None,
                vec![
                    item(10, "fact", "Warden", fact),
                    item(20, "fact", "Warden", fact),
                ],
            )
            .unwrap();
        // Offered again, at a moment already counted: nothing changes.
        store
            .ingest(None, vec![item(20, "fact", "Warden", fact)])
            .unwrap();
        let entries = store.entries();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].count, 2);
        assert!(store.render(&entries, 4096).contains("\u{00d7}2"));
        assert_eq!(
            fs::read_to_string(dir.join("blob"))
                .unwrap()
                .matches(fact)
                .count(),
            1,
            "its text is kept once"
        );
    }

    #[test]
    fn a_sync_hands_the_source_only_what_is_new() {
        let dir = scratch("sync");
        let store = Store::open(&dir);
        let log: Vec<String> = (0..50)
            .map(|n| format!("turn {n} about topic {n}"))
            .collect();
        let offered = std::cell::Cell::new(0);
        let pull = |from: Option<&str>| {
            let from: usize = from.and_then(|at| at.parse().ok()).unwrap_or(0);
            let items: Vec<Item> = log[from..]
                .iter()
                .enumerate()
                .map(|(n, text)| item((from + n) as u64, "user", &format!("#{}", from + n), text))
                .collect();
            offered.set(offered.get() + items.len());
            (items, log.len().to_string())
        };
        assert_eq!(store.sync("turns", pull).unwrap(), 50);
        assert_eq!(offered.get(), 50);
        assert_eq!(store.sync("turns", pull).unwrap(), 0);
        assert_eq!(offered.get(), 50, "a caught-up source is handed nothing");
        let before = fs::metadata(dir.join("table")).unwrap().len();
        store.sync("turns", pull).unwrap();
        assert_eq!(
            fs::metadata(dir.join("table")).unwrap().len(),
            before,
            "and writes nothing"
        );
        // A source whose cursor is inclusive re-offers its last item: that is
        // a sighting already counted, and still nothing is written.
        store
            .sync("turns", |_| {
                (
                    vec![item(49, "user", "#49", "turn 49 about topic 49")],
                    "50".into(),
                )
            })
            .unwrap();
        assert_eq!(fs::metadata(dir.join("table")).unwrap().len(), before);
    }

    #[test]
    fn another_writer_is_read_by_its_tail() {
        let dir = scratch("tail");
        let ours = Store::open(&dir);
        ours.ingest(None, vec![item(1, "user", "#0", "first")])
            .unwrap();
        // A second process appends; simulate by writing through a fresh table.
        {
            let theirs = Store {
                dir: dir.clone(),
                table: Arc::new(Mutex::new(Table::default())),
            };
            theirs
                .ingest(Some(("turns", "2")), vec![item(2, "kaos", "#1", "second")])
                .unwrap();
        }
        let entries = ours.entries();
        assert_eq!(entries.len(), 2, "{entries:?}");
        assert_eq!(ours.cursor("turns").as_deref(), Some("2"));
        // A torn last line — a writer mid-append — is not read yet.
        fs::OpenOptions::new()
            .append(true)
            .open(dir.join("table"))
            .unwrap()
            .write_all(b"E\tdeadbeef")
            .unwrap();
        assert_eq!(ours.entries().len(), 2);
    }

    #[test]
    fn a_forgotten_store_forgets_in_every_holder() {
        let dir = scratch("forget");
        let store = Store::open(&dir);
        store
            .ingest(None, vec![item(1, "user", "#0", "a secret")])
            .unwrap();
        let key = store.short(store.entries()[0].key);
        assert!(store.get(&key).is_some());
        fs::remove_dir_all(&dir).unwrap();
        assert!(store.get(&key).is_none());
        assert!(store.is_empty());
    }

    #[test]
    fn keys_grow_only_where_they_collide() {
        let mut sorted = BTreeSet::new();
        sorted.insert(0x1234_5678_9abc_def0);
        sorted.insert(0x1234_5678_9abc_0000);
        sorted.insert(0xffff_0000_0000_0000);
        assert_eq!(short_in(&sorted, 0xffff_0000_0000_0000), "m:ffff0000");
        assert_eq!(short_in(&sorted, 0x1234_5678_9abc_def0), "m:123456789abcd");
    }

    #[test]
    fn neighbouring_memories_get_unrelated_keys() {
        let a = format!("{:016x}", key_of("", "Scribe wrote chapter 1"));
        let b = format!("{:016x}", key_of("", "Scribe wrote chapter 2"));
        let same = a
            .chars()
            .zip(b.chars())
            .take(SHORT)
            .filter(|(x, y)| x == y)
            .count();
        assert!(same <= 3, "{a} vs {b}");
    }

    #[test]
    fn a_key_is_found_in_whatever_a_model_writes() {
        assert_eq!(
            keys_in("see m:3F9A1C2B and (m:b71e04d9), not rm:12345678 or m:12"),
            ["m:3f9a1c2b", "m:b71e04d9"]
        );
    }

    #[test]
    fn an_index_that_overflows_keeps_the_newest_and_counts_the_rest() {
        let dir = scratch("budget");
        let store = Store::open(&dir);
        let items: Vec<Item> = (0..200)
            .map(|n| {
                item(
                    1_790_000_000 + n,
                    "user",
                    &format!("#{n}"),
                    &format!("message number {n}"),
                )
            })
            .collect();
        store.ingest(None, items).unwrap();
        let index = store.render(&store.entries(), 1024);
        assert!(index.len() <= 1024, "{}", index.len());
        assert!(index.contains("\"message number 199\""));
        assert!(!index.contains("\"message number 0\""));
        assert!(index.starts_with('\u{2026}'), "{index}");
        // The index is stable: rendering it again changes nothing.
        assert_eq!(index, store.render(&store.entries(), 1024));
    }

    #[test]
    fn filtered_index_preserves_order_and_counts_without_exceeding_budget() {
        let dir = scratch("filtered");
        let store = Store::open(&dir);
        store
            .ingest(
                None,
                vec![
                    item(1, "user", "#8", "first"),
                    item(2, "model", "#9", "excluded"),
                    item(3, "user", "#3", "second 🦀"),
                    item(4, "user", "#8", "first"),
                ],
            )
            .unwrap();
        let entries: Vec<_> = store
            .entries()
            .into_iter()
            .filter(|e| e.kind == "user")
            .collect();
        assert_eq!(entries[0].count, 2);
        for budget in 0..160 {
            let (count, text) = store.render_matching(budget, |e| e.kind == "user");
            assert_eq!(count, 2);
            assert!(text.len() <= budget);
            assert_eq!(text, store.render(&entries, budget));
            assert!(!text.contains("excluded"));
        }
        let (_, full) = store.render_matching(160, |e| e.kind == "user");
        assert!(full.find("first").unwrap() < full.find("second 🦀").unwrap());
        assert_eq!(store.render_matching(100, |_| false), (0, String::new()));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn recent_index_matches_stable_sort_including_ties_and_repeat_sightings() {
        let store = Store::open(&scratch("last"));
        let mut items: Vec<_> = (0..200)
            .map(|i| item(i % 7, "user", "", &format!("note {i}")))
            .collect();
        items.push(item(99, "user", "", "note 0"));
        store.ingest(None, items).unwrap();
        let mut expected = store.entries();
        expected.sort_by_key(|entry| entry.last);
        for budget in [0, 1, 14, 80, 128, 256, 1024, 8192] {
            let (total, rendered) = store.render_recent_matching(budget, |_| true);
            assert_eq!(total, expected.len());
            assert_eq!(rendered, store.render(&expected, budget));
        }
    }

    #[test]
    fn a_day_is_absolute() {
        assert_eq!(day(1_790_380_800).as_deref(), Some("09-26"));
        assert_eq!(day(1_790_380_800_000).as_deref(), Some("09-26"));
    }
}
