//! The bot as Abraxas: plain messages are Abraxas turns, its answers come
//! back set and drawn, its plans wait behind Apply, and what needs the person
//! reaches them here.

use crate::{
    abraxas::{self, Place},
    command::{self, Incoming},
    draw, markup,
    runtime::{event, Live, Plan, Service},
};
use kaos_universe::plane::Plane;
use serde_json::{json, Value};
use std::{
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

/// How often the live status message may be edited: Telegram throttles
/// edits, and a line that changes every half second cannot be read anyway.
const EDIT_EVERY: Duration = Duration::from_millis(2500);
/// How often the inbox, schedules and the conversation are looked at.
const WATCH_EVERY: Duration = Duration::from_secs(10);

fn short_clock(elapsed: Duration) -> String {
    let s = elapsed.as_secs();
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

fn buttons(rows: &[&[(&str, String)]]) -> Value {
    json!({"inline_keyboard": rows.iter().map(|row| row.iter().map(|(text, data)| json!({"text": text, "callback_data": data})).collect::<Vec<_>>()).collect::<Vec<_>>()})
}

fn cut(text: &str, max: usize) -> String {
    let mut chars = text.chars();
    let kept: String = chars.by_ref().take(max).collect();
    if chars.next().is_some() {
        format!("{}…", kept.trim_end())
    } else {
        kept
    }
}

/// Most messages a long text is split across before it goes as a file.
const MAX_PARTS: usize = 4;
/// Room for one part's escaped text inside a `<pre>`, under Telegram's 4096.
const PART: usize = 3600;

/// `text` in pieces whose HTML-escaped form fits one message, split at line
/// ends where it can.
fn parts(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut size = 0;
    for line in text.split_inclusive('\n') {
        let cost = markup::escape(line).encode_utf16().count();
        if size + cost > PART && !current.is_empty() {
            out.push(std::mem::take(&mut current));
            size = 0;
        }
        if cost > PART {
            // One line longer than a message: cut it by characters.
            for ch in line.chars() {
                let cost = markup::escape(&ch.to_string()).encode_utf16().count();
                if size + cost > PART {
                    out.push(std::mem::take(&mut current));
                    size = 0;
                }
                current.push(ch);
                size += cost;
            }
            continue;
        }
        current.push_str(line);
        size += cost;
    }
    if !current.trim().is_empty() {
        out.push(current);
    }
    out
}

fn toggle(rest: &str, current: bool) -> Result<bool, String> {
    match rest.trim() {
        "" => Ok(!current),
        "on" | "yes" | "true" => Ok(true),
        "off" | "no" | "false" => Ok(false),
        other => Err(format!("Say on or off, not {other:?}")),
    }
}

impl Service<'_> {
    /// Where this chat works: the real multiverse, or the imaginary plane it
    /// stepped into, read as that plane's own Pleroma.
    fn place(&self, chat_id: i64) -> Result<Place, String> {
        let aeon = self
            .state
            .chats
            .get(&chat_id)
            .map(|c| c.aeon.clone())
            .unwrap_or_default();
        match self.plane(chat_id) {
            Some(plane) => plane.root().scoped(|| Place::find(&aeon)),
            None => Place::find(&aeon),
        }
    }

    /// The imaginary plane this chat is in, while it still exists.
    fn plane(&self, chat_id: i64) -> Option<Plane> {
        self.state
            .chats
            .get(&chat_id)?
            .plane
            .as_deref()
            .and_then(|id| Plane::find(id).ok())
    }

    /// `/imagine [--files] [TASK]`: step into an imaginary plane — a fork of
    /// this chat's Pleroma where everything works and nothing is kept — and
    /// hand Abraxas the task there.
    fn imagine(&mut self, chat_id: i64, update: i64, rest: &str) -> Result<(), String> {
        let (files, task) = match rest.trim().strip_prefix("--files") {
            Some(task) => (true, task.trim()),
            None => (false, rest.trim()),
        };
        if self.plane(chat_id).is_none() {
            if self.live.as_ref().is_some_and(|live| live.chat == chat_id) {
                return Err("I am mid-turn here. /stop it first, then /imagine.".into());
            }
            let real = self.place(chat_id)?;
            let chat = self.chat(chat_id);
            let from = kaos_universe::root::Root::for_registry(&real.registry.root);
            let mirror = files.then_some(chat.workspace.as_path());
            let plane = Plane::open(&from, mirror, &format!("telegram {chat_id}"))?;
            self.state.chats.get_mut(&chat_id).unwrap().plane = Some(plane.id.clone());
            self.save()?;
            event(
                &self.shared,
                format!("imaginary plane {} for {chat_id}", plane.id),
            );
            self.say(
                chat_id,
                &format!(
                    "**✧ Imaginary plane {}**\n\nA fork of **{}**{}. Everything works here — Aeons, Archons, Angels, rites, the host, me — and nothing reaches the real one. What I plan is cast at once. /wake dissolves it and returns you.",
                    plane.id,
                    real.multiverse,
                    if files { format!(", with a copy of `{}` to work on", chat.workspace.display()) } else { String::new() },
                ),
                Some(buttons(&[&[("Map", "/map".into()), ("Dashboard", "/dashboard".into()), ("Wake", "/wake".into())]])),
            );
        } else if task.is_empty() {
            let plane = self.plane(chat_id).unwrap();
            self.say(
                chat_id,
                &format!(
                    "You are already in imaginary plane **{}**. Write to me, or /wake to leave it.",
                    plane.id
                ),
                Some(buttons(&[&[("Wake", "/wake".into())]])),
            );
        }
        if !task.is_empty() {
            self.converse(chat_id, update, task)?;
        }
        Ok(())
    }

    /// `/btw QUESTION`: ask Abraxas on the side. Answered at once, beside any
    /// turn it is working on; the turn is not interrupted and nothing joins
    /// the conversation.
    fn btw(&mut self, chat_id: i64, question: &str) -> Result<(), String> {
        if question.trim().is_empty() {
            return Err("Usage: /btw QUESTION — a quick side question; my current turn keeps going and the conversation is untouched.".into());
        }
        if self
            .btws
            .iter()
            .filter(|(chat, _)| *chat == chat_id)
            .count()
            >= 2
        {
            return Err("Two btws are already on their way here; wait for one.".into());
        }
        let place = self.place(chat_id)?;
        let live = self
            .live
            .as_ref()
            .map(|live| {
                format!(
                    "{}\n{}",
                    live.trace
                        .iter()
                        .rev()
                        .take(12)
                        .rev()
                        .cloned()
                        .collect::<Vec<_>>()
                        .join("\n"),
                    live.line
                )
            })
            .unwrap_or_default();
        let model = self.chat(chat_id).model;
        let answer = kaos_universe::abraxas::btw::spawn(
            &place.sessions,
            &place.registry.root,
            &live,
            &model,
            question,
        );
        self.btws.push((chat_id, answer));
        let _ = self.api.action(chat_id, "typing");
        Ok(())
    }

    /// Answers to `/btw`s that have arrived.
    pub(crate) fn collect_btws(&mut self) {
        let mut done = Vec::new();
        for (index, (chat, answer)) in self.btws.iter().enumerate() {
            match answer.try_recv() {
                Ok(result) => done.push((index, *chat, Some(result))),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => done.push((index, *chat, None)),
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        for (index, chat, result) in done.into_iter().rev() {
            self.btws.remove(index);
            match result {
                Some(Ok(answer)) => self.say(chat, &format!("**btw** · {answer}"), None),
                Some(Err(error)) => self.reply(chat, &format!("btw: {error}"), None),
                None => self.reply(chat, "btw: the answer was lost.", None),
            }
        }
    }

    /// `/wake [ID|all]`: dissolve this chat's plane (or any), back to the real.
    fn wake(&mut self, chat_id: i64, rest: &str) -> Result<(), String> {
        let rest = rest.trim();
        if rest == "all" || (!rest.is_empty() && self.plane(chat_id).is_none_or(|p| p.id != rest)) {
            let planes: Vec<Plane> = Plane::all()
                .into_iter()
                .filter(|p| rest == "all" || p.id == rest)
                .collect();
            if planes.is_empty() {
                return Err(format!("No imaginary plane {rest:?}."));
            }
            if planes.iter().any(|p| {
                self.state
                    .chats
                    .values()
                    .any(|c| c.plane.as_deref() == Some(&p.id))
                    && self.live.as_ref().is_some_and(|l| {
                        Plane::of_registry(&l.turn.registry).is_some_and(|lp| lp.id == p.id)
                    })
            }) {
                return Err("A turn is working in that plane. /stop it first.".into());
            }
            let said: Vec<String> = planes
                .into_iter()
                .map(|p| p.dissolve().unwrap_or_else(|e| e))
                .collect();
            for chat in self.state.chats.values_mut() {
                if chat
                    .plane
                    .as_deref()
                    .is_some_and(|id| Plane::find(id).is_err())
                {
                    chat.plane = None;
                }
            }
            self.save()?;
            self.reply(chat_id, &said.join("\n"), None);
            return Ok(());
        }
        let Some(plane) = self.plane(chat_id) else {
            self.state.chats.get_mut(&chat_id).unwrap().plane = None;
            self.save()?;
            return Err("You are not in an imaginary plane. /imagine opens one.".into());
        };
        if self.live.as_ref().is_some_and(|live| live.chat == chat_id) {
            return Err("I am mid-turn in the plane. /stop first, then /wake.".into());
        }
        let said = plane.dissolve()?;
        self.state.chats.get_mut(&chat_id).unwrap().plane = None;
        self.save()?;
        event(&self.shared, said.clone());
        self.reply(
            chat_id,
            &format!("{said}\nBack in the real multiverse."),
            None,
        );
        Ok(())
    }

    /// Planes chats left open and forgot: dissolved after a long idle.
    fn dissolve_idle_planes(&mut self) {
        let idle = std::env::var("KAOS_PLANE_IDLE_S")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(kaos_universe::plane::IDLE_DEFAULT);
        let busy = self
            .live
            .as_ref()
            .and_then(|l| Plane::of_registry(&l.turn.registry))
            .map(|p| p.id);
        let stale: Vec<(i64, Plane)> = self
            .state
            .chats
            .iter()
            .filter_map(|(chat, state)| Some((*chat, Plane::find(state.plane.as_deref()?).ok()?)))
            .filter(|(_, plane)| {
                plane.idle() > idle * 1000
                    && busy.as_deref() != Some(&plane.id)
                    && plane.running().is_empty()
            })
            .collect();
        for (chat, plane) in stale {
            let id = plane.id.clone();
            if plane.dissolve().is_ok() {
                self.state.chats.get_mut(&chat).unwrap().plane = None;
                let _ = self.save();
                self.reply(chat, &format!("✧ Imaginary plane {id} sat idle, so it dissolved. Back in the real multiverse."), None);
            }
        }
    }

    /// Commands this side answers. `false` hands the command on to the Kaos
    /// controls in the runtime.
    pub(crate) fn command(
        &mut self,
        chat_id: i64,
        update: i64,
        head: &str,
        rest: &str,
        input: &Incoming,
    ) -> Result<bool, String> {
        match head {
            "/start" | "/menu" => {
                let place = self.place(chat_id).ok();
                let greeting = match &place {
                    Some(place) => format!(
                        "**Abraxas** · {} · {}\n\nWrite to me as you would on Home. I read the multiverse, delegate to its beings and propose rites; pictures arrive as images.",
                        place.multiverse, place.universe.name
                    ),
                    None => "**Abraxas**\n\nWrite to me as you would on Home.".into(),
                };
                self.say(chat_id, &greeting, Some(Self::menu()));
            }
            "/help" => self.say(chat_id, command::HELP, Some(Self::menu())),
            "/id" => self.reply(chat_id, &command::identity_reply(input.user, true), None),
            "/ping" => self.reply(
                chat_id,
                &format!("Here. Up {}.", short_clock(self.started.elapsed())),
                None,
            ),
            "/status" => self.status(chat_id)?,
            "/imagine" | "/plane" => self.imagine(chat_id, update, rest)?,
            "/btw" => self.btw(chat_id, rest)?,
            // Into the running turn, on purpose: the text given, or the last
            // message queued here.
            "/steer" => {
                let text = if rest.trim().is_empty() {
                    let at = self.queued.iter().rposition(|(chat, _)| *chat == chat_id).ok_or("Nothing queued to steer in. /steer TEXT says something to the running turn.")?;
                    self.queued
                        .remove(at)
                        .map(|(_, text)| text)
                        .unwrap_or_default()
                } else {
                    rest.trim().to_string()
                };
                match &self.live {
                    Some(live) => {
                        abraxas::tell(&live.turn, &text)?;
                        self.reply(chat_id, "↳ Steered into this turn; it hears it before its next step, and keeps its objective.", None);
                    }
                    None => self.converse(chat_id, update, &text)?,
                }
            }
            "/unqueue" | "/queue" => {
                if head == "/unqueue" {
                    let at = self
                        .queued
                        .iter()
                        .rposition(|(chat, _)| *chat == chat_id)
                        .ok_or("Nothing queued here.")?;
                    self.queued.remove(at);
                }
                let mine: Vec<String> = self
                    .queued
                    .iter()
                    .filter(|(chat, _)| *chat == chat_id)
                    .map(|(_, text)| cut(text, 120))
                    .collect();
                if mine.is_empty() {
                    self.reply(chat_id, "Nothing queued.", None);
                } else {
                    let list = mine
                        .iter()
                        .enumerate()
                        .map(|(i, t)| format!("{}. {t}", i + 1))
                        .collect::<Vec<_>>()
                        .join("\n");
                    self.reply(chat_id, &format!("Queued, in order:\n{list}"), None);
                }
            }
            "/wake" | "/real" => self.wake(chat_id, rest)?,
            "/planes" => {
                let planes = Plane::all();
                if planes.is_empty() {
                    self.reply(chat_id, "No imaginary planes. /imagine opens one.", None);
                } else {
                    let here = self.plane(chat_id).map(|p| p.id);
                    let text = planes
                        .iter()
                        .map(|p| {
                            format!(
                                "✧ {}{}",
                                p.describe(),
                                if here.as_deref() == Some(&p.id) {
                                    " ◀ you are here"
                                } else {
                                    ""
                                }
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    let rows: Vec<Vec<(String, String)>> = planes
                        .iter()
                        .take(8)
                        .map(|p| vec![(format!("Dissolve {}", p.id), format!("/wake {}", p.id))])
                        .collect();
                    let refs: Vec<Vec<(&str, String)>> = rows
                        .iter()
                        .map(|r| r.iter().map(|(t, d)| (t.as_str(), d.clone())).collect())
                        .collect();
                    let slices: Vec<&[(&str, String)]> = refs.iter().map(Vec::as_slice).collect();
                    self.reply(chat_id, &text, Some(buttons(&slices)));
                }
            }
            "/dashboard" => {
                let place = self.place(chat_id)?;
                let visual = abraxas::dashboard(&place, self.live.is_some());
                self.picture(
                    chat_id,
                    &visual,
                    Some(buttons(&[&[
                        ("Refresh", "/dashboard".into()),
                        ("Needs you", "/inbox".into()),
                        ("Map", "/map".into()),
                    ]])),
                );
            }
            "/new" => {
                if self.live.is_some() {
                    return Err("I am mid-turn. /stop first, then /new.".into());
                }
                abraxas::forget()?;
                let chat = self.state.chats.get_mut(&chat_id).unwrap();
                chat.session = crate::runtime::session_id();
                chat.replying = None;
                self.state.seen.turns = 0;
                self.save()?;
                self.reply(
                    chat_id,
                    "A new conversation. The old one is kept in the session store.",
                    None,
                );
            }
            "/stop" => self.stop_turn(chat_id, rest)?,
            "/plan" => {
                if rest.is_empty() {
                    return Err("Usage: /plan TASK".into());
                }
                self.converse(
                    chat_id,
                    update,
                    &format!("Only plan, do not act yet: {rest}"),
                )?;
            }
            "/draw" => {
                if rest.is_empty() {
                    return Err("Usage: /draw WHAT — e.g. /draw tokens by Archon this week".into());
                }
                self.converse(chat_id, update, &format!("Answer with a picture: read the real numbers first, then draw them — one ```viz figure (JSON panels: several series, stats, heatmap, scatter, timeline, graph, table…) when the answer has more than one part, or a ```chart (bar, line or pie), ```progress, ```tree or ```flow block when one simple picture says it — with a one-line reading under it. {rest}"))?;
            }
            "/trace" => {
                let trace = self
                    .traces
                    .get(&chat_id)
                    .cloned()
                    .ok_or("No finished turn yet in this chat.")?;
                self.html(chat_id, &markup::folded("What Abraxas did", &trace), None);
            }
            "/history" => {
                let count = rest.parse::<usize>().unwrap_or(6).clamp(1, 40);
                let turns = abraxas::history(count * 2);
                if turns.is_empty() {
                    self.reply(chat_id, "The conversation is empty.", None);
                }
                let mut text = String::new();
                for (user, said, _) in turns {
                    let who = if user { "**You**" } else { "**Abraxas**" };
                    text.push_str(&format!("{who}\n{}\n\n", cut(said.trim(), 700)));
                }
                self.say(chat_id, &text, None);
            }
            "/apply" | "/discard" | "/mystery" | "/rites" => self.plan(chat_id, head, rest)?,
            "/pick" => {
                let n = rest
                    .trim()
                    .parse::<usize>()
                    .ok()
                    .filter(|n| *n > 0)
                    .ok_or("Usage: /pick N — one of the numbered answers")?;
                let Some(answer) = self.chat(chat_id).choice.get(n - 1).cloned() else {
                    return Err("That question was already answered, or has no such answer.".into());
                };
                self.state.chats.get_mut(&chat_id).unwrap().choice.clear();
                self.save()?;
                self.converse(chat_id, update, &answer)?;
            }
            "/auto" => {
                let place = self.place(chat_id)?;
                let on = toggle(rest, abraxas::auto_accept(&place))?;
                abraxas::set_auto_accept(&place, on)?;
                self.reply(chat_id, if on {
                    "Auto-accept on, in every window too: my plans apply as they come. A plan that destroys work still waits for you."
                } else {
                    "Auto-accept off: my plans wait for Apply."
                }, None);
            }
            "/sovereign" => {
                let word = if rest.is_empty() { "status" } else { rest };
                let text = abraxas::schedules(
                    &["sovereign".into(), word.into()],
                    self.exe,
                    &self.config.workspace,
                )?;
                self.reply(chat_id, &text, None);
            }
            "/inbox" => self.inbox(chat_id)?,
            "/reply" => {
                let (id, answer) = command::split_head(rest);
                if id.is_empty() {
                    return Err("Usage: /reply ITEM_ID [ANSWER]".into());
                }
                if answer.is_empty() {
                    self.state.chats.get_mut(&chat_id).unwrap().replying = Some(id.to_string());
                    self.save()?;
                    self.reply(
                        chat_id,
                        "Send your answer. /cancel_reply to leave it.",
                        None,
                    );
                } else {
                    self.answer(chat_id, update, id, answer)?;
                }
            }
            "/cancel_reply" => {
                self.state.chats.get_mut(&chat_id).unwrap().replying = None;
                self.save()?;
                self.reply(chat_id, "Left it unanswered.", None);
            }
            "/done" => {
                if rest.is_empty() {
                    return Err("Usage: /done ITEM_ID".into());
                }
                let place = self.place(chat_id)?;
                let item = abraxas::done(&place, rest)?;
                self.reply(chat_id, &format!("Done: {}", item.title), None);
            }
            "/notify" | "/follow" => {
                let current = self.chat(chat_id);
                let on = toggle(
                    rest,
                    if head == "/notify" {
                        current.notify
                    } else {
                        current.follow
                    },
                )?;
                let chat = self.state.chats.get_mut(&chat_id).unwrap();
                if head == "/notify" {
                    chat.notify = on;
                } else {
                    chat.follow = on;
                }
                self.save()?;
                self.reply(chat_id, match (head, on) {
                    ("/notify", true) => "I will tell you here when something needs you.",
                    ("/notify", false) => "No inbox alerts here. /inbox still lists them.",
                    (_, true) => "Following: my answers on other surfaces and scheduled runs arrive here too.",
                    _ => "Not following: only this chat's turns arrive here.",
                }, None);
            }
            "/schedule" => {
                if rest.is_empty() {
                    return Err(
                        "Usage: /schedule [--after 5m] [--every 1h] [--for 8h] [--runs N] TASK"
                            .into(),
                    );
                }
                let mut args = vec!["schedule".to_string()];
                args.extend(command::words(rest)?);
                let text = abraxas::schedules(&args, self.exe, &self.config.workspace)?;
                self.reply(
                    chat_id,
                    &text,
                    Some(buttons(&[&[("Schedules", "/schedules".into())]])),
                );
            }
            "/schedules" => {
                let text =
                    abraxas::schedules(&["schedules".into()], self.exe, &self.config.workspace)?;
                self.reply(chat_id, &text, None);
            }
            "/unschedule" => {
                if rest.is_empty() {
                    return Err("Usage: /unschedule ID (see /schedules)".into());
                }
                let text = abraxas::schedules(
                    &["cancel-schedule".into(), rest.into()],
                    self.exe,
                    &self.config.workspace,
                )?;
                self.reply(chat_id, &text, None);
            }
            "/pause" | "/resume" => {
                let verb = if head == "/pause" {
                    "pause-schedules"
                } else {
                    "resume-schedules"
                };
                let text = abraxas::schedules(&[verb.into()], self.exe, &self.config.workspace)?;
                self.reply(chat_id, &text, None);
            }
            "/roster" => {
                let (text, _) = abraxas::roster(&self.place(chat_id)?);
                self.say(
                    chat_id,
                    &text,
                    Some(buttons(&[&[
                        ("Map", "/map".into()),
                        ("Chain", "/chain".into()),
                        ("Tokens", "/tokens".into()),
                    ]])),
                );
            }
            "/map" => {
                let (_, visual) = abraxas::roster(&self.place(chat_id)?);
                self.picture(chat_id, &visual, None);
            }
            "/chain" => {
                let visual = abraxas::map(&self.place(chat_id)?);
                if visual.is_empty() {
                    self.reply(chat_id, "No Archons in this Aeon yet.", None);
                } else {
                    self.picture(chat_id, &visual, None);
                }
            }
            "/tokens" => {
                let visual = abraxas::tokens(&self.place(chat_id)?);
                if visual.is_empty() {
                    self.reply(chat_id, "No being has spent tokens yet.", None);
                } else {
                    self.picture(chat_id, &visual, None);
                }
            }
            "/activity" => {
                let days = rest.parse::<i64>().unwrap_or(14).clamp(2, 90);
                let (visual, summary) = abraxas::activity(days, kaos_universe::stamp() / 1000);
                self.picture(chat_id, &visual, None);
                self.reply(chat_id, &summary, None);
            }
            "/aeons" | "/universes" => {
                let place = self.place(chat_id)?;
                let cosmos = place.cosmos();
                let mut text = format!("**Aeons of {}**\n", place.multiverse);
                for universe in place.registry.all() {
                    let mark = if universe.id == place.universe.id {
                        " ◀"
                    } else {
                        ""
                    };
                    text.push_str(&format!(
                        "- **{}** `{}` · {} Archon(s){mark}\n",
                        universe.name,
                        universe.id,
                        cosmos.in_universe(&universe).len()
                    ));
                }
                text.push_str(
                    "\n/use AEON addresses another; /use default follows the active one.",
                );
                self.say(chat_id, &text, None);
            }
            "/use" => {
                let aeon = if rest == "default" {
                    String::new()
                } else {
                    rest.to_string()
                };
                let place = Place::find(&aeon)?;
                self.state.chats.get_mut(&chat_id).unwrap().aeon = aeon;
                self.save()?;
                self.reply(
                    chat_id,
                    &format!(
                        "Addressing {} in {}.",
                        place.universe.name, place.multiverse
                    ),
                    None,
                );
            }
            "/pleromas" | "/multiverses" => {
                let catalog = kaos_universe::multiverse::Catalog::open()?;
                let open = catalog.open_one();
                let mut text = String::from("**Pleromas**\n");
                for multiverse in catalog.all() {
                    let mark = if multiverse.id == open.id {
                        " ◀ open"
                    } else {
                        ""
                    };
                    text.push_str(&format!(
                        "- **{}** `{}`{mark}\n",
                        multiverse.name, multiverse.id
                    ));
                }
                self.say(chat_id, &text, None);
            }
            "/send" => {
                let mut args = command::words(rest)?;
                if args.len() < 2 {
                    return Err("Usage: /send \"Archon/Angel\" MESSAGE".into());
                }
                let target = args.remove(0);
                let message = args.join(" ");
                let chat = self.chat(chat_id);
                self.launch(
                    chat_id,
                    update,
                    vec![
                        "pleroma".into(),
                        "send".into(),
                        target,
                        message,
                        "--from".into(),
                        "Telegram".into(),
                    ],
                    chat,
                )?;
            }
            "/demiurge" => {
                let mut args = vec!["pleroma".to_string(), "demiurge".to_string()];
                args.extend(command::words(rest)?);
                let chat = self.chat(chat_id);
                self.launch(chat_id, update, args, chat)?;
            }
            "/viz" | "/figure" => {
                if rest.trim().is_empty() {
                    let html = format!("<b>Figures</b> — send /viz with a JSON figure, or ask /draw and I write one.\n<pre>{}</pre>", markup::escape(crate::viz::GUIDE));
                    self.html(chat_id, &html, None);
                } else {
                    let source = rest
                        .trim()
                        .trim_start_matches("```viz")
                        .trim_start_matches("```json")
                        .trim_end_matches("```");
                    let figure = crate::viz::parse(source)?;
                    self.picture(chat_id, &draw::Visual::Figure(Box::new(figure)), None);
                }
            }
            "/chart" | "/bar" | "/line" | "/pie" | "/donut" | "/progress" | "/tree" | "/flow" => {
                if rest.is_empty() {
                    return Err(format!(
                        "Usage: {head} title: T, a: 1, b: 2 — or one item per line"
                    ));
                }
                let lines = draw::spec_lines(rest);
                let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
                let visual = draw::fenced(head.trim_start_matches('/'), &refs)
                    .ok_or("Nothing to draw: give `label: value` pairs (or `A -> B` for /flow).")?;
                self.picture(chat_id, &visual, None);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn status(&mut self, chat_id: i64) -> Result<(), String> {
        let chat = self.chat(chat_id);
        let place = self.place(chat_id)?;
        let state = if self.live.is_some() {
            "working on your message".to_string()
        } else if abraxas::busy(&place) {
            "working for another surface".to_string()
        } else {
            "listening".to_string()
        };
        let mut flags = Vec::new();
        if abraxas::sovereign(&place) {
            flags.push("sovereign");
        } else if abraxas::auto_accept(&place) {
            flags.push("auto-accept");
        }
        if chat.follow {
            flags.push("following");
        }
        if !chat.notify {
            flags.push("alerts off");
        }
        let plane = self.plane(chat_id).map(|p| p.id);
        if plane.is_some() {
            flags.push("✧ imaginary");
        }
        let text = format!(
            "**Abraxas** · {state}{}\n- Pleroma: {}\n- Aeon: {}\n- Model: {}\n- Needs you: {}\n- Waiting plans: {}\n- Workspace: `{}`\n- Bot jobs: {}/{}",
            if flags.is_empty() { String::new() } else { format!(" · {}", flags.join(" · ")) },
            place.multiverse,
            place.universe.name,
            if chat.model.is_empty() { "Kaos default" } else { &chat.model },
            abraxas::needs_you(&place).len(),
            self.state.plans.iter().filter(|p| p.chat == chat_id).count(),
            match &plane {
                Some(id) => format!("imaginary plane {id}"),
                None => chat.workspace.display().to_string(),
            },
            self.active.len(),
            self.config.max_jobs,
        );
        self.say(chat_id, &text, Some(Self::menu()));
        Ok(())
    }

    /// A plain message: an Abraxas turn, an inbox answer, or more for the
    /// turn already working.
    pub(crate) fn converse(&mut self, chat_id: i64, update: i64, text: &str) -> Result<(), String> {
        if let Some(id) = self.chat(chat_id).replying {
            self.state.chats.get_mut(&chat_id).unwrap().replying = None;
            self.save()?;
            return self.answer(chat_id, update, &id, text);
        }
        // While a turn works, a message waits its turn rather than cutting
        // into this one: steering every message in left the turn holding only
        // the latest aside, its original objective gone. /steer is the
        // deliberate way into the running turn, as "Steer now" in the window.
        if self.live.is_some() {
            self.queued.push_back((chat_id, text.to_string()));
            let waiting = self
                .queued
                .iter()
                .filter(|(chat, _)| *chat == chat_id)
                .count();
            self.reply(
                chat_id,
                &format!(
                    "⏳ Queued as your next message ({waiting} waiting) — I finish what I am on first. Steer it in to have this turn take it now."
                ),
                Some(buttons(&[&[("Steer it in", "/steer".into()), ("Drop it", "/unqueue".into())]])),
            );
            return Ok(());
        }
        self.begin(chat_id, text)
    }

    fn answer(&mut self, chat_id: i64, _update: i64, id: &str, text: &str) -> Result<(), String> {
        let place = self.place(chat_id)?;
        let request = abraxas::reply(&place, id, text)?;
        if self.live.is_some() {
            // The open turn takes it as a follow-up instead.
            let live = self.live.as_ref().unwrap();
            abraxas::tell(&live.turn, &request)?;
            self.reply(
                chat_id,
                "Answer recorded; I'll take it up between steps.",
                None,
            );
            return Ok(());
        }
        self.begin(chat_id, &request)
    }

    fn begin(&mut self, chat_id: i64, request: &str) -> Result<(), String> {
        let chat = self.chat(chat_id);
        let place = self.place(chat_id)?;
        // A message from the person is what resumes automation after Stop.
        abraxas::resume(&place)?;
        let waiting = abraxas::busy(&place);
        let plane = self.plane(chat_id);
        let first = match (&plane, waiting) {
            (Some(plane), _) => format!("<b>✧ Abraxas</b> · in imaginary plane {}…", plane.id),
            (None, true) => "<b>◌ Abraxas</b> · waiting for the turn already under way".to_string(),
            (None, false) => "<b>◐ Abraxas</b> · reading the multiverse…".to_string(),
        };
        // In a plane Abraxas works on the plane's files, never the real ones.
        let cwd = plane.as_ref().map_or_else(
            || chat.workspace.clone(),
            |plane| {
                plane.touch();
                plane.dir.clone()
            },
        );
        let stop = buttons(&[&[("Stop", "/stop".into())]]);
        let status_message = self.api.message(chat_id, &first, true, Some(stop)).ok();
        let _ = self.api.action(chat_id, "typing");
        let turn = match abraxas::start(&place, request, &chat.model, &cwd, self.exe) {
            Ok(turn) => turn,
            Err(error) => {
                if let Some(message) = status_message {
                    let _ = self.api.edit(
                        chat_id,
                        message,
                        "<b>✗ Abraxas</b> · could not start",
                        true,
                        None,
                    );
                }
                return Err(error);
            }
        };
        event(&self.shared, format!("Abraxas turn for {chat_id}"));
        self.live = Some(Live {
            chat: chat_id,
            turn,
            status_message,
            started: Instant::now(),
            steps: 0,
            status: kaos_agent::progress::Status::default(),
            line: String::new(),
            thought: String::new(),
            shown: first,
            next_edit: Instant::now() + EDIT_EVERY,
            next_action: Instant::now() + Duration::from_secs(5),
            trace: Vec::new(),
        });
        Ok(())
    }

    fn stop_turn(&mut self, chat_id: i64, rest: &str) -> Result<(), String> {
        // Stop always stops: this chat's turn, another surface's, a scheduled
        // one. `force` is still accepted from older buttons.
        let _ = rest;
        let place = self.place(chat_id)?;
        abraxas::pause(&place)?;
        // What waited behind the turn would start the moment it ended and
        // read as a Stop that did nothing.
        let before = self.queued.len();
        self.queued.retain(|(chat, _)| *chat != chat_id);
        let dropped = before - self.queued.len();
        let ours = self.live.is_some();
        if let Some(live) = &self.live {
            live.turn.cancel.store(true, Ordering::Relaxed);
        }
        let other =
            !ours && kaos_universe::abraxas::schedule::turn_holder(&place.sessions).is_some();
        // The supervisor and the fallback kill, off the bot's loop, for
        // every holder of the turn, ours included in case its flag is missed.
        let sessions = place.sessions.clone();
        std::thread::spawn(move || {
            let _ = kaos_universe::abraxas::worker::stop_now(&sessions);
        });
        let mut text = if ours {
            "Stopping. Automatic follow-ups are paused until your next message.".to_string()
        } else if other {
            "Stopping the turn another surface was running. Automatic follow-ups are paused; completed actions remain in effect.".to_string()
        } else {
            "Abraxas is not working right now. Automatic follow-ups are paused until your next message.".to_string()
        };
        if dropped > 0 {
            text.push_str(&format!(
                " Dropped {dropped} queued message{}.",
                if dropped == 1 { "" } else { "s" }
            ));
        }
        self.reply(chat_id, &text, None);
        Ok(())
    }

    /// Move the live turn along: progress into the status line, the result
    /// into the chat.
    pub(crate) fn pump(&mut self) {
        let Some(live) = self.live.as_mut() else {
            return;
        };
        for progress in live.turn.progress.try_iter() {
            if let Some(step) = progress["step"].as_str() {
                live.trace
                    .push(step.lines().next().unwrap_or_default().to_string());
            }
            if progress["act"].is_object() {
                live.steps += 1;
                let thought = progress["act"]["thought"].as_str().unwrap_or_default();
                let thought = thought.replace("<think>", "").replace("</think>", "");
                if !thought.trim().is_empty() {
                    live.thought = thought.trim().to_string();
                }
            }
            if let Some(line) = abraxas::follow(&mut live.status, &progress) {
                live.line = line;
            }
        }
        let now = Instant::now();
        if now >= live.next_action {
            let _ = self.api.action(live.chat, "typing");
            live.next_action = now + Duration::from_secs(5);
        }
        if now >= live.next_edit {
            live.next_edit = now + EDIT_EVERY;
            const SPIN: [&str; 4] = ["◐", "◓", "◑", "◒"];
            let elapsed = live.started.elapsed();
            let mut text = format!(
                "<b>{} Abraxas</b> · {}{}",
                SPIN[(elapsed.as_secs() / 2 % 4) as usize],
                short_clock(elapsed),
                if live.steps > 0 {
                    format!(
                        " · {} step{}",
                        live.steps,
                        if live.steps == 1 { "" } else { "s" }
                    )
                } else {
                    String::new()
                }
            );
            if !live.line.is_empty() {
                text.push_str(&format!(
                    "\n<i>{}</i>",
                    markup::escape(&cut(&live.line, 600))
                ));
            }
            if !live.thought.is_empty() {
                text.push_str(&format!(
                    "\n<blockquote expandable>💭 {}</blockquote>",
                    markup::escape(&cut(&live.thought, 1200))
                ));
            }
            if text != live.shown {
                if let Some(message) = live.status_message {
                    match self.api.edit(
                        live.chat,
                        message,
                        &text,
                        true,
                        Some(buttons(&[&[("Stop", "/stop".into())]])),
                    ) {
                        Ok(()) => live.shown = text,
                        Err(error) if error.code == 429 => {
                            live.next_edit = now + Duration::from_secs(error.retry_after)
                        }
                        Err(_) => {}
                    }
                }
            }
        }
        let outcome = match live.turn.done.try_recv() {
            Ok(outcome) => outcome,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                Err("The Abraxas turn ended without an answer.".into())
            }
        };
        let live = self.live.take().unwrap();
        self.finish(live, outcome);
        // The next message that waited, as a turn of its own.
        if let Some((chat, text)) = self.queued.pop_front() {
            if let Err(error) = self.begin(chat, &text) {
                self.reply(chat, &format!("Abraxas: {error}"), None);
            }
        }
    }

    pub(crate) fn finish(
        &mut self,
        live: Live,
        outcome: Result<kaos_universe::abraxas::Vision, String>,
    ) {
        let chat = live.chat;
        let elapsed = short_clock(live.started.elapsed());
        let steps = if live.steps > 0 {
            format!(
                " · {} step{}",
                live.steps,
                if live.steps == 1 { "" } else { "s" }
            )
        } else {
            String::new()
        };
        let (mark, verb) = match &outcome {
            Ok(_) => ("✓", "worked"),
            Err(error) if error.starts_with("Stopped") => ("■", "stopped after"),
            Err(_) => ("✗", "failed after"),
        };
        let trace = live.trace.join("\n");
        if !trace.is_empty() {
            self.traces.insert(chat, trace);
        }
        if let Some(message) = live.status_message {
            let keys =
                (!live.trace.is_empty()).then(|| buttons(&[&[("What I did", "/trace".into())]]));
            let place = if Plane::of_registry(&live.turn.registry).is_some() {
                " · ✧ imaginary"
            } else {
                ""
            };
            let _ = self.api.edit(
                chat,
                message,
                &format!("<b>{mark} Abraxas</b> · {verb} {elapsed}{steps}{place}"),
                true,
                keys,
            );
        }
        let _ = std::fs::remove_file(&live.turn.inbox);
        let _ = std::fs::remove_file(live.turn.inbox.with_extension("history"));
        event(&self.shared, format!("Abraxas {verb} {elapsed} for {chat}"));
        match outcome {
            Ok(vision) => {
                let (speech, choice) = match kaos_universe::abraxas::choice::split(&vision.speech) {
                    Some((rest, choice)) => (rest, Some(choice)),
                    None => (vision.speech.clone(), None),
                };
                if !speech.trim().is_empty() {
                    self.say(chat, &speech, None);
                }
                if let Some(choice) = choice {
                    self.ask_choice(chat, &choice);
                }
                if let Some(casting) = vision.casting.filter(|c| !c.rites.is_empty()) {
                    self.propose(
                        chat,
                        &live.turn.registry,
                        &live.turn.universe,
                        &casting,
                        None,
                    );
                }
            }
            Err(error) => self.reply(chat, &format!("Abraxas: {error}"), None),
        }
        // What this turn wrote is not news for the follow mirror.
        if let Ok(place) = Place::find(&live.turn.universe) {
            self.state.seen.conversation = abraxas::conversation_len(&place);
            self.state.seen.turns = abraxas::history(usize::MAX).len();
            let _ = self.save();
        }
    }

    /// A question Abraxas asked with fixed answers, as buttons. The answers
    /// are kept on the chat; a button sends `/pick N`, which says the answer
    /// to Abraxas as the person's next message.
    fn ask_choice(&mut self, chat: i64, choice: &kaos_universe::abraxas::choice::Choice) {
        let answers: Vec<String> = (0..choice.options.len())
            .filter_map(|n| choice.answer(n))
            .collect();
        if let Some(state) = self.state.chats.get_mut(&chat) {
            state.choice = answers;
        }
        let _ = self.save();
        let mut text = format!(
            "**{}**",
            if choice.question.is_empty() {
                "Which one?"
            } else {
                &choice.question
            }
        );
        for option in choice
            .options
            .iter()
            .filter(|option| !option.detail.is_empty())
        {
            text.push_str(&format!("\n• {} — {}", option.label, option.detail));
        }
        let rows: Vec<Vec<(&str, String)>> = choice
            .options
            .iter()
            .enumerate()
            .map(|(n, option)| vec![(option.label.as_str(), format!("/pick {}", n + 1))])
            .collect();
        let slices: Vec<&[(&str, String)]> = rows.iter().map(Vec::as_slice).collect();
        self.say(chat, &text, Some(buttons(&slices)));
    }

    /// Rites from a turn: applied at once when the person said so, otherwise
    /// kept behind Apply.
    fn propose(
        &mut self,
        chat: i64,
        registry: &std::path::Path,
        aeon: &str,
        casting: &kaos_universe::ritual::Casting,
        event: Option<std::path::PathBuf>,
    ) {
        // In an imaginary plane nothing is kept, so nothing waits: the
        // mystery is cast there at once, sealed in the plane, and shown whole.
        if let Some(plane) = Plane::of_registry(registry) {
            let count = casting.rites.len();
            let title = format!(
                "✧ {count} rite{} cast in plane {}",
                if count == 1 { "" } else { "s" },
                plane.id
            );
            let (text, lang) = rebis_of(casting);
            self.whole(
                chat,
                &title,
                &text,
                lang,
                &format!("mystery-{}.rebis", plane.id),
                None,
            );
            // The mystery itself, as Rebis, planned again by the plane's own
            // planner against the plane's Pleroma — the same path as the
            // framework's (in-plane …) rite.
            let result = if casting.source.trim().is_empty() {
                Err("this plan carries no mystery to cast".to_string())
            } else {
                plane.cast(self.exe, &casting.source)
            };
            let keys = Some(buttons(&[&[
                ("Map", "/map".into()),
                ("Dashboard", "/dashboard".into()),
                ("Wake", "/wake".into()),
            ]]));
            match result {
                Ok(text) => self.reply(chat, &text, keys),
                Err(error) => {
                    self.reply(chat, &format!("Casting in the plane failed: {error}"), keys)
                }
            }
            return;
        }
        let applies = Place::find(aeon).is_ok_and(|place| abraxas::applies_itself(&place, casting));
        if applies {
            let result = abraxas::apply(registry, &casting.saved());
            if let Some(path) = &event {
                if let Ok(place) = Place::find(aeon) {
                    let _ = abraxas::acknowledge(&place, path);
                }
            }
            let count = casting.rites.len();
            let title = format!(
                "📜 {count} rite{} applied",
                if count == 1 { "" } else { "s" }
            );
            let (text, lang) = rebis_of(casting);
            self.whole(
                chat,
                &title,
                &text,
                lang,
                &format!("mystery-{}.rebis", kaos_universe::stamp()),
                None,
            );
            match result {
                Ok(text) => self.reply(chat, &text, None),
                Err(error) => {
                    self.reply(chat, &format!("Applying the rites failed: {error}"), None)
                }
            }
            return;
        }
        let id = format!("p{}", kaos_universe::stamp());
        let describe = abraxas::rites_in_full(casting);
        let count = casting.rites.len();
        let warning = if casting.destructive() {
            " · ⚠️ destroys work"
        } else {
            ""
        };
        let (text, lang) = rebis_of(casting);
        self.whole(
            chat,
            &format!(
                "📜 {count} rite{} proposed{warning}",
                if count == 1 { "" } else { "s" }
            ),
            &text,
            lang,
            &format!("mystery-{id}.rebis"),
            Some(buttons(&[&[
                ("Apply", format!("/apply {id}")),
                ("Rites", format!("/rites {id}")),
                ("Discard", format!("/discard {id}")),
            ]])),
        );
        self.state
            .plans
            .retain(|plan| plan.chat != chat || plan.event.is_some());
        self.state.plans.push(Plan {
            id,
            chat,
            registry: registry.to_path_buf(),
            casting: casting.saved(),
            describe,
            source: casting.source.clone(),
            destructive: casting.destructive(),
            event,
        });
        if self.state.plans.len() > 50 {
            self.state.plans.remove(0);
        }
        let _ = self.save();
    }

    fn plan(&mut self, chat_id: i64, head: &str, rest: &str) -> Result<(), String> {
        let position = if rest.is_empty() {
            self.state.plans.iter().rposition(|p| p.chat == chat_id)
        } else {
            self.state
                .plans
                .iter()
                .position(|p| p.chat == chat_id && p.id == rest)
        }
        .ok_or("No proposed rites waiting. They may already be applied or discarded.")?;
        match head {
            "/mystery" | "/rites" => {
                let plan = &self.state.plans[position];
                let id = plan.id.clone();
                let keys = Some(buttons(&[&[
                    ("Apply", format!("/apply {id}")),
                    ("Discard", format!("/discard {id}")),
                ]]));
                if head == "/rites" {
                    let describe = plan.describe.clone();
                    self.whole(
                        chat_id,
                        "📜 The rites",
                        &describe,
                        "",
                        &format!("rites-{id}.txt"),
                        keys,
                    );
                } else {
                    let source = if plan.source.trim().is_empty() {
                        plan.describe.clone()
                    } else {
                        plan.source.clone()
                    };
                    self.whole(
                        chat_id,
                        "The mystery",
                        &source,
                        "lisp",
                        &format!("mystery-{id}.rebis"),
                        keys,
                    );
                }
            }
            "/discard" => {
                let plan = self.state.plans.remove(position);
                if let Some(path) = &plan.event {
                    if let Ok(place) = self.place(chat_id) {
                        let _ = abraxas::acknowledge(&place, path);
                    }
                }
                self.save()?;
                self.reply(chat_id, "Discarded. Nothing changed.", None);
            }
            _ => {
                let plan = self.state.plans.remove(position);
                self.save()?;
                let result = abraxas::apply(&plan.registry, &plan.casting);
                if let Some(path) = &plan.event {
                    if let Ok(place) = self.place(chat_id) {
                        let _ = abraxas::acknowledge(&place, path);
                    }
                }
                self.reply(chat_id, &result?, None);
            }
        }
        Ok(())
    }

    /// Long preformatted text, never cut: in up to `MAX_PARTS` messages, or
    /// as a file beside its opening part when longer. The keyboard rides on
    /// the last message.
    fn whole(
        &mut self,
        chat: i64,
        title: &str,
        text: &str,
        lang: &str,
        file: &str,
        keyboard: Option<Value>,
    ) {
        let pieces = parts(text);
        let pre = |body: &str| {
            if lang.is_empty() {
                format!("<pre>{}</pre>", markup::escape(body))
            } else {
                format!(
                    "<pre><code class=\"language-{lang}\">{}</code></pre>",
                    markup::escape(body)
                )
            }
        };
        let title = markup::escape(title);
        if pieces.len() <= 1 {
            self.html(
                chat,
                &format!(
                    "<b>{title}</b>\n{}",
                    pre(pieces.first().map_or("", String::as_str))
                ),
                keyboard,
            );
            return;
        }
        if pieces.len() <= MAX_PARTS {
            let last = pieces.len() - 1;
            for (index, piece) in pieces.iter().enumerate() {
                let keys = if index == last {
                    keyboard.clone()
                } else {
                    None
                };
                self.html(
                    chat,
                    &format!(
                        "<b>{title}</b> · {}/{}\n{}",
                        index + 1,
                        pieces.len(),
                        pre(piece)
                    ),
                    keys,
                );
            }
            return;
        }
        self.html(
            chat,
            &format!(
                "<b>{title}</b> · 1/{} — the whole text is in the file below\n{}",
                pieces.len(),
                pre(&pieces[0])
            ),
            None,
        );
        self.file(chat, file, text.as_bytes().to_vec());
        self.html(
            chat,
            &format!(
                "<b>{title}</b> · {} lines, complete in <code>{}</code>",
                text.lines().count(),
                markup::escape(file)
            ),
            keyboard,
        );
    }

    fn inbox(&mut self, chat_id: i64) -> Result<(), String> {
        let place = self.place(chat_id)?;
        let items = abraxas::needs_you(&place);
        if items.is_empty() {
            self.reply(chat_id, "Nothing needs you.", None);
            return Ok(());
        }
        for item in items.iter().take(10) {
            self.alert(chat_id, item);
        }
        if items.len() > 10 {
            self.reply(
                chat_id,
                &format!("… and {} more in the window's Inbox.", items.len() - 10),
                None,
            );
        }
        Ok(())
    }

    fn alert(&mut self, chat_id: i64, item: &kaos_universe::attention::Item) {
        let html = format!(
            "<b>🔔 {} · {}</b>\n<b>{}</b>\n{}{}",
            markup::escape(item.kind_label()),
            item.priority.label(),
            markup::escape(&item.title),
            markup::escape(&cut(&item.body, 2500)),
            if item.input_required_reason.is_empty() {
                String::new()
            } else {
                format!(
                    "\n<i>{}</i>",
                    markup::escape(&cut(&item.input_required_reason, 400))
                )
            }
        );
        self.html(
            chat_id,
            &html,
            Some(buttons(&[&[
                ("Reply", format!("/reply {}", item.id)),
                ("Done", format!("/done {}", item.id)),
            ]])),
        );
    }

    /// Look at what Abraxas left for the person: new inbox items, finished
    /// scheduled runs, answers given on other surfaces.
    pub(crate) fn watch(&mut self) {
        if Instant::now() < self.next_watch {
            return;
        }
        self.next_watch = Instant::now() + WATCH_EVERY;
        self.dissolve_idle_planes();
        let notify: Vec<i64> = self
            .state
            .chats
            .iter()
            .filter(|(_, c)| c.notify)
            .map(|(id, _)| *id)
            .collect();
        let follow: Vec<i64> = self
            .state
            .chats
            .iter()
            .filter(|(_, c)| c.follow)
            .map(|(id, _)| *id)
            .collect();
        let Ok(place) = Place::find("") else { return };
        let before = serde_json::to_string(&self.state.seen).unwrap_or_default();
        let items = abraxas::needs_you(&place);
        let events = abraxas::events(&place);
        let primed = self.state.seen.primed;
        if !primed {
            // What was already waiting when the bot started is in /inbox;
            // alerts are for what arrives from now on.
            self.state.seen.primed = true;
            self.state.seen.conversation = abraxas::conversation_len(&place);
            self.state.seen.turns = abraxas::history(usize::MAX).len();
        }
        for item in &items {
            if self.state.seen.items.get(&item.id) == Some(&item.revision) {
                continue;
            }
            self.state.seen.items.insert(item.id.clone(), item.revision);
            if primed {
                for chat in &notify {
                    self.alert(*chat, item);
                }
            }
        }
        let open: std::collections::BTreeSet<&str> = items.iter().map(|i| i.id.as_str()).collect();
        self.state
            .seen
            .items
            .retain(|id, _| open.contains(id.as_str()));
        for (path, value) in &events {
            let id = value["id"].as_str().unwrap_or_default().to_string();
            if id.is_empty() || self.state.seen.events.contains(&id) {
                continue;
            }
            self.state.seen.events.push(id);
            if !primed {
                continue;
            }
            for chat in &follow {
                let note = value["note"].as_str().unwrap_or("scheduled task");
                let text = match abraxas::decode(&value["result"]) {
                    Ok(vision) => format!(
                        "**⏰ Scheduled run** · {}\n\n{}",
                        cut(note, 200),
                        vision.speech
                    ),
                    Err(error) => format!(
                        "**⏰ Scheduled run failed** · {}\n\n{error}",
                        cut(note, 200)
                    ),
                };
                self.say(*chat, &text, None);
                if value["acceptance"] == true {
                    if let Ok(Some(casting)) = abraxas::decode(&value["result"]).map(|v| v.casting)
                    {
                        let registry = value["context"]["registry"]
                            .as_str()
                            .map(std::path::PathBuf::from)
                            .unwrap_or_else(|| place.registry.root.clone());
                        let aeon = value["context"]["universe"]
                            .as_str()
                            .unwrap_or_default()
                            .to_string();
                        self.propose(*chat, &registry, &aeon, &casting, Some(path.clone()));
                    }
                }
            }
        }
        let keep = self.state.seen.events.len().saturating_sub(200);
        self.state.seen.events.drain(..keep);
        // Answers given elsewhere: the window, the CLI, a timer.
        if self.live.is_none() && primed {
            let len = abraxas::conversation_len(&place);
            if len != self.state.seen.conversation {
                self.state.seen.conversation = len;
                let turns = abraxas::history(usize::MAX);
                let start = self.state.seen.turns.min(turns.len());
                if !follow.is_empty() {
                    for (user, text, _) in &turns[start..] {
                        if *user || text.trim().is_empty() {
                            continue;
                        }
                        let (said, choice) = match kaos_universe::abraxas::choice::split(text) {
                            Some((rest, choice)) => (rest, Some(choice)),
                            None => (text.clone(), None),
                        };
                        for chat in &follow {
                            self.say(*chat, &format!("**Abraxas** · elsewhere\n\n{said}"), None);
                            if let Some(choice) = &choice {
                                self.ask_choice(*chat, choice);
                            }
                        }
                    }
                }
                self.state.seen.turns = turns.len();
            }
        }
        if serde_json::to_string(&self.state.seen).unwrap_or_default() != before {
            let _ = self.save();
        }
    }
}

/// What a phone is shown for a casting: the Rebis itself, as Abraxas wrote
/// it, with the language for its code block — or, for a casting that carries
/// no source, the rites described one per line.
fn rebis_of(casting: &kaos_universe::ritual::Casting) -> (String, &'static str) {
    if casting.source.trim().is_empty() {
        (abraxas::rites_in_full(casting), "")
    } else {
        (casting.source.trim().to_string(), "lisp")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        api::Api,
        config::Config,
        runtime::{Payload, Snapshot, State},
    };
    use kaos_universe::{attention, root::Root};
    use std::sync::{atomic::AtomicBool, mpsc, Arc, Mutex};

    fn incoming(text: &str) -> Incoming {
        Incoming {
            user: 42,
            chat: 42,
            text: text.into(),
            callback: None,
            file: None,
        }
    }

    /// Send one command and take what it queued.
    fn ask(
        service: &mut Service,
        text: &str,
    ) -> Result<Vec<(String, Option<Value>, bool)>, String> {
        let (head, rest) = command::split_head(text);
        let input = incoming(text);
        assert!(
            service.command(42, 7, head, rest, &input)?,
            "{head} is answered here"
        );
        Ok(service
            .outbox
            .drain(..)
            .map(|out| match out.payload {
                Payload::Text { text, .. } => (text, out.keyboard, false),
                Payload::Photo { caption, .. } => (caption, out.keyboard, true),
                Payload::Document { name, .. } => (name, out.keyboard, false),
            })
            .collect())
    }

    /// Telegram sends the Rebis Abraxas wrote, not a description of it.
    #[test]
    fn a_casting_is_shown_as_its_rebis() {
        let casting = kaos_universe::ritual::Casting {
            source: "(charge \"Hub\" \"ship it\")\n".into(),
            universe: "origin".into(),
            god: String::new(),
            by: "abraxas".into(),
            at: 1,
            rites: Vec::new(),
            steps: Vec::new(),
        };
        assert_eq!(
            rebis_of(&casting),
            ("(charge \"Hub\" \"ship it\")".to_string(), "lisp")
        );
        let bare = kaos_universe::ritual::Casting {
            source: String::new(),
            ..casting
        };
        assert_eq!(
            rebis_of(&bare).1,
            "",
            "with no source, the rites are described"
        );
    }

    #[test]
    fn commands_answer_from_a_scratch_multiverse_without_a_network() {
        let dir = std::env::temp_dir().join(format!(
            "kaos-telegram-bot-{}-{}",
            std::process::id(),
            kaos_universe::stamp()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Root::Project(dir.clone()).scoped(|| {
            let config = Config {
                token: "123:abcdefghijklmnopqrstuvwxyz".into(),
                allowed_users: vec![42],
                workspace: dir.clone(),
                ..Config::default()
            };
            let (send, _) = mpsc::channel();
            let mut service = Service::new(&config, std::path::Path::new("kaos"), Api::new(&config.token), State::default(),
                dir.join("state.json"), Arc::new(Mutex::new(Snapshot::default())), Arc::new(AtomicBool::new(false)), send);
            service.chat(42);

            // Pictures on demand, from one typed line.
            let sent = ask(&mut service, "/pie title: Spend, Hub: 3, Shop: 5").unwrap();
            assert_eq!(sent.len(), 1);
            assert!(sent[0].2, "a photo");
            assert_eq!(sent[0].0, "Spend");
            assert!(ask(&mut service, "/flow nothing here").is_err());

            // Figures from scratch: JSON panels drawn as one photo; the bare
            // command teaches the grammar; a broken figure says why.
            let sent = ask(&mut service, r#"/viz {"title":"Week","columns":2,"panels":[{"type":"stats","items":[{"label":"Turns","value":12}]},{"type":"graph","edges":["A -> B"]}]}"#).unwrap();
            assert!(sent[0].2 && sent[0].0 == "Week", "{sent:?}");
            let guide = ask(&mut service, "/viz").unwrap();
            assert!(guide[0].0.contains("heatmap"));
            assert!(ask(&mut service, r#"/viz {"type":"nope"}"#).unwrap_err().contains("unknown type"));

            // Every picture of the multiverse draws, even an empty one.
            for command in ["/dashboard", "/map"] {
                let sent = ask(&mut service, command).unwrap();
                assert!(sent[0].2, "{command} sends a picture");
            }
            let roster = ask(&mut service, "/roster").unwrap();
            assert!(roster[0].0.contains("Pleroma"), "{}", roster[0].0);
            assert!(ask(&mut service, "/use no-such-aeon").is_err());

            // A question Abraxas asks with fixed answers arrives as buttons,
            // and a wrong number leaves it asked.
            let choice = kaos_universe::abraxas::choice::of(
                "```choice\nWhere should this go?\n- Imaginary plane: quick, nothing kept\n- Multiverse: a being keeps it\n```",
            )
            .unwrap();
            service.ask_choice(42, &choice);
            let asked = service.outbox.drain(..).next_back().expect("the question is sent");
            let Payload::Text { text, .. } = &asked.payload else { panic!() };
            assert!(text.contains("Where should this go?") && text.contains("nothing kept"), "{text}");
            let keys = asked.keyboard.expect("buttons");
            assert_eq!(keys["inline_keyboard"][0][0]["text"], "Imaginary plane");
            assert_eq!(keys["inline_keyboard"][1][0]["callback_data"], "/pick 2");
            assert!(ask(&mut service, "/pick 3").is_err());
            assert!(ask(&mut service, "/pick nope").is_err());
            assert_eq!(service.chat(42).choice, ["Where should this go? → Imaginary plane", "Where should this go? → Multiverse"]);

            // Help is set as HTML, with the menu on it.
            let help = ask(&mut service, "/help").unwrap();
            assert!(help.iter().any(|(text, _, _)| text.contains("<b>Abraxas</b>")));
            assert!(help.last().unwrap().1.is_some(), "the menu rides on the last part");

            // Auto-accept is the window's flag, not a bot setting.
            let place = Place::find("").unwrap();
            ask(&mut service, "/auto on").unwrap();
            assert!(abraxas::auto_accept(&place));
            ask(&mut service, "/auto off").unwrap();
            assert!(!abraxas::auto_accept(&place));

            // A proposed plan waits, shows its mystery, and is discarded.
            service.state.plans.push(Plan {
                id: "p1".into(), chat: 42, registry: place.registry.root.clone(),
                casting: json!({"source":"(fact \"a\" \"b\")","universe":"origin","god":"","by":"abraxas","at":1,"rites":[]}),
                describe: "1. a fact".into(), source: "(fact \"a\" \"b\")".into(), destructive: false, event: None,
            });
            let mystery = ask(&mut service, "/mystery").unwrap();
            assert!(mystery[0].0.contains("(fact &quot;a&quot; &quot;b&quot;)"), "{}", mystery[0].0);
            assert_eq!(mystery[0].1.as_ref().unwrap()["inline_keyboard"][0][0]["callback_data"], "/apply p1");
            let rites = ask(&mut service, "/rites").unwrap();
            assert!(rites[0].0.contains("1. a fact"), "{}", rites[0].0);
            ask(&mut service, "/discard p1").unwrap();
            assert!(service.state.plans.is_empty());

            // A long plan arrives whole: split across messages, or as a file
            // when it would take more than a few.
            let long: String = (0..400).map(|i| format!(" {i:>3}. charge Hub · {}\n", "x".repeat(60))).collect();
            for (lines, file) in [(120, false), (400, true)] {
                let text: String = long.lines().take(lines).map(|l| format!("{l}\n")).collect();
                service.state.plans.push(Plan {
                    id: "p2".into(), chat: 42, registry: place.registry.root.clone(),
                    casting: json!({"source":"","universe":"origin","god":"","by":"abraxas","at":1,"rites":[]}),
                    describe: text.clone(), source: String::new(), destructive: false, event: None,
                });
                let sent = ask(&mut service, "/rites").unwrap();
                let shown: String = sent.iter().map(|(t, ..)| t.as_str()).collect();
                if file {
                    assert!(sent.iter().any(|(name, ..)| name == "rites-p2.txt"), "the whole plan is attached");
                } else {
                    assert!(sent.len() > 1 && shown.contains(&format!("{:>3}.", lines - 1)), "every line is shown");
                }
                assert!(sent.iter().all(|(t, ..)| t.encode_utf16().count() < 4096));
                assert!(sent.last().unwrap().1.is_some(), "Apply rides on the last part");
                ask(&mut service, "/discard p2").unwrap();
            }
            assert!(ask(&mut service, "/apply").is_err(), "nothing left to apply");

            // The inbox: alerts arrive once per revision, with Reply and Done.
            service.watch();
            assert!(service.outbox.is_empty(), "what was waiting at start is not re-announced");
            let item = attention::post(&place.catalogue, "release", attention::InputRequest {
                kind: "question", title: "Choose release target", message: "Which target?",
                priority: attention::Priority::High, reason: "Only you can choose.",
            }, Value::Null).unwrap();
            service.next_watch = Instant::now();
            service.watch();
            let alert = service.outbox.pop_front().expect("an inbox alert");
            let Payload::Text { text, .. } = &alert.payload else { panic!() };
            assert!(text.contains("Choose release target") && text.contains("High"), "{text}");
            assert_eq!(alert.keyboard.unwrap()["inline_keyboard"][0][1]["callback_data"], format!("/done {}", item.id));
            service.next_watch = Instant::now();
            service.watch();
            assert!(service.outbox.is_empty(), "announced once");
            ask(&mut service, &format!("/reply {}", item.id)).unwrap();
            assert_eq!(service.state.chats[&42].replying.as_deref(), Some(item.id.as_str()));
            ask(&mut service, "/cancel_reply").unwrap();
            ask(&mut service, &format!("/done {}", item.id)).unwrap();
            assert!(abraxas::needs_you(&place).is_empty());

            // An imaginary plane: entered, read as its own Pleroma, and gone
            // without a trace on /wake.
            let opened = ask(&mut service, "/imagine").unwrap();
            assert!(opened[0].0.contains("Imaginary plane"), "{}", opened[0].0);
            let plane = service.plane(42).expect("the chat is in a plane");
            assert!(service.place(42).unwrap().registry.root.starts_with(&plane.dir), "reads come from the plane");
            assert!(ask(&mut service, "/status").unwrap()[0].0.contains("imaginary"));
            assert!(ask(&mut service, "/map").unwrap()[0].2, "the plane draws like any Pleroma");
            assert!(ask(&mut service, "/planes").unwrap()[0].0.contains("you are here"));
            ask(&mut service, "/wake").unwrap();
            assert!(!plane.dir.exists() && service.plane(42).is_none());
            assert!(service.place(42).unwrap().registry.root.starts_with(&dir), "back in the real one");

            // Messages written mid-turn wait their turn; /queue shows them,
            // /unqueue drops the last, /steer with nothing queued says so.
            assert!(ask(&mut service, "/steer").is_err());
            service.queued.push_back((42, "first".into()));
            service.queued.push_back((42, "second".into()));
            let listed = ask(&mut service, "/queue").unwrap();
            assert!(listed[0].0.contains("1. first") && listed[0].0.contains("2. second"), "{}", listed[0].0);
            ask(&mut service, "/unqueue").unwrap();
            assert_eq!(service.queued.iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>(), ["first"]);
            service.queued.clear();

            // Toggles persist with the chat.
            ask(&mut service, "/follow on").unwrap();
            ask(&mut service, "/notify off").unwrap();
            let saved = State::load(&dir.join("state.json")).unwrap();
            assert!(saved.chats[&42].follow && !saved.chats[&42].notify);
        });
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn small_helpers_read_as_people_write() {
        assert_eq!(short_clock(Duration::from_secs(75)), "1:15");
        assert_eq!(short_clock(Duration::from_secs(3725)), "1:02:05");
        assert_eq!(toggle("", true), Ok(false));
        assert_eq!(toggle("on", false), Ok(true));
        assert!(toggle("maybe", false).is_err());
        assert_eq!(cut("abcdef", 3), "abc…");
        let text = format!("{}\n{}\n", "<".repeat(1000), "a".repeat(9000));
        let pieces = parts(&text);
        assert_eq!(pieces.concat(), text, "nothing is lost");
        assert!(pieces
            .iter()
            .all(|p| markup::escape(p).encode_utf16().count() <= PART));
        let keys = buttons(&[&[("Apply", "/apply p1".into())]]);
        assert_eq!(keys["inline_keyboard"][0][0]["callback_data"], "/apply p1");
    }

    /// A real Abraxas turn through the worker the window uses, collected by
    /// the bot's own pump: `KAOS_TELEGRAM_E2E_BIN=target/debug/kaos cargo test
    /// -p kaos-telegram -- --ignored live_turn`. Runs in a scratch Pleroma
    /// with the simulated model, so no store and no key are touched.
    #[test]
    #[ignore]
    fn live_turn_reaches_the_chat_through_the_worker() {
        let bin = std::path::PathBuf::from(
            std::env::var("KAOS_TELEGRAM_E2E_BIN").expect("KAOS_TELEGRAM_E2E_BIN"),
        )
        .canonicalize()
        .unwrap();
        let dir = std::env::temp_dir().join(format!(
            "kaos-telegram-live-{}-{}",
            std::process::id(),
            kaos_universe::stamp()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Root::Project(dir.clone()).scoped(|| {
            let config = Config {
                token: "123:abcdefghijklmnopqrstuvwxyz".into(),
                allowed_users: vec![42],
                workspace: dir.clone(),
                model: std::env::var("KAOS_TELEGRAM_E2E_MODEL").unwrap_or_else(|_| "sim".into()),
                ..Config::default()
            };
            let (send, _) = mpsc::channel();
            let mut service = Service::new(
                &config,
                &bin,
                Api::new(&config.token),
                State::default(),
                dir.join("state.json"),
                Arc::new(Mutex::new(Snapshot::default())),
                Arc::new(AtomicBool::new(false)),
                send,
            );
            let chat = service.chat(42);
            let place = Place::find("").unwrap();
            let request = std::env::var("KAOS_TELEGRAM_E2E_REQUEST")
                .unwrap_or_else(|_| "Hello from Telegram. What is in this multiverse?".into());
            let turn =
                abraxas::start(&place, &request, &chat.model, &chat.workspace, &bin).unwrap();
            service.live = Some(Live {
                chat: 42,
                turn,
                status_message: None,
                started: Instant::now(),
                steps: 0,
                status: kaos_agent::progress::Status::default(),
                line: String::new(),
                thought: String::new(),
                shown: String::new(),
                next_edit: Instant::now() + Duration::from_secs(3600),
                next_action: Instant::now() + Duration::from_secs(3600),
                trace: Vec::new(),
            });
            let deadline = Instant::now() + Duration::from_secs(300);
            while service.live.is_some() && Instant::now() < deadline {
                service.pump();
                std::thread::sleep(Duration::from_millis(50));
            }
            assert!(service.live.is_none(), "the turn finished");
            let mut photos = 0;
            let said: Vec<String> = service
                .outbox
                .drain(..)
                .filter_map(|out| match out.payload {
                    Payload::Text { text, .. } => Some(text),
                    Payload::Photo { png, caption } => {
                        photos += 1;
                        if let Ok(shots) = std::env::var("KAOS_TELEGRAM_SHOTS") {
                            let _ = std::fs::write(format!("{shots}/live-{photos}.png"), png);
                        }
                        eprintln!("photo: {caption}");
                        None
                    }
                    _ => None,
                })
                .collect();
            eprintln!("{said:#?}\ntrace: {:?}", service.traces.get(&42));
            assert!(!said.is_empty(), "Abraxas answered in the chat");
            assert!(
                !said[0].starts_with("Abraxas: "),
                "an answer, not an error: {said:?}"
            );
            // The turn is the shared conversation's, as on Home.
            let history = abraxas::history(4);
            assert!(
                history
                    .iter()
                    .any(|(user, text, _)| *user && text.contains("from Telegram")),
                "{history:?}"
            );
            let pictures = said.len();
            eprintln!("{pictures} text part(s)");
        });
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A window's turn holds the lock: a Telegram turn waits in line, says
    /// so in its status, and runs when the lock is free — never "busy".
    /// `KAOS_TELEGRAM_E2E_BIN=$PWD/target/debug/kaos cargo test -p
    /// kaos-telegram -- --ignored waits_behind`.
    #[test]
    #[ignore]
    fn a_turn_waits_behind_a_window_turn_instead_of_failing() {
        let bin = std::path::PathBuf::from(
            std::env::var("KAOS_TELEGRAM_E2E_BIN").expect("KAOS_TELEGRAM_E2E_BIN"),
        );
        let dir = std::env::temp_dir().join(format!(
            "kaos-telegram-queue-{}-{}",
            std::process::id(),
            kaos_universe::stamp()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Root::Project(dir.clone()).scoped(|| {
            let place = Place::find("").unwrap();
            let window = kaos_universe::abraxas::schedule::turn_lock(&place.sessions).unwrap();
            let turn =
                abraxas::start(&place, "Hello while the window works", "sim", &dir, &bin).unwrap();
            let mut status = kaos_agent::progress::Status::default();
            let mut waited = false;
            let started = Instant::now();
            while started.elapsed() < Duration::from_secs(4) {
                for event in turn.progress.try_iter() {
                    waited |= event["step"]
                        .as_str()
                        .is_some_and(|s| s.contains("Waiting for the current Abraxas turn"));
                    abraxas::follow(&mut status, &event);
                }
                assert!(
                    turn.done.try_recv().is_err(),
                    "it must wait, not fail, while the window's turn runs"
                );
                std::thread::sleep(Duration::from_millis(50));
            }
            assert!(waited, "the status says it is waiting");
            drop(window);
            let outcome = turn.done.recv_timeout(Duration::from_secs(120)).unwrap();
            let text = match outcome {
                Ok(vision) => vision.speech,
                Err(error) => error,
            };
            assert!(!text.contains("already has an active turn"), "{text}");
            assert!(abraxas::history(2)
                .iter()
                .any(|(user, t, _)| *user && t.contains("while the window works")));
        });
        std::fs::remove_dir_all(dir).unwrap();
    }
}
