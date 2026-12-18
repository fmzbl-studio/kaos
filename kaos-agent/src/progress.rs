//! User-facing progress policy, shared by tool loops and native CLI adapters.
//! Cadence belongs to a run, never to provider usage counters or model names.
use std::time::{Duration, Instant};

/// Percentage of observation bytes removed from a prompt view. This is
/// separate from provider token accounting and never changes a spend limit.
pub fn reduction_percent(body: &str) -> Option<u8> {
    let (number, _) = body
        .strip_prefix("Context · ")?
        .split_once("% smaller · ")?;
    number.parse::<u8>().ok().filter(|value| *value <= 100)
}

/// Labels shared by the terminal and graphical activity timelines.
pub fn activity_badge(body: &str) -> Option<(&str, &str)> {
    let (label, rest) = body.split_once(" · ")?;
    match label {
        "Rebis" | "Recall" | "Memory" => Some((label, rest)),
        _ => {
            label.strip_prefix("Step ")?.parse::<usize>().ok()?;
            let (tool, detail) = rest.split_once(" · ")?;
            if tool.is_empty() || !tool.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') {
                return None;
            }
            Some((&body[..body.len() - detail.len() - " · ".len()], detail))
        }
    }
}

pub const INTERVAL: Duration = Duration::from_secs(30);
pub const ACTION_INTERVAL: usize = 4;

pub const INSTRUCTION: &str = "The person follows your work as you go, so tell them each step \
    and each decision. Before calling tools, say in a sentence or two what you found and what \
    you are doing next and why; when you choose between approaches, say which and why. Use \
    actual observations; do not invent results. Commands, scripts, JSON, tool arguments and \
    private reasoning are not progress updates. Put executable content only in tools. Keep \
    the final answer in its requested format.";

/// First action, then every four actions or thirty seconds at an event boundary.
/// A blocked synchronous call cannot produce new observations until it returns.
#[derive(Clone, Debug)]
pub struct Narrator {
    began: Instant,
    last: Option<(usize, Duration)>,
    spoken: usize,
    previous: String,
}

impl Default for Narrator {
    fn default() -> Self {
        Self {
            began: Instant::now(),
            last: None,
            spoken: 0,
            previous: String::new(),
        }
    }
}

impl Narrator {
    pub fn due(&mut self, actions: usize) -> Option<usize> {
        self.due_at(actions, self.began.elapsed())
    }

    fn due_at(&mut self, actions: usize, now: Duration) -> Option<usize> {
        if actions == 0
            || self.last.is_some_and(|(last_actions, last_time)| {
                actions == last_actions
                    || (actions.saturating_sub(last_actions) < ACTION_INTERVAL
                        && now.saturating_sub(last_time) < INTERVAL)
            })
        {
            return None;
        }
        self.last = Some((actions, now));
        let depth = self.spoken;
        self.spoken += 1;
        Some(depth)
    }

    /// What to say before an action: the depth and the words.
    ///
    /// Every action is said, so a person can follow each step without opening
    /// a trace. Measured on one three-file chat before this: Claude and Codex
    /// said 6 lines and OpenRouter 1. What is said, best first:
    ///
    /// 1. a new paragraph the mind wrote about its work, in its own words;
    /// 2. what the action is, with the reason the mind gave on the call;
    /// 3. what the action is, in the host's words, when it gave no reason.
    ///
    /// Commands are described, never shown ([`doing`]). `None` only for an
    /// action already narrated, which is what keeps the count honest when a
    /// caller asks twice.
    pub fn speak(
        &mut self,
        actions: usize,
        visible: &str,
        why: &str,
        tool: &crate::conductor::Tool,
    ) -> Option<(usize, String)> {
        self.speak_as(actions, visible, why, &doing(tool))
    }

    /// [`Self::speak`] for an adapter that has the action's words, not a tool.
    pub fn speak_as(
        &mut self,
        actions: usize,
        visible: &str,
        why: &str,
        what: &str,
    ) -> Option<(usize, String)> {
        if actions == 0 || self.last.is_some_and(|(last, _)| last == actions) {
            return None;
        }
        let text = paragraph(visible);
        let line = if !text.is_empty() && text != self.previous {
            self.previous.clone_from(&text);
            text
        } else {
            let why = paragraph(why);
            let why = why.trim_end_matches('.');
            // A required field gets filled whether or not there is a reason.
            let empty = matches!(
                why.to_ascii_lowercase().as_str(),
                "" | "placeholder" | "n/a" | "none" | "null" | "todo" | "tbd"
            );
            if empty {
                what.to_string()
            } else {
                format!("{} \u{2014} {why}.", what.trim_end_matches('.'))
            }
        };
        self.last = Some((actions, self.began.elapsed()));
        let depth = self.spoken;
        self.spoken += 1;
        Some((depth, line))
    }

    /// Avoid presenting the same plan repeatedly for a batch of tool calls.
    pub fn paragraph(&mut self, visible: &str, fallback: &str) -> String {
        let text = paragraph(visible);
        if text.is_empty() || text == self.previous {
            return fallback.to_string();
        }
        self.previous = text.clone();
        text
    }
}

/// Keep a readable paragraph, including wrapped lines, without executable blocks.
/// This is a display projection only: original tool evidence stays in the trace.
pub fn paragraph(text: &str) -> String {
    const KEEP: usize = 1600;
    let text = crate::backend::strip_think(text);
    let mut prose = Vec::new();
    let mut fenced = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with("```") || line.starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        if fenced || line.is_empty() {
            continue;
        }
        // Stop at an action (including its arguments), rather than scavenging
        // arbitrary script lines after an opening protocol tag.
        let action = ["<act", "<tool_call"]
            .iter()
            .filter_map(|tag| line.find(tag))
            .min();
        let line = &line[..action.unwrap_or(line.len())];
        if line.is_empty() {
            break;
        }
        if code_line(line) {
            continue;
        }
        prose.push(line);
        if action.is_some() {
            break;
        }
        if prose.iter().map(|s| s.len()).sum::<usize>() >= KEEP * 4 {
            break;
        }
    }
    let text = prose.join(" ");
    if text.chars().count() <= KEEP {
        return text;
    }
    let prefix: String = text.chars().take(KEEP).collect();
    let end = prefix
        .rfind(char::is_whitespace)
        .filter(|&end| end > KEEP / 2)
        .unwrap_or(prefix.len());
    format!("{}…", prefix[..end].trim_end())
}

/// Report outcomes without copying program bodies, model replies, search
/// terms or file contents into the visible activity stream.
pub(crate) fn evidence_activity(
    tool: &crate::conductor::Tool,
    output: &str,
    proposal: bool,
) -> Option<String> {
    use crate::conductor::Tool;
    let refused = output.starts_with("REFUSED") || output.starts_with("error:");
    let status = match tool {
        Tool::RebisEval { .. } if refused => "Rebis · evaluation failed or refused".into(),
        Tool::RebisEval { .. } => {
            // Only the ordinary chat host supplies this accounting footer.
            // Other hosts may run arbitrary stages. Do not infer a free run.
            let calls = output.lines().last().and_then(|line| {
                let (count, rest) = line.split_once(" model call(s), ")?;
                rest.strip_suffix(" left this turn")?
                    .parse::<usize>()
                    .ok()?;
                count.parse::<usize>().ok()
            });
            match calls {
                Some(0) => "Rebis · evaluated locally · 0 model calls".into(),
                Some(1) => "Rebis · evaluated · 1 model call".into(),
                Some(n) => format!("Rebis · evaluated · {n} model calls"),
                None => "Rebis · evaluation returned".into(),
            }
        }
        Tool::Rebis { .. } if refused => "Rebis · request refused".into(),
        Tool::Rebis { .. } if proposal => "Rebis · proposal recorded for host review".into(),
        Tool::Rebis { .. } => "Rebis · nested run queued · awaiting execution".into(),
        Tool::RebisModules { .. } => {
            format!("Rebis · module lookup · {} bytes returned", output.len())
        }
        Tool::Recall { query, .. } => {
            let key = crate::working_evidence::recall_request(query.trim())
                .map(|(key, _)| key)
                .filter(|key| key.starts_with(['E', 'A']) && key[1..].parse::<usize>().is_ok())
                .unwrap_or("search");
            if refused || output.starts_with("Unknown evidence handle") {
                format!("Recall · {key} unavailable")
            } else {
                format!("Recall · {key} · {} bytes returned", output.len())
            }
        }
        _ if output.starts_with("(from memory ") => "Memory · reused a recorded observation".into(),
        _ => return None,
    };
    Some(status)
}

/// What a tool is doing, as a short sentence a person can read: a command
/// is described by what it does — "Reading the window's live state",
/// "Running the tests" — never shown. Paths and the names of beings are the
/// only words carried over from the call.
pub fn doing(tool: &crate::conductor::Tool) -> String {
    use crate::conductor::Tool;
    let text = match tool {
        Tool::Bash { cmd, .. } => command(cmd),
        Tool::ReadFile { path } => format!("reading {}", shown(path)),
        Tool::WriteFile { path, .. } | Tool::EditFile { path, .. } => {
            format!("updating {}", shown(path))
        }
        Tool::Search { .. } | Tool::SiteSearch { .. } => "searching the web".into(),
        Tool::Fetch { url } => format!("opening a page on {}", host_of(url)),
        Tool::Crawl { seeds, .. } => format!(
            "reading pages on {}",
            seeds
                .first()
                .map_or_else(|| "the web".to_string(), |url| host_of(url))
        ),
        Tool::Browse { .. } => "browsing a page".into(),
        Tool::Recall { .. } => "recalling earlier evidence from this conversation".into(),
        Tool::Keep { .. } => "saving a note for later turns".into(),
        Tool::Rebis { .. } => "preparing a nested Rebis program".into(),
        Tool::RebisModules { .. } => "checking which Rebis modules already exist".into(),
        Tool::PluginCatalog => "refreshing the plugin catalog".into(),
        Tool::Plugin { plugin, hook, .. } => format!("running {plugin}/{hook}"),
        Tool::App { .. } => "working in your Kaos window".into(),
        Tool::RebisEval { .. } => "running a Rebis program".into(),
        Tool::Timer { after, .. } => format!("setting a follow-up for {}", after.trim()),
        Tool::Budget { .. } | Tool::Hint { .. } => "checking the budget left for this work".into(),
        Tool::Finish { .. } => "writing the answer".into(),
    };
    sentence(&text)
}

/// A command, described by what it does. Only the first real command of a
/// pipeline or `&&` chain is read; nothing of its arguments is shown except
/// a path, a being's name or an app operation's name.
#[must_use]
pub fn command(cmd: &str) -> String {
    // `cd X && real`, `export A=b; real`: describe the real one.
    let segments = shell_words(cmd.trim());
    let words: Vec<String> = segments
        .iter()
        .find(|words| {
            !words.is_empty()
                && !matches!(words[0].as_str(), "cd" | "export" | "set" | "source" | ".")
        })
        .cloned()
        .unwrap_or_default();
    let mut words: Vec<&str> = words.iter().map(String::as_str).collect();
    while matches!(
        words.first(),
        Some(&("sudo" | "env" | "time" | "nice" | "timeout"))
    ) || words
        .first()
        .is_some_and(|w| w.contains('=') && !w.starts_with('-'))
        || words
            .first()
            .is_some_and(|w| w.chars().all(|c| c.is_ascii_digit()))
    {
        words.remove(0);
    }
    let arg = |i: usize| words.get(i).copied().unwrap_or("");
    let program = arg(0).rsplit('/').next().unwrap_or("");
    let plain = |w: &str| !w.starts_with('-');
    let target = || {
        words
            .iter()
            .skip(1)
            .copied()
            .rfind(|w| plain(w))
            .unwrap_or("")
    };
    match program {
        "kaos" | "kaos-app" => kaos_command(&words[1.min(words.len())..]),
        "abraxas" if arg(1) == "schedule" => match arg(2) {
            "list" | "ls" | "" => "checking Abraxas's schedules".into(),
            "cancel" | "rm" | "delete" | "stop" => "cancelling a schedule".into(),
            _ => "saving a schedule".into(),
        },
        "cargo" => match arg(1) {
            "test" | "nextest" => "running the tests".into(),
            "build" | "check" => "building the project".into(),
            "clippy" => "linting the code".into(),
            "run" => "running the program".into(),
            "fmt" => "formatting the code".into(),
            _ => "running a cargo task".into(),
        },
        "npm" | "pnpm" | "yarn" | "npx" => match arg(1) {
            "test" => "running the tests".into(),
            "install" | "i" | "add" => "installing packages".into(),
            "run" if arg(2) == "build" => "building the project".into(),
            _ => "running a package script".into(),
        },
        "pytest" | "jest" | "vitest" => "running the tests".into(),
        "make" => "building the project".into(),
        "git" => match arg(1) {
            "status" => "checking which files changed".into(),
            "diff" | "show" => "reviewing the changes".into(),
            "log" => "reading the history".into(),
            "commit" => "committing the changes".into(),
            "push" => "pushing the changes".into(),
            "pull" | "fetch" | "clone" => "fetching code".into(),
            _ => "using git".into(),
        },
        "rg" | "grep" | "ag" | "ack" => "searching the code".into(),
        "find" | "fd" | "ls" | "tree" => match target() {
            "" | "." => "listing the files here".into(),
            path => format!("listing {}", shown(path)),
        },
        "cat" | "head" | "tail" | "less" | "sed" | "awk" | "wc" | "jq" | "bat" => match target() {
            "" => "reading a file".into(),
            path => format!("reading {}", shown(path)),
        },
        "curl" | "wget" => match words.iter().find(|w| w.contains("://")) {
            Some(url) => format!("calling {}", host_of(url)),
            None => "calling a web service".into(),
        },
        "python" | "python3" | "node" | "ruby" | "perl" | "bash" | "sh" | "zsh" | "deno" => {
            "running a script".into()
        }
        "mkdir" | "cp" | "mv" | "touch" | "ln" => "arranging files".into(),
        "rm" => "removing files".into(),
        "ps" | "pgrep" | "top" | "htop" => "checking running processes".into(),
        "kill" | "pkill" => "stopping a process".into(),
        "systemctl" | "journalctl" => "checking a system service".into(),
        "docker" | "podman" => "working with containers".into(),
        "ollama" => "checking the local models".into(),
        _ => "running a command".into(),
    }
}

fn kaos_command(words: &[&str]) -> String {
    let arg = |i: usize| words.get(i).copied().unwrap_or("");
    let quoted = |i: usize| shown_name(arg(i));
    match arg(0) {
        "app" => match arg(1) {
            "state" => "reading the window's live state".into(),
            "api" => "reading what the window can do".into(),
            "call" | "send" => {
                let json = arg(2);
                let op = json_string(json, "op")
                    .filter(|op| !op.trim().is_empty())
                    .map(|op| match json_string(json, "action") {
                        Some(action) => format!("{op} {action}"),
                        None => op,
                    });
                match op {
                    Some(op) => format!("asking the window to {}", op.replace('.', " ")),
                    None => "operating the window".into(),
                }
            }
            "command" => format!("running the window command {}", quoted(2)),
            "" => "operating the window".into(),
            verb => format!("operating the window ({verb})"),
        },
        "pleroma" | "universe" | "multiverse" => match arg(1) {
            "demiurge" => match arg(2) {
                "raise" | "start" | "up" | "resume" => "raising the Demiurge".into(),
                "wake" | "pass" | "now" => "waking the Demiurge".into(),
                "revive" | "rouse" => match arg(3) {
                    "--all" | "" => "raising every sleeping being".into(),
                    _ => format!("raising {}", quoted(3)),
                },
                "rest" | "stop" | "pause" => "letting the Demiurge rest".into(),
                _ => "checking what hosts the Pleroma".into(),
            },
            "send" => format!("sending a message to {}", quoted(2)),
            "cast" | "enact" => "casting a mystery".into(),
            "plan" => "planning a mystery".into(),
            "archons" | "gods" => "reading the Archons and their courts".into(),
            "aeons" | "universes" => "reading the Aeons".into(),
            "pleromas" | "multiverses" => "reading the Pleromas".into(),
            "show" => format!("reading {}", quoted(2)),
            "hosts" => "checking which Demiurges are running".into(),
            "fates" => "reading the Fates in force".into(),
            "recall" | "gnosis" => "reading what the Pleroma knows".into(),
            "lineage" => "reading who brought forth whom".into(),
            "" => "reading the Pleroma's map".into(),
            verb => format!("working on the Pleroma ({verb})"),
        },
        "processes" | "ps" | "jobs" => match arg(1) {
            "log" => "reading a process log".into(),
            "stop" | "kill" => "stopping a process".into(),
            _ => "checking background processes".into(),
        },
        "abraxas" if arg(1) == "schedule" => "checking Abraxas's schedules".into(),
        _ => "running Kaos".into(),
    }
}

/// The string value of `"key"` in a small JSON object, without a parser: an
/// app operation's name is a plain word, and anything else is not shown.
fn json_string(json: &str, key: &str) -> Option<String> {
    let at = json.find(&format!("\"{key}\""))? + key.len() + 2;
    let rest = json[at..]
        .trim_start()
        .strip_prefix(':')?
        .trim_start()
        .strip_prefix('"')?;
    let value = &rest[..rest.find('"')?];
    value
        .chars()
        .all(|c| c.is_alphanumeric() || "._-".contains(c))
        .then(|| value.to_string())
}

/// Split a command line into its commands — at unquoted `|`, `;`, `&` and
/// newlines — and each into words, honouring quotes. Good enough to find a
/// program, a subcommand and a path; never used to run anything.
fn shell_words(line: &str) -> Vec<Vec<String>> {
    let mut segments = vec![Vec::new()];
    let mut word = String::new();
    let mut quote: Option<char> = None;
    let mut any = false;
    let flush = |word: &mut String, any: &mut bool, segments: &mut Vec<Vec<String>>| {
        if *any || !word.is_empty() {
            segments
                .last_mut()
                .expect("one segment")
                .push(std::mem::take(word));
            *any = false;
        }
    };
    for c in line.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => word.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                any = true;
            }
            (None, '|' | ';' | '&' | '\n') => {
                flush(&mut word, &mut any, &mut segments);
                if !segments.last().is_some_and(Vec::is_empty) {
                    segments.push(Vec::new());
                }
            }
            (None, c) if c.is_whitespace() => flush(&mut word, &mut any, &mut segments),
            (None, c) => word.push(c),
        }
    }
    flush(&mut word, &mut any, &mut segments);
    segments
}

/// A path as shown: short, and only when it looks like a path.
fn shown(path: &str) -> String {
    let path: String = path.chars().filter(|c| !c.is_control()).collect();
    let path = path.trim();
    if path.is_empty() || path.contains(['$', '`', '(', ')', '{', '}', '<', '>', '*']) {
        return "a file".into();
    }
    let short = if path.chars().count() > 60 {
        let tail: Vec<&str> = path.rsplit('/').take(2).collect();
        format!("…/{}", tail.into_iter().rev().collect::<Vec<_>>().join("/"))
    } else {
        path.to_string()
    };
    format!("`{short}`")
}

/// A being's or command's name as shown: a short plain name, else nothing.
fn shown_name(name: &str) -> String {
    let name = name.trim();
    if name.is_empty()
        || name.chars().count() > 48
        || !name
            .chars()
            .all(|c| c.is_alphanumeric() || " /-_.".contains(c))
    {
        return "a being".into();
    }
    name.to_string()
}

fn host_of(url: &str) -> String {
    url.split("://")
        .nth(1)
        .unwrap_or(url)
        .split(['/', '?', '#'])
        .next()
        .filter(|host| {
            !host.is_empty()
                && host
                    .chars()
                    .all(|c| c.is_alphanumeric() || ".-:".contains(c))
        })
        .unwrap_or("the web")
        .to_string()
}

fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => format!("{}{}.", first.to_uppercase(), chars.as_str()),
        None => String::new(),
    }
}

/// Only a file path can become a displayed target, never an edit or command body.
pub fn tool_action(tool: &crate::conductor::Tool) -> String {
    use crate::conductor::Tool;
    let path = match tool {
        Tool::ReadFile { path } | Tool::WriteFile { path, .. } | Tool::EditFile { path, .. } => {
            path.as_str()
        }
        _ => "",
    };
    action(tool.kind(), path)
}

fn code_line(line: &str) -> bool {
    let first = line.split_whitespace().next().unwrap_or("");
    line.len() < 4
        || line.starts_with([
            '<', '{', '}', '[', ']', '$', '#', '|', '+', '-', '"', '\'', '`',
        ])
        || line.contains("&&")
        || line.contains("<<")
        || line.contains("$(")
        || line.ends_with(';')
        || first.contains('=')
        || first.contains('(')
        || first.ends_with(':')
        || matches!(
            first,
            "bash"
                | "sh"
                | "zsh"
                | "python"
                | "python3"
                | "node"
                | "ruby"
                | "rg"
                | "grep"
                | "sed"
                | "awk"
                | "cat"
                | "head"
                | "tail"
                | "ls"
                | "cd"
                | "pwd"
                | "find"
                | "printf"
                | "echo"
                | "curl"
                | "wget"
                | "git"
                | "cargo"
                | "npm"
                | "npx"
                | "pnpm"
                | "yarn"
                | "pytest"
                | "make"
                | "cmake"
                | "rm"
                | "cp"
                | "mv"
                | "mkdir"
                | "export"
                | "set"
                | "sudo"
                | "import"
                | "from"
                | "def"
                | "fn"
                | "let"
                | "const"
                | "if"
                | "then"
                | "fi"
                | "for"
                | "while"
                | "do"
                | "done"
                | "return"
        )
}

/// A factual fallback for tool-only replies. Targets are paths, never scripts.
pub fn action(kind: &str, target: &str) -> String {
    let raw = target;
    let target: String = target
        .chars()
        .filter(|c| !c.is_control())
        .take(180)
        .collect();
    let object = if target.is_empty() {
        "the project".to_string()
    } else {
        shown(&target)
    };
    let text = match kind {
        "read" | "read_file" | "Read" | "context.read" => format!("reading {object}"),
        "write" | "edit" | "write_file" | "edit_file" | "Write" | "Edit" | "file_change"
        | "program.write" => format!("updating {object}"),
        "bash" | "Bash" | "command_execution" => command(raw),
        "recall" => "recalling earlier evidence from this conversation".into(),
        "keep" => "saving a note for later turns".into(),
        "search" | "Search" | "Grep" | "Glob" | "web_search" | "site_search" | "context.search" => {
            "searching for what the task needs".into()
        }
        "fetch" | "WebFetch" | "browse" | "crawl" => "opening a source to read it".into(),
        "agent.spawn" => "starting a new agent for the work".into(),
        "rebis" | "program.run" | "run.start" => "starting the next piece of work".into(),
        // The waiting form is the same gesture from the reader's side — work
        // handed to the language — with its result still to come.
        "rebis_eval" | "rebis.run" => "running a Rebis program".into(),
        "agent.message" | "god.message" => "sending a message to another agent".into(),
        "abraxas.message" => "raising a question to Abraxas".into(),
        "god.create" => "bringing forth a new God".into(),
        "pleroma.cast" => "casting a mystery into the Pleroma".into(),
        "timer" => "setting a follow-up".into(),
        "budget" | "hint" => "checking the budget left for this work".into(),
        _ => "working on the next step".into(),
    };
    sentence(&text)
}

/// The tag a synthetic, host-made update carries, so it is never mistaken for
/// a paragraph the run wrote about itself.
pub const SYNTHETIC: &str = "say      Progress · ";

/// The live status every surface shows while a run works: the TUI's status
/// row, the app's chat header and spinner line, any panel that mirrors a run.
///
/// One implementation, because each surface had grown its own and each fell
/// back to the newest raw trace line — so with a provider whose narration is
/// a separate event, the status read `bash: kaos app state | python3 -c …`
/// between paragraphs. The status is the latest paragraph the run wrote about
/// itself; before the first one, a plain sentence for the action in hand.
/// Commands, scripts, arguments and output are never shown here: they stay in
/// the trace, where they are evidence.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    said: String,
    doing: String,
}

impl Status {
    /// A paragraph the run wrote about itself.
    pub fn said(&mut self, text: &str) {
        let text = paragraph(text);
        if !text.is_empty() {
            self.said = text;
        }
    }

    /// An action has started or finished, by its tool kind.
    pub fn acted(&mut self, kind: &str) {
        self.doing = action(kind, "");
    }

    /// Any line off the run's stream. Narration is taken as said, known
    /// activity is translated, and everything else is ignored.
    pub fn line(&mut self, line: &str) {
        if let Some(text) = narration(line) {
            self.said = text;
        } else if let Some(text) = activity(line) {
            self.doing = text;
        }
    }

    /// What to show: empty until the run has said or done anything.
    pub fn text(&self) -> &str {
        if self.said.is_empty() {
            &self.doing
        } else {
            &self.said
        }
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// A paragraph the run wrote about itself, from one stream line (`say …`,
/// folded or not). Host-made heartbeats are not narration.
pub fn narration(line: &str) -> Option<String> {
    let content = match kaos_core::fold::classify(line) {
        kaos_core::fold::Marker::Loud(text) | kaos_core::fold::Marker::Line(text) => text.trim(),
        _ => return None,
    };
    let content = content
        .strip_prefix("step ")
        .map(str::trim)
        .unwrap_or(content);
    if content.starts_with(SYNTHETIC) {
        return None;
    }
    let (tag, body) = content.split_once(char::is_whitespace)?;
    if tag != "say" {
        return None;
    }
    let text = paragraph(body);
    (!text.is_empty()).then_some(text)
}

/// Known activity states, in prose. Tool arguments, raw model JSON and command
/// output are never translated: an unknown line is `None`, not shown.
pub fn activity(line: &str) -> Option<String> {
    let content = match kaos_core::fold::classify(line) {
        kaos_core::fold::Marker::Loud(content) | kaos_core::fold::Marker::Line(content) => content,
        _ => return None,
    };
    let content = content.trim();
    if content.starts_with(SYNTHETIC) {
        return None;
    }
    let (tag, body) = content.split_once(char::is_whitespace)?;
    let body = body.trim();
    if tag == "model" && (body.starts_with("generating") || body.starts_with("working")) {
        return Some("Thinking about the next step.".into());
    }
    if tag == "Completed"
        || (matches!(tag, "step" | "tool" | "firing")
            && (body.starts_with("complete") || body.starts_with("result:")))
    {
        return Some("Weighing the result of the last step.".into());
    }
    // `doing` carries a sentence this crate already wrote ([`doing`]).
    if tag == "doing" {
        let text = paragraph(body);
        return (!text.is_empty()).then_some(text);
    }
    if !matches!(tag, "step" | "tool" | "firing" | "Starting") {
        return None;
    }
    let body = body
        .strip_prefix("working · ")
        .or_else(|| body.strip_prefix("Starting "))
        .or_else(|| body.strip_prefix("start: "))
        .unwrap_or(body);
    let kind = body.split([' ', ':', '·']).next().unwrap_or_default();
    let rest = body[kind.len()..]
        .trim_start_matches([' ', ':', '·'])
        .trim();
    let kind = match kind {
        "reading" | "Reading" => "read",
        "running" | "Running" => "bash",
        "writing" | "editing" => "edit",
        other => other,
    };
    // A command or a path rides after the kind; only its description is shown.
    let target = match kind {
        "bash" | "read" | "read_file" | "edit" | "edit_file" | "write" | "write_file" => {
            rest.split(" · ").next().unwrap_or_default()
        }
        _ => "",
    };
    matches!(
        kind,
        "read"
            | "read_file"
            | "edit"
            | "edit_file"
            | "write"
            | "write_file"
            | "bash"
            | "search"
            | "recall"
            | "fetch"
            | "rebis"
            | "keep"
            | "timer"
    )
    .then(|| action(kind, target))
}

#[cfg(feature = "api")]
pub fn event(text: &str) -> String {
    serde_json::json!({"type":"kaos_say", "text":text}).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_is_a_paragraph_never_a_command() {
        let mut status = Status::default();
        status.line("Starting bash");
        assert_eq!(status.text(), "Running a command.");
        status.line("Completed bash: kaos app state | python3 -c \"import json\" · 1.2s");
        assert!(!status.text().contains("kaos app state"));
        status.line("step working · bash: python3 - <<'PY'");
        assert!(!status.text().contains("python3"));
        status.line("$ cargo test");
        status.line("{\"tool_calls\":[]}");
        assert_eq!(status.text(), "Running a script.");
        status.line("say    I found the handler. I’m checking its callers.");
        assert_eq!(
            status.text(),
            "I found the handler. I’m checking its callers."
        );
        // An action after a paragraph does not displace it: the paragraph
        // already says what the run is doing, in its own words.
        status.line("Starting read");
        status.line("model    generating turn 4 · openrouter/x");
        assert_eq!(
            status.text(),
            "I found the handler. I’m checking its callers."
        );
        status.line(&format!("{SYNTHETIC}0:30 · still waiting"));
        assert_eq!(
            status.text(),
            "I found the handler. I’m checking its callers."
        );
        status.clear();
        assert_eq!(status.text(), "");
    }

    /// Every action is said: in the mind's new words when it has them, else
    /// as the action with its stated reason, else as the action alone. One
    /// action is never said twice.
    #[test]
    fn every_action_is_said_once_in_the_best_words_available() {
        let mut n = Narrator::default();
        let said = |r: Option<(usize, String)>| r.map(|(_, text)| text);
        assert_eq!(
            said(n.speak_as(1, "I'll create the files.", "", "Writing a file.")).as_deref(),
            Some("I'll create the files.")
        );
        assert_eq!(
            n.speak_as(1, "Again.", "", "Writing a file."),
            None,
            "one action, one line"
        );
        assert_eq!(
            said(n.speak_as(2, "", "", "Running a command.")).as_deref(),
            Some("Running a command."),
            "a silent step is still said"
        );
        assert_eq!(
            said(n.speak_as(3, "", "to prove the fix.", "Running the tests.")).as_deref(),
            Some("Running the tests \u{2014} to prove the fix."),
            "the reason on the call"
        );
        assert_eq!(
            said(n.speak_as(4, "I'll create the files.", "", "Reading `a.rs`.")).as_deref(),
            Some("Reading `a.rs`."),
            "the same words are not repeated"
        );
        assert_eq!(
            said(n.speak_as(5, "", "placeholder", "Reading `b.rs`.")).as_deref(),
            Some("Reading `b.rs`."),
            "a filler reason is no reason"
        );
    }

    #[test]
    fn cadence_stays_regular_without_tokens_and_is_local_to_each_run() {
        let mut narrator = Narrator::default();
        let at: Vec<_> = (0..30)
            .filter(|&n| narrator.due_at(n, Duration::ZERO).is_some())
            .collect();
        assert_eq!(at, [1, 5, 9, 13, 17, 21, 25, 29]);
        assert_eq!(Narrator::default().due_at(1, Duration::ZERO), Some(0));
    }

    #[test]
    fn slow_actions_trigger_by_time_without_repeating_an_event() {
        let mut n = Narrator::default();
        assert_eq!(n.due_at(1, Duration::ZERO), Some(0));
        assert_eq!(n.due_at(2, Duration::from_secs(29)), None);
        assert_eq!(n.due_at(2, INTERVAL), Some(1));
        assert_eq!(n.due_at(2, INTERVAL * 2), None);
        assert_eq!(n.due_at(3, INTERVAL * 2), Some(2));
    }

    #[test]
    fn paragraphs_keep_findings_and_next_steps_but_exclude_scripts() {
        let prose =
            "I found the missing handler.\nI’m checking whether the same bug affects workers.";
        assert_eq!(paragraph(prose), prose.replace('\n', " "));
        assert_eq!(
            paragraph(&format!("{prose}\n```bash\necho secret\n```")),
            prose.replace('\n', " ")
        );
        for script in [
            "bash -lc 'cat file'",
            "{\"command\":\"ls\"}",
            "rg needle src\ncargo test",
            "<act tool=\"bash\">\ncat file\n</act>",
            "print('secret')\nconfig.update(value)",
            "{\n\"command\": \"cat file\"\n}",
        ] {
            assert!(paragraph(script).is_empty(), "{script}");
        }
        assert_eq!(
            paragraph("<think>private reasoning</think>I’m checking the result."),
            "I’m checking the result."
        );
    }

    #[test]
    fn repeated_prose_uses_current_activity_instead_of_repeating_a_plan() {
        let mut n = Narrator::default();
        assert_eq!(
            n.paragraph("I found the issue.", "fallback"),
            "I found the issue."
        );
        assert_eq!(
            n.paragraph("I found the issue.", "current activity"),
            "current activity"
        );
        assert_eq!(
            n.paragraph("I found the issue.", "next activity"),
            "next activity"
        );
        assert!(paragraph(&"évidence ".repeat(1000)).chars().count() <= 1601);
    }

    #[test]
    fn commands_are_described_by_what_they_do_never_shown() {
        for (cmd, said) in [
            ("kaos app state", "reading the window's live state"),
            (
                "kaos app call '{\"op\":\"multiverse.control\",\"action\":\"resume\"}'",
                "asking the window to multiverse control resume",
            ),
            (
                "kaos pleroma send \"Steward\" \"ship the fix\" --from x",
                "sending a message to Steward",
            ),
            (
                "kaos pleroma demiurge revive --all",
                "raising every sleeping being",
            ),
            (
                "cd /repo && cargo test -p kaos-agent 2>&1 | tail",
                "running the tests",
            ),
            ("sed -n 1,80p src/main.rs", "reading `src/main.rs`"),
            ("rg 'secret token' src", "searching the code"),
            ("python3 - <<'PY'\nprint('x')\nPY", "running a script"),
            (
                "curl -s https://api.example.com/v1?key=abc",
                "calling api.example.com",
            ),
            ("abraxas schedule add --every 1h check", "saving a schedule"),
            ("FOO=1 sudo git status", "checking which files changed"),
        ] {
            assert_eq!(command(cmd), said, "{cmd}");
        }
        assert_eq!(command("cat $(secret)"), "reading a file");
        assert_eq!(
            command("kaos pleroma send \"x; rm -rf /\" hi"),
            "sending a message to a being"
        );
    }
}

#[cfg(test)]
mod activity_tests {
    use super::*;
    use crate::conductor::Tool;

    #[test]
    fn activity_distinguishes_evaluation_queue_review_and_recall() {
        let eval = Tool::RebisEval {
            source: "private".into(),
        };
        let run = Tool::Rebis {
            source: "private".into(),
            note: String::new(),
        };
        for (tool, result, proposal, expected) in [
            (
                &eval,
                "private\n0 model call(s), 3 left this turn",
                false,
                "locally",
            ),
            (
                &eval,
                "private\n2 model call(s), 1 left this turn",
                false,
                "2 model calls",
            ),
            (&eval, "private", false, "evaluation returned"),
            (&eval, "error: private", false, "failed"),
            (&run, "queued", true, "review"),
            (&run, "queued", false, "queued"),
            (&run, "REFUSED: private", false, "refused"),
        ] {
            let line = evidence_activity(tool, result, proposal).unwrap();
            assert!(line.contains(expected));
            assert!(!line.contains("private"));
            assert_eq!(activity_badge(&line).unwrap().0, "Rebis");
        }
        assert_eq!(
            activity_badge("Step 4 · rebis_eval · Evaluating."),
            Some(("Step 4 · rebis_eval", "Evaluating."))
        );
        assert_eq!(activity_badge("Step several · free form"), None);
    }
}


/// A single framed line keeps embedded newlines and fold markers inert.
/// Only send this to a local fold-capable frontend, never to model history.
pub fn rebis_source_line(tool: &crate::conductor::Tool) -> Option<String> {
    use crate::conductor::Tool;
    let (kind, source) = match tool {
        Tool::RebisEval { source } => ("eval", source),
        Tool::Rebis { source, .. } => ("nested", source),
        _ => return None,
    };
    let payload = serde_json::to_string(&(kind, source)).ok()?;
    Some(format!("\u{1e}FOLD_SAY\u{1f}rebis-source {payload}"))
}

pub const SOURCE_TITLE: &str = "Rebis · source · ";

pub fn rebis_source(said: &str) -> Option<(String, String)> {
    let payload = said.strip_prefix("rebis-source ")?;
    let (kind, source): (String, String) = serde_json::from_str(payload).ok()?;
    if !matches!(kind.as_str(), "eval" | "nested") {
        return None;
    }
    let title = format!("{SOURCE_TITLE}{kind} · {} bytes", source.len());
    let display = source.chars().map(|c| match c {
        '\n' | '\t' => c,
        c if c.is_control() => '�',
        c => c,
    }).collect();
    Some((title, display))
}
