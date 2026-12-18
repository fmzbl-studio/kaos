use serde_json::Value;

/// The command menu Telegram shows when the person types `/`, and the order
/// `/help` lists them in. Descriptions stay short: a phone shows one line.
pub const COMMANDS: &[(&str, &str)] = &[
    ("menu", "Abraxas's control menu"),
    ("dashboard", "Everything on one card"),
    ("status", "Abraxas, models, jobs"),
    ("inbox", "What needs you"),
    ("stop", "Stop Abraxas's turn"),
    ("new", "Start a new conversation"),
    ("plan", "Ask for a plan only"),
    ("draw", "Ask Abraxas for a picture"),
    ("apply", "Apply proposed rites"),
    ("discard", "Discard proposed rites"),
    ("mystery", "Show the proposed mystery"),
    ("rites", "Show the proposed rites in full"),
    ("history", "Recent conversation"),
    ("trace", "What the last turn did"),
    ("roster", "Pleroma, Aeons, Archons, beings"),
    ("map", "Picture of who is where"),
    ("chain", "Picture of who reports to whom"),
    ("tokens", "Tokens spent by Archon"),
    ("activity", "Abraxas's answers a day"),
    ("aeons", "Aeons in this Pleroma"),
    ("use", "Address another Aeon"),
    ("pleromas", "Multiverses"),
    ("schedule", "Schedule an Abraxas task"),
    ("schedules", "Scheduled tasks"),
    ("unschedule", "Cancel a schedule"),
    ("auto", "Auto-accept rites on/off"),
    ("sovereign", "Abraxas's full powers"),
    ("follow", "Mirror other surfaces here"),
    ("notify", "Inbox alerts on/off"),
    ("send", "Message any being"),
    ("demiurge", "Background host"),
    ("chart", "Draw a bar chart"),
    ("line", "Draw a line chart"),
    ("pie", "Draw a pie chart"),
    ("progress", "Draw progress bars"),
    ("tree", "Draw a tree"),
    ("flow", "Draw boxes and arrows"),
    ("viz", "Draw a figure from JSON"),
    ("btw", "Side question; my turn keeps going"),
    ("steer", "Put a message into the running turn"),
    ("queue", "Messages waiting their turn"),
    ("imagine", "Work in an imaginary plane"),
    ("wake", "Dissolve the plane, back to real"),
    ("planes", "Imaginary planes open"),
    ("chat", "Coding chat in the workspace"),
    ("code", "Coding agent"),
    ("cast", "One model request"),
    ("run", "Start detached Rebis"),
    ("processes", "Manage Kaos runs"),
    ("jobs", "Bot jobs"),
    ("log", "Read a job log"),
    ("cancel", "Stop a bot job"),
    ("cd", "Change workspace"),
    ("model", "Choose this chat's model"),
    ("get", "Download a workspace file"),
    ("kaos", "Run any Kaos command"),
    ("id", "Your Telegram user ID"),
    ("help", "Everything this bot does"),
];

pub const HELP: &str = "# Abraxas\n\
Write to me as you would on Home: I read the whole multiverse, delegate to its beings and propose rites. While I work, anything you send reaches me between steps.\n\n\
**Conversation**\n\
- /stop — stop Abraxas, whichever surface started the turn\n\
- /new — start a new conversation; the old one stays in the store\n\
- /plan TASK — a plan only, nothing done\n\
- /btw QUESTION — a quick side question, answered at once beside my turn; not added to the conversation\n\
- While I work, what you write is queued as your next message · /steer [TEXT] puts it into this turn · /queue lists, /unqueue drops the last\n\
- /draw WHAT — I answer with a picture, from one chart to a dashboard of panels\n\
- /history [N] · /trace — what was said, what I did\n\n\
**Rites**\n\
- /apply · /discard — the plan I proposed\n\
- /rites · /mystery — that plan in full: every rite whole, or its Rebis source\n\
- /auto on|off — apply plans as they come (destructive ones still ask)\n\
- /sovereign on|off|status — all powers, and a watchdog that wakes me\n\n\
**Imaginary plane** — a fork of the multiverse where everything works and nothing is kept\n\
- /imagine [--files] [TASK] — step in (--files brings a copy of the workspace); I cast at once there\n\
- /wake — dissolve it and return · /planes — every plane open\n- Quick work that fits no Archon I do in a plane myself; when I cannot tell where you want something, I ask with buttons · /pick N answers\n\n\
**Needs you**\n\
- /inbox — questions I left you, each with Reply and Done\n\
- /reply ID [ANSWER] · /done ID\n\
- /notify on|off — alert me here when something needs you\n\
- /follow on|off — mirror answers from other surfaces and scheduled runs\n\n\
**The multiverse**\n\
- /dashboard · /status — the state at a glance\n\
- /roster · /map · /chain — who is where, as text or pictures\n\
- /tokens · /activity [DAYS] — spend and work as charts\n\
- /aeons · /use AEON · /pleromas\n\
- /send TARGET MESSAGE — reach any being (`Archon/Angel`)\n\
- /demiurge [raise|wake|rest|revive X] — the background host\n\
- /schedule [--after 5m] [--every 1h] TASK · /schedules · /unschedule ID\n\n\
**Pictures** — one per line, or one line with commas\n\
- /chart · /line · /pie `title: Spend, Hub: 3, Shop: 5`\n\
- /progress `Tests: 3/4, Docs: 50%`\n\
- /flow `Abraxas -> Hub: charges, Hub -> Shop`\n\
- /tree (indented lines)\n\
- /viz JSON — a figure of panels (bar, line, scatter, heatmap, table, graph, timeline…); /viz alone shows the grammar\n\n\
**Kaos**\n\
- /chat · /code · /cast TASK — the workspace agents\n\
- /run REBIS · /processes · /jobs · /log ID · /cancel ID|all\n\
- /cd PATH · /model [MODEL|default] · /get PATH — send a file to save it\n\
- /kaos COMMAND [ARGS] — any noninteractive Kaos command\n\
- /id — your Telegram user ID";

pub struct Incoming {
    pub user: i64,
    pub chat: i64,
    pub text: String,
    pub callback: Option<String>,
    pub file: Option<(String, String, u64)>,
}

/// Authenticate both messages and callbacks by the actual sender, never by
/// forwarded content, channel identity, username or a caller-supplied chat ID.
pub fn incoming(update: &Value, allowed: &[i64], username: &str) -> Option<Incoming> {
    read_incoming(update, username).filter(|input| allowed.contains(&input.user))
}

/// Setup may reveal only the sender's own ID, even before an owner is approved.
/// It never accepts callbacks or attachments and never grants command access.
pub fn identity_request(update: &Value, username: &str) -> Option<i64> {
    let input = read_incoming(update, username)?;
    (input.callback.is_none()
        && input.file.is_none()
        && matches!(split_head(&input.text).0, "/start" | "/id"))
    .then_some(input.user)
}

pub fn identity_reply(user: i64, approved: bool) -> String {
    let mut text = format!("Your Telegram user ID: {user}");
    if approved {
        text.push_str(
            "\nYou are approved. Abraxas is listening: write to it, or /help for every command.",
        );
    } else {
        text.push_str("\nAdd this ID to Approved user IDs in kaos telegram, then save and restart the bot. Abraxas and the Kaos controls stay locked until you are approved.");
    }
    text
}

fn read_incoming(update: &Value, username: &str) -> Option<Incoming> {
    let callback = update.get("callback_query");
    let message = if let Some(callback) = callback {
        callback.get("message")?
    } else {
        update.get("message")?
    };
    let sender = if let Some(callback) = callback {
        &callback["from"]
    } else {
        &message["from"]
    };
    let user = sender["id"].as_i64()?;
    let chat = message["chat"]["id"].as_i64()?;
    if sender["is_bot"] != false
        || user <= 0
        || message["chat"]["type"] != "private"
        || chat != user
    {
        return None;
    }
    let raw = callback
        .and_then(|c| c["data"].as_str())
        .or_else(|| message["text"].as_str())
        .or_else(|| message["caption"].as_str())
        .unwrap_or("")
        .trim();
    let text = if raw.starts_with('/') {
        let (head, tail) = split_head(raw);
        if let Some((command, target)) = head.split_once('@') {
            if !target.eq_ignore_ascii_case(username) {
                return None;
            }
            format!("{command} {tail}").trim().to_string()
        } else {
            raw.to_string()
        }
    } else {
        raw.to_string()
    };
    let file = message
        .get("document")
        .map(|d| {
            (
                d["file_id"].as_str().unwrap_or("").to_string(),
                d["file_name"].as_str().unwrap_or("upload.bin").to_string(),
                d["file_size"].as_u64().unwrap_or(0),
            )
        })
        .or_else(|| {
            message["photo"].as_array().and_then(|p| p.last()).map(|p| {
                (
                    p["file_id"].as_str().unwrap_or("").to_string(),
                    "photo.jpg".into(),
                    p["file_size"].as_u64().unwrap_or(0),
                )
            })
        });
    Some(Incoming {
        user,
        chat,
        text,
        file,
        callback: callback.and_then(|c| c["id"].as_str()).map(String::from),
    })
}

pub fn split_head(text: &str) -> (&str, &str) {
    text.split_once(char::is_whitespace)
        .map(|(a, b)| (a, b.trim()))
        .unwrap_or((text, ""))
}

/// Tokenization only. No shell evaluation, globbing or environment expansion.
pub fn words(text: &str) -> Result<Vec<String>, String> {
    let mut args = vec![];
    let mut word = String::new();
    let mut quote = None;
    let mut active = false;
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' if quote != Some('\'') => {
                word.push(chars.next().ok_or("Trailing backslash")?);
                active = true;
            }
            '\'' | '"' if quote == Some(ch) => quote = None,
            '\'' | '"' if quote.is_none() => {
                quote = Some(ch);
                active = true;
            }
            c if c.is_whitespace() && quote.is_none() => {
                if active {
                    args.push(std::mem::take(&mut word));
                    active = false;
                }
            }
            c => {
                word.push(c);
                active = true;
            }
        }
    }
    if quote.is_some() {
        return Err("Unclosed quote".into());
    }
    if active {
        args.push(word);
    }
    Ok(args)
}

pub fn cli(text: &str) -> Result<Vec<String>, String> {
    let (head, rest) = split_head(text.trim_start_matches('/'));
    let mut args = match head {
        "run" => vec!["processes".into(), "run".into(), rest.into()],
        // Preserve source quotes and prompt punctuation verbatim.
        "cast" | "code" | "chat" | "conclave" | "request" => vec![head.into(), rest.into()],
        "rebis" => {
            let (verb, source) = split_head(rest);
            vec!["rebis".into(), verb.into(), source.into()]
        }
        "kaos" => words(rest)?,
        _ => words(text.trim_start_matches('/'))?,
    };
    if args.len() == 1 && matches!(args[0].as_str(), "system" | "systems") {
        args.push("help".into());
    }
    let command = args
        .first()
        .map(String::as_str)
        .ok_or("Usage: /kaos COMMAND [ARGS]")?;
    if matches!(
        command,
        "telegram" | "visual" | "edit" | "repl" | "myth" | "mirror"
    ) {
        return Err("That command needs a local UI. Use a noninteractive Kaos command.".into());
    }
    if matches!(command, "rebis")
        && !matches!(
            args.get(1).map(String::as_str),
            Some(
                "run"
                    | "check"
                    | "tree"
                    | "mandala"
                    | "format"
                    | "runs"
                    | "ls"
                    | "resume"
                    | "help"
                    | "--help"
            )
        )
    {
        return Err("Use /run SOURCE or /kaos rebis run FILE for remote Rebis execution".into());
    }
    if matches!(command, "chat" | "code" | "cast" | "request" | "conclave")
        && args.get(1).is_none_or(|s| s.is_empty())
    {
        return Err(format!("Usage: /{command} TASK"));
    }
    if command == "processes"
        && args.get(1).is_some_and(|s| s == "run")
        && args.get(2).is_none_or(|s| s.is_empty())
    {
        return Err("Usage: /run REBIS_SOURCE".into());
    }
    Ok(args)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn setup_reveals_only_the_private_senders_id_without_authorizing_commands() {
        let mut update = json!({"message": {"from": {"id": 42, "is_bot": false}, "chat": {"id":42,"type":"private"}, "text":"/start"}});
        for text in ["/start", "/id", "/start@kaos_bot", "/start@KAOS_BOT setup"] {
            update["message"]["text"] = json!(text);
            assert_eq!(identity_request(&update, "kaos_bot"), Some(42), "{text}");
            assert!(incoming(&update, &[], "kaos_bot").is_none());
        }
        for text in [
            "/start@another_bot",
            "/status",
            "/kaos config list",
            "/startbad",
            "hello",
        ] {
            update["message"]["text"] = json!(text);
            assert_eq!(identity_request(&update, "kaos_bot"), None, "{text}");
            assert!(incoming(&update, &[], "kaos_bot").is_none());
        }
        update["message"]["text"] = json!("/start");
        update["message"]["chat"]["type"] = json!("group");
        assert_eq!(identity_request(&update, "kaos_bot"), None);
        update["message"]["chat"]["type"] = json!("private");
        update["message"]["chat"]["id"] = json!(7);
        assert_eq!(identity_request(&update, "kaos_bot"), None);
        update["message"]["chat"]["id"] = json!(42);
        update["message"]["from"]["is_bot"] = json!(true);
        assert_eq!(identity_request(&update, "kaos_bot"), None);
        update["message"]["from"]["is_bot"] = json!(false);
        let callback = json!({"callback_query": {"id":"q", "from":{"id":42,"is_bot":false}, "message":update["message"], "data":"/start"}});
        assert_eq!(identity_request(&callback, "kaos_bot"), None);
        update["message"]["document"] = json!({"file_id":"file"});
        assert_eq!(identity_request(&update, "kaos_bot"), None);
    }
    #[test]
    fn every_remote_entry_checks_sender_and_private_chat() {
        let mut message = json!({"message": {"from": {"id": 42, "is_bot": false}, "chat": {"id":42,"type":"private"}, "text":"/status@kaos_bot"}});
        assert!(incoming(&message, &[42], "kaos_bot").is_some());
        assert!(incoming(&message, &[], "kaos_bot").is_none());
        assert!(incoming(&message, &[42], "another_bot").is_none());
        message["message"]["chat"]["type"] = json!("group");
        assert!(incoming(&message, &[42], "kaos_bot").is_none());
        message["message"]["chat"]["type"] = json!("private");
        let callback = json!({"callback_query": {"id":"q", "from":{"id":7,"is_bot":false}, "message":message["message"], "data":"/cancel all"}});
        assert!(incoming(&callback, &[42], "kaos_bot").is_none());
    }
    #[test]
    fn source_and_arguments_survive_without_a_shell() {
        assert_eq!(
            cli("/run (-> \"a b\" \"c\")").unwrap(),
            ["processes", "run", "(-> \"a b\" \"c\")"]
        );
        assert_eq!(
            cli("/kaos sigils save 'my sigil' '(-> \"a\" \"b\")'").unwrap(),
            ["sigils", "save", "my sigil", "(-> \"a\" \"b\")"]
        );
        assert_eq!(
            words("cast '$(touch /tmp/no)' \"\"").unwrap(),
            ["cast", "$(touch /tmp/no)", ""]
        );
        assert!(words("'oops").is_err());
        for cmd in [
            "/kaos telegram run",
            "/kaos visual",
            "/kaos repl",
            "/run",
        ] {
            assert!(cli(cmd).is_err(), "{cmd}");
        }
    }
}
