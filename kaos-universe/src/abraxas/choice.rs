//! A question Abraxas puts to the person with fixed answers.
//!
//! Abraxas ends an answer with a fenced block when only the person can
//! decide — most often WHERE work should go: the Multiverse, where a being
//! keeps it, or an imaginary plane, where it is done at once and nothing is
//! kept ([`WHERE`]). Every surface reads the block here and shows its options
//! as buttons; the pick goes back to Abraxas as the person's next message.
//!
//! ````text
//! ```choice
//! Where should I build the price scraper?
//! - Imaginary plane: a quick try now, nothing kept
//! - Multiverse: Money Machine's Scout keeps it running
//! ```
//! ````

/// Said to Abraxas outside a plane: which work belongs where, and how to ask
/// when it cannot tell.
///
/// The test is whether the work has an END, not whether it takes long. A
/// watch on one run lasts hours and still ends with the run; built as a
/// Multiverse watcher it stayed forever (measured on the Home Pleroma
/// 2026-10-11: "keep a watch on it and tell me when it's finished" became a
/// permanent Prompt File Warden, beside ~20 more watchers and one-task
/// Executors nobody retired).
pub const WHERE: &str = "\nWHERE WORK GOES — A DIRECT INSTRUCTION WINS: told to make a Multiverse, an Aeon, a God or a being, or to use a plane, cast exactly that, with no choice block, no dream in its place and no argument. Otherwise decide before any rite: does the work have an END of its own?\n- IT ENDS (temporal, however long it takes): watching or checking on a run, a process, a build, a file being written, a deploy; \"tell me when it finishes\"; looking after things while the person is away; a lookup, a measurement, a one-off script, a prototype, a comparison, a what-if, a first version to look at. NEVER the Multiverse: no God, Angel, court, vigil, watcher or sentinel, and no standing duty added to an existing being. A WATCH IS YOURS: (abraxas-watch \"120\" \"12\" \"check <what>, from disk; when it has finished or failed, tell the person (kaos telegram send) with the evidence\") as your whole mystery — a turn of yours every 120 seconds for 12 hours at most, cancelled once the subject has ended; it makes no being and waiting costs nothing. Work that needs hands is an imaginary agent, at once: (dream \"Name\" \"objective\") as your whole mystery, applied without asking, on the plane's own copy. Its report comes back to you by itself as a [KAOS DREAM REPORT] turn, so do not watch it or schedule a check; tell the person it is under way and what it will answer. A plane cannot message the person or see the real process registry, so watching a real run stays on your schedule. Do not spend the person's wait doing long work yourself with bash.\n- DREAM FIRST: a quick question you cannot answer from the ROSTER or a look (measure it, try it, compare, reproduce, draft), an experiment, a risky or messy change to try before anyone keeps it, anything that should not land in the main Pleroma — all dreams. A dream works on a copy, so a change the person wants in their real files goes to a real being. The real Multiverse grows only when the person's words say the thing should last; for a question the host refuses new beings there.\n- IT LASTS (no end of its own): a duty the person says to keep (always, from now on, every day), an existing being's domain, files that must stay. The Multiverse: charge, emanate, enthrone, pantheon.\n- NOT SURE: a request to make or build something that does not say whether it should last. Do not stop to ask: start the dream now, say in one line that you took it as a first try, and how to keep it. Only when a wrong guess would destroy something or spend real money, say the two readings in one line and end with a ```choice block — the question on its first line, then one `- Option: what it means` line each, e.g. `- Imaginary plane: a quick try now, nothing kept` and `- Multiverse: a God keeps it running` — with no mystery this turn. The window, the terminal and Telegram show the options as buttons. Never ask twice for the same work.\nGOD MANAGEMENT — the Multiverse is a standing organisation, not a scratchpad. Before you enthrone or emanate, charge an existing being whose role fits (the ROSTER). Never name a being for one task (an Executor, a P22 Runner, a Cycle-8 Auditor): one task is a charge or a dream. One watcher per lasting subject, never a second. When a watched subject has ended, end the watch, (release \"God/Angel\"); when a being's one task is done, (cast-down \"God/Angel\"); say which in your answer.\n";

/// Whether the person is telling Abraxas to make a part of the Multiverse:
/// "create a multiverse called Shop", "add a God for billing", "armá un dios".
///
/// The verb must act on the part itself, so talk about building software that
/// merely has such a word in it stays ordinary work: "make a god class", "build
/// a universe simulator", "create a new agent loop". A false negative costs
/// little, since the model still reads the words; a false positive would make a
/// being nobody asked for.
#[must_use]
pub fn direct_instruction(request: &str) -> bool {
    const VERBS: &[&str] = &[
        "create", "make", "build", "found", "spawn", "add", "start", "open", "enthrone", "summon",
        "crear", "crea", "creá", "creame", "hacer", "hace", "hacé", "haceme", "haz", "armar",
        "arma", "armá", "armame", "agregar", "agrega", "agregá", "fundar", "funda", "fundá",
    ];
    const SKIPPED: &[&str] = &[
        "a", "an", "the", "new", "one", "two", "three", "four", "five", "another", "my", "me",
        "us", "some", "several", "real", "un", "una", "unos", "unas", "nuevo", "nueva", "otro",
        "otra", "el", "la", "dos", "tres", "cuatro", "cinco",
    ];
    // These words only name the Multiverse's parts.
    const PARTS: &[&str] = &[
        "multiverse",
        "multiverses",
        "pleroma",
        "pleromas",
        "aeon",
        "aeons",
        "universe",
        "universes",
        "god",
        "gods",
        "archon",
        "archons",
        "angel",
        "angels",
        "being",
        "beings",
        "multiverso",
        "multiversos",
        "universo",
        "universos",
        "dios",
        "dioses",
        "angeles",
    ];
    // These also name ordinary software, so what follows must read as a being.
    const AMBIGUOUS: &[&str] = &[
        "agent", "agents", "team", "teams", "court", "courts", "worker", "workers", "agente",
        "agentes", "equipo", "equipos",
    ];
    const NOT_THE_PART: &[&str] = &[
        "class",
        "object",
        "mode",
        "simulator",
        "simulation",
        "game",
        "engine",
        "loop",
        "library",
        "model",
        "file",
        "function",
        "method",
        "sdk",
        "api",
        "view",
        "page",
        "component",
        "app",
        "template",
        "theme",
        "icon",
        "logo",
        "post",
        "story",
        "name",
    ];
    const NAMES_A_BEING: &[&str] = &[
        "called", "named", "for", "to", "that", "who", "in", "and", "with", "llamado", "llamada",
        "para", "que", "con",
    ];
    let text = request.to_lowercase();
    let words: Vec<&str> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    words.iter().enumerate().any(|(at, word)| {
        if !VERBS.contains(word) {
            return false;
        }
        let mut rest = words[at + 1..].iter().copied();
        let Some(part) = rest.by_ref().find(|word| !SKIPPED.contains(word)) else {
            return false;
        };
        let next = rest.next();
        if PARTS.contains(&part) {
            return next.is_none_or(|word| !NOT_THE_PART.contains(&word));
        }
        AMBIGUOUS.contains(&part) && next.is_none_or(|word| NAMES_A_BEING.contains(&word))
    })
}

/// The rites a passing watch may not cast in the real Pleroma, by what they
/// make: a God, a being, a vigil, or standing work of Abraxas's own.
///
/// A doctrine alone was not enough — the model read "keep a watch on it" as a
/// lasting duty and the planner accepted it — so the host refuses the plan
/// and Abraxas repairs it, as it repairs any refused mystery. Charges to
/// beings that already exist, and anything inside a plane, are allowed.
///
/// # Errors
///
/// Returns the refusal shown to Abraxas.
pub fn passing_work_stays_out(request: &str, rites: &[crate::rite::Rite]) -> Result<(), String> {
    use crate::rite::Rite;
    // The person told it to exist. These guards exist to stop Abraxas growing
    // the Multiverse on its own initiative, not to overrule the person.
    if direct_instruction(request) {
        return Ok(());
    }
    if !passing_watch(request) {
        return one_off_stays_out(request, rites);
    }
    let made: Vec<String> = rites
        .iter()
        .filter_map(|rite| match rite {
            Rite::Found { name, .. } => Some(format!("a God, {name}")),
            Rite::Invoke { name, .. } => Some(format!("a being, {name}")),
            Rite::Consecrate { being, .. } => Some(format!("a vigil on {being}")),
            Rite::Create { name } => Some(format!("an Aeon, {name}")),
            Rite::Pleroma { name } => Some(format!("a Pleroma, {name}")),
            Rite::AbraxasEvery { .. } => Some("standing work of your own in the world".into()),
            Rite::Charge { being, message, .. } if repeats(message) => {
                Some(format!("a repeating duty for {being}"))
            }
            _ => None,
        })
        .collect();
    if made.is_empty() {
        return Ok(());
    }
    Err(format!(
        "REFUSED: the person asked for a watch on something that ends, and this mystery makes \
         {} in the real Multiverse, where it would outlive what it watches. The watch is your own: \
         write the mystery as (abraxas-watch \"120\" \"12\" \"check …; when it has finished or \
         failed, tell the person with the evidence\") — a turn of yours every 120 seconds for 12 \
         hours at most, no being, cancelled once the subject has ended. Beside it a mystery here \
         may only charge beings that already exist, once, or (dream …) work that needs hands.",
        made.join(", ")
    ))
}

/// A question may not grow the real Multiverse: the person said the
/// Multiverse is "reserved for stuff that persists", and a quick question is
/// a dream's. Only questions are held to it here: work that must change the
/// person's real files ("the tests fail, fix them") cannot be done on a
/// plane's copy, so the doctrine steers it and the host does not refuse it.
/// A request whose words say the work lasts, or that names the Multiverse's
/// own parts, may grow it. Host events and Abraxas's own scheduled turns are
/// not the person's words and are not judged here.
fn one_off_stays_out(request: &str, rites: &[crate::rite::Rite]) -> Result<(), String> {
    use crate::rite::Rite;
    let text = request.trim_start();
    if text.starts_with("[KAOS")
        || text.starts_with("Scheduled request")
        || lasting_intent(text)
        || !quick_question(text)
    {
        return Ok(());
    }
    let made: Vec<String> = rites
        .iter()
        .filter_map(|rite| match rite {
            Rite::Found { name, .. } => Some(format!("a God, {name}")),
            Rite::Invoke { name, .. } => Some(format!("a being, {name}")),
            Rite::Consecrate { being, .. } => Some(format!("a vigil on {being}")),
            Rite::Create { name } => Some(format!("an Aeon, {name}")),
            Rite::Pleroma { name } => Some(format!("a Pleroma, {name}")),
            _ => None,
        })
        .collect();
    if made.is_empty() {
        return Ok(());
    }
    Err(format!(
        "REFUSED: nothing in the person's words says this should last, and this mystery makes {} \
         in the real Multiverse, which is kept for what persists. Quick or one-off work is a \
         dream: write (dream \"Name\" \"objective\") as the whole mystery — it runs at once in an \
         imaginary plane and its report comes back to you by itself. If the person may well want \
         it to last, ask instead: end with a ```choice block and no mystery.",
        made.join(", ")
    ))
}

/// Whether the person asks something rather than asks for a change: a
/// question, or a measure/compare/try, with no verb that changes their files.
#[must_use]
pub fn quick_question(request: &str) -> bool {
    let lower = request.trim().to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    const CHANGES: [&str; 22] = [
        "fix",
        "build",
        "make",
        "write",
        "implement",
        "add",
        "change",
        "update",
        "deploy",
        "ship",
        "refactor",
        "create",
        "install",
        "delete",
        "remove",
        "rename",
        "migrate",
        "edit",
        "commit",
        "push",
        "set",
        "port",
    ];
    if words.iter().any(|word| CHANGES.contains(word)) {
        return false;
    }
    const ASKS: [&str; 18] = [
        "what",
        "which",
        "why",
        "how",
        "is",
        "are",
        "does",
        "do",
        "can",
        "could",
        "would",
        "should",
        "compare",
        "measure",
        "benchmark",
        "try",
        "estimate",
        "who",
    ];
    lower.ends_with('?') || words.first().is_some_and(|first| ASKS.contains(first))
}

/// Whether the person's words ask for something that lasts, or name the
/// Multiverse's own parts — a God, a court, an Aeon — as what they want made.
#[must_use]
pub fn lasting_intent(request: &str) -> bool {
    let lower = request.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric() && c != '-')
        .filter(|w| !w.is_empty())
        .collect();
    const WORDS: [&str; 34] = [
        "keep",
        "keeps",
        "always",
        "permanent",
        "permanently",
        "forever",
        "daily",
        "weekly",
        "hourly",
        "ongoing",
        "standing",
        "recurring",
        "maintain",
        "persist",
        "persistent",
        "lasting",
        "god",
        "gods",
        "archon",
        "archons",
        "angel",
        "angels",
        "power",
        "court",
        "team",
        "crew",
        "pantheon",
        "steward",
        "aeon",
        "pleroma",
        "multiverse",
        "emanate",
        "enthrone",
        "hire",
    ];
    words.iter().any(|word| WORDS.contains(word))
        || [
            "from now on",
            "every day",
            "every week",
            "long-term",
            "long term",
            "make it real",
            "for good",
            "make it last",
        ]
        .iter()
        .any(|phrase| lower.contains(phrase))
}

/// Whether a charge hands its being a repeating duty: "every ten minutes",
/// "a standing watch". Observed: a passing watch given to an existing Angel
/// as "every ten minutes it re-runs the gates", which never ended.
fn repeats(message: &str) -> bool {
    let lower = message.to_lowercase();
    if [
        "standing watch",
        "your watch",
        "keep watching",
        "periodically",
        "on a loop",
    ]
    .iter()
    .any(|w| lower.contains(w))
    {
        return true;
    }
    const UNITS: [&str; 10] = [
        "second", "seconds", "minute", "minutes", "min", "mins", "hour", "hours", "day", "days",
    ];
    const COUNTS: [&str; 7] = ["two", "three", "five", "ten", "fifteen", "thirty", "few"];
    let unit = |word: &str| UNITS.contains(&word) || ["s", "m", "h"].contains(&word);
    // "10m" is a count and a unit in one word.
    let count_and_unit = |word: &str| {
        let digits = word.trim_end_matches(char::is_alphabetic);
        !digits.is_empty()
            && digits.chars().all(|c| c.is_ascii_digit())
            && unit(&word[digits.len()..])
    };
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    (0..words.len()).any(|i| {
        let next = |n: usize| words.get(i + n).copied().unwrap_or("");
        matches!(words[i], "every" | "each")
            && (UNITS.contains(&next(1))
                || count_and_unit(next(1))
                || (next(1).chars().all(|c| c.is_ascii_digit()) && !next(1).is_empty()
                    || COUNTS.contains(&next(1)))
                    && unit(next(2)))
    })
}

/// Whether the person asks to watch something that will end: a run, a
/// process, a file being written, "tell me when it finishes". A request that
/// says the duty lasts (always, from now on, every day) is not passing, and
/// neither is a system event: the gate reads the person's own words.
#[must_use]
pub fn passing_watch(request: &str) -> bool {
    let text = request.trim_start();
    if text.starts_with("[KAOS") {
        return false;
    }
    let lower = text.to_lowercase().replace('\u{2019}', "'");
    let has = |words: &[&str]| words.iter().any(|w| lower.contains(w));
    let watching = has(&[
        "watch",
        "monitor",
        "keep an eye",
        "keep track of",
        "check on",
        "check back",
        "tell me when",
        "let me know when",
        "notify me when",
        "ping me when",
        "alert me when",
        "wait for",
        "until it finish",
        "until it's done",
        "until it is done",
        "when it finish",
        "when it's finished",
        "when it's done",
        "when it ends",
        "while i'm away",
        "while im away",
        "im leaving",
        "i'm leaving",
    ]);
    let lasting = has(&[
        "from now on",
        "always",
        "forever",
        "permanent",
        "standing",
        "every day",
        "daily",
        "weekly",
        "ongoing",
        "for good",
        "24/7",
        "indefinitely",
        "watchdog",
    ]);
    watching && !lasting
}

/// The most options one question offers.
pub const MAX_OPTIONS: usize = 6;

/// One answer the person can pick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pick {
    /// What the button says.
    pub label: String,
    /// What it means, when Abraxas said.
    pub detail: String,
}

/// A question with fixed answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub question: String,
    pub options: Vec<Pick>,
}

impl Choice {
    /// The message that answers this question with option `n`, or `None`
    /// when there is no such option.
    #[must_use]
    pub fn answer(&self, n: usize) -> Option<String> {
        let picked = self.options.get(n)?;
        Some(if self.question.is_empty() {
            picked.label.clone()
        } else {
            format!("{} → {}", self.question, picked.label)
        })
    }

    /// The options, numbered for a surface with no buttons.
    #[must_use]
    pub fn numbered(&self) -> Vec<String> {
        self.options
            .iter()
            .enumerate()
            .map(|(n, option)| {
                if option.detail.is_empty() {
                    format!("{} {}", n + 1, option.label)
                } else {
                    format!("{} {} — {}", n + 1, option.label, option.detail)
                }
            })
            .collect()
    }
}

/// The last choice block in `text`, and the text without it.
///
/// Tolerant of what models do to fences: indentation, a capitalised tag,
/// `*` or numbered options, a missing closing fence. A block with fewer than
/// two options is not a question and is left in the text.
#[must_use]
pub fn split(text: &str) -> Option<(String, Choice)> {
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.iter().rposition(|line| {
        line.trim()
            .trim_start_matches('`')
            .eq_ignore_ascii_case("choice")
            && line.trim().starts_with("```")
    })?;
    let end = lines[start + 1..]
        .iter()
        .position(|line| line.trim().starts_with("```"))
        .map_or(lines.len(), |n| start + 1 + n);
    let mut question = Vec::new();
    let mut options = Vec::new();
    for line in &lines[start + 1..end] {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        match option_line(line) {
            Some(option) if options.len() < MAX_OPTIONS => options.push(option),
            Some(_) => {}
            None if options.is_empty() => question.push(line.trim_start_matches(['#', ' '])),
            None => {}
        }
    }
    if options.len() < 2 {
        return None;
    }
    let rest = lines[..start]
        .iter()
        .chain(lines.get(end + 1..).unwrap_or_default())
        .copied()
        .collect::<Vec<_>>()
        .join("\n");
    Some((
        rest.trim_end().to_string(),
        Choice {
            question: question
                .join(" ")
                .trim()
                .trim_start_matches("question:")
                .trim()
                .to_string(),
            options,
        },
    ))
}

/// The choice block in `text`, if it has one.
#[must_use]
pub fn of(text: &str) -> Option<Choice> {
    split(text).map(|(_, choice)| choice)
}

fn option_line(line: &str) -> Option<Pick> {
    let body = if let Some(rest) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
        rest
    } else {
        let digits = line.find(|c: char| !c.is_ascii_digit())?;
        if digits == 0 {
            return None;
        }
        line[digits..]
            .strip_prefix(". ")
            .or_else(|| line[digits..].strip_prefix(") "))?
    };
    let body = body.trim().trim_matches('*').trim();
    if body.is_empty() {
        return None;
    }
    let (label, detail) = match body.split_once(": ").or_else(|| body.split_once(" — ")) {
        Some((label, detail)) => (label.trim().trim_matches('*').trim(), detail.trim()),
        None => (body, ""),
    };
    Some(Pick {
        label: label.chars().take(60).collect(),
        detail: detail.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_direct_instruction_is_told_from_software_that_shares_the_word() {
        for told in [
            "create a multiverse called Shop",
            "make a god",
            "Create a new God named Scout to watch prices",
            "add two beings to the billing god",
            "spawn an agent to review the PRs",
            "build a team for the launch",
            "creá un multiverso para la tienda",
            "armame un dios llamado Scout",
            "open a new universe",
        ] {
            assert!(direct_instruction(told), "{told}");
        }
        for not in [
            "make a god class refactor",
            "build a universe simulator in rust",
            "create a new agent loop",
            "fix the agent team page",
            "what is a multiverse?",
            "how many gods are there",
            "make me a price scraper",
            "compare these two libraries",
        ] {
            assert!(!direct_instruction(not), "{not}");
        }
    }

    /// The guards stop Abraxas growing the Multiverse on its own, never the
    /// person: told to make a God, a passing-sounding request still makes it.
    #[test]
    fn a_direct_instruction_passes_the_growth_guards() {
        let rites = [crate::rite::Rite::Create {
            name: "Shop".into(),
        }];
        assert!(passing_work_stays_out("create a universe called Shop", &rites).is_ok());
    }

    const ANSWER: &str = "I can do this two ways.\n\n```choice\nWhere should I build the scraper?\n- Imaginary plane: a quick try now, nothing kept\n- Multiverse: Scout keeps it running\n```\n";

    #[test]
    fn a_choice_block_is_read_and_taken_out_of_the_answer() {
        let (rest, choice) = split(ANSWER).unwrap();
        assert_eq!(rest, "I can do this two ways.");
        assert_eq!(choice.question, "Where should I build the scraper?");
        assert_eq!(choice.options.len(), 2);
        assert_eq!(choice.options[0].label, "Imaginary plane");
        assert_eq!(choice.options[1].detail, "Scout keeps it running");
        assert_eq!(
            choice.answer(0).unwrap(),
            "Where should I build the scraper? → Imaginary plane"
        );
        assert_eq!(choice.answer(2), None);
        assert_eq!(
            choice.numbered()[1],
            "2 Multiverse — Scout keeps it running"
        );
    }

    #[test]
    fn models_drift_and_the_block_is_still_read() {
        let drifted = "Pick one.\n  ```Choice\n  question: Where?\n  1. **Plane** — throwaway\n  2) Multiverse\n";
        let choice = of(drifted).unwrap();
        assert_eq!(choice.question, "Where?");
        assert_eq!(
            choice.options[0],
            Pick {
                label: "Plane".into(),
                detail: "throwaway".into()
            }
        );
        assert_eq!(choice.options[1].label, "Multiverse");
    }

    #[test]
    fn one_option_or_another_fence_is_not_a_question() {
        assert_eq!(of("```choice\nWhere?\n- Only here\n```"), None);
        assert_eq!(of("```rebis\n- a: b\n- c: d\n```"), None);
        assert_eq!(of("no block at all"), None);
    }

    #[test]
    fn abraxas_is_told_where_work_goes_and_how_to_ask() {
        for needle in [
            "(dream",
            "```choice",
            "Imaginary plane",
            "Multiverse",
            "NOT SURE",
            "no mystery",
            "Never ask twice",
            "A WATCH IS YOURS",
            "(abraxas-watch",
            "GOD MANAGEMENT",
            "(release",
            "(cast-down",
            "DREAM FIRST",
            "[KAOS DREAM REPORT]",
        ] {
            assert!(WHERE.contains(needle), "WHERE must mention {needle}");
        }
    }

    #[test]
    fn a_watch_on_something_that_ends_is_passing_work() {
        for passing in [
            "keep a watch on it and tell me when it\u{2019}s finished",
            "watch the rebis run 2699",
            "monitor the system by yourself, im leaving",
            "let me know when the build finishes",
        ] {
            assert!(passing_watch(passing), "{passing}");
        }
        for not_passing in [
            "from now on, watch the money run every hour",
            "always keep a watcher on the ledger",
            "build me a scraper",
            "[KAOS UPWARD EVENT] the watcher reports",
        ] {
            assert!(!passing_watch(not_passing), "{not_passing}");
        }
    }

    #[test]
    fn a_passing_watch_may_not_make_beings_in_the_real_pleroma() {
        use crate::rite::Rite;
        let watcher = Rite::Invoke {
            god: "g".into(),
            name: "Run 2699 Watcher".into(),
            role: "worker".into(),
            under: "0".into(),
            model: String::new(),
            domain: String::new(),
        };
        let refused = passing_work_stays_out(
            "watch run 2699 and tell me when it ends",
            std::slice::from_ref(&watcher),
        )
        .unwrap_err();
        assert!(refused.contains("Run 2699 Watcher") && refused.contains("(abraxas-watch"));
        let charge = Rite::Charge {
            god: "g".into(),
            being: "1".into(),
            message: "check once".into(),
        };
        assert!(passing_work_stays_out("watch run 2699", &[charge]).is_ok());
        for standing in [
            "Every ten minutes re-run the gates from disk",
            "check it every 10m",
            "Keep your watch on it",
        ] {
            let charge = Rite::Charge {
                god: "g".into(),
                being: "Warden".into(),
                message: standing.into(),
            };
            assert!(
                passing_work_stays_out("keep a watch on it", &[charge]).is_err(),
                "{standing}"
            );
        }
        let plane = Rite::InPlane {
            plane: "p".into(),
            source: "(enthrone \"W\" \"x\")".into(),
        };
        assert!(passing_work_stays_out("watch run 2699", &[plane]).is_ok());
        assert!(passing_work_stays_out("from now on watch the ledger", &[watcher]).is_ok());
        let own = Rite::AbraxasWatch {
            every: 120,
            lasting: 12 * 3600,
            task: "check run 2699".into(),
        };
        assert!(
            passing_work_stays_out("watch run 2699", &[own]).is_ok(),
            "Abraxas's own watch is the answer"
        );
    }

    /// The rite the refusal points to plans, makes no being, and is not
    /// spoken into the world's pattern once it is a schedule.
    #[test]
    fn abraxas_watch_is_a_bounded_schedule_and_no_part_of_the_logos() {
        use crate::rite::Rite;
        let wire = Rite::AbraxasWatch {
            every: 120,
            lasting: 7200,
            task: "check".into(),
        };
        let json = wire.saved();
        assert_eq!(Rite::restored(&json).unwrap(), wire);
        let dir = std::env::temp_dir().join(format!("kaos-watch-logos-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let registry = crate::universes::Registry::open_in(&dir.join("gods/.universe")).unwrap();
        let context = crate::abraxas::schedule::Context {
            registry: registry.root.clone(),
            universe: registry.active().id,
            model: "sim".into(),
            cwd: dir.clone(),
            executable: dir.join("kaos"),
        };
        let every = std::time::Duration::from_secs(120);
        let options = |until| crate::abraxas::schedule::Options {
            after: every,
            every: Some(every),
            until,
            ..Default::default()
        };
        crate::abraxas::schedule::create(
            &dir,
            &context,
            "watch run 2699",
            options(Some(std::time::Duration::from_secs(7200))),
        )
        .unwrap();
        crate::abraxas::schedule::create(&dir, &context, "tend the ledger", options(None)).unwrap();
        assert_eq!(
            crate::logos::abraxas_standing(&dir),
            vec![(120, "tend the ledger".to_string())]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn one_off_work_is_a_dream_and_lasting_work_may_grow_the_multiverse() {
        use crate::rite::Rite;
        let god = Rite::Found {
            universe: "origin".into(),
            name: "Bench".into(),
            objective: "x".into(),
            by: "abraxas".into(),
        };
        let refused = passing_work_stays_out(
            "which of these two sorts is faster on our data?",
            std::slice::from_ref(&god),
        )
        .unwrap_err();
        assert!(
            refused.contains("(dream") && refused.contains("```choice"),
            "{refused}"
        );
        for lasting in [
            "keep a God on the ledger",
            "from now on someone should triage my inbox",
            "Where should I build the scraper? → Multiverse",
            "make a court for the release train",
        ] {
            assert!(
                passing_work_stays_out(lasting, std::slice::from_ref(&god)).is_ok(),
                "{lasting}"
            );
        }
        assert!(
            passing_work_stays_out("[KAOS UPWARD REVIEW] report", std::slice::from_ref(&god))
                .is_ok()
        );
        assert!(
            passing_work_stays_out(
                "the payment tests are failing, fix them",
                std::slice::from_ref(&god)
            )
            .is_ok(),
            "a fix must land in the real files, which a plane's copy cannot"
        );
        assert!(passing_work_stays_out(
            "compare serde and miniserde compile times",
            std::slice::from_ref(&god)
        )
        .is_err());
        let plane = Rite::InPlane {
            plane: "bench".into(),
            source: "(enthrone \"Bench\" \"x\")".into(),
        };
        assert!(
            passing_work_stays_out("which sort is faster?", &[plane]).is_ok(),
            "a dream is the answer"
        );
        let charge = Rite::Charge {
            god: "g".into(),
            being: "1".into(),
            message: "look at it".into(),
        };
        assert!(
            passing_work_stays_out("why did the build fail?", &[charge]).is_ok(),
            "existing beings may be charged"
        );
    }
}
