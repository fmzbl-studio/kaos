//! Memory first: a read-only action answered from memory while nothing it
//! reads has changed.
//!
//! An agent looks at the world through actions — `grep`, `cat`, `git log`, a
//! file read — and asks the same questions again and again: inside one turn,
//! across the turns of a conversation, and across the conversations, runs and
//! agents of one host working in the same place. Each repeat costs a command
//! and a prompt's worth of output. This module puts the memdex in front of
//! those actions:
//!
//! 1. [`seal`] decides whether an action is a pure observation — a function of
//!    the files it reads and nothing else — and, when it is, fingerprints
//!    everything it can read: the files and trees it names, the programs it
//!    runs, the repository state a `git` query consults.
//! 2. [`Observations::recall`] answers an action from memory when an earlier
//!    run was sealed with the same fingerprint. Same action, same inputs: the
//!    same output, by construction, so it is served with its key instead of
//!    being run again.
//! 3. [`Observations::remember`] indexes a fresh run's output under its seal,
//!    for the next time.
//!
//! The classifier is deliberately conservative. Anything it cannot prove
//! read-only — a redirect into a file, a substitution, an environment
//! expansion, a program outside the list, a tree too large to fingerprint —
//! is not sealed, and the host simply runs it. A wrong refusal costs one run;
//! a wrong seal would serve a stale answer, so every doubt resolves to
//! running. An action ending in [`FRESH`] is never answered from memory; its
//! run refreshes the memory for the plain action.
//!
//! Build output (`target`, `node_modules`) and `.git` are not walked when a
//! whole tree is fingerprinted; a `git` query seals the repository's own
//! state instead, and a path that names something inside a skipped directory
//! is fingerprinted directly.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use super::{key_of, Item, Store};

/// The kind observations are indexed under.
pub const KIND: &str = "obs";

/// Written at the end of a command, forces a run even when memory holds a
/// sealed answer. A shell comment, so the command runs unchanged.
pub const FRESH: &str = "# fresh";

/// The most entries one action's trees may hold and still be fingerprinted.
pub const WALK_LIMIT: usize = 40_000;

/// The size past which an observation store is started over. Observations are
/// a cache over the filesystem, not a record: dropping them costs one run each.
pub const MAX_BYTES: u64 = 128 * 1024 * 1024;

/// Directories a whole-tree fingerprint does not descend into.
const SKIPPED: [&str; 3] = [".git", "target", "node_modules"];

/// An action an agent is about to take to look at the world.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action<'a> {
    /// A shell command, run in `cwd`.
    Command {
        /// The command as the agent wrote it.
        cmd: &'a str,
        /// Where it runs.
        cwd: &'a Path,
    },
    /// Reading one file whole.
    Read {
        /// The file, already resolved by the host.
        path: &'a Path,
    },
}

/// What an action is and the state of everything it reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seal {
    identity: String,
    shown: String,
    print: u64,
}

impl Seal {
    /// The action itself, independent of the state it reads.
    #[must_use]
    pub fn identity(&self) -> &str {
        &self.identity
    }

    /// The action as a reader is shown it: `$ grep …` or `read src/lib.rs`.
    #[must_use]
    pub fn shown(&self) -> &str {
        &self.shown
    }

    /// The fingerprint of everything the action reads.
    #[must_use]
    pub fn print(&self) -> u64 {
        self.print
    }

    fn reference(&self) -> String {
        format!("{} @{:016x}", self.identity, self.print)
    }
}

/// Whether the agent asked for a fresh run with [`FRESH`].
#[must_use]
pub fn forced(action: &Action<'_>) -> bool {
    matches!(action, Action::Command { cmd, .. } if cmd.trim_end().ends_with(FRESH))
}

/// Seal `action`: `None` when it is not provably a pure observation or what
/// it reads cannot be fingerprinted.
#[must_use]
pub fn seal(action: &Action<'_>) -> Option<Seal> {
    match *action {
        Action::Read { path } => {
            let mut print = Print::default();
            print.path(path, Depth::Shallow)?;
            let shown = format!("read {}", path.display());
            Some(Seal {
                identity: shown.clone(),
                shown,
                print: print.finish(),
            })
        }
        Action::Command { cmd, cwd } => {
            let written = cmd.trim().strip_suffix(FRESH).unwrap_or(cmd.trim()).trim();
            if written.is_empty() {
                return None;
            }
            let inner = unwrap_shell(written);
            let segments = split(inner)?;
            let mut print = Print::default();
            let mut dir = cwd.to_path_buf();
            let mut piped = false;
            for (segment, joint) in segments {
                if segment.is_empty() {
                    return None;
                }
                if segment[0].text == "cd" && !segment[0].quoted {
                    if segment.len() != 2 || segment[1].glob || piped {
                        return None;
                    }
                    dir = join(&dir, &expand_home(&segment[1].text));
                    print.path(&dir, Depth::Shallow)?;
                    piped = false;
                    continue;
                }
                observe_segment(&segment, &dir, piped, &mut print)?;
                piped = joint == Joint::Pipe;
            }
            Some(Seal {
                identity: format!("$ {written} @ {}", cwd.display()),
                shown: format!("$ {written}"),
                print: print.finish(),
            })
        }
    }
}

/// An observation answered from memory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recollection {
    /// Its key as a prompt shows it, `m:` and hex.
    pub key: String,
    /// When it was last run, in the unit the host records (seconds or ms).
    pub at: u64,
    /// The action as it was shown.
    pub shown: String,
    /// What the run printed.
    pub output: String,
}

impl Recollection {
    /// The recollection as an agent is shown it: where it came from, then
    /// the output exactly as the run printed it.
    #[must_use]
    pub fn render(&self) -> String {
        let when = super::day(self.at).map_or(String::new(), |day| format!(", observed {day}"));
        format!(
            "(from memory {}{when}: nothing it reads has changed since, so it was not run \
             again. Act on it; end the command with `{FRESH}` only if a new run is truly needed.)\n{}",
            self.key, self.output
        )
    }
}

/// A store of sealed observations.
#[derive(Clone, Debug)]
pub struct Observations {
    store: Store,
}

impl Observations {
    /// Open the observation store at `dir`, starting it over when it has
    /// grown past [`MAX_BYTES`].
    #[must_use]
    pub fn open(dir: &Path) -> Self {
        let store = Store::open(dir);
        if store.bytes() > MAX_BYTES {
            let _ = fs::remove_dir_all(dir);
            return Self {
                store: Store::open(dir),
            };
        }
        Self { store }
    }

    /// The underlying memdex store, so its keys resolve like any other.
    #[must_use]
    pub fn store(&self) -> &Store {
        &self.store
    }

    /// The output an identical action printed when everything it reads was in
    /// the state `seal` fingerprints.
    #[must_use]
    pub fn recall(&self, seal: &Seal) -> Option<Recollection> {
        let reference = seal.reference();
        let entry = self
            .store
            .latest(|entry| entry.kind == KIND && entry.reference == reference)?;
        let text = self.store.text(&entry)?;
        let (shown, output) = text.split_once('\n').unwrap_or((text.as_str(), ""));
        Some(Recollection {
            key: self.store.short(entry.key),
            at: entry.last,
            shown: shown.to_string(),
            output: output.to_string(),
        })
    }

    /// Index what a run of the sealed action printed. Answers its key, or
    /// `None` when the output is too large to keep whole — a head would be
    /// served as though it were all of it.
    ///
    /// # Errors
    ///
    /// The store cannot be written.
    pub fn remember(&self, seal: &Seal, at: u64, output: &str) -> Result<Option<String>, String> {
        let text = format!("{}\n{output}", seal.shown);
        if text.len() > super::MAX_TEXT {
            return Ok(None);
        }
        let key = key_of(KIND, &text);
        self.store.ingest(
            None,
            vec![Item {
                at,
                kind: KIND.to_string(),
                reference: seal.reference(),
                text,
            }],
        )?;
        Ok(Some(self.store.short(key)))
    }
}

/// How deep a path is fingerprinted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Depth {
    /// The file itself; a directory and its immediate entries.
    Shallow,
    /// A directory's whole tree, bounded by [`WALK_LIMIT`].
    Recursive,
}

/// An order-independent fingerprint: every part is hashed alone and the
/// hashes are summed, so walking a directory in a different order changes
/// nothing.
#[derive(Default)]
struct Print {
    sum: u64,
    parts: u64,
    walked: usize,
}

impl Print {
    fn add(&mut self, part: &str) {
        self.sum = self.sum.wrapping_add(key_of("seal", part));
        self.parts += 1;
    }

    fn finish(&self) -> u64 {
        key_of("seal", &format!("{:016x}:{}", self.sum, self.parts))
    }

    /// Fingerprint `path` to `depth`. A path that does not exist is sealed as
    /// absent, with its parent's listing, so creating it breaks the seal.
    fn path(&mut self, path: &Path, depth: Depth) -> Option<()> {
        let Ok(meta) = fs::symlink_metadata(path) else {
            self.add(&format!("absent {}", path.display()));
            if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                if let Ok(meta) = fs::symlink_metadata(parent) {
                    self.add(&format!("dir {} {}", parent.display(), stamp(&meta)));
                }
            }
            return Some(());
        };
        self.add(&format!("{} {}", path.display(), stamp(&meta)));
        if meta.file_type().is_symlink() {
            // What it points at is what gets read.
            if let Ok(target) = fs::metadata(path) {
                self.add(&format!("-> {}", stamp(&target)));
                if target.is_dir() {
                    return self.dir(&fs::canonicalize(path).ok()?, depth);
                }
            }
            return Some(());
        }
        if meta.is_dir() {
            return self.dir(path, depth);
        }
        Some(())
    }

    fn dir(&mut self, root: &Path, depth: Depth) -> Option<()> {
        let mut pending = vec![root.to_path_buf()];
        while let Some(dir) = pending.pop() {
            let entries = fs::read_dir(&dir).ok()?;
            for entry in entries {
                let entry = entry.ok()?;
                self.walked += 1;
                if self.walked > WALK_LIMIT {
                    return None;
                }
                let meta = entry.metadata().ok()?;
                let path = entry.path();
                self.add(&format!("{} {}", path.display(), stamp(&meta)));
                let skipped = SKIPPED.iter().any(|name| entry.file_name() == *name);
                if depth == Depth::Recursive && meta.is_dir() && !skipped {
                    pending.push(path);
                }
            }
        }
        Some(())
    }
}

/// Size, modification time to the nanosecond, and kind: what changes when a
/// file's content does.
fn stamp(meta: &fs::Metadata) -> String {
    let modified = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_nanos());
    let kind = if meta.is_dir() {
        'd'
    } else if meta.file_type().is_symlink() {
        'l'
    } else {
        'f'
    };
    format!("{kind}{}:{modified}", meta.len())
}

/// One word of a command.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Word {
    text: String,
    /// Any part of it was quoted.
    quoted: bool,
    /// It holds an unquoted glob character, so the shell expands it.
    glob: bool,
}

/// How a segment joins the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Joint {
    Pipe,
    Sequence,
    End,
}

/// `bash -lc 'inner'` and its relatives run `inner`.
fn unwrap_shell(cmd: &str) -> &str {
    for shell in ["bash -lc ", "bash -c ", "sh -c ", "bash -l -c "] {
        if let Some(rest) = cmd.strip_prefix(shell) {
            let rest = rest.trim();
            for quote in ['\'', '"'] {
                if rest.len() >= 2 && rest.starts_with(quote) && rest.ends_with(quote) {
                    let inner = &rest[1..rest.len() - 1];
                    if !inner.contains(quote) {
                        return inner;
                    }
                }
            }
        }
    }
    cmd
}

/// Split a command into segments of words, refusing every construct whose
/// effect this module cannot see: substitutions, expansions, subshells,
/// background jobs, here-documents and redirects into anything but
/// `/dev/null`.
#[allow(clippy::too_many_lines)]
fn split(cmd: &str) -> Option<Vec<(Vec<Word>, Joint)>> {
    let chars: Vec<char> = cmd.chars().collect();
    let mut segments = Vec::new();
    let mut words: Vec<Word> = Vec::new();
    let mut current: Option<Word> = None;
    let mut i = 0;
    let push = |current: &mut Option<Word>, words: &mut Vec<Word>| {
        if let Some(word) = current.take() {
            words.push(word);
        }
    };
    while i < chars.len() {
        let c = chars[i];
        match c {
            '\'' => {
                let word = current.get_or_insert_with(empty);
                word.quoted = true;
                i += 1;
                while i < chars.len() && chars[i] != '\'' {
                    word.text.push(chars[i]);
                    i += 1;
                }
                if i == chars.len() {
                    return None;
                }
            }
            '"' => {
                let word = current.get_or_insert_with(empty);
                word.quoted = true;
                i += 1;
                while i < chars.len() && chars[i] != '"' {
                    match chars[i] {
                        '$' | '`' => return None,
                        '\\' if i + 1 < chars.len() => {
                            i += 1;
                            word.text.push(chars[i]);
                        }
                        other => word.text.push(other),
                    }
                    i += 1;
                }
                if i == chars.len() {
                    return None;
                }
            }
            '\\' => {
                i += 1;
                let next = *chars.get(i)?;
                if next != '\n' {
                    current.get_or_insert_with(empty).text.push(next);
                }
            }
            '$' | '`' | '(' | ')' | '{' | '}' => return None,
            '#' if current.is_none() => {
                // A comment runs to the end of the line.
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
                continue;
            }
            ' ' | '\t' => push(&mut current, &mut words),
            '|' | ';' | '\n' | '&' => {
                push(&mut current, &mut words);
                let next = chars.get(i + 1).copied();
                let joint = match (c, next) {
                    ('|', Some('|')) | ('&', Some('&')) => {
                        i += 1;
                        Joint::Sequence
                    }
                    ('|', _) => Joint::Pipe,
                    ('&', Some('>')) => {
                        // `&>/dev/null`.
                        i += 2;
                        if !redirect_target_is_null(&chars, &mut i) {
                            return None;
                        }
                        continue;
                    }
                    // A lone `&` backgrounds a job.
                    ('&', _) => return None,
                    _ => Joint::Sequence,
                };
                if !words.is_empty() {
                    segments.push((std::mem::take(&mut words), joint));
                } else if joint == Joint::Pipe {
                    return None;
                }
            }
            '<' => {
                if chars.get(i + 1) == Some(&'<') {
                    return None;
                }
                // Input from a file: the file is read, so it is a word the
                // segment depends on.
                push(&mut current, &mut words);
            }
            '>' => {
                // A digit word right before is the descriptor, not an argument.
                if current
                    .as_ref()
                    .is_some_and(|w| !w.quoted && w.text.chars().all(|d| d.is_ascii_digit()))
                {
                    current = None;
                } else {
                    push(&mut current, &mut words);
                }
                i += 1;
                if chars.get(i) == Some(&'>') {
                    i += 1;
                }
                if chars.get(i) == Some(&'&') {
                    // `2>&1`: descriptor duplication writes nowhere new.
                    i += 1;
                    while i < chars.len() && chars[i].is_ascii_digit() {
                        i += 1;
                    }
                    continue;
                }
                if !redirect_target_is_null(&chars, &mut i) {
                    return None;
                }
                continue;
            }
            '*' | '?' | '[' => {
                let word = current.get_or_insert_with(empty);
                word.glob = true;
                word.text.push(c);
            }
            other => current.get_or_insert_with(empty).text.push(other),
        }
        i += 1;
    }
    push(&mut current, &mut words);
    if !words.is_empty() {
        segments.push((words, Joint::End));
    }
    if segments.is_empty() {
        return None;
    }
    Some(segments)
}

fn empty() -> Word {
    Word {
        text: String::new(),
        quoted: false,
        glob: false,
    }
}

/// Read a redirect's target starting at `i`; only `/dev/null` writes nothing.
fn redirect_target_is_null(chars: &[char], i: &mut usize) -> bool {
    while *i < chars.len() && chars[*i] == ' ' {
        *i += 1;
    }
    let start = *i;
    while *i < chars.len() && !matches!(chars[*i], ' ' | '\t' | '\n' | '|' | ';' | '&') {
        *i += 1;
    }
    chars[start..*i].iter().collect::<String>() == "/dev/null"
}

/// Programs whose output is a function of the files they are given.
const PURE: [&str; 44] = [
    "cat",
    "head",
    "tail",
    "grep",
    "egrep",
    "fgrep",
    "rg",
    "ls",
    "find",
    "wc",
    "sort",
    "uniq",
    "cut",
    "tr",
    "nl",
    "tree",
    "du",
    "diff",
    "cmp",
    "md5sum",
    "sha1sum",
    "sha256sum",
    "basename",
    "dirname",
    "realpath",
    "readlink",
    "jq",
    "column",
    "echo",
    "printf",
    "true",
    "file",
    "od",
    "hexdump",
    "strings",
    "comm",
    "paste",
    "fold",
    "rev",
    "tac",
    "sed",
    "awk",
    "git",
    "xxd",
];

/// Shell builtins: no file is run, so none is sealed.
const BUILTINS: [&str; 3] = ["echo", "printf", "true"];

/// Programs that read the working directory's tree when given no path.
const READS_TREE: [&str; 6] = ["find", "rg", "tree", "du", "git", "grep"];

/// `git` subcommands that only read.
const GIT_READS: [&str; 13] = [
    "log",
    "show",
    "diff",
    "status",
    "ls-files",
    "grep",
    "blame",
    "rev-parse",
    "shortlog",
    "cat-file",
    "ls-tree",
    "describe",
    "branch",
];

/// `git` subcommands that read the working tree, not only the history.
const GIT_TREE: [&str; 5] = ["diff", "status", "ls-files", "grep", "blame"];

#[allow(clippy::too_many_lines)]
fn observe_segment(words: &[Word], cwd: &Path, piped: bool, print: &mut Print) -> Option<()> {
    let program = &words[0];
    if program.glob || program.text.contains('=') {
        // `X=1 cmd` sets the environment the output may depend on.
        return None;
    }
    let name = Path::new(&program.text).file_name()?.to_str()?.to_string();
    if !BUILTINS.contains(&program.text.as_str()) {
        let binary = locate(&program.text, cwd)?;
        print.path(&binary, Depth::Shallow)?;
    }
    let args = &words[1..];
    // `anything --help` reads the program and nothing else.
    if args.len() == 1
        && matches!(
            args[0].text.as_str(),
            "--help" | "-h" | "--version" | "-V" | "help"
        )
    {
        return Some(());
    }
    if !PURE.contains(&name.as_str()) || !arguments_only_read(&name, args) {
        return None;
    }
    let mut depth = match name.as_str() {
        "ls" if !args.iter().any(|a| {
            a.text.starts_with('-') && !a.text.starts_with("--") && a.text.contains('R')
        }) =>
        {
            Depth::Shallow
        }
        "cat" | "head" | "tail" | "wc" | "sort" | "uniq" | "cut" | "tr" | "nl" | "diff" | "cmp"
        | "md5sum" | "sha1sum" | "sha256sum" | "jq" | "file" | "od" | "hexdump" | "strings"
        | "comm" | "paste" | "fold" | "rev" | "tac" | "sed" | "awk" | "xxd" | "column" => {
            Depth::Shallow
        }
        _ => Depth::Recursive,
    };
    if name == "grep" || name == "egrep" || name == "fgrep" {
        let recursive = args.iter().any(|a| {
            a.text == "--recursive"
                || (a.text.starts_with('-')
                    && !a.text.starts_with("--")
                    && (a.text.contains('r') || a.text.contains('R')))
        });
        if !recursive {
            depth = Depth::Shallow;
        }
    }
    if name == "diff"
        && args
            .iter()
            .any(|a| a.text.starts_with('-') && a.text.contains('r'))
    {
        depth = Depth::Recursive;
    }
    let mut named = false;
    let mut git_tree = false;
    if name == "git" {
        let (sub, rest) = git_subcommand(args)?;
        if !GIT_READS.contains(&sub.as_str()) {
            return None;
        }
        if sub == "branch"
            && rest.iter().any(|a| {
                !a.text.starts_with('-')
                    || matches!(
                        a.text.as_str(),
                        "-d" | "-D"
                            | "-m"
                            | "-M"
                            | "-c"
                            | "-C"
                            | "--delete"
                            | "--move"
                            | "--copy"
                            | "--set-upstream-to"
                            | "-u"
                    )
            })
        {
            return None;
        }
        // Relative dates and `--since`-style limits read the clock.
        let clock = |a: &str| {
            [
                "--since",
                "--until",
                "--after",
                "--before",
                "--relative",
                "--date=relative",
                "--date=human",
            ]
            .iter()
            .any(|flag| a.starts_with(flag))
                || a.contains(".ago")
                || a.ends_with(" ago")
        };
        if rest.iter().any(|a| {
            a.text.starts_with("--output")
                || a.text == "--ext-diff"
                || a.text == "--textconv"
                || clock(&a.text)
        }) {
            return None;
        }
        git_meta(cwd, print)?;
        git_tree = GIT_TREE.contains(&sub.as_str());
    }
    for word in args {
        if word.text.starts_with('-') && !word.quoted {
            continue;
        }
        let text = expand_home(&word.text);
        if word.glob {
            // The shell expands it against a directory: whatever matches
            // depends on that directory's tree.
            let prefix: String = text
                .chars()
                .take_while(|c| !matches!(c, '*' | '?' | '['))
                .collect();
            let base = match prefix.rfind('/') {
                Some(at) => join(cwd, &prefix[..=at]),
                None => cwd.to_path_buf(),
            };
            print.path(&base, Depth::Recursive)?;
            named = true;
            continue;
        }
        let path = join(cwd, &text);
        if fs::symlink_metadata(&path).is_ok() {
            print.path(&path, depth)?;
            named = true;
        } else if looks_like_path(&text) {
            print.path(&path, Depth::Shallow)?;
            named = true;
        }
    }
    if !named && !piped {
        if name == "git" {
            if git_tree {
                print.path(&repository_root(cwd)?, Depth::Recursive)?;
            }
        } else if name == "ls" {
            print.path(cwd, Depth::Shallow)?;
        } else if READS_TREE.contains(&name.as_str()) {
            print.path(cwd, Depth::Recursive)?;
        } else if !matches!(name.as_str(), "echo" | "printf" | "true") {
            // Reading standard input that is not a pipe: nothing to seal.
            return None;
        }
    }
    Some(())
}

/// Whether a pure program's arguments keep it read-only.
fn arguments_only_read(name: &str, args: &[Word]) -> bool {
    let any = |test: &dyn Fn(&str) -> bool| args.iter().any(|a| test(&a.text));
    let positional = args
        .iter()
        .filter(|a| !a.text.starts_with('-') || a.quoted)
        .count();
    match name {
        "sed" => {
            !any(&|a| {
                a.starts_with("--in-place")
                    || (a.starts_with('-') && !a.starts_with("--") && a.contains('i'))
            }) && !sed_scripts(args).iter().any(|script| sed_writes(script))
        }
        "awk" => !any(&|a| {
            a.contains("system") || a.contains('>') || a.contains('|') || a.contains("getline")
        }),
        "find" => !any(&|a| {
            matches!(
                a,
                "-exec"
                    | "-execdir"
                    | "-ok"
                    | "-okdir"
                    | "-delete"
                    | "-fprint"
                    | "-fprint0"
                    | "-fprintf"
                    | "-fls"
                    // Ages are measured against the clock, not the files.
                    | "-mtime"
                    | "-mmin"
                    | "-atime"
                    | "-amin"
                    | "-ctime"
                    | "-cmin"
                    | "-used"
            ) || a.starts_with("-newer") && a.len() > "-newer".len()
        }),
        "tail" => !any(&|a| a == "-f" || a == "-F" || a.starts_with("--follow")),
        "sort" => !any(&|a| a.starts_with("-o") || a.starts_with("--output")),
        "rg" => !any(&|a| a.starts_with("--pre")),
        // A second operand is a file they write.
        "uniq" | "xxd" => positional <= 1,
        _ => true,
    }
}

/// The scripts a `sed` invocation runs: each `-e` value, or else its first
/// operand.
fn sed_scripts(args: &[Word]) -> Vec<&str> {
    let mut scripts = Vec::new();
    let mut expression = false;
    for arg in args {
        if expression {
            scripts.push(arg.text.as_str());
            expression = false;
        } else if arg.text == "-e" || arg.text == "--expression" {
            expression = true;
        } else if let Some(script) = arg.text.strip_prefix("--expression=") {
            scripts.push(script);
        }
    }
    if scripts.is_empty() {
        if let Some(first) = args.iter().find(|a| a.quoted || !a.text.starts_with('-')) {
            scripts.push(first.text.as_str());
        }
    }
    scripts
}

/// Whether a `sed` script holds a command that writes or executes: `w`, `W`
/// or `e` outside a `/regex/` address.
fn sed_writes(script: &str) -> bool {
    let mut in_regex = false;
    let mut previous = ' ';
    let mut in_replacement = 0u8;
    for c in script.chars() {
        if previous == '\\' {
            previous = ' ';
            continue;
        }
        if c == '/' {
            if in_replacement > 0 {
                in_replacement -= 1;
            } else {
                in_regex = !in_regex;
            }
        } else if c == 's' && !in_regex && in_replacement == 0 && !previous.is_alphanumeric() {
            // `s/a/b/`: two more slashes belong to it.
            in_replacement = 2;
            in_regex = true;
        } else if !in_regex
            && in_replacement == 0
            && matches!(c, 'w' | 'W' | 'e')
            && !previous.is_alphabetic()
        {
            return true;
        }
        previous = c;
    }
    false
}

/// The subcommand after `git`'s own options, and its arguments.
fn git_subcommand(args: &[Word]) -> Option<(String, &[Word])> {
    let mut i = 0;
    while i < args.len() {
        let a = &args[i].text;
        if a == "-C" || a == "-c" {
            // `-C dir` moves; `-c key=value` configures — both change what is read.
            return None;
        }
        if a == "--no-pager" || a == "--no-optional-locks" {
            i += 1;
            continue;
        }
        if a.starts_with('-') {
            return None;
        }
        return Some((a.clone(), &args[i + 1..]));
    }
    None
}

/// Seal the repository state `git` reads: where `HEAD` points, the index and
/// every ref.
fn git_meta(cwd: &Path, print: &mut Print) -> Option<()> {
    let root = repository_root(cwd)?;
    let dot = root.join(".git");
    let git_dir = if dot.is_file() {
        let pointer = fs::read_to_string(&dot).ok()?;
        let target = pointer.trim().strip_prefix("gitdir:")?.trim();
        join(&root, target)
    } else {
        dot
    };
    for part in [
        "HEAD",
        "index",
        "packed-refs",
        "FETCH_HEAD",
        "ORIG_HEAD",
        "MERGE_HEAD",
    ] {
        print.path(&git_dir.join(part), Depth::Shallow)?;
    }
    print.path(&git_dir.join("refs"), Depth::Recursive)?;
    // A linked worktree keeps its branches in the common directory.
    if let Ok(common) = fs::read_to_string(git_dir.join("commondir")) {
        let common = join(&git_dir, common.trim());
        print.path(&common.join("packed-refs"), Depth::Shallow)?;
        print.path(&common.join("refs"), Depth::Recursive)?;
    }
    Some(())
}

fn repository_root(cwd: &Path) -> Option<PathBuf> {
    let mut dir = Some(cwd);
    while let Some(at) = dir {
        if at.join(".git").exists() {
            return Some(at.to_path_buf());
        }
        dir = at.parent();
    }
    None
}

/// Where the shell would find `program`.
fn locate(program: &str, cwd: &Path) -> Option<PathBuf> {
    if program.contains('/') {
        let path = join(cwd, &expand_home(program));
        return path.is_file().then_some(path);
    }
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join(program))
        .find(|path| path.is_file())
}

fn looks_like_path(text: &str) -> bool {
    !text.contains(char::is_whitespace)
        && (text.contains('/')
            || text.rsplit_once('.').is_some_and(|(stem, ext)| {
                !stem.is_empty()
                    && (1..=5).contains(&ext.len())
                    && ext.chars().all(char::is_alphanumeric)
            }))
}

fn expand_home(text: &str) -> String {
    match text.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => {
            std::env::var("HOME").map_or_else(|_| text.to_string(), |home| format!("{home}{rest}"))
        }
        _ => text.to_string(),
    }
}

fn join(base: &Path, path: &str) -> PathBuf {
    let path = Path::new(path);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        base.join(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "rebis-observe-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |since| since.as_nanos())
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sealed(cmd: &str, cwd: &Path) -> Option<Seal> {
        seal(&Action::Command { cmd, cwd })
    }

    #[test]
    fn reads_are_sealed_and_writes_are_not() {
        let dir = scratch("classify");
        fs::write(dir.join("a.txt"), "alpha\nbeta\n").unwrap();
        for read in [
            "cat a.txt",
            "grep -rn beta .",
            "head -n 5 a.txt | wc -l",
            "sed -n '1,2p' a.txt",
            "ls -la",
            "find . -name '*.txt'",
            "cat a.txt 2>&1 | head",
            "bash -lc 'cat a.txt 2>/dev/null'",
            "cd . && cat a.txt",
            "awk '{print $1}' a.txt",
            "sed -n '/alpha/,/beta/p' a.txt",
        ] {
            assert!(sealed(read, &dir).is_some(), "{read}");
        }
        for write in [
            "sed -i 's/a/b/' a.txt",
            "cat a.txt > b.txt",
            "echo hi >> a.txt",
            "rm a.txt",
            "find . -delete",
            "cat $(ls)",
            "cat `ls`",
            "echo $HOME",
            "X=1 cat a.txt",
            "sort -o a.txt a.txt",
            "uniq a.txt b.txt",
            "tail -f a.txt",
            "sleep 1 &",
            "git -C /tmp log",
            "git commit -m x",
            "git branch new",
            "git log --since=2.days",
            "git log --date=relative",
            "find . -mtime -1",
            "find . -newermt yesterday",
            "sed 's/a/b/w out' a.txt",
            "cat",
            "awk '{print > \"x\"}' a.txt",
            "(cat a.txt)",
        ] {
            assert!(sealed(write, &dir).is_none(), "{write}");
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_change_to_what_is_read_breaks_the_seal() {
        let dir = scratch("change");
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(dir.join("src/a.rs"), "fn a() {}\n").unwrap();
        fs::write(dir.join("other.txt"), "x").unwrap();
        let grep = sealed("grep -rn 'fn a' src", &dir).unwrap();
        let cat = sealed("cat other.txt", &dir).unwrap();
        assert_eq!(
            grep,
            sealed("grep -rn 'fn a' src", &dir).unwrap(),
            "stable while nothing changes"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
        fs::write(dir.join("src/a.rs"), "fn a() { changed(); }\n").unwrap();
        assert_ne!(
            grep,
            sealed("grep -rn 'fn a' src", &dir).unwrap(),
            "an edit deep in the tree"
        );
        assert_eq!(
            cat,
            sealed("cat other.txt", &dir).unwrap(),
            "an unrelated file keeps its seal"
        );
        // A file that did not exist is sealed as absent; creating it breaks it.
        let missing = sealed("cat missing.txt", &dir).unwrap();
        fs::write(dir.join("missing.txt"), "now here").unwrap();
        assert_ne!(missing, sealed("cat missing.txt", &dir).unwrap());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_observation_is_recalled_only_under_its_seal() {
        let dir = scratch("recall");
        fs::write(dir.join("a.txt"), "one\n").unwrap();
        let observations = Observations::open(&dir.join("store"));
        let seal = sealed("cat a.txt", &dir).unwrap();
        assert!(observations.recall(&seal).is_none());
        let key = observations
            .remember(&seal, 1_790_000_000, "exit 0\none\n")
            .unwrap()
            .unwrap();
        let hit = observations.recall(&seal).unwrap();
        assert_eq!(hit.key, key);
        assert_eq!(hit.output, "exit 0\none\n");
        assert!(hit.render().contains(&key) && hit.render().ends_with("one\n"));
        std::thread::sleep(std::time::Duration::from_millis(5));
        fs::write(dir.join("a.txt"), "two\n").unwrap();
        let moved = sealed("cat a.txt", &dir).unwrap();
        assert!(
            observations.recall(&moved).is_none(),
            "a stale observation is never served"
        );
        // The key resolves through the store like any memory.
        assert!(super::super::resolve(&[dir.join("store")], &key)
            .unwrap()
            .contains("one"));
        let forced = Action::Command {
            cmd: "cat a.txt # fresh",
            cwd: &dir,
        };
        assert!(super::forced(&forced));
        assert_eq!(
            super::seal(&forced).unwrap().identity(),
            moved.identity(),
            "a fresh run refreshes the plain action"
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn help_reads_only_the_program() {
        let dir = scratch("help");
        let seal = sealed("ls --help", &dir).unwrap();
        fs::write(dir.join("new.txt"), "x").unwrap();
        assert_eq!(seal, sealed("ls --help", &dir).unwrap());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn sed_scripts_that_write_are_seen() {
        assert!(!sed_writes("1,20p"));
        assert!(!sed_writes("/where/,+5p"));
        assert!(!sed_writes("s/were/was/g"));
        assert!(sed_writes("w out.txt"));
        assert!(sed_writes("1,2w out"));
        assert!(sed_writes("s/a/b/;e date"));
    }
}
