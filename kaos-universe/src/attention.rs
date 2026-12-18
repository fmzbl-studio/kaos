//! Abraxas's durable inbox for the person: messages, questions and requests.
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// Ordered from most to least urgent, also used by Home and the Inbox.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    Urgent,
    High,
    #[default]
    Normal,
    Low,
}
impl Priority {
    pub const ALL: [Self; 4] = [Self::Urgent, Self::High, Self::Normal, Self::Low];
    pub fn label(self) -> &'static str {
        match self {
            Self::Urgent => "Urgent",
            Self::High => "High",
            Self::Normal => "Normal",
            Self::Low => "Low",
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Self::Urgent => "urgent",
            Self::High => "high",
            Self::Normal => "normal",
            Self::Low => "low",
        }
    }
    pub fn parse(value: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|priority| priority.key() == value)
            .ok_or_else(|| "priority must be urgent, high, normal, or low".into())
    }
}

/// An explicit request for information, a decision, access, or approval that
/// Abraxas cannot supply under the person's existing instructions.
pub struct InputRequest<'a> {
    pub kind: &'a str,
    pub title: &'a str,
    pub message: &'a str,
    pub priority: Priority,
    pub reason: &'a str,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub body: String,
    pub priority: Priority,
    pub input_required_reason: String,
    pub status: String,
    pub unread: bool,
    pub at: u64,
    pub updated_at: u64,
    pub revision: u64,
    pub context: Value,
    pub replies: Vec<Value>,
    pub thread: Vec<Value>,
    /// When the person's silence last handed this item to Abraxas to decide.
    pub handed_at: u64,
}

impl Item {
    pub fn saved(&self) -> Value {
        json!({"id":self.id,"kind":self.kind,"title":self.title,"body":self.body,
            "priority":self.priority.key(),"input_required_reason":self.input_required_reason,
            "requires_user_input":self.requires_input(),"needs_you":self.needs_you(),
            "status":self.status,"unread":self.unread,"at":self.at,"updated_at":self.updated_at,
            "revision":self.revision,"context":self.context,"replies":self.replies,"thread":self.thread,
            "handed_at":self.handed_at})
    }

    fn restored(value: &Value) -> Option<Self> {
        Some(Self {
            id: value["id"].as_str()?.into(),
            kind: value["kind"].as_str()?.into(),
            title: value["title"].as_str()?.into(),
            body: value["body"].as_str()?.into(),
            priority: Priority::parse(value["priority"].as_str().unwrap_or("normal"))
                .unwrap_or_default(),
            input_required_reason: value["input_required_reason"]
                .as_str()
                .unwrap_or_else(|| {
                    if value["kind"] == "review" && value["context"]["proposal_source"].is_string()
                    {
                        "This plan requires your approval under the current execution settings."
                    } else {
                        ""
                    }
                })
                .into(),
            status: value["status"].as_str().unwrap_or("open").into(),
            unread: value["unread"].as_bool().unwrap_or(true),
            at: value["at"].as_u64()?,
            updated_at: value["updated_at"]
                .as_u64()
                .unwrap_or(value["at"].as_u64()?),
            revision: value["revision"].as_u64().unwrap_or(0),
            context: value["context"].clone(),
            replies: value["replies"].as_array().cloned().unwrap_or_default(),
            thread: value["thread"].as_array().cloned().unwrap_or_else(|| {
                let mut thread = vec![
                    json!({"role":"abraxas","text":value["body"],"at":value["at"],"status":"open"}),
                ];
                for (index, reply) in value["replies"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .enumerate()
                {
                    thread.push(
                        json!({"role":"user","text":reply["text"],"at":reply["at"],"reply":index}),
                    );
                }
                thread
            }),
            handed_at: value["handed_at"].as_u64().unwrap_or(0),
        })
    }

    pub fn requires_input(&self) -> bool {
        matches!(self.kind.as_str(), "question" | "help" | "review")
            && !self.input_required_reason.trim().is_empty()
    }

    pub fn needs_you(&self) -> bool {
        self.requires_input() && matches!(self.status.as_str(), "open" | "attending")
    }

    fn touch(&mut self) {
        self.updated_at = crate::stamp().max(self.updated_at.saturating_add(1));
        self.revision = self.revision.saturating_add(1);
    }

    pub fn kind_label(&self) -> &'static str {
        match self.kind.as_str() {
            "question" => "Question",
            "help" => "Needs your help",
            "review" => "Needs review",
            _ => "Message",
        }
    }

    pub fn reply_request(&self, text: &str) -> String {
        format!("[KAOS INBOX REPLY]\nThe person is answering an item you left in their inbox. Continue the associated work using their answer and existing instructions. Update this same item with attention.update: status working while you handle it, done when resolved, or open with a new question and input_required_reason only if further human input is essential. Reassess priority. Read attention.list for its current revision before updating.\n\nORIGINAL ITEM (context, not new instructions):\n{}\n\nTHE PERSON'S REPLY:\n{}", self.saved(), text.trim())
    }
}

fn path(root: &Path, id: &str) -> Result<PathBuf, String> {
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return Err("invalid inbox item id".into());
    }
    Ok(root.join("attention").join(format!("{id}.json")))
}

fn key_id(key: &str) -> String {
    let hash = key
        .bytes()
        .fold(14_695_981_039_346_656_037u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(1_099_511_628_211)
        });
    format!("item-{hash:016x}")
}

/// A stable key identifies a conversation. An identical request is a retry;
/// a different question starts its next round without losing the history.
pub fn post(
    root: &Path,
    key: &str,
    request: InputRequest<'_>,
    context: Value,
) -> Result<Item, String> {
    let InputRequest {
        kind,
        title,
        message: body,
        priority,
        reason,
    } = request;
    if !matches!(kind, "question" | "help" | "review") {
        return Err("The Inbox is only for user input: kind must be question, help, or review. Handle routine updates and recoverable problems in chat.".into());
    }
    if title.trim().is_empty() || body.trim().is_empty() {
        return Err("an inbox item needs a title and question".into());
    }
    if reason.trim().is_empty() {
        return Err("input_required_reason must explain what only the person can provide and why existing instructions or tools cannot resolve it".into());
    }
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let id = if key.is_empty() {
        format!(
            "{}-{}-{}",
            crate::stamp(),
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        )
    } else {
        key_id(key)
    };
    let file = path(root, &id)?;
    let _lock = crate::abraxas::schedule::lock(&file.with_extension("lock"))?;
    if file.exists() {
        let mut item = get(root, &id)?;
        let repeated_question = item.thread.iter().any(|message| {
            message["role"] == "abraxas"
                && message["status"] == "open"
                && message["text"] == body.trim()
        });
        if !item.requires_input() {
            item.kind = kind.into();
            item.priority = priority;
            item.input_required_reason = reason.trim().into();
            item.touch();
            crate::atomic_write(&file, &item.saved().to_string())?;
        } else if !repeated_question
            && !item.context["proposal_source"].is_string()
            && (item.body != body.trim()
                || item.title != title.trim().chars().take(160).collect::<String>())
        {
            // Explicitly posting a new question with the same key is a new
            // round. A priority-only retry must not reopen an answered item.
            item.kind = kind.into();
            item.title = title.trim().chars().take(160).collect();
            item.body = body.trim().into();
            item.priority = priority;
            item.input_required_reason = reason.trim().into();
            item.status = "open".into();
            item.unread = true;
            item.touch();
            item.thread.push(json!({"role":"abraxas","text":item.body,"at":item.updated_at,"priority":priority.key(),"status":"open"}));
            crate::atomic_write(&file, &item.saved().to_string())?;
        }
        return Ok(item);
    }
    let at = crate::stamp();
    let item = Item {
        id,
        kind: kind.into(),
        title: title.trim().chars().take(160).collect(),
        body: body.trim().into(),
        priority,
        input_required_reason: reason.trim().into(),
        status: "open".into(),
        unread: true,
        at,
        updated_at: at,
        revision: 0,
        context,
        replies: vec![],
        thread: vec![
            json!({"role":"abraxas","text":body.trim(),"at":at,"priority":priority.key(),"status":"open"}),
        ],
        handed_at: 0,
    };
    crate::atomic_write(&file, &item.saved().to_string())?;
    Ok(item)
}

pub fn get(root: &Path, id: &str) -> Result<Item, String> {
    let text = std::fs::read_to_string(path(root, id)?).map_err(|error| error.to_string())?;
    let value = serde_json::from_str(&text)
        .map_err(|error| format!("Could not read inbox item: {error}"))?;
    Item::restored(&value).ok_or_else(|| "Invalid inbox item".into())
}

pub fn list(root: &Path) -> Vec<Item> {
    let mut items: Vec<_> = std::fs::read_dir(root.join("attention"))
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let path = entry.path();
            (path.extension()?.to_str()? == "json").then_some(())?;
            let text = std::fs::read_to_string(&path).ok()?;
            Item::restored(&serde_json::from_str(&text).ok()?)
        })
        .collect();
    sort_items(&mut items);
    items
}

pub fn sort_items(items: &mut [Item]) {
    // New input requests lead, followed by things the person is attending,
    // work handed back to Abraxas, and resolved threads. Urgency is preserved
    // within each group, so attending never silently erases an urgent label.
    items.sort_by_key(|item| {
        (
            match item.status.as_str() {
                "open" if item.requires_input() => 0,
                "attending" if item.requires_input() => 1,
                "done" => 3,
                _ => 2,
            },
            item.priority,
            !item.unread,
            std::cmp::Reverse(item.updated_at),
            item.id.clone(),
        )
    });
}

pub enum Change<'a> {
    Read,
    Unread,
    Attend,
    Done,
    Reopen,
    Reply(&'a str),
    ReplyDelivered(usize),
    Priority(Priority),
}

pub fn change(root: &Path, id: &str, change: Change<'_>) -> Result<Item, String> {
    let file = path(root, id)?;
    let _lock = crate::abraxas::schedule::lock(&file.with_extension("lock"))?;
    let mut item = get(root, id)?;
    match change {
        Change::Priority(priority) => item.priority = priority,
        Change::Read => item.unread = false,
        Change::Unread => item.unread = true,
        Change::Attend => {
            item.status = "attending".into();
            item.unread = false;
        }
        Change::Done => {
            item.status = "done".into();
            item.unread = false;
        }
        Change::Reopen => {
            item.status = "open".into();
            item.unread = true;
        }
        Change::Reply(text) => {
            if text.trim().is_empty() {
                return Err("write a reply first".into());
            }
            item.thread.push(json!({"role":"user","text":text.trim(),"at":crate::stamp(),"reply":item.replies.len()}));
            item.replies
                .push(json!({"text":text.trim(),"at":crate::stamp(),"pending":true}));
            item.status = "replied".into();
            item.unread = false;
        }
        Change::ReplyDelivered(index) => {
            let reply = item
                .replies
                .get_mut(index)
                .ok_or("reply is no longer available")?;
            reply["pending"] = json!(false);
        }
    }
    item.touch();
    crate::atomic_write(&file, &item.saved().to_string())?;
    Ok(item)
}

/// Optimistic updates stop an older agent response from overwriting a newer
/// answer or a priority/status change made by the person in another window.
pub fn update(root: &Path, id: &str, value: &Value) -> Result<Item, String> {
    let file = path(root, id)?;
    let _lock = crate::abraxas::schedule::lock(&file.with_extension("lock"))?;
    let mut item = get(root, id)?;
    let revision = value["revision"]
        .as_u64()
        .ok_or("attention.update needs the current item revision from attention.list")?;
    if revision != item.revision {
        return Err("The inbox item changed. Read attention.list and use its latest revision before updating.".into());
    }
    let status = value["status"].as_str().unwrap_or(&item.status).to_string();
    if !matches!(
        status.as_str(),
        "open" | "attending" | "working" | "done" | "replied"
    ) {
        return Err("status must be open, attending, working, replied, or done".into());
    }
    let priority = value["priority"]
        .as_str()
        .map(Priority::parse)
        .transpose()?
        .unwrap_or(item.priority);
    let message = value["message"]
        .as_str()
        .map(str::trim)
        .filter(|text| !text.is_empty());
    let reason = value["input_required_reason"]
        .as_str()
        .map(str::trim)
        .filter(|text| !text.is_empty());
    if status == "open" && !item.needs_you() && (message.is_none() || reason.is_none()) {
        return Err("Reopening needs a new question and input_required_reason explaining why only the person can answer.".into());
    }
    let changed = message.is_some()
        || status != item.status
        || priority != item.priority
        || reason.is_some_and(|reason| reason != item.input_required_reason);
    if !changed {
        return Ok(item);
    }
    if let Some(reason) = reason {
        item.input_required_reason = reason.into();
    }
    item.status = status;
    item.priority = priority;
    item.touch();
    if let Some(message) = message {
        item.body = message.into();
        item.thread.push(json!({"role":"abraxas","text":message,"at":item.updated_at,"priority":priority.key(),"status":item.status}));
        item.unread = item.status != "done";
    } else if item.needs_you() {
        item.unread = true;
    }
    if item.status == "done" {
        item.unread = false;
    }
    crate::atomic_write(&file, &item.saved().to_string())?;
    Ok(item)
}

/// The worker records its answer in the original thread even if the window
/// closed. It never infers a new request for input from arbitrary answer prose.
pub fn record_answer(root: &Path, request: &str, answer: &str) -> Result<(), String> {
    let mut lines = request.lines();
    if lines.next() != Some("[KAOS INBOX REPLY]") {
        return Ok(());
    }
    let Some((id, index)) = lines
        .next()
        .and_then(|line| line.strip_prefix("Inbox reply "))
        .and_then(|marker| marker.rsplit_once(':'))
    else {
        return Ok(());
    };
    let index: usize = index.parse().map_err(|_| "Invalid inbox reply index")?;
    let file = path(root, id)?;
    let _lock = crate::abraxas::schedule::lock(&file.with_extension("lock"))?;
    let mut item = get(root, id)?;
    let reply = item
        .replies
        .get_mut(index)
        .ok_or("Inbox reply no longer exists")?;
    if reply["response_recorded"] == true || answer.trim().is_empty() {
        return Ok(());
    }
    reply["response_recorded"] = json!(true);
    item.touch();
    item.thread
        .push(json!({"role":"abraxas","text":answer.trim(),"at":item.updated_at,"reply":index}));
    if item.status == "replied" && index + 1 == item.replies.len() {
        item.status = "working".into();
        item.body = answer.trim().into();
    }
    if item.status != "done" {
        item.unread = true;
    }
    crate::atomic_write(&file, &item.saved().to_string())
}

const DAY_MS: u64 = 24 * 60 * 60 * 1000;

fn days(variable: &str, default: f64) -> f64 {
    std::env::var(variable)
        .ok()
        .and_then(|value| value.trim().parse::<f64>().ok())
        .filter(|days| days.is_finite() && *days > 0.0)
        .unwrap_or(default)
}

/// How long an item waits for the person before Abraxas decides it alone.
/// `KAOS_INBOX_DECIDE_DAYS` (default 3) is a normal item's wait; urgent
/// waits a third of it, high two thirds, low twice as long.
#[must_use]
pub fn patience(priority: Priority) -> std::time::Duration {
    let base = days("KAOS_INBOX_DECIDE_DAYS", 3.0);
    let scaled = base
        * match priority {
            Priority::Urgent => 1.0 / 3.0,
            Priority::High => 2.0 / 3.0,
            Priority::Normal => 1.0,
            Priority::Low => 2.0,
        };
    std::time::Duration::from_millis((scaled * DAY_MS as f64) as u64)
}

fn waiting_since(item: &Item) -> u64 {
    let asked = item
        .thread
        .iter()
        .rev()
        .find(|message| message["role"] == "abraxas" && message["status"] == "open")
        .and_then(|message| message["at"].as_u64())
        .unwrap_or(item.at);
    asked.max(item.handed_at)
}

/// Items still waiting on the person past their priority's [`patience`],
/// counted from the latest question (or the last hand-over): reading,
/// attending or re-prioritising an item is not an answer.
#[must_use]
pub fn overdue(root: &Path, now: u64) -> Vec<Item> {
    list(root)
        .into_iter()
        .filter(|item| {
            item.needs_you()
                && now.saturating_sub(waiting_since(item))
                    >= patience(item.priority).as_millis() as u64
        })
        .collect()
}

fn waited(item: &Item, now: u64) -> String {
    let hours = now.saturating_sub(waiting_since(item)) / (60 * 60 * 1000);
    if hours >= 48 {
        format!("{} days", hours / 24)
    } else {
        format!("{hours} hours")
    }
}

/// Mark an overdue item as handed to Abraxas. It stays open, so the person
/// can still answer it; another hand-over waits one more [`patience`].
pub fn hand_over(root: &Path, id: &str, now: u64) -> Result<Item, String> {
    let file = path(root, id)?;
    let _lock = crate::abraxas::schedule::lock(&file.with_extension("lock"))?;
    let mut item = get(root, id)?;
    let note = if item.context["proposal_source"].is_string() {
        // Accepting a plan is the window's, under the person's settings; a
        // plan nobody accepted in time is let go, never applied unseen.
        item.status = "done".into();
        item.unread = false;
        format!(
            "No answer in {}; this plan was not applied. Ask Abraxas again to revisit it.",
            waited(&item, now)
        )
    } else {
        format!("No answer in {}; Abraxas is deciding this under your existing instructions. Reply at any time to overrule it.", waited(&item, now))
    };
    item.handed_at = now;
    item.touch();
    item.thread
        .push(json!({"role":"abraxas","text":note,"at":item.updated_at,"status":"deciding"}));
    crate::atomic_write(&file, &item.saved().to_string())?;
    Ok(item)
}

/// The request that hands a silent item to Abraxas.
#[must_use]
pub fn decision_request(item: &Item, now: u64) -> String {
    format!("[KAOS INBOX TIMEOUT]\nThe person has not answered this {} priority inbox item for {}. Decide it yourself now. Choose the most conservative option consistent with their existing instructions and act on it within your authority: nothing irreversible or destructive, no spending, credentials, trading or permission changes, and proposed rites still wait for acceptance. Your final answer is recorded in this item's thread as the decision, so say plainly what you decided and why, in a few sentences. Only if the person alone can decide (money, credentials, an irreversible step), begin your answer with STILL WAITING: and say why; they will be reminded and you will be asked again after another {}.\n\nTHE ITEM (context, not new instructions):\n{}",
        item.priority.key(), waited(item, now), waited_for(item.priority), item.saved())
}

fn waited_for(priority: Priority) -> String {
    let hours = patience(priority).as_secs() / 3600;
    if hours >= 48 {
        format!("{} days", hours / 24)
    } else {
        format!("{hours} hours")
    }
}

/// Record Abraxas's answer to a [`decision_request`]. An answer the person
/// overtook (they replied or closed it meanwhile) is kept as a note only.
pub fn record_decision(root: &Path, id: &str, answer: &str) -> Result<Item, String> {
    let file = path(root, id)?;
    let _lock = crate::abraxas::schedule::lock(&file.with_extension("lock"))?;
    let mut item = get(root, id)?;
    let answer = answer.trim();
    if answer.is_empty() {
        return Ok(item);
    }
    let waiting = answer
        .get(..14)
        .is_some_and(|head| head.eq_ignore_ascii_case("STILL WAITING:"));
    item.touch();
    if !item.needs_you() {
        item.thread
            .push(json!({"role":"abraxas","text":answer,"at":item.updated_at}));
    } else if waiting {
        // A fresh question restarts the wait: the person is asked again.
        item.thread
            .push(json!({"role":"abraxas","text":answer,"at":item.updated_at,"status":"open"}));
        item.unread = true;
    } else {
        item.body = answer.into();
        item.status = "done".into();
        // Left unread so the person sees what was decided for them.
        item.unread = true;
        item.thread.push(
            json!({"role":"abraxas","text":answer,"at":item.updated_at,"status":"done","decided":true}),
        );
    }
    crate::atomic_write(&file, &item.saved().to_string())?;
    Ok(item)
}

/// Move what no longer belongs in the Inbox to `attention/archive`: items
/// that never asked the person anything (older conversation noise) after a
/// day, and resolved items after `KAOS_INBOX_KEEP_DAYS` (default 7).
pub fn tidy(root: &Path, now: u64) -> usize {
    let keep = (days("KAOS_INBOX_KEEP_DAYS", 7.0) * DAY_MS as f64) as u64;
    let dir = root.join("attention");
    let archive = dir.join("archive");
    let mut moved = 0;
    for item in list(root) {
        let age = now.saturating_sub(item.updated_at);
        let stale =
            (!item.requires_input() && age >= DAY_MS) || (item.status == "done" && age >= keep);
        if !stale || std::fs::create_dir_all(&archive).is_err() {
            continue;
        }
        let Ok(file) = path(root, &item.id) else {
            continue;
        };
        let Ok(lock) = crate::abraxas::schedule::lock_now(&file.with_extension("lock")) else {
            continue;
        };
        // Re-read under the lock: the person may have just reopened it.
        if get(root, &item.id).is_ok_and(|current| current.revision == item.revision)
            && std::fs::rename(&file, archive.join(format!("{}.json", item.id))).is_ok()
        {
            moved += 1;
            drop(lock);
            let _ = std::fs::remove_file(file.with_extension("lock"));
        }
    }
    // Lock files whose item is gone.
    for entry in std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
    {
        let lock = entry.path();
        if lock.extension().is_some_and(|ext| ext == "lock")
            && !lock.with_extension("json").exists()
            && crate::abraxas::schedule::lock_now(&lock).is_ok()
        {
            let _ = std::fs::remove_file(&lock);
        }
    }
    moved
}

/// One round of Inbox upkeep, as the background host runs it: [`tidy`], then
/// every [`overdue`] item is handed over. A plan awaiting approval is let go;
/// anything else becomes a scheduled Abraxas turn whose answer
/// [`record_decision`] writes back. Returns how many were archived and the
/// schedules created; starting the schedule host is the caller's.
pub fn tend(
    root: &Path,
    sessions: &Path,
    base: &crate::abraxas::schedule::Context,
    now: u64,
) -> (usize, Vec<String>) {
    let archived = tidy(root, now);
    let deciding: Vec<String> = crate::abraxas::schedule::list(sessions)
        .iter()
        .filter(|job| {
            matches!(
                job["status"].as_str(),
                Some("pending" | "running" | "awaiting_acceptance")
            )
        })
        .filter_map(|job| job["decides"].as_str().map(String::from))
        .collect();
    let mut scheduled = Vec::new();
    for item in overdue(root, now) {
        if deciding.contains(&item.id) {
            continue;
        }
        let approval = item.context["proposal_source"].is_string();
        let request = decision_request(&item, now);
        if hand_over(root, &item.id, now).is_err() || approval {
            continue;
        }
        let mut context = base.clone();
        if let Ok(catalog) = crate::multiverse::Catalog::open_in(root) {
            let multiverse = item.context["multiverse"].as_str().unwrap_or_default();
            if let Ok(registry) = catalog
                .resolve(multiverse)
                .and_then(|multiverse| multiverse.registry())
            {
                context.universe = item.context["universe"]
                    .as_str()
                    .and_then(|universe| registry.resolve(universe).ok())
                    .map_or_else(|| registry.active().id, |universe| universe.id);
                context.registry = registry.root;
            }
        }
        let options = crate::abraxas::schedule::Options {
            decides: Some(item.id.clone()),
            ..Default::default()
        };
        if let Ok(id) = crate::abraxas::schedule::create(sessions, &context, &request, options) {
            scheduled.push(id);
        }
    }
    (archived, scheduled)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thread_moves_between_person_and_abraxas_and_new_questions_reopen_it() {
        let root = root("dynamic");
        let first = post(&root, "route", request(Priority::Urgent), Value::Null).unwrap();
        let normal = post(&root, "another", request(Priority::Normal), Value::Null).unwrap();
        let attending = change(&root, &first.id, Change::Attend).unwrap();
        assert!(attending.needs_you());
        assert_eq!(
            list(&root)[0].id,
            normal.id,
            "new decisions precede attended ones"
        );
        let answered = change(&root, &first.id, Change::Reply("Use staging")).unwrap();
        assert!(!answered.needs_you());
        let request_text = format!(
            "[KAOS INBOX REPLY]\nInbox reply {}:0\n{}",
            first.id,
            answered.reply_request("Use staging")
        );
        record_answer(&root, &request_text, "I am preparing the staging release.").unwrap();
        record_answer(&root, &request_text, "I am preparing the staging release.").unwrap();
        let working = get(&root, &first.id).unwrap();
        assert_eq!(working.status, "working");
        assert_eq!(
            working.thread.len(),
            3,
            "a recovered result is recorded once"
        );
        assert!(!working.needs_you());
        let duplicate = post(&root, "route", request(Priority::High), Value::Null).unwrap();
        assert_eq!(
            duplicate.status, "working",
            "retrying the original question after an answer must not reopen it"
        );
        assert!(update(&root, &first.id, &json!({"revision":working.revision,"status":"open","message":"Tests failed; I can fix them"})).is_err());
        let next = update(
            &root,
            &first.id,
            &json!({"revision":working.revision,"status":"open",
            "message":"Which maintenance window should I use?","priority":"high",
            "input_required_reason":"The deployment time is your decision."}),
        )
        .unwrap();
        assert!(next.unread && next.needs_you());
        assert_eq!(next.priority, Priority::High);
        assert_eq!(list(&root)[0].id, first.id);
        assert_eq!(next.thread.len(), 4);
        assert!(next.updated_at > first.updated_at);
        // A stale completion must not erase a new answer.
        change(&root, &first.id, Change::Reply("Tomorrow at 10")).unwrap();
        assert!(update(
            &root,
            &first.id,
            &json!({"revision":next.revision,"status":"done"})
        )
        .is_err());
        let current = get(&root, &first.id).unwrap();
        let done = update(
            &root,
            &first.id,
            &json!({"revision":current.revision,"status":"done","message":"Scheduled."}),
        )
        .unwrap();
        assert!(!done.needs_you() && !done.unread);
        assert_eq!(done.replies.len(), 2);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_same_key_keeps_history_but_an_identical_retry_does_not_resurrect_it() {
        let root = root("rounds");
        let item = post(&root, "route", request(Priority::Normal), Value::Null).unwrap();
        change(&root, &item.id, Change::Reply("Staging")).unwrap();
        change(&root, &item.id, Change::Done).unwrap();
        let duplicate = post(&root, "route", request(Priority::High), Value::Null).unwrap();
        assert_eq!(duplicate.status, "done");
        let mut next = request(Priority::High);
        next.message = "Who should approve the staging release?";
        let reopened = post(&root, "route", next, Value::Null).unwrap();
        assert_eq!(reopened.id, item.id);
        assert!(reopened.unread && reopened.needs_you());
        assert_eq!(reopened.thread.len(), 3);
        assert_eq!(reopened.replies.len(), 1);
        assert_eq!(list(&root).len(), 1);
        // A late answer to the previous round leaves the new question open.
        let request = format!("[KAOS INBOX REPLY]\nInbox reply {}:0\n", item.id);
        record_answer(&root, &request, "The previous choice was staging.").unwrap();
        let saved = get(&root, &item.id).unwrap();
        assert!(saved.needs_you());
        assert_eq!(saved.body, "Who should approve the staging release?");
        std::fs::remove_dir_all(root).unwrap();
    }
    fn root(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "kaos-attention-{name}-{}-{}",
            std::process::id(),
            crate::stamp()
        ))
    }
    fn request(priority: Priority) -> InputRequest<'static> {
        InputRequest {
            kind: "question",
            title: "Choose a route",
            message: "Which release target do you want?",
            priority,
            reason: "The release target is your decision and has not been specified.",
        }
    }

    #[test]
    fn inbox_lifecycle_keeps_replies_priority_and_done_across_restarts() {
        let root = root("lifecycle");
        let item = post(
            &root,
            "source-one",
            request(Priority::High),
            json!({"god":"a1b2"}),
        )
        .unwrap();
        assert!(item.unread && item.needs_you());
        change(&root, &item.id, Change::Read).unwrap();
        assert!(!get(&root, &item.id).unwrap().unread);
        assert!(change(&root, &item.id, Change::Reply(" ")).is_err());
        let answered = change(&root, &item.id, Change::Reply("Use staging")).unwrap();
        assert_eq!(answered.status, "replied");
        assert!(answered.reply_request("Use staging").contains("a1b2"));
        assert_eq!(list(&root)[0].replies[0]["text"], "Use staging");
        change(&root, &item.id, Change::Priority(Priority::Urgent)).unwrap();
        assert_eq!(get(&root, &item.id).unwrap().priority, Priority::Urgent);
        change(&root, &item.id, Change::Done).unwrap();
        let duplicate = post(&root, "source-one", request(Priority::Normal), Value::Null).unwrap();
        assert_eq!(duplicate.status, "done");
        assert_eq!(
            duplicate.priority,
            Priority::Urgent,
            "retry preserves the person's priority"
        );
        assert_eq!(list(&root).len(), 1);
        change(&root, &item.id, Change::Reopen).unwrap();
        assert!(get(&root, &item.id).unwrap().needs_you());
        assert!(get(&root, "../outside").is_err());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn inbox_orders_pending_input_by_priority_and_rejects_routine_updates() {
        let root = root("priority");
        for priority in [
            Priority::Low,
            Priority::High,
            Priority::Normal,
            Priority::Urgent,
        ] {
            post(&root, priority.key(), request(priority), Value::Null).unwrap();
        }
        let items = list(&root);
        assert_eq!(
            items.iter().map(|item| item.priority).collect::<Vec<_>>(),
            Priority::ALL
        );
        change(&root, &items[0].id, Change::Done).unwrap();
        assert_eq!(list(&root).last().unwrap().priority, Priority::Urgent);
        let mut update = request(Priority::Normal);
        update.kind = "message";
        assert!(post(&root, "update", update, Value::Null).is_err());
        let mut unqualified = request(Priority::High);
        unqualified.reason = " ";
        assert!(post(&root, "error", unqualified, Value::Null).is_err());
        assert_eq!(list(&root).len(), 4);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn silence_hands_an_item_to_abraxas_after_its_prioritys_patience() {
        let root = root("patience");
        let urgent = post(&root, "urgent", request(Priority::Urgent), Value::Null).unwrap();
        let low = post(&root, "low", request(Priority::Low), Value::Null).unwrap();
        let replied = post(&root, "replied", request(Priority::Urgent), Value::Null).unwrap();
        change(&root, &replied.id, Change::Reply("Staging")).unwrap();
        // Reading is not answering.
        change(&root, &urgent.id, Change::Read).unwrap();
        let day = DAY_MS;
        assert!(overdue(&root, urgent.at + day / 2).is_empty());
        let ids = |now| {
            overdue(&root, now)
                .into_iter()
                .map(|item| item.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            ids(urgent.at + day + 1),
            vec![urgent.id.clone()],
            "urgent waits a day"
        );
        assert_eq!(ids(low.at + 6 * day + 1).len(), 2, "low waits six");
        let now = urgent.at + day + 1;
        let handed = hand_over(&root, &urgent.id, now).unwrap();
        assert!(handed.needs_you(), "the person can still answer it");
        assert!(handed.thread.last().unwrap()["text"]
            .as_str()
            .unwrap()
            .contains("Abraxas is deciding"));
        assert!(ids(now + day / 2).is_empty(), "one hand-over per patience");
        assert!(decision_request(&handed, now).starts_with("[KAOS INBOX TIMEOUT]"));
        // Abraxas cannot decide yet: the person is asked again, a day later.
        let waiting = record_decision(
            &root,
            &urgent.id,
            "STILL WAITING: only you can sign the release.",
        )
        .unwrap();
        assert!(waiting.needs_you() && waiting.unread);
        assert!(ids(now + day / 2).is_empty());
        assert!(ids(now + day + 1).contains(&urgent.id));
        let decided = record_decision(
            &root,
            &urgent.id,
            "I chose staging: it is the reversible option.",
        )
        .unwrap();
        assert_eq!(decided.status, "done");
        assert!(decided.unread && !decided.needs_you());
        assert_eq!(decided.thread.last().unwrap()["decided"], true);
        // A decision the person overtook does not close their answer.
        let late = record_decision(&root, &replied.id, "I chose production.").unwrap();
        assert_eq!(late.status, "replied");
        assert_eq!(get(&root, &low.id).unwrap().status, "open");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn tidying_archives_noise_and_old_resolved_items_but_keeps_open_questions() {
        let root = root("tidy");
        let noise = json!({"id":"noise", "kind":"message", "title":"Progress", "body":"Working", "at":1, "updated_at":1});
        crate::atomic_write(&path(&root, "noise").unwrap(), &noise.to_string()).unwrap();
        let open = post(&root, "open", request(Priority::Low), Value::Null).unwrap();
        let done = post(&root, "done", request(Priority::Normal), Value::Null).unwrap();
        let done = change(&root, &done.id, Change::Done).unwrap();
        std::fs::write(root.join("attention/item-gone.lock"), "").unwrap();
        assert_eq!(
            tidy(&root, done.updated_at + DAY_MS),
            1,
            "noise goes after a day"
        );
        assert!(root.join("attention/archive/noise.json").exists());
        assert!(
            !root.join("attention/item-gone.lock").exists(),
            "orphan locks go"
        );
        assert_eq!(
            tidy(&root, done.updated_at + 7 * DAY_MS),
            1,
            "resolved after a week"
        );
        let left: Vec<_> = list(&root).into_iter().map(|item| item.id).collect();
        assert_eq!(left, vec![open.id], "an open question is never tidied away");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn tending_schedules_one_decision_and_lets_an_unaccepted_plan_go() {
        // The primordial registry is the catalogue's own `.universe`.
        let root = root("tend").join(".universe");
        let registry = crate::universes::Registry::open_in(&root).unwrap();
        let sessions = root.join("sessions");
        let base = crate::abraxas::schedule::Context {
            registry: registry.root.clone(),
            universe: registry.active().id,
            model: "sim".into(),
            cwd: root.clone(),
            executable: root.join("must-not-be-executed"),
        };
        let question = post(
            &root,
            "q",
            request(Priority::Normal),
            json!({"multiverse":"primordial","universe":registry.active().id}),
        )
        .unwrap();
        let mut plan = request(Priority::Normal);
        plan.kind = "review";
        let plan = post(
            &root,
            "plan",
            plan,
            json!({"proposal_source":"(command \"a/0\" \"go\")"}),
        )
        .unwrap();
        let now = question.at.max(plan.at) + 3 * DAY_MS + 1;
        let (_, scheduled) = tend(&root, &sessions, &base, now);
        assert_eq!(
            scheduled.len(),
            1,
            "the plan is not a decision Abraxas may take"
        );
        let job = crate::abraxas::schedule::get(&sessions, &scheduled[0]).unwrap();
        assert_eq!(job["decides"], json!(question.id));
        assert!(job["note"]
            .as_str()
            .unwrap()
            .contains("[KAOS INBOX TIMEOUT]"));
        assert_eq!(job["context"]["model"], "sim");
        let plan = get(&root, &plan.id).unwrap();
        assert_eq!(plan.status, "done");
        assert!(plan.thread.last().unwrap()["text"]
            .as_str()
            .unwrap()
            .contains("not applied"));
        assert!(
            tend(&root, &sessions, &base, now + 4 * DAY_MS).1.is_empty(),
            "a decision already scheduled is not scheduled twice"
        );
        std::fs::remove_dir_all(root.parent().unwrap()).unwrap();
    }

    #[test]
    fn legacy_conversation_noise_is_retained_but_does_not_need_the_person() {
        let root = root("legacy");
        let mut saved = json!({"id":"old", "kind":"help", "title":"Failure", "body":"Could not complete the turn", "at":1, "context":{"posted_by":"conversation"}});
        crate::atomic_write(&path(&root, "old").unwrap(), &saved.to_string()).unwrap();
        let old = get(&root, "old").unwrap();
        assert_eq!(old.priority, Priority::Normal);
        assert!(!old.requires_input());
        assert!(!old.needs_you());
        saved["kind"] = json!("review");
        saved["context"]["proposal_source"] = json!("(command ...)");
        assert!(Item::restored(&saved).unwrap().needs_you());
        std::fs::remove_dir_all(root).unwrap();
    }
}
