//! The fullscreen app — a ratatui terminal UI for the Pact.
//!
//! A scrollable transcript, an input line with arrow-key history, a status bar, and
//! the green Chaos Star on the splash. Commands are executed by re-invoking the `kaos`
//! binary in one-shot mode as a **subprocess**, whose themed ANSI output is streamed
//! back through a pipe and rendered into the transcript with `ansi-to-tui`. That way
//! ratatui owns the screen (the subprocess writes to a pipe, never the terminal), and
//! long/agent commands stream live. The model is passed down via `KAOS_MODEL`.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::io::{self, BufReader, Read, Write};
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use ansi_to_tui::IntoText;
#[cfg(not(test))]
use base64::Engine;
use crossterm::event::EnableMouseCapture;
use crossterm::event::{
    self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, Event, KeyCode,
    KeyEventKind, KeyModifiers, KeyboardEnhancementFlags, MouseButton, MouseEventKind,
    PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::execute;
use ratatui::buffer::Buffer;
use ratatui::layout::{Alignment, Constraint, Layout, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, Borders, Clear, Paragraph, Wrap};
use ratatui::{DefaultTerminal, Frame};

use kaos_core::chat::STOPPED_MARK;
use kaos_core::retained::RetainedLog;

use crate::rebis_workspace::{
    self, handle_edit_key, EditKey, EditModifiers, Highlight, Mode as RebisMode, RunRequest,
    RunScope, Visualization, Workspace as RebisWorkspace, WorkspaceAction, WorkspaceEvent,
};
use crate::theme;

// The terminal palette follows the configured mode (`/theme dark|light`).
// Black or white page and grey structure; green for done and red for failure are
// the only hues, until the game earns a colour — see `kaos_core::theme`.
fn tone(rgb: (u8, u8, u8)) -> Color {
    Color::Rgb(rgb.0, rgb.1, rgb.2)
}
fn c_ink() -> Color {
    tone(crate::theme::current().ink)
}
#[allow(non_snake_case)]
fn C_PRIMARY() -> Color {
    tone(crate::theme::current().accent)
}
/// Frames, dividers, and hairlines. The dim grey — quieter than any text, so a
/// screen of framed panes reads as panes with words in them rather than as a
/// grid.
#[allow(non_snake_case)]
fn C_OX() -> Color {
    tone(crate::theme::current().rule)
}
/// Headings and pane titles. Silver: a second class of emphasis that is still
/// text, so a title does not have to borrow one of the three state colours to
/// stand out from the body under it.
#[allow(non_snake_case)]
fn C_SILVER() -> Color {
    tone(crate::theme::current().mid)
}
#[allow(non_snake_case)]
fn C_ASH() -> Color {
    tone(crate::theme::current().faint)
}
#[allow(non_snake_case)]
fn C_BONE() -> Color {
    tone(crate::theme::current().ink)
}
// Semantic RGB carries state; quiet structure still separates by brightness
// through the `mid` and `faint` tones.
/// The page the whole app is drawn on.
fn c_ground() -> Color {
    tone(crate::theme::current().ground)
}
#[allow(non_snake_case)]
fn C_ACCENT() -> Color {
    tone(crate::theme::current().accent)
}
/// Rebis symbols — the language's own words, in the ink.
#[allow(non_snake_case)]
fn C_SYMBOL() -> Color {
    tone(crate::theme::current().accent)
}
#[allow(non_snake_case)]
fn C_SECONDARY() -> Color {
    tone(crate::theme::current().secondary)
}
#[allow(non_snake_case)]
fn C_DANGER() -> Color {
    tone(crate::theme::current().danger)
}
/// A finished run uses success green.
#[allow(non_snake_case)]
fn C_DONE() -> Color {
    tone(crate::theme::current().success)
}
/// Internal marker distinguishing a literal chat intent from `/code`'s CLI
/// grammar (`[dir] [xK] task -- gate`). It is consumed before spawning.
const RAW_CHAT_TASK_ARG: &str = "__kaos_raw_chat_task__";
const RAW_CHAT_TASK_ENV: &str = "KAOS_RAW_CHAT_TASK_STDIN";

#[derive(Clone, Debug, Eq, PartialEq)]
struct CommandSpec {
    display: Cow<'static, str>,
    insert: Cow<'static, str>,
}

const fn command(display: &'static str, insert: &'static str) -> CommandSpec {
    CommandSpec {
        display: Cow::Borrowed(display),
        insert: Cow::Borrowed(insert),
    }
}

fn owned_command(display: String, insert: String) -> CommandSpec {
    CommandSpec {
        display: Cow::Owned(display),
        insert: Cow::Owned(insert),
    }
}

const MAIN_SLASH_COMMANDS: &[CommandSpec] = &[
    command("rebis [FILE]", "rebis "),
    command("runs", "runs"),
    command("watch [latest|PID|PATH]", "watch "),
    command("chat run [ID] [QUESTION]", "chat run "),
    command("btw [QUESTION]", "btw "),
    command("auth", "auth"),
    command("auth openrouter", "auth openrouter "),
    command("auth anthropic", "auth anthropic "),
    command("auth openai", "auth openai "),
    // Search providers use the same credential store as the model providers.
    command("auth brave", "auth brave "),
    command("auth serper", "auth serper "),
    command("auth tavily", "auth tavily "),
    command("auth forget", "auth forget "),
    command("config", "config"),
    command("config restore", "config restore"),
    // Genesis: a program that writes a program, with you in the loop. It seeds
    // the buffer and runs as chat, because every step of it is a question —
    // what to build, what is wrong with the draft, whether to run it.
    command("genesis", "genesis"),
    command("sigils [QUERY]", "sigils "),
    command("code [PATH] [INTENT]", "code "),
    command("cast [INTENT]", "cast "),
    command("attach [FILE]", "attach "),
    command("cd [DIR]", "cd "),
    command("model [MODEL]", "model "),
    // Every level, listed. `Think::from_command` has always accepted the
    // named efforts; only the completion table said `[on|off]`, so the one
    // surface that tells a reader what exists advertised two of six. Reasoning
    // and the answer share ONE budget, which makes the middle of this ladder
    // the useful part rather than a refinement.
    command("think [off|on|low|medium|high|max]", "think "),
    command("think off", "think off"),
    command("think on", "think on"),
    command("think low", "think low"),
    command("think medium", "think medium"),
    command("think high", "think high"),
    command("think max", "think max"),
    command("chaos [on|off]", "chaos"),
    command("depth [escalate|panel|full|adaptive|generative]", "depth "),
    command("attempts [N]", "attempts "),
    command("auto [on|off]", "auto"),
    // Every verb its own entry, so the palette shows what can be done.
    command("processes", "processes"),
    command("processes pause [id]", "processes pause "),
    command("processes resume [id]", "processes resume "),
    command("processes input [id] [port] [value]", "processes input "),
    command("processes stop [id]", "processes stop "),
    command("processes log [id]", "processes log "),
    command("processes forget [id]", "processes forget "),
    command("processes reap", "processes reap"),
    command("background", "background"),
    #[cfg(feature = "browser")]
    command(
        "browser [watch|headless|install|uninstall|status]",
        "browser",
    ),
    command("mouse [on|off]", "mouse"),
    command("panel", "panel"),
    command("panel toggle", "panel toggle"),
    command("panel hide", "panel hide"),
    command("panel show", "panel show"),
    command("new", "new"),
    command("clear", "clear"),
    command("sessions", "sessions"),
    command("resume [N|id]", "resume "),
    command("forget-session [N|id]", "forget-session "),
    command("theme dark", "theme dark"),
    command("theme light", "theme light"),
    command("help", "help"),
    command("quit", "quit"),
];
const REBIS_SLASH_COMMANDS: &[CommandSpec] = &[
    command("chat", "chat"),
    // Genesis: a program that writes a program, with you in the loop. It seeds
    // the buffer and runs as chat, because every step of it is a question —
    // what to build, what is wrong with the draft, whether to run it.
    command("genesis", "genesis"),
    command("chat run [ID] [QUESTION]", "chat run "),
    command("btw [QUESTION]", "btw "),
    command("config", "config"),
    command("config restore", "config restore"),
    command("model [MODEL]", "model "),
    // Every level, listed. `Think::from_command` has always accepted the
    // named efforts; only the completion table said `[on|off]`, so the one
    // surface that tells a reader what exists advertised two of six. Reasoning
    // and the answer share ONE budget, which makes the middle of this ladder
    // the useful part rather than a refinement.
    command("think [off|on|low|medium|high|max]", "think "),
    command("think off", "think off"),
    command("think on", "think on"),
    command("think low", "think low"),
    command("think medium", "think medium"),
    command("think high", "think high"),
    command("think max", "think max"),
    command("chaos", "chaos"),
    command("depth [escalate|panel|full|adaptive|generative]", "depth "),
    command("attempts [N]", "attempts "),
    command("auto", "auto"),
    command("pleroma", "pleroma"),
    command("pleroma gods", "pleroma gods"),
    command("pleroma laws", "pleroma laws"),
    command("pleroma memory", "pleroma memory"),
    command("pleroma rituals", "pleroma rituals"),
    command("pleroma imaginary", "pleroma imaginary"),
    command("pleroma imaginary plan [ID]", "pleroma imaginary plan "),
    command(
        "pleroma imaginary add [RITUAL] [TEXT]",
        "pleroma imaginary add ",
    ),
    command(
        "pleroma imaginary edit [ID] [TEXT]",
        "pleroma imaginary edit ",
    ),
    command(
        "pleroma imaginary realize [ID]",
        "pleroma imaginary realize ",
    ),
    command("pleroma imaginary forget [ID]", "pleroma imaginary forget "),
    command("pleroma show [GOD]", "pleroma show "),
    command("pleroma plan [RITUAL]", "pleroma plan "),
    command("pleroma cast [RITUAL]", "pleroma cast "),
    command("pleroma new [NAME]", "pleroma new "),
    command("pleroma use [NAME]", "pleroma use "),
    command("pleroma bond [A] [B]", "pleroma bond "),
    command("pleroma decree [NAME] [TEXT]", "pleroma decree "),
    command("pleroma remember [S] [V] [O]", "pleroma remember "),
    command("pleroma recall [QUERY]", "pleroma recall "),
    command("pleroma run", "pleroma run"),
    command("pleroma hosts", "pleroma hosts"),
    command("pleroma stop", "pleroma stop"),
    command("pleroma guide", "pleroma guide"),
    command("universe", "universe"),
    command("universe help", "universe help"),
    command("abraxas [WHAT SHOULD BE TRUE]", "abraxas "),
    command("processes", "processes"),
    command("processes pause [id]", "processes pause "),
    command("processes resume [id]", "processes resume "),
    command("processes input [id] [port] [value]", "processes input "),
    command("processes stop [id]", "processes stop "),
    command("processes log [id]", "processes log "),
    command("processes forget [id]", "processes forget "),
    command("processes reap", "processes reap"),
    command("background", "background"),
    #[cfg(feature = "browser")]
    command("browser", "browser"),
    command("chaos on", "chaos on"),
    command("chaos off", "chaos off"),
    command("auto on", "auto on"),
    command("auto off", "auto off"),
    command("mouse [on|off]", "mouse"),
    command("new", "new"),
    command("clear", "clear"),
    command("quit", "quit"),
    command("run", "run"),
    command("run parallel", "run parallel"),
    // Run the program inside a live chat instead of headless. Every `&` in it
    // is a question for a person, and a headless run can only block in its
    // input seam waiting for one — which is right for a supervised job and
    // wrong for anything where answering IS the work.
    command("run chat", "run chat"),
    command("run block chat", "run block chat"),
    // Off unless asked for, every time. A command naming sudo is otherwise
    // refused with a reason rather than run.
    command("run sudo", "run sudo"),
    command("run --think", "run --think"),
    command("run --no-think", "run --no-think"),
    command("run parallel --think", "run parallel --think"),
    command("run parallel --no-think", "run parallel --no-think"),
    command("run block", "run block"),
    command("run block parallel", "run block parallel"),
    command("run block --think", "run block --think"),
    command("run block --no-think", "run block --no-think"),
    command("run block parallel --think", "run block parallel --think"),
    command(
        "run block parallel --no-think",
        "run block parallel --no-think",
    ),
    command("runs", "runs"),
    command("watch [latest|PID|PATH]", "watch "),
    command("save [FILE]", "save "),
    command("vim on", "vim on"),
    command("vim off", "vim off"),
    command("vim toggle", "vim toggle"),
    command("vim always", "vim always"),
    command("vim never", "vim never"),
    command("output", "output"),
    command("output copy", "output copy"),
    command("output write [FILE]", "output write "),
    command("mandala", "mandala"),
    command("visual", "visual"),
    command("visual open", "visual open"),
    command("theme dark", "theme dark"),
    command("theme light", "theme light"),
    command("sessions", "sessions"),
    command("resume [N|id]", "resume "),
    command("forget-session [N|id]", "forget-session "),
    command("tree", "tree"),
    command("graph", "graph"),
    command("dream", "dream"),
    command("dream forget [N|all]", "dream forget "),
    command("music", "music"),
    command("music play", "music play"),
    command("music stop", "music stop"),
    command("music export [FILE]", "music export "),
    command("music root [HZ]", "music root "),
    command("music pace [SECONDS]", "music pace "),
    command("music partials [1-6]", "music partials "),
    command("music octaves [1-6]", "music octaves "),
    command("music timbre [sine|triangle|saw|square]", "music timbre "),
    command("source", "source"),
    command("panel", "panel"),
    command("panel toggle", "panel toggle"),
    command("panel hide", "panel hide"),
    command("panel show", "panel show"),
    command("format", "format"),
    command("format!", "format!"),
    command("search [TEXT]", "search "),
    command("sigils [QUERY]", "sigils "),
    command("sigil chat", "sigil chat"),
    command("sigil save [NAME]", "sigil save "),
    command("sigil open [NAME|temp:N]", "sigil open "),
    command("record [FILE]", "record "),
    command("help", "help"),
];

const HOST_SLASH_COMMANDS: &[CommandSpec] = &[
    command("sessions [list|show|export|delete]", "sessions "),
    command("collection [status|update]", "collection "),
    command("models [QUERY]", "models "),
    command("web [help|read|crawl|search]", "web "),
    #[cfg(feature = "telegram")]
    command("telegram [visual|status]", "telegram "),
];

fn completions(query: &str, catalog: &'static [CommandSpec]) -> Vec<CommandSpec> {
    let query = query.trim_start_matches('/').to_ascii_lowercase();
    catalog
        .iter()
        .filter(|command| {
            command.insert.starts_with(&query)
                || (command.insert.ends_with(' ') && query.starts_with(command.insert.as_ref()))
        })
        .cloned()
        .collect()
}

fn model_completions_from(query: &str, catalogue: &[String]) -> Vec<CommandSpec> {
    // The catalogue and the predicate both come from the shared model catalogue,
    // so `/model` and the visual Settings picker offer exactly the same minds for
    // the same query — fetched, ranked, cheapest and reachable first.
    let typed = query
        .trim_start_matches('/')
        .strip_prefix("model")
        .unwrap_or("")
        .trim_start();
    crate::provider::completing_models(typed, &catalogue)
        .into_iter()
        .map(|model| {
            let insert = format!("model {model}");
            owned_command(insert.clone(), insert)
        })
        .collect()
}

fn model_completions(query: &str) -> Vec<CommandSpec> {
    // Ranked against what the person typed, so the closest mind is offered
    // first rather than whichever happened to sort first.
    let typed = query
        .trim_start_matches('/')
        .strip_prefix("model")
        .unwrap_or("")
        .trim_start();
    let catalogue = kaos_agent::catalogue::picker_choices(typed, None);
    model_completions_from(query, &catalogue)
}

fn main_completions(query: &str) -> Vec<CommandSpec> {
    let normalized = query.trim_start_matches('/').to_ascii_lowercase();
    if normalized.starts_with("model ") {
        model_completions(query)
    } else {
        completions(query, MAIN_SLASH_COMMANDS)
            .into_iter()
            .chain(completions(query, HOST_SLASH_COMMANDS))
            .collect()
    }
}

fn rebis_completions(query: &str) -> Vec<CommandSpec> {
    let normalized = query.trim_start_matches('/').to_ascii_lowercase();
    if normalized.starts_with("model ") {
        model_completions(query)
    } else {
        completions(query, REBIS_SLASH_COMMANDS)
            .into_iter()
            .chain(completions(query, HOST_SLASH_COMMANDS))
            .collect()
    }
}

fn missing_command_argument(query: &str, command: &CommandSpec) -> bool {
    let query = query.trim_start_matches('/');
    command.display.contains('<')
        && command.insert.ends_with(' ')
        && query.trim_end() == command.insert.trim_end()
}

fn primary_bold() -> Style {
    Style::new().fg(C_PRIMARY()).add_modifier(Modifier::BOLD)
}

/// Render a status line while reserving the right edge for the selected model.
/// Returning the status rectangle lets command-mode cursor placement stay out
/// of the model badge.
fn render_footer_with_model(f: &mut Frame, area: Rect, status: Line<'_>, model: &str) -> Rect {
    let badge = format!(" MODEL {model} ");
    let badge_width = (badge.chars().count() as u16).min(area.width);
    let areas =
        Layout::horizontal([Constraint::Min(0), Constraint::Length(badge_width)]).split(area);
    f.render_widget(Paragraph::new(status), areas[0]);
    f.render_widget(
        Paragraph::new(Span::styled(
            badge,
            Style::new()
                .fg(c_ground())
                .bg(C_ACCENT())
                .add_modifier(Modifier::BOLD),
        ))
        .alignment(Alignment::Right),
        areas[1],
    );
    areas[0]
}

/// The working indicator: the star turning, advanced by wall-clock so it moves
/// at one speed regardless of how often the UI redraws.
///
/// See [`kaos_core::star`] for why it is the star and not a rotating dot.
fn spin_frame(elapsed: Duration) -> String {
    kaos_core::star::at(elapsed)
}

/// Strip ANSI escape sequences so streamed, coloured output can be shown as plain
/// text in the one-line status bar.
/// Whether a panel line is a drawn wave rather than text.
///
/// Braille is only ever emitted by the sound projection, so the whole test is
/// "is this line made of braille" — no marker to keep in step with the
/// producer, and nothing else in the app can accidentally claim the style.
fn is_braille(line: &str) -> bool {
    !line.is_empty() && line.chars().all(|c| ('\u{2800}'..='\u{28ff}').contains(&c))
}

/// Clear an overlay's area and repaint it with the palette's ground.
///
/// `Clear` resets cells to the *terminal's* default background, so on its own
/// it punches a dark hole through a light theme (and a light hole through a
/// dark one). Every overlay therefore restores the ground it sits on, which is
/// what keeps the configured mode — not the surrounding terminal — in charge of
/// how the app looks.
fn clear_to_ground(f: &mut Frame, area: Rect) {
    f.render_widget(Clear, area);
    f.render_widget(
        Block::default().style(Style::new().bg(c_ground()).fg(c_ink())),
        area,
    );
}

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for n in chars.by_ref() {
                    if n.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// The narration text itself, with the leading `say` tag word dropped.
///
/// A narration line arrives already wrapped in the fold protocol's own SAY
/// marker (`crate::fold::Marker::Loud`), which is what every reader here
/// uses to recognise it — the `say` word inside the text is there only for
/// plain, unmarked output with no protocol to carry the distinction. Once
/// `Marker::Loud` has already said what this is, showing that word again
/// is noise in front of the sentence a reader is meant to actually read.
fn narration_body(text: &str) -> String {
    let trimmed = text.trim_start();
    let body = match trimmed.strip_prefix("say") {
        Some(rest) if rest.starts_with(char::is_whitespace) => rest.trim_start(),
        _ => trimmed,
    };
    if let Some((label, detail)) = kaos_agent::progress::activity_badge(body) {
        let mark = if label.starts_with("Step ") { "▶" } else { "◆" };
        return format!("{mark} {label}  {detail}");
    }
    if let Some(percent) = kaos_agent::progress::reduction_percent(body) {
        let filled = (usize::from(percent) + 5) / 10;
        return format!("{}{} {body}", "█".repeat(filled), "░".repeat(10 - filled));
    }
    body.to_string()
}

/// Inline Markdown inside one line: strong, code, emphasis.
///
/// Deliberately smaller than a Markdown parser, and deliberately conservative
/// about where a marker counts. `**` and a backtick are unambiguous; a single
/// `*` is only opened when the character after it is not a space, because an
/// unpaired asterisk in prose is far more common than emphasis and a renderer
/// that guesses wrong swallows the rest of the line. `_` is not a marker at
/// all here: this is a terminal showing an agent's answers, where
/// `snake_case` and `__init__` appear constantly and italics almost never.
fn markdown_spans(text: &str, base: Style) -> Vec<Span<'static>> {
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut plain = String::new();
    let mut rest = text;
    while !rest.is_empty() {
        let found = [("**", 0u8), ("`", 1), ("*", 2)]
            .iter()
            .find_map(|(mark, kind)| {
                let after = rest.strip_prefix(mark)?;
                if *kind == 2 && after.starts_with(char::is_whitespace) {
                    return None;
                }
                let end = after.find(mark).filter(|at| *at > 0)?;
                Some((*kind, after[..end].to_string(), mark.len() * 2 + end))
            });
        match found {
            Some((kind, content, width)) => {
                if !plain.is_empty() {
                    spans.push(Span::styled(std::mem::take(&mut plain), base));
                }
                let style = match kind {
                    0 => base.add_modifier(Modifier::BOLD).fg(C_BONE()),
                    1 => base.fg(C_SECONDARY()),
                    _ => base.add_modifier(Modifier::ITALIC),
                };
                spans.push(Span::styled(content, style));
                rest = &rest[width..];
            }
            None => {
                let character = rest.chars().next().unwrap_or_default();
                plain.push(character);
                rest = &rest[character.len_utf8()..];
            }
        }
    }
    if !plain.is_empty() {
        spans.push(Span::styled(plain, base));
    }
    if spans.is_empty() {
        spans.push(Span::styled(String::new(), base));
    }
    spans
}

/// One line of an answer, rendered as the Markdown a model actually wrote.
///
/// Every surface that shows a chat turn renders Markdown — the visual pane
/// through `god::render`, the Telegram bridge through its own formatter — and
/// the terminal was the one that did not: a heading arrived with its hashes, a
/// list with its dashes, `**the point**` with its asterisks. The harness now
/// asks for Markdown explicitly (`kaos_core::chaos::ANSWER`), so this is the
/// end of that contract the terminal is responsible for.
///
/// `in_fence` suspends all of it: inside a fenced block the text is source,
/// where `- x` is a diff line and `*ptr` is a dereference, and styling either
/// as prose is worse than styling neither.
fn markdown_line(line: &str, in_fence: bool) -> Line<'static> {
    let body = line.trim_end();
    let trimmed = body.trim_start();
    if in_fence || trimmed.starts_with("```") {
        // The source itself, and the fences around it, kept literal and set
        // apart by tone alone — the terminal is monospace throughout, so a
        // code block cannot announce itself with a face the way it does in the
        // visual pane.
        return Line::from(Span::styled(
            format!("  {body}"),
            Style::new().fg(C_SECONDARY()),
        ));
    }
    if matches!(trimmed, "---" | "***" | "___") {
        return Line::from(Span::styled(
            "\u{2500}".repeat(48),
            Style::new().fg(C_ASH()),
        ));
    }
    let hashes = trimmed.bytes().take_while(|byte| *byte == b'#').count();
    if (1..=6).contains(&hashes) && trimmed.as_bytes().get(hashes) == Some(&b' ') {
        let heading = trimmed[hashes + 1..].trim();
        return Line::from(Span::styled(
            heading.to_string(),
            Style::new()
                .fg(C_ACCENT())
                .add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
        ));
    }
    let base = Style::new().fg(C_BONE());
    if let Some(item) = trimmed
        .strip_prefix("- ")
        .or_else(|| trimmed.strip_prefix("* "))
        .or_else(|| trimmed.strip_prefix("+ "))
    {
        // The original indentation decides the depth, so a nested list still
        // reads as one.
        let indent = body.len() - trimmed.len();
        let mut spans = vec![Span::styled(
            format!("{}\u{2022} ", " ".repeat(indent + 2)),
            Style::new().fg(C_SECONDARY()),
        )];
        spans.extend(markdown_spans(item, base));
        return Line::from(spans);
    }
    if let Some(at) = trimmed
        .find(". ")
        .filter(|at| *at > 0 && trimmed[..*at].bytes().all(|byte| byte.is_ascii_digit()))
    {
        let indent = body.len() - trimmed.len();
        let mut spans = vec![Span::styled(
            format!("{}{}. ", " ".repeat(indent + 2), &trimmed[..at]),
            Style::new().fg(C_SECONDARY()),
        )];
        spans.extend(markdown_spans(trimmed[at + 2..].trim_start(), base));
        return Line::from(spans);
    }
    if let Some(quote) = trimmed.strip_prefix("> ") {
        let mut spans = vec![Span::styled(
            "  \u{2502} ".to_string(),
            Style::new().fg(C_SECONDARY()),
        )];
        spans.extend(markdown_spans(quote, Style::new().fg(C_ASH())));
        return Line::from(spans);
    }
    Line::from(markdown_spans(body, base))
}

/// The protocol tag a streamed line leads with, if it leads with one.
///
/// A child writes two kinds of line into the same stream: the machine-readable
/// record of what it did (`step     working · read src/tui.rs`) and the
/// answer it produced. Only the second is prose, and only the second is read
/// as Markdown, so something has to tell them apart.
///
/// Wider than [`stream_tone`]'s own match, which is the reason this is a
/// separate list rather than "does it have a colour": `step` and `say` carry
/// no semantic tone — they are painted by the renderers that own them — but
/// they are emphatically protocol, and a reading that asked only about colour
/// took every step line for a paragraph of the answer.
fn protocol_tag(line: &str) -> Option<&str> {
    const TAGS: &[&str] = &[
        "answer",
        "awaiting",
        "budget",
        "cancelled",
        "chat",
        "complete",
        "denied",
        "diagnostic",
        "directive",
        "error",
        "event",
        "failed",
        "firing",
        "input",
        "model",
        "note",
        "paused",
        "permission",
        "prompt",
        "received",
        "refused",
        "reply",
        "resumed",
        "result",
        "say",
        "score",
        "started",
        "step",
    ];
    let content = line.trim_start();
    let tag = content
        .find(char::is_whitespace)
        .map_or(content, |at| &content[..at]);
    TAGS.contains(&tag).then_some(tag)
}

/// Semantic colour for the machine-readable prefix used by retained run
/// streams. Plain model prose has no role and keeps the normal ink.
fn stream_tone(line: &str) -> Option<Color> {
    let content = line.trim_start();
    let boundary = content.find(char::is_whitespace);
    let (tag, body) = boundary.map_or((content, ""), |at| {
        (&content[..at], content[at..].trim_start())
    });
    let body = body.to_ascii_lowercase();
    if ["failed", "error", "cancelled", "refused", "denied"]
        .iter()
        .any(|word| body.starts_with(word))
    {
        return Some(C_DANGER());
    }
    match tag {
        "event" | "prompt" | "model" | "chat" | "firing" | "directive" => Some(C_SECONDARY()),
        "complete" => Some(C_DONE()),
        "answer" | "result" | "received" | "reply" | "score" | "started" | "resumed" | "input"
        | "awaiting" | "permission" | "note" => Some(C_ACCENT()),
        // `paused` here is a process that stopped on an exit code.
        "diagnostic" | "paused" | "cancelled" | "failed" | "error" => Some(C_DANGER()),
        _ => None,
    }
}

/// Parse an ANSI-bearing string into a single styled `Line` (its first line). Used
/// to turn a fold's summary marker payload into a renderable header.
fn ansi_first_line(s: &str) -> Line<'static> {
    match s.into_text() {
        Ok(text) => text.lines.into_iter().next().unwrap_or_default(),
        Err(_) => Line::raw(s.to_string()),
    }
}

/// A paragraph on how a working chat turn is going, written every
/// `KAOS_PROGRESS_EVERY_S` by the chat's own model.
///
/// Here rather than in the agent loop because the loop is not always Kaos's:
/// a subscription CLI drives its own tools and never reaches the conductor's
/// progress lines. What every provider does share is the stream this app
/// reads, and one plain completion over it through [`crate::provider::Spec`].
#[derive(Default)]
struct Progress {
    /// Streamed output since the last paragraph was asked for, plain text.
    trail: String,
    /// The same stream as the shared status, for a fallback that never
    /// quotes the trail: the trail is commands and output.
    status: kaos_agent::progress::Status,
    /// The previous paragraph, so the next one continues rather than restarts.
    last: String,
    /// When the next paragraph is due; `None` when no chat turn is working
    /// or the feature is off.
    due: Option<Instant>,
    /// The paragraph being written off the UI thread.
    pending: Option<Receiver<Result<String, String>>>,
    /// A truthful host-generated paragraph when the progress model is silent,
    /// unavailable, or returns protocol/code instead of prose.
    fallback: Option<String>,
    /// Whether the opening paragraph has been asked for. The first one is
    /// written when the turn starts, from the request alone, so the person
    /// hears what is about to happen before the first interval has passed.
    opened: bool,
}

impl Progress {
    /// Only the newest output is worth a summary call; older text is already
    /// in [`Self::last`].
    const TRAIL_BYTES: usize = 12_000;
    const DEFAULT_EVERY: Duration = kaos_agent::progress::INTERVAL;

    /// `None` when turned off with 0.
    fn every() -> Option<Duration> {
        match crate::config::setting("KAOS_PROGRESS_EVERY_S").map(|v| v.parse::<u64>()) {
            Some(Ok(0)) => None,
            Some(Ok(secs)) => Some(Duration::from_secs(secs)),
            _ => Some(Self::DEFAULT_EVERY),
        }
    }

    fn start(&mut self, now: Instant) {
        *self = Progress {
            due: Self::every().map(|_| now),
            ..Progress::default()
        };
    }

    fn record(&mut self, line: &str) {
        let text = match crate::fold::classify(line) {
            crate::fold::Marker::Open(summary) => format!("▶ {}", strip_ansi(summary)),
            crate::fold::Marker::Close => return,
            crate::fold::Marker::Loud(said) => narration_body(&strip_ansi(said)),
            crate::fold::Marker::Line(content) => strip_ansi(content),
        };
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        if matches!(crate::fold::classify(line), crate::fold::Marker::Loud(_)) {
            self.status.said(text);
        } else {
            self.status.line(text);
        }
        self.trail.push_str(text);
        self.trail.push('\n');
        if self.trail.len() > Self::TRAIL_BYTES {
            let mut cut = self.trail.len() - Self::TRAIL_BYTES;
            while !self.trail.is_char_boundary(cut) {
                cut += 1;
            }
            self.trail.drain(..cut);
        }
    }

    /// Ask for the next paragraph if one is due and there is anything new.
    fn poll_due(&mut self, now: Instant, model: &str, request: &str) {
        let Some(due) = self.due else {
            return;
        };
        if now < due || self.pending.is_some() {
            return;
        }
        self.due = Self::every().map(|every| now + every);
        let opening = !std::mem::replace(&mut self.opened, true);
        if !opening && self.trail.trim().is_empty() {
            return;
        }
        let trail = std::mem::take(&mut self.trail);
        self.fallback = Some(if trail.trim().is_empty() {
            "I’m starting the requested work and will report the first concrete result as soon as it arrives.".into()
        } else if self.status.text().is_empty() {
            "I’m still gathering evidence from the running work; the next result will make the current state clearer.".into()
        } else {
            self.status.text().to_string()
        });
        let user = progress_prompt(request, &self.last, &trail);
        let spec = crate::provider::Spec::parse(model);
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let timeout = Duration::from_secs(
                crate::config::positive_number("KAOS_TIMEOUT_S").unwrap_or(120),
            );
            let _ = tx.send(spec.complete(PROGRESS_SYSTEM, &user, timeout));
        });
        self.pending = Some(rx);
    }

    /// A finished paragraph, if one arrived.
    fn take_ready(&mut self) -> Option<String> {
        let reply = match self.pending.as_ref()?.try_recv() {
            Ok(reply) => reply,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err(String::new()),
        };
        self.pending = None;
        let fallback = self.fallback.take().unwrap_or_else(|| {
            "I’m continuing the requested work and will report the next concrete result when it arrives.".into()
        });
        let paragraph = reply
            .ok()
            .map(|reply| kaos_agent::progress::paragraph(&reply))
            .filter(|paragraph| !paragraph.is_empty())
            .unwrap_or(fallback);
        self.last.clone_from(&paragraph);
        Some(paragraph)
    }
}

const PROGRESS_SYSTEM: &str = "You report on work that is still in progress, for the person \
    who asked for it and is waiting. Write ONE short plain paragraph, three or four sentences, \
    no headings, no lists, no Markdown: what has been done so far, what is happening right \
    now, and what looks like it comes next. Say only what the activity shows; do not invent \
    results and do not answer the request yourself. If little has happened, say that plainly.";

fn progress_prompt(request: &str, last: &str, trail: &str) -> String {
    let request = truncate(request.trim(), 2_000);
    let mut user = format!("THE REQUEST\n{request}\n\n");
    if !last.is_empty() {
        user.push_str(&format!("YOUR PREVIOUS UPDATE\n{last}\n\n"));
    }
    if trail.trim().is_empty() {
        user.push_str(
            "ACTIVITY SO FAR\n(nothing yet \u{2014} the work is only starting; say what it is \
             about to do)",
        );
    } else {
        user.push_str(&format!("ACTIVITY SINCE THEN (newest last)\n{trail}"));
    }
    user
}

/// A message from a running command subprocess.
enum Msg {
    Line(String),
    Done(i32),
}

/// One item in the transcript: either a plain rendered line, or a collapsible fold
/// (a summary the reader always sees + a body they can expand). Folds are how the
/// app shows "what the system is doing" without drowning the screen — a coding
/// conclave streams each adept's steps into a fold that opens on demand.
enum Entry {
    Line(Line<'static>),
    Fold(Fold),
}

struct Fold {
    /// The always-visible summary (parsed from the child's FOLD_OPEN marker).
    summary: Line<'static>,
    body: Vec<Line<'static>>,
    collapsed: bool,
}

/// A running command.
struct Job {
    child: Arc<Mutex<Child>>,
    rx: Receiver<Msg>,
    label: String,
    /// Which subscription CLI this job creates/resumes a coding-agent
    /// conversation on (the single-adept `code` path) — on success it marks the
    /// Identity of a hosted Rebis run. Its stream is retained in the run tree
    /// as well as the workspace output pane and chat transcript.
    rebis_run_id: Option<u64>,
    /// Identity of a parallel conversation bound to one retained run.
    run_chat_id: Option<u64>,
    /// Hosted children lead their own process group, so pause/cancel includes
    /// model and command descendants instead of orphaning them.
    owns_process_group: bool,
    /// Where a message typed while this job is working is left for it, when it
    /// is the kind of job there is any point talking to.
    ///
    /// Only a conversation has one. A `/models` listing has no tool boundary to
    /// take a message at, and queueing the line for afterwards is the right
    /// thing there.
    inbox: Option<PathBuf>,
}

impl Drop for Job {
    fn drop(&mut self) {
        let mut child = self
            .child
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.owns_process_group {
            let _ = signal_process(child.id(), true, "-KILL");
        } else {
            let _ = child.kill();
        }
    }
}

struct ChildTransport {
    args: Vec<String>,
    stdin: Option<String>,
    raw_chat_task: bool,
    label: String,
}

/// Move literal chat text off argv and onto stdin. Besides avoiding the OS's
/// per-argument limit, this prevents pasted code containing ` -- `, `x3`, or a
/// directory-looking first token from being reinterpreted as `/code` syntax.
fn prepare_child_transport(args: Vec<String>, input: Option<String>) -> ChildTransport {
    let raw_chat_task = input.is_none()
        && args.first().is_some_and(|arg| arg == "code")
        && args.get(1).is_some_and(|arg| arg == RAW_CHAT_TASK_ARG);
    if raw_chat_task {
        let task = args.get(2).cloned().unwrap_or_default();
        return ChildTransport {
            args: vec!["code".to_string()],
            stdin: Some(task.clone()),
            raw_chat_task: true,
            label: format!(
                "code . {}",
                task.lines().next().unwrap_or("(empty chat task)")
            ),
        };
    }
    ChildTransport {
        label: args.join(" "),
        args,
        stdin: input,
        raw_chat_task: false,
    }
}

struct JobPoll {
    lines: Vec<String>,
    done: Option<i32>,
}

/// One isolated supervisory turn. The model edits a private bridge copy, never
/// the live editor buffer directly; completion validates and merges that copy
/// against the exact source revision on which the turn began.
///
/// A turn is one or two SMALL subagent calls, never one large one:
/// [`SigilChatStep::Plan`] decides, cheaply, whether anything needs to
/// change at all, and names exactly one instruction if so; only when it
/// does is a second, narrowly-scoped [`SigilChatStep::Act`] subagent
/// launched to make just that one change. Most turns — a question, a
/// status check — end after Plan alone, at a fraction of what one
/// open-ended "read everything, do whatever it takes" call would have
/// cost.
struct SigilChatJob {
    job: Job,
    base_source: String,
    bridge_dir: PathBuf,
    run_id: Option<u64>,
    /// The channel paused this run, so a completed turn should continue it.
    /// A run that was already paused remains paused for the user to inspect.
    resume_after: bool,
    step: SigilChatStep,
    /// The user's own words for this turn, carried past the Plan call so
    /// Act's own, narrower prompt does not have to re-derive what was
    /// asked for from plan.txt alone.
    message: String,
}

/// Which of a turn's up-to-two subagent calls is in flight.
#[derive(Clone, Debug, Eq, PartialEq)]
enum SigilChatStep {
    /// Reads the user's turn and a trimmed context; decides NO_CHANGE (with
    /// a direct answer) or CHANGE (naming one small, specific edit) and
    /// writes that decision to `plan.txt`. Never touches `sigil.rebis`.
    Plan,
    /// Makes exactly the one change Plan decided on. Never re-reads the
    /// full God Agent brief Plan itself read — the instruction is the
    /// whole task.
    Act {
        /// Plan's own words for what to change, unedited.
        instruction: String,
    },
}

/// What a Plan subagent decided, read back from its own `plan.txt`.
#[derive(Clone, Debug, Eq, PartialEq)]
enum SigilChatPlanDecision {
    /// Nothing needs to change; this is the whole answer.
    NoChange(String),
    /// Exactly one instruction for the Act step to carry out.
    Change(String),
}

/// Read a Plan subagent's one line of decision. A well-formed `plan.txt`
/// always parses; anything else — missing, empty, an unrecognized leading
/// word — is reported rather than guessed at, the same conservatism
/// `parse_sigil_run_controls` already applies to a malformed manifest.
fn parse_sigil_chat_plan(source: &str) -> Result<SigilChatPlanDecision, String> {
    let first_line = source
        .lines()
        .find(|line| !line.trim().is_empty())
        .ok_or_else(|| "plan.txt is empty".to_string())?;
    if let Some(answer) = first_line.strip_prefix("NO_CHANGE:") {
        return Ok(SigilChatPlanDecision::NoChange(answer.trim().to_string()));
    }
    if let Some(instruction) = first_line.strip_prefix("CHANGE:") {
        let instruction = instruction.trim();
        if instruction.is_empty() {
            return Err("a CHANGE decision named no instruction".to_string());
        }
        return Ok(SigilChatPlanDecision::Change(instruction.to_string()));
    }
    Err(format!(
        "plan.txt's first line is neither NO_CHANGE nor CHANGE: {first_line:?}"
    ))
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct RunChatTurn {
    question: String,
    answer: String,
}

const SAVED_REBIS_RUN_HEADER: &str = "KAOS_REBIS_SAVED_RUN_V4\n";
const SAVED_REBIS_RUN_HEADER_V3: &str = "KAOS_REBIS_SAVED_RUN_V3\n";
const SAVED_REBIS_RUN_HEADER_V2: &str = "KAOS_REBIS_SAVED_RUN_V2\n";
const SAVED_REBIS_RUN_HEADER_V1: &str = "KAOS_REBIS_SAVED_RUN_V1\n";

#[derive(Clone, Debug, Eq, PartialEq)]
struct SavedRebisRun {
    source: String,
    input: String,
    scope: RunScope,
    parallel: bool,
    chaos: bool,
    think: Option<kaos_core::think::Think>,
    output: Vec<String>,
    elapsed: Duration,
    pause_reason: String,
    /// The directory relative reads and writes meant when this run stopped.
    /// A resumed sigil must not inherit the directory of the window that
    /// happened to reopen it.
    working_dir: Option<PathBuf>,
    /// Kept separately because a program can live below its worktree root.
    program_root: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SigilRunControl {
    Pause(u64),
    Resume(u64),
    ApplyDirective(u64),
    ClearDirective(u64),
}

fn parse_sigil_run_controls(source: &str) -> Result<Vec<SigilRunControl>, String> {
    let mut controls = Vec::new();
    for (line_index, raw) in source.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut words = line.split_whitespace();
        let command = words.next().unwrap_or_default();
        let id = words
            .next()
            .ok_or_else(|| format!("control line {} has no run id", line_index + 1))?
            .parse::<u64>()
            .map_err(|_| format!("control line {} has an invalid run id", line_index + 1))?;
        if words.next().is_some() {
            return Err(format!(
                "control line {} has unexpected trailing text",
                line_index + 1
            ));
        }
        controls.push(match command {
            "PAUSE" => SigilRunControl::Pause(id),
            "RESUME" => SigilRunControl::Resume(id),
            "APPLY_DIRECTIVE" => SigilRunControl::ApplyDirective(id),
            "CLEAR_DIRECTIVE" => SigilRunControl::ClearDirective(id),
            _ => {
                return Err(format!(
                    "control line {} uses unknown action {command:?}",
                    line_index + 1
                ))
            }
        });
    }
    Ok(controls)
}

fn push_saved_run_field(encoded: &mut Vec<u8>, value: &str) {
    encoded.extend_from_slice(value.len().to_string().as_bytes());
    encoded.push(b'\n');
    encoded.extend_from_slice(value.as_bytes());
    encoded.push(b'\n');
}

fn take_saved_run_field(encoded: &mut &[u8]) -> Result<String, String> {
    let Some(newline) = encoded.iter().position(|byte| *byte == b'\n') else {
        return Err("saved run field has no length terminator".to_string());
    };
    let length = std::str::from_utf8(&encoded[..newline])
        .map_err(|_| "saved run field length is not UTF-8".to_string())?
        .parse::<usize>()
        .map_err(|_| "saved run field length is not a number".to_string())?;
    *encoded = &encoded[newline + 1..];
    if encoded.len() < length + 1 || encoded[length] != b'\n' {
        return Err("saved run field is truncated".to_string());
    }
    let value = String::from_utf8(encoded[..length].to_vec())
        .map_err(|_| "saved run field is not UTF-8".to_string())?;
    *encoded = &encoded[length + 1..];
    Ok(value)
}

fn encode_saved_rebis_run(saved: &SavedRebisRun) -> Vec<u8> {
    let mut encoded = SAVED_REBIS_RUN_HEADER.as_bytes().to_vec();
    push_saved_run_field(&mut encoded, &saved.source);
    push_saved_run_field(&mut encoded, &saved.input);
    push_saved_run_field(
        &mut encoded,
        match saved.scope {
            RunScope::Program => "program",
            RunScope::Block => "block",
        },
    );
    push_saved_run_field(&mut encoded, if saved.parallel { "1" } else { "0" });
    push_saved_run_field(&mut encoded, if saved.chaos { "1" } else { "0" });
    // The level's own name. `1`/`0` are still READ (see the decoder) so a run
    // saved by an older build reloads, but a level cannot be written as a
    // boolean without losing which level it was.
    push_saved_run_field(
        &mut encoded,
        match saved.think {
            Some(level) => level.label(),
            None => "",
        },
    );
    push_saved_run_field(&mut encoded, &saved.elapsed.as_millis().to_string());
    push_saved_run_field(&mut encoded, &saved.pause_reason);
    let working_dir = saved
        .working_dir
        .as_ref()
        .map_or_else(String::new, |path| path.display().to_string());
    push_saved_run_field(&mut encoded, &working_dir);
    let program_root = saved
        .program_root
        .as_ref()
        .map_or_else(String::new, |path| path.display().to_string());
    push_saved_run_field(&mut encoded, &program_root);
    push_saved_run_field(&mut encoded, &saved.output.len().to_string());
    for line in &saved.output {
        push_saved_run_field(&mut encoded, line);
    }
    encoded
}

fn decode_saved_rebis_run(encoded: &[u8]) -> Result<SavedRebisRun, String> {
    let (mut fields, has_think, has_working_dir, has_program_root) =
        if let Some(fields) = encoded.strip_prefix(SAVED_REBIS_RUN_HEADER.as_bytes()) {
            (fields, true, true, true)
        } else if let Some(fields) = encoded.strip_prefix(SAVED_REBIS_RUN_HEADER_V3.as_bytes()) {
            (fields, true, true, false)
        } else if let Some(fields) = encoded.strip_prefix(SAVED_REBIS_RUN_HEADER_V2.as_bytes()) {
            (fields, true, false, false)
        } else if let Some(fields) = encoded.strip_prefix(SAVED_REBIS_RUN_HEADER_V1.as_bytes()) {
            (fields, false, false, false)
        } else {
            return Err("unrecognized saved Rebis run format".to_string());
        };
    let source = take_saved_run_field(&mut fields)?;
    let input = take_saved_run_field(&mut fields)?;
    let scope = match take_saved_run_field(&mut fields)?.as_str() {
        "program" => RunScope::Program,
        "block" => RunScope::Block,
        _ => return Err("saved Rebis run has an invalid scope".to_string()),
    };
    let parallel = match take_saved_run_field(&mut fields)?.as_str() {
        "0" => false,
        "1" => true,
        _ => return Err("saved Rebis run has an invalid parallel flag".to_string()),
    };
    let chaos = match take_saved_run_field(&mut fields)?.as_str() {
        "0" => false,
        "1" => true,
        _ => return Err("saved Rebis run has an invalid chaos flag".to_string()),
    };
    let think = if has_think {
        match take_saved_run_field(&mut fields)?.as_str() {
            "" => None,
            // What older builds wrote. Kept readable so a saved run from before
            // the ladder existed still reloads instead of being reported corrupt.
            "0" => Some(kaos_core::think::Think::Off),
            "1" => Some(kaos_core::think::Think::On),
            // A level name, read strictly: only what `label` writes. `parse`
            // answers `Off` for any unknown word, which would turn a corrupt
            // field into a run that quietly stopped thinking.
            named => match kaos_core::think::Think::from_label(named) {
                Some(level) => Some(level),
                None => return Err("saved Rebis run has an invalid think flag".to_string()),
            },
        }
    } else {
        None
    };
    let elapsed_ms = take_saved_run_field(&mut fields)?
        .parse::<u64>()
        .map_err(|_| "saved Rebis run has an invalid elapsed time".to_string())?;
    let pause_reason = take_saved_run_field(&mut fields)?;
    let working_dir = has_working_dir
        .then(|| take_saved_run_field(&mut fields))
        .transpose()?
        .filter(|path| !path.is_empty())
        .map(PathBuf::from);
    let program_root = has_program_root
        .then(|| take_saved_run_field(&mut fields))
        .transpose()?
        .filter(|path| !path.is_empty())
        .map(PathBuf::from);
    let output_count = take_saved_run_field(&mut fields)?
        .parse::<usize>()
        .map_err(|_| "saved Rebis run has an invalid output count".to_string())?;
    let mut output = Vec::with_capacity(output_count);
    for _ in 0..output_count {
        output.push(take_saved_run_field(&mut fields)?);
    }
    if !fields.is_empty() {
        return Err("saved Rebis run has trailing data".to_string());
    }
    Ok(SavedRebisRun {
        source,
        input,
        scope,
        parallel,
        chaos,
        think,
        output,
        elapsed: Duration::from_millis(elapsed_ms),
        pause_reason,
        working_dir,
        program_root,
    })
}

fn atomic_write(path: &std::path::Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension(format!("tmp.{}", std::process::id()));
    std::fs::write(&temporary, bytes)?;
    std::fs::rename(temporary, path)
}

fn poll_job(job: &Job) -> JobPoll {
    let mut lines = Vec::new();
    let mut done = None;
    loop {
        match job.rx.try_recv() {
            Ok(Msg::Line(line)) => lines.push(line),
            Ok(Msg::Done(code)) => done = Some(code),
            Err(TryRecvError::Empty) => break,
            Err(TryRecvError::Disconnected) => {
                done.get_or_insert(-1);
                break;
            }
        }
    }
    JobPoll { lines, done }
}

/// One captured unit waiting behind the active subprocess. Rebis requests
/// carry their source and record input by value, so later editor changes cannot
/// mutate what will eventually run.
enum QueuedWork {
    Line(String),
    Rebis { id: u64, request: RunRequest },
}

/// Shared lifecycle vocabulary; this frontend adds process/timer state but
/// does not invent another meaning for queued, running, or complete.
type RebisRunState = kaos_core::run_model::State;
const MAX_RUN_CHAT_REPLY_BYTES: usize = 2 * 1024 * 1024;
const MAX_RUN_CHAT_TURNS: usize = 128;
/// The most of an `/abraxas` answer kept to look for a question in.
const ABRAXAS_SAID_BYTES: usize = 256 * 1024;
/// A `/btw` side-conversation is stored in the run-chat maps under this
/// reserved id. No real run can claim it: run ids come from `next_run_id`,
/// which starts counting at 1 and only ever goes up.
pub(crate) const BTW_ID: u64 = u64::MAX;

/// Durable UI history for one submitted run. Queued requests begin empty,
/// receive their text stream once active, and remain explorable after exit.
#[derive(Clone, Debug, Eq, PartialEq)]
struct RebisRunEntry {
    id: u64,
    /// Registry identity for a background run adopted from an earlier Kaos.
    /// Such a run has no resident `Job`; its process and stream live here.
    detached: Option<String>,
    /// The registry id of this run's process, whoever owns it.
    ///
    /// Distinct from `detached`, which means "control this through the registry
    /// because there is no pipe". This one is only identity, and an ATTACHED
    /// run has it too: every `kaos rebis run` registers itself, and until the
    /// row could be matched to that record the sweep below had no way to know
    /// the process it was already streaming was the process it was looking at.
    /// It seated a second row for it — one showing the pipe, one showing an
    /// empty registry log — and no run could say which registry id was its own,
    /// so a run opened beneath an attached run had no parent to name.
    registry: Option<String>,
    detached_pid: Option<u32>,
    detached_log_read: u64,
    /// Saved-sigil identity and durable sidecars, when this unfinished run has
    /// been attached by `/sigil save` or restored by `/sigil open`.
    sigil: Option<String>,
    saved_run_path: Option<PathBuf>,
    saved_checkpoint_path: Option<PathBuf>,
    /// Captured source/input used both for the first child and for a replacement
    /// child. Ordinary editor changes cannot touch it; an explicit guarded
    /// `/sigil chat` revision may replace only `source` while preserving input,
    /// identity, trace, timers, and the prompt journal.
    request: RunRequest,
    /// Completed prompt answers, committed before the interpreter advances.
    checkpoint_path: PathBuf,
    /// Persistent guidance read by the child before every unfinished prompt.
    /// `/sigil chat` is the only writer; checkpoint replays ignore it.
    directive_path: PathBuf,
    /// Values delivered to the child's `(& port …)` input ports. Written when
    /// the user answers a run that has stopped awaiting input.
    inlet_path: PathBuf,
    /// Programs the child asks to have run beneath this one. Drained on each
    /// poll; see [`kaos_core::nest`].
    nest_path: PathBuf,
    /// This run's own directory — see [`kaos_core::sandbox`].
    ///
    /// The four paths above all live in it, and so does the program and a
    /// manifest saying where the run came from. They used to be `/tmp` files
    /// named after this app's session, which is the same as saying they were
    /// only findable by this app, this time it was opened: a run adopted by a
    /// second Kaos got freshly minted names pointing at nothing, so its journal
    /// was invisible (a resume repaid every answered prompt), its directive
    /// went nowhere, and the runs it asked to open beneath itself were written
    /// into a file no one would ever drain.
    ///
    /// `None` only when the directory could not be made, which falls back to
    /// the old per-session temp paths — a run that works unshareably beats a
    /// run that does not start.
    sandbox: Option<kaos_core::sandbox::Sandbox>,
    /// The directory this run was launched in. This is captured per run rather
    /// than read from `App::cwd` at restart time: `/cd` changes the directory
    /// for new work, never the meaning of an interrupted run's relative paths.
    working_dir: PathBuf,
    /// Where this run sits in the tree of runs, shared with the visual editor
    /// so both draw the same shape.
    lineage: kaos_core::run_model::Lineage,
    scope: RunScope,
    preview: String,
    state: RebisRunState,
    output: RetainedLog,
    expanded: bool,
    /// Submission time lets queued and permission-gated runs expose how long
    /// they have waited before the model process actually starts.
    queued_at: Instant,
    started_at: Option<Instant>,
    /// Frozen execution duration once a run exits or is cancelled.
    elapsed: Option<Duration>,
    /// Explicit opt-in: this run owns a subprocess outside the shared FIFO.
    parallel: bool,
    /// Captured when submitted so toggling `/chaos` cannot change queued work.
    chaos: bool,
    /// A running run whose subprocess has been suspended (SIGSTOP) with `p`.
    /// It stays `Running` but makes no progress until resumed (SIGCONT).
    paused: bool,
    pause_reason: Option<String>,
    paused_at: Option<Instant>,
    paused_total: Duration,
    /// Live model/tool unit within this run, fed from the shared stream protocol.
    step_clock: kaos_core::run_model::StepClock,
    /// This run's cost so far, fed from the same stream.
    token_ledger: kaos_core::run_model::TokenLedger,
    /// The live run graph the run announced (`graph PATH` on its stream);
    /// `G` in the browser opens it. See `crate::run_graph_view`.
    graph: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct RebisRunView<'a> {
    entry: &'a RebisRunEntry,
    /// One-based position in the shared FIFO, including queued chat work.
    queue_position: Option<usize>,
    /// How many runs stand above this one. Zero is a run a person started.
    nesting: usize,
}

#[derive(Clone, Copy, Debug)]
struct RebisWorkspaceChrome<'a> {
    selected_model: &'a str,
    config_document: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum RebisRunTreeRow {
    Header(usize),
    Section {
        run: usize,
        depth: usize,
        kind: RebisRunSectionKind,
        title: String,
    },
    Output {
        run: usize,
        depth: usize,
        text: String,
        /// The agent's own progress narration (`Marker::Loud`) rather than
        /// ordinary trace content — rendered as its own message, not as one
        /// more row in the list. See `narration_body`.
        loud: bool,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RebisRunSectionKind {
    Agent,
    Model,
    Step,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TextPaneKind {
    Chat,
    RebisSource,
    RebisPanel,
}

impl TextPaneKind {
    const fn label(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::RebisSource => "source",
            Self::RebisPanel => "right panel",
        }
    }
}

/// A plain-cell snapshot of one rendered text pane. Keeping panes separate is
/// what prevents a drag in the source from swallowing the right-hand panel.
#[derive(Clone, Debug, Eq, PartialEq)]
struct TextPane {
    kind: TextPaneKind,
    /// Full rendered pane, including non-document chrome such as a gutter.
    area: Rect,
    /// First selectable column. For Rebis/config source this begins after the
    /// line-number separator; other panes use `area.x`.
    content_left: u16,
    rows: Vec<Vec<String>>,
}

impl TextPane {
    fn content_area(&self) -> Rect {
        let left = self.content_left.clamp(self.area.x, self.area.right());
        Rect::new(
            left,
            self.area.y,
            self.area.right().saturating_sub(left),
            self.area.height,
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct TextPaneRegion {
    kind: TextPaneKind,
    area: Rect,
    content_left: u16,
}

impl TextPaneRegion {
    const fn full(kind: TextPaneKind, area: Rect) -> Self {
        Self {
            kind,
            area,
            content_left: area.x,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct PaneSelection {
    pane: TextPaneKind,
    anchor: Position,
    head: Position,
    dragged: bool,
    copied_text: String,
}

struct PendingRebisRun {
    id: u64,
    request: RunRequest,
    parallel: bool,
}

/// The application state.
/// The user answering a run that stopped at a `(& port …)` input.
struct RebisInput {
    /// The run awaiting input.
    run: u64,
    /// The port the value is for.
    port: String,
    /// The line typed so far.
    buffer: String,
}

/// The browser question, and the run it is holding up.
#[cfg(feature = "browser")]
struct PendingBrowser {
    /// What the question defaults to, from configuration.
    question: kaos_browser::Question,
    /// What to say the run is, so the reader knows what they are answering for.
    label: String,
}

/// A run stopped at a fork, with the two doors it is offering.
struct RebisFork {
    /// The run waiting on the answer.
    run: u64,
    /// The `door:…` source, which is also the port the answer is delivered to.
    port: String,
    /// The two captions, as the program wrote them.
    fork: kaos_core::binary::Fork,
    /// Which door the hand is on. `true` is the left, which is `%`'s `when-one`.
    left: bool,
}

/// The two halves of a fork screen, in the order they are drawn.
///
/// Returned by the renderer and used by the hit test, so a click lands on the
/// door that was actually painted rather than on a second guess at the layout.
/// One function owns the geometry; the two callers agree by construction.
fn fork_doors(area: Rect) -> [Rect; 2] {
    let halves = Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(fork_stage(area));
    [halves[0], halves[1]]
}

/// The band the doors are drawn in: the screen minus the title and the footer.
fn fork_stage(area: Rect) -> Rect {
    let rows = Layout::vertical([
        Constraint::Length(2), // the question
        Constraint::Min(3),    // the doors
        Constraint::Length(1), // the keys
    ])
    .split(area);
    rows[1]
}

pub struct App {
    /// Dedicated Rebis source/graph workspace. While present it owns the screen;
    /// background model jobs continue to stream into the retained transcript.
    rebis: Option<RebisWorkspace>,
    /// Workspace suspended while chat owns the screen.
    suspended_rebis: Option<RebisWorkspace>,
    /// `/config` reuses the editor while remembering where `:q` should return.
    config_editor: bool,
    config_return_rebis: Option<RebisWorkspace>,
    transcript: Vec<Entry>,
    /// The fold currently receiving streamed body lines, and how deeply nested we are
    /// (the child may open a fold inside a fold; we render one level and keep the rest
    /// as body, but must balance the CLOSE count).
    open_fold: Option<usize>,
    fold_depth: usize,
    /// Whether the top level of the stream is currently inside a fenced code
    /// block, so [`markdown_line`] leaves the source alone.
    ///
    /// State rather than a per-line test, because a fence is a pair: the only
    /// way to know that `- x` is a diff line and not a bullet is to have seen
    /// the ``` above it. Tracked at the top level only — a fold's body is the
    /// mechanical trace, which is not Markdown and is not rendered as any.
    in_code_fence: bool,
    /// The fold the reader has selected to toggle (ordinal among all folds).
    sel_fold: Option<usize>,
    scroll: u16,
    follow: bool,
    view_h: u16,
    /// Total wrapped display rows (set each draw) — the basis for scroll clamping.
    content_rows: u16,
    input: String,
    cursor: usize,
    command_choice: usize,
    history: Vec<String>,
    hist_nav: Option<usize>,
    stash: String,
    model: String, // "sim" | "claude" | "ollama:<model>"
    /// The conversation as durable data, saved on exit and reloadable with
    /// `/chat resume`. Separate from `transcript`, which is the rendered screen.
    session: crate::sessions::Session,
    /// Plain text streamed by the running job, flushed into `session` as one
    /// model turn when the job finishes.
    session_reply: String,
    cwd: PathBuf,
    cwd_edit: Option<rebis_workspace::Editor>,
    cwd_error: Option<String>,
    cwd_button: Rect,
    job: Option<Job>,
    /// Distinguishes one job's inbox file from the next in this process. A
    /// timestamp would do too, but a counter cannot collide with itself when
    /// two jobs start inside the same millisecond.
    job_serial: u64,
    /// Opt-in Rebis evaluations running beside the shared serial job.
    parallel_jobs: Vec<Job>,
    /// An Abraxas `/btw` on its way: asked beside the running `/abraxas`
    /// turn, never part of its conversation.
    abraxas_btw: Option<(String, std::sync::mpsc::Receiver<Result<String, String>>)>,
    /// The Abraxas btw side chat so far, oldest first: each btw reads the
    /// ones before it, so it is a conversation beside the main one.
    abraxas_btw_thread: Vec<(String, String)>,
    /// What the running `/abraxas` job has said, read for a question with
    /// fixed answers when it ends; see `kaos_universe::abraxas::choice`.
    abraxas_said: String,
    /// The question Abraxas last asked with fixed answers: `/pick N`, or a
    /// bare number, answers it.
    abraxas_choice: Option<kaos_universe::abraxas::choice::Choice>,
    /// Source-bound god-agent turn running beside Rebis without occupying its
    /// serial FIFO or ordinary chat conversation.
    sigil_chat_job: Option<SigilChatJob>,
    /// Per-run provider conversations. Run chat remains independent from the
    /// ordinary session while retaining its own in-process history.
    run_chat_sessions: BTreeMap<u64, String>,
    run_chat_history: BTreeMap<u64, Vec<RunChatTurn>>,
    /// A `/btw` side-conversation rides the same parallel-chat machinery as a
    /// run chat, under a reserved id, so its streaming, folds and finished
    /// turns need no second copy of any of it. The session UUID is separate
    /// from the main one: a btw reads the main conversation, never writes it.
    btw_session: Option<String>,
    btw_history: Vec<RunChatTurn>,
    run_chat_replies: BTreeMap<u64, String>,
    /// Open fold entry and nesting depth for each parallel run conversation.
    /// Run chats can stream beside one another, so the ordinary primary-fold
    /// pointer cannot safely own their sections.
    run_chat_folds: BTreeMap<u64, (usize, usize)>,
    /// Run ids whose retained snapshot has already been placed in the visible
    /// terminal chat transcript for this app session.
    run_chat_context_shown: std::collections::BTreeSet<u64>,
    /// When the current job started (for the spinner + elapsed clock).
    job_start: Option<Instant>,
    /// What the agent is doing, shown next to the spinner: the run's own
    /// latest paragraph, or a plain sentence for its action (`status`).
    activity: String,
    /// What a running turn is doing, as a paragraph; feeds `activity`.
    status: kaos_agent::progress::Status,
    /// The periodic progress paragraph for the working chat turn.
    progress: Progress,
    /// Live model/tool unit in ordinary chat.
    chat_step_clock: kaos_core::run_model::StepClock,
    /// This job's cost so far. Cleared alongside `chat_step_clock`, at the
    /// same job boundaries, so a fresh job reads zero rather than carrying
    /// the last one's number.
    job_tokens: kaos_core::run_model::TokenLedger,
    /// The whole session's cost, across every job this window has run. Never
    /// cleared — what answers "how much has this chat cost so far".
    session_tokens: kaos_core::run_model::TokenLedger,
    /// Whether the adept may run shell (bash), not only edit files. `None` until the
    /// first coding task forces the choice; then remembered for the session.
    yolo: Option<bool>,
    /// A coding job held back until the yolo question is answered.
    pending: Option<Vec<String>>,
    /// A chaos-mode Rebis run held until its tool-using agents receive authority.
    pending_rebis: Option<PendingRebisRun>,
    /// Further parallel runs waiting for the one-at-a-time authority prompt.
    parallel_gate_queue: Vec<PendingRebisRun>,
    /// Remembered authority for every later Rebis agent in this app session.
    rebis_authority: bool,
    /// The chaos stance, for **everything this app launches** — not only Rebis
    /// runs, which is all it used to reach.
    ///
    /// On a chat it means the turn is composed into a Rebis program and the
    /// program is what runs. On a Rebis run it means each model node gets the
    /// whole Kaos pipeline instead of one node-scoped agent (a native Claude
    /// agent on the Claude CLI, a scoped Conductor run elsewhere). One toggle,
    /// because it is one stance: the work is done by a program rather than by
    /// an agent that was told what to do. See [`kaos_core::chaos`].
    ///
    /// It is exported to every child as `KAOS_CHAOS`, so a run that opens a
    /// nested run keeps the stance without the parent restating it.
    chaos_mode: bool,
    /// Full auto: keep going and heal what can be healed, rather than stopping
    /// and waiting. Toggled with `/auto`; see [`kaos_core::auto`].
    auto_mode: bool,
    /// Messages, commands, and Rebis evaluations submitted while a working was
    /// already underway. They run in one shared FIFO, one per finished job.
    queue: Vec<QueuedWork>,
    /// Submitted Rebis runs remain browsable through queued, running, and
    /// completed states; Tab expands each run's captured text stream.
    rebis_runs: Vec<RebisRunEntry>,
    rebis_run_choice: usize,
    /// The live run-graph view (`G` in the run browser, `/watch`), drawn over
    /// everything until it is closed.
    run_graph_view: Option<crate::run_graph_view::RunGraphView>,
    /// Active input mode: a run stopped at a `(& port …)` and the user is
    /// typing the value it awaits. `None` unless the user opened input mode on
    /// an awaiting run with Enter.
    rebis_input: Option<RebisInput>,
    /// A run stopped at a fork, and the door currently under the hand.
    ///
    /// Separate from [`Self::rebis_input`] because the two are opposite kinds of
    /// question. Input mode is a line the user composes and the run waits for it
    /// quietly at the bottom of the browser. A fork has exactly two answers,
    /// neither of which can be typed wrong, and it takes the whole screen —
    /// there is nothing else to look at while a program is asking which way to
    /// go, and a lazy `%` means the rest of the run does not exist yet.
    rebis_fork: Option<RebisFork>,
    /// Whether a submitted run is detached rather than streamed.
    ///
    /// A stance rather than a per-run flag on the submit path, because the
    /// decision is almost always about the session ("I am going to close this
    /// window") rather than about one program.
    background_runs: bool,
    /// The browser stance question, while it stands.
    ///
    /// Raised once per session, before the first run that could browse. Asking
    /// per run would train the reader to dismiss it; asking never would make a
    /// window something you can only get by editing a config file.
    #[cfg(feature = "browser")]
    pending_browser: Option<PendingBrowser>,
    /// Whether the question has already been settled this session.
    #[cfg(feature = "browser")]
    browser_asked: bool,
    /// Scroll offset in the flattened run/output tree. This is deliberately
    /// separate from the mandala's scroll so browsing runs never moves it.
    rebis_run_top: usize,
    next_rebis_run_id: u64,
    /// Registry scans ask the OS about pids, so they are periodic rather than
    /// tied to the terminal's 20Hz paint loop. `None` scans immediately.
    last_detached_scan: Option<Instant>,
    /// A stable id pinning one provider-affinity and run record to this
    /// session, so later turns extend the same conversation. `/new` mints a
    /// fresh one to forget.
    session_id: String,
    quit: bool,
    confirmation: Option<Confirmation<App>>,
    /// Whether the pending modal is asking to exit.
    confirm_quit: bool,
    /// Whether the terminal's mouse events are captured by the app (wheel scroll,
    /// click focus, and pane-local selection). `/mouse off` releases it for raw
    /// terminal selection instead.
    mouse_captured: bool,
    /// Last rendered text for each pane plus the current clipped mouse drag.
    text_panes: Vec<TextPane>,
    text_selection: Option<PaneSelection>,
    /// Kept alive because X11/Wayland clipboard contents are owned by the
    /// process that set them. This also supplies a reliable local fallback when
    /// a terminal consumes Ctrl-Shift-C or ignores OSC-52.
    clipboard: Option<arboard::Clipboard>,
}

/// A pending UI action. Nothing runs until the modal receives confirmation.
pub(crate) struct Confirmation<T> {
    title: String,
    message: String,
    action: Box<dyn FnOnce(&mut T)>,
    confirm_selected: bool,
}

impl<T> Confirmation<T> {
    pub(crate) fn new(
        title: impl Into<String>,
        message: impl Into<String>,
        action: impl FnOnce(&mut T) + 'static,
    ) -> Self {
        Self {
            title: title.into(),
            message: message.into(),
            action: Box::new(action),
            confirm_selected: false,
        }
    }

    pub(crate) fn key(&mut self, code: KeyCode, mods: KeyModifiers) -> Option<bool> {
        if ctrl_c_shortcut(code, mods) {
            return Some(false);
        }
        if mods.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER) {
            return None;
        }
        match code {
            KeyCode::Char('y' | 'Y') => Some(true),
            KeyCode::Char('n' | 'N') | KeyCode::Esc => Some(false),
            KeyCode::Enter => Some(self.confirm_selected),
            KeyCode::Tab | KeyCode::BackTab => {
                self.confirm_selected = !self.confirm_selected;
                None
            }
            KeyCode::Left => {
                self.confirm_selected = false;
                None
            }
            KeyCode::Right => {
                self.confirm_selected = true;
                None
            }
            _ => None,
        }
    }

    pub(crate) fn apply(self, target: &mut T) {
        (self.action)(target);
    }

    pub(crate) fn draw(&self, f: &mut Frame) {
        let area = f.area();
        let width = area.width.min(76);
        let height = area.height.min(11);
        let popup = Rect::new(
            area.x + area.width.saturating_sub(width) / 2,
            area.y + area.height.saturating_sub(height) / 2,
            width,
            height,
        );
        let block = Block::default()
            .borders(Borders::ALL)
            .title(format!(" {} ", self.title))
            .style(Style::new().bg(c_ground()).fg(C_DANGER()));
        let inner = block.inner(popup);
        f.render_widget(Clear, popup);
        f.render_widget(block, popup);
        let [body, buttons, help] = Layout::vertical([
            Constraint::Min(0),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .areas(inner);
        f.render_widget(
            Paragraph::new(self.message.as_str())
                .style(Style::new().fg(C_BONE()))
                .wrap(Wrap { trim: false }),
            body,
        );
        let choices = if self.confirm_selected {
            "  Cancel     [ Confirm ]"
        } else {
            "[ Cancel ]     Confirm  "
        };
        f.render_widget(
            Paragraph::new(choices).alignment(Alignment::Center),
            buttons,
        );
        f.render_widget(
            Paragraph::new("Tab choose · Enter select · Y confirm · Esc cancel")
                .alignment(Alignment::Center)
                .style(Style::new().fg(C_ASH())),
            help,
        );
    }
}

/// Enter the alternate screen and run the app to completion, then restore.
pub fn run() -> io::Result<()> {
    run_with_rebis(Some(None))
}

/// Enter the application directly in the Rebis editor/graph workspace.
pub fn run_rebis(path: Option<&str>) -> io::Result<()> {
    run_with_rebis(Some(path))
}

fn run_with_rebis(rebis_path: Option<Option<&str>>) -> io::Result<()> {
    let mut terminal = ratatui::init();
    // Mouse capture lets Kaos clip a drag to the pane where it began. Raw
    // terminal selection remains available through `/mouse off`.
    let _ = execute!(io::stdout(), EnableMouseCapture);
    let _ = execute!(io::stdout(), EnableBracketedPaste);
    let _ = execute!(
        io::stdout(),
        PushKeyboardEnhancementFlags(
            KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
                | KeyboardEnhancementFlags::REPORT_ALL_KEYS_AS_ESCAPE_CODES
                | KeyboardEnhancementFlags::REPORT_ALTERNATE_KEYS
        )
    );
    let mut app = App::new();
    if let Some(path) = rebis_path {
        app.open_rebis(path);
    }
    let res = app.run_loop(&mut terminal);
    // Persist before tearing the terminal down, so a session survives any exit
    // path — /quit, Ctrl-C, or an error out of the loop.
    app.save_session();
    let _ = execute!(io::stdout(), PopKeyboardEnhancementFlags);
    let _ = execute!(io::stdout(), DisableMouseCapture);
    let _ = execute!(io::stdout(), DisableBracketedPaste);
    ratatui::restore();
    res
}

/// A hiccup worth retrying rather than tearing down the whole session for —
/// e.g. a signal interrupting a blocking terminal syscall.
fn is_transient_io_error(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
    )
}

impl App {
    fn request_confirmation(
        &mut self,
        title: impl Into<String>,
        message: impl Into<String>,
        action: impl FnOnce(&mut Self) + 'static,
    ) {
        if self.confirmation.is_none() {
            self.confirmation = Some(Confirmation::new(title, message, action));
        }
    }

    fn on_confirmation_key(&mut self, code: KeyCode, mods: KeyModifiers) -> bool {
        let Some(pending) = &mut self.confirmation else {
            return false;
        };
        if let Some(confirmed) = pending.key(code, mods) {
            let pending = self.confirmation.take().expect("pending confirmation");
            self.confirm_quit = false;
            if confirmed {
                pending.apply(self);
            }
        }
        true
    }

    fn request_clear_transcript(&mut self) {
        if !self.transcript.is_empty() {
            self.request_confirmation(
                "Clear transcript?",
                "Clear the visible conversation and its folds?",
                Self::clear_transcript,
            );
        }
    }

    fn request_clear_input(&mut self) {
        if !self.input.is_empty() {
            self.request_confirmation(
                "Discard draft?",
                "Discard the message you are typing?",
                |app| {
                    app.input.clear();
                    app.cursor = 0;
                    app.hist_nav = None;
                    app.command_choice = 0;
                },
            );
        }
    }

    fn request_remove_rebis_run(&mut self) {
        self.clamp_rebis_run_choice();
        let Some(run) = self.rebis_runs.get(self.rebis_run_choice) else {
            return;
        };
        if run.state == RebisRunState::Running {
            self.remove_selected_rebis_run();
            return;
        }
        let id = run.id;
        self.request_confirmation(
            "Remove run?",
            format!(
                "Remove run #{id}, its retained output, and its journal? This cannot be undone."
            ),
            move |app| {
                if let Some(index) = app.rebis_runs.iter().position(|run| run.id == id) {
                    app.rebis_run_choice = index;
                    app.remove_selected_rebis_run();
                }
            },
        );
    }

    fn new() -> App {
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let mut app = App {
            rebis: None,
            job_serial: 0,
            suspended_rebis: None,
            config_editor: false,
            config_return_rebis: None,
            transcript: Vec::new(),
            open_fold: None,
            fold_depth: 0,
            in_code_fence: false,
            sel_fold: None,
            scroll: 0,
            follow: true,
            view_h: 1,
            content_rows: 1,
            input: String::new(),
            cursor: 0,
            command_choice: 0,
            history: load_history(),
            hist_nav: None,
            stash: String::new(),
            // Resolved: the roles are model variables, so `KAOS_MODEL =
            // chaos:expert` opens the workspace on the mind that role names.
            model: crate::provider::Spec::parse(&crate::provider::global_model()).canonical(),
            session: crate::sessions::Session::new(
                crate::provider::global_model(),
                cwd.display().to_string(),
            ),
            session_reply: String::new(),
            cwd,
            cwd_edit: None,
            cwd_error: None,
            cwd_button: Rect::default(),
            job: None,
            parallel_jobs: Vec::new(),
            abraxas_btw: None,
            abraxas_btw_thread: Vec::new(),
            abraxas_said: String::new(),
            abraxas_choice: None,
            sigil_chat_job: None,
            run_chat_sessions: BTreeMap::new(),
            run_chat_history: BTreeMap::new(),
            run_chat_replies: BTreeMap::new(),
            run_chat_folds: BTreeMap::new(),
            run_chat_context_shown: std::collections::BTreeSet::new(),
            btw_session: None,
            btw_history: Vec::new(),
            job_start: None,
            progress: Progress::default(),
            activity: String::new(),
            status: Default::default(),
            chat_step_clock: kaos_core::run_model::StepClock::default(),
            job_tokens: kaos_core::run_model::TokenLedger::default(),
            session_tokens: kaos_core::run_model::TokenLedger::default(),
            // Honour a pre-set env var; otherwise leave undecided so the first
            // coding task raises the question.
            yolo: std::env::var("KAOS_ALLOW_TOOLS")
                .ok()
                .map(|v| !matches!(v.as_str(), "0" | "false" | "no" | "")),
            pending: None,
            pending_rebis: None,
            parallel_gate_queue: Vec::new(),
            rebis_authority: false,
            // Direct is the default: one provider agent per prompt, and a chat
            // answered rather than composed. File/command authority is gated
            // independently; `/chaos on` is a larger, explicit orchestration
            // choice, not the way tools are enabled.
            //
            // The default is read from `KAOS_CHAOS`/config rather than hardcoded
            // false, so an operator who works in chaos mode can say so once in
            // `/config` instead of retyping `/chaos on` every launch.
            chaos_mode: kaos_core::chaos::enabled(),
            auto_mode: kaos_core::auto::enabled(),
            queue: Vec::new(),
            rebis_runs: Vec::new(),
            rebis_run_choice: 0,
            run_graph_view: None,
            rebis_input: None,
            rebis_fork: None,
            background_runs: false,
            #[cfg(feature = "browser")]
            pending_browser: None,
            #[cfg(feature = "browser")]
            browser_asked: false,
            rebis_run_top: 0,
            next_rebis_run_id: 1,
            last_detached_scan: None,
            session_id: gen_uuid(),
            quit: false,
            confirmation: None,
            confirm_quit: false,
            // Captured by default so selection understands pane boundaries.
            mouse_captured: true,
            text_panes: Vec::new(),
            text_selection: None,
            clipboard: None,
        };
        app.splash();
        #[cfg(not(test))]
        app.sync_detached_runs();
        app
    }

    fn splash(&mut self) {
        self.push_line(Line::raw(""));
        self.push_line(Line::from(Span::styled("Kaos", primary_bold())));
        self.push_line(Line::from(Span::styled(
            "Say what you want done. /cast runs one task, /help lists the rest.",
            Style::new().fg(C_ASH()),
        )));
        self.push_line(Line::raw(""));
    }

    /// Snapshot the already-rendered pane cells, then paint the active clipped
    /// selection over them. Text extraction therefore sees the real display but
    /// never crosses from one pane into another.
    fn capture_text_panes(&mut self, f: &mut Frame, regions: &[TextPaneRegion]) {
        let buffer = f.buffer_mut();
        self.text_panes = regions
            .iter()
            .copied()
            .filter(|region| {
                region.area.width > 0
                    && region.area.height > 0
                    && region.content_left < region.area.right()
            })
            .map(|region| snapshot_text_pane(buffer, region))
            .collect();

        let Some(selection) = &self.text_selection else {
            return;
        };
        let Some(pane) = self
            .text_panes
            .iter()
            .find(|pane| pane.kind == selection.pane)
        else {
            self.text_selection = None;
            return;
        };
        highlight_pane_selection(buffer, pane.content_area(), selection);
    }

    fn begin_pane_selection(&mut self, column: u16, row: u16) -> bool {
        let position = Position { x: column, y: row };
        let Some(pane) = self
            .text_panes
            .iter()
            .find(|pane| point_in_rect(position, pane.area))
        else {
            self.text_selection = None;
            return false;
        };
        let position = clamp_to_rect(position, pane.content_area());
        self.text_selection = Some(PaneSelection {
            pane: pane.kind,
            anchor: position,
            head: position,
            dragged: false,
            copied_text: String::new(),
        });
        true
    }

    fn drag_pane_selection(&mut self, column: u16, row: u16) -> bool {
        let dragging_chat = {
            let Some(selection) = &mut self.text_selection else {
                return false;
            };
            let Some(pane) = self
                .text_panes
                .iter()
                .find(|pane| pane.kind == selection.pane)
            else {
                return false;
            };
            selection.head = clamp_to_rect(Position { x: column, y: row }, pane.content_area());
            selection.dragged |= selection.head != selection.anchor;
            selection.dragged && selection.pane == TextPaneKind::Chat
        };
        // A real drag over the chat transcript means the reader has left the
        // live tail to copy something. Stop auto-following so new streamed
        // output does not scroll the transcript — and thus the highlighted
        // range — out from under the cursor mid-selection. A bare click never
        // reaches here (it stays `dragged == false`), so it leaves follow
        // alone; End or scrolling back to the bottom re-follows as usual.
        if dragging_chat {
            self.follow = false;
        }
        true
    }

    /// Finish a drag and return whether it was a selection (rather than a
    /// click), which pane owned it, and the pane-local text copied.
    fn finish_pane_selection(
        &mut self,
        column: u16,
        row: u16,
    ) -> Option<(bool, TextPaneKind, String)> {
        self.drag_pane_selection(column, row);
        let selection = self.text_selection.as_mut()?;
        if !selection.dragged {
            let pane = selection.pane;
            self.text_selection = None;
            return Some((false, pane, String::new()));
        }
        let pane = self
            .text_panes
            .iter()
            .find(|pane| pane.kind == selection.pane)?;
        let text = selected_pane_text(pane, selection);
        selection.copied_text.clone_from(&text);
        Some((true, selection.pane, text))
    }

    fn announce_pane_copy(&mut self, pane: TextPaneKind, text: &str, copied: bool) {
        let message = if text.is_empty() {
            format!("empty {} selection", pane.label())
        } else if copied {
            format!(
                "copied {} character(s) from {} · /mouse off uses raw terminal selection",
                text.chars().count(),
                pane.label()
            )
        } else {
            format!(
                "selected {} text, but the terminal clipboard refused it",
                pane.label()
            )
        };
        if let Some(workspace) = &mut self.rebis {
            workspace.message = message;
        } else {
            self.activity = message;
        }
    }

    /// Copy the active pane-local drag selection without changing focus,
    /// cancelling a job, or clearing the highlighted range.
    fn copy_active_pane_selection(&mut self) {
        let selected = self.text_selection.as_ref().and_then(|selection| {
            self.text_panes
                .iter()
                .find(|pane| pane.kind == selection.pane)
                .map(|pane| {
                    let text = if selection.copied_text.is_empty() {
                        selected_pane_text(pane, selection)
                    } else {
                        selection.copied_text.clone()
                    };
                    (selection.pane, text)
                })
        });
        let Some((pane, text)) = selected else {
            let message = "no active pane selection · drag over text first".to_string();
            if let Some(workspace) = &mut self.rebis {
                workspace.message = message;
            } else {
                self.activity = message;
            }
            return;
        };
        let copied = text.is_empty() || self.copy_to_clipboard(&text).is_ok();
        self.announce_pane_copy(pane, &text, copied);
    }

    /// Put pane text on the native desktop clipboard when available. Retaining
    /// the `Clipboard` in `App` keeps Linux clipboard ownership alive; OSC-52
    /// remains useful over SSH and in terminals without a desktop connection.
    fn copy_to_clipboard(&mut self, text: &str) -> io::Result<()> {
        #[cfg(not(test))]
        {
            if self.clipboard.is_none() {
                self.clipboard = arboard::Clipboard::new().ok();
            }
            if let Some(clipboard) = &mut self.clipboard {
                if clipboard.set_text(text.to_string()).is_ok() {
                    return Ok(());
                }
                // Reconnect on the next copy if the compositor/X server went
                // away while Kaos was running.
                self.clipboard = None;
            }
            copy_to_terminal_clipboard(text)
        }
        #[cfg(test)]
        {
            // Unit tests exercise routing without touching the developer's
            // real desktop clipboard.
            let _ = &mut self.clipboard;
            copy_to_terminal_clipboard(text)
        }
    }

    fn register_rebis_run(&mut self, request: &RunRequest, state: RebisRunState) -> u64 {
        self.register_rebis_run_with_mode(request, state, false)
    }

    fn register_rebis_run_with_mode(
        &mut self,
        request: &RunRequest,
        state: RebisRunState,
        parallel: bool,
    ) -> u64 {
        self.register_rebis_run_under(
            request,
            state,
            parallel,
            kaos_core::run_model::Lineage::root(),
        )
    }

    /// Register a run at a given place in the tree of runs.
    ///
    /// The two-argument forms above are this with a root lineage; a run a child
    /// asked for comes through here with the asking run's lineage extended.
    fn register_rebis_run_under(
        &mut self,
        request: &RunRequest,
        state: RebisRunState,
        parallel: bool,
        lineage: kaos_core::run_model::Lineage,
    ) -> u64 {
        self.prune_rebis_run_history();
        let id = self.next_rebis_run_id;
        self.next_rebis_run_id += 1;
        let now = Instant::now();
        let already_started = matches!(
            state,
            RebisRunState::Running
                | RebisRunState::Complete
                | RebisRunState::Abstained
                | RebisRunState::Cancelled
        );
        let already_finished = matches!(
            state,
            RebisRunState::Complete | RebisRunState::Abstained | RebisRunState::Cancelled
        );
        let workspace = if self.config_editor {
            self.config_return_rebis
                .as_ref()
                .or(self.suspended_rebis.as_ref())
        } else {
            self.rebis.as_ref().or(self.suspended_rebis.as_ref())
        };
        let saved_identity = workspace.and_then(|workspace| {
            workspace.current_sigil().map(|name| {
                let (run_path, checkpoint_path) = workspace.sigil_resume_paths(name);
                (name.to_string(), run_path, checkpoint_path)
            })
        });
        // The run's own directory, made before the row exists so every sidecar
        // below is one of its files rather than a name only this app knows.
        // See `RebisRunEntry::sandbox` for what the temp-dir fallback costs.
        let sandbox = kaos_core::sandbox::Sandbox::create().ok();
        if let Some(sandbox) = &sandbox {
            let _ = sandbox.write_program(&request.source);
            let _ = sandbox.write_manifest(&kaos_core::sandbox::Manifest {
                cwd: self.cwd.clone(),
                program_root: request
                    .program_root
                    .as_ref()
                    .map(|root| absolute_run_path(root, &self.cwd)),
                source_path: None,
                checkpoint: Some(sandbox.checkpoint()),
                parent: None,
                label: rebis_source_preview(&request.source),
                // The child writes its own flags once it starts; see the
                // attach in `rebis_run_cmd`, which is the only place that
                // knows how the process was actually invoked.
                flags: Vec::new(),
                model: None,
            });
        }
        let session = self.session_id.clone();
        let sidecar = |name: &str, own: fn(&kaos_core::sandbox::Sandbox) -> PathBuf| match &sandbox
        {
            Some(sandbox) => own(sandbox),
            None => std::env::temp_dir().join(format!("kaos-rebis-{session}-{id}.{name}")),
        };
        let checkpoint_path = sidecar("checkpoint", kaos_core::sandbox::Sandbox::checkpoint);
        let directive_path = sidecar("directive", kaos_core::sandbox::Sandbox::directive);
        let inlet_path = sidecar("inlet", kaos_core::sandbox::Sandbox::inlet);
        let nest_path = sidecar("nest", kaos_core::sandbox::Sandbox::nest);
        self.rebis_runs.push(RebisRunEntry {
            id,
            detached: None,
            registry: None,
            detached_pid: None,
            detached_log_read: 0,
            sigil: saved_identity.as_ref().map(|saved| saved.0.clone()),
            saved_run_path: saved_identity.as_ref().map(|saved| saved.1.clone()),
            saved_checkpoint_path: saved_identity.as_ref().map(|saved| saved.2.clone()),
            request: request.clone(),
            checkpoint_path,
            directive_path,
            inlet_path,
            nest_path,
            sandbox,
            working_dir: self.cwd.clone(),
            lineage,
            scope: request.scope,
            preview: rebis_source_preview(&request.source),
            state,
            output: RetainedLog::default(),
            expanded: state == RebisRunState::Running,
            queued_at: now,
            started_at: already_started.then_some(now),
            elapsed: already_finished.then_some(Duration::ZERO),
            parallel,
            chaos: self.chaos_mode,
            paused: false,
            pause_reason: None,
            paused_at: None,
            paused_total: Duration::ZERO,
            step_clock: kaos_core::run_model::StepClock::default(),
            token_ledger: kaos_core::run_model::TokenLedger::default(),
            graph: None,
        });
        self.rebis_run_choice = self.rebis_runs.len() - 1;
        id
    }

    /// The directory a relaunch must use. A manifest can safely fall back to
    /// the run sandbox when a checkout was deleted; the UI's current directory
    /// must never become an implicit fallback for old work.
    fn rebis_run_working_dir(run: &RebisRunEntry) -> PathBuf {
        run.sandbox
            .as_ref()
            .and_then(|sandbox| {
                sandbox
                    .manifest()
                    .map(|manifest| manifest.working_dir(sandbox))
            })
            .unwrap_or_else(|| run.working_dir.clone())
    }

    /// Move a newly restored or nested row back into the directory its parent
    /// recorded. The manifest is kept in lockstep because the CLI can pick the
    /// same run up after this window has gone away.
    fn set_rebis_run_working_dir(&mut self, id: u64, cwd: PathBuf) {
        let Some(run) = self.rebis_runs.iter_mut().find(|run| run.id == id) else {
            return;
        };
        run.working_dir = cwd.clone();
        if let Some(sandbox) = &run.sandbox {
            if let Some(mut manifest) = sandbox.manifest() {
                manifest.cwd = cwd;
                let _ = sandbox.write_manifest(&manifest);
            }
        }
    }

    /// Open every run the children have asked for, beneath whichever asked.
    ///
    /// Drained on each pump rather than at completion, so a program that opens
    /// a run early is visible while it is still going. The same channel and the
    /// same shared ordering the visual editor uses — one protocol, two hosts.
    fn open_requested_rebis_runs(&mut self) {
        let asked = self
            .rebis_runs
            .iter()
            .filter_map(|run| {
                let requests = kaos_core::nest::drain(&run.nest_path);
                (!requests.is_empty()).then_some((
                    run.id,
                    run.request.clone(),
                    run.lineage,
                    Self::rebis_run_working_dir(run),
                    requests,
                ))
            })
            .collect::<Vec<_>>();
        for (parent, request, lineage, working_dir, requests) in asked {
            // The parent's registry id, so the child's own directory can say
            // whose it is. Lineage in memory only lasts as long as this app;
            // written down, the tree is still a tree in the next one.
            let parent_process = self
                .rebis_runs
                .iter()
                .find(|run| run.id == parent)
                .and_then(|run| run.registry.clone().or_else(|| run.detached.clone()));
            for asked in requests {
                let child_request = RunRequest {
                    source: asked.source.clone(),
                    ..request.clone()
                };
                let child = self.register_rebis_run_under(
                    &child_request,
                    RebisRunState::Queued,
                    false,
                    kaos_core::run_model::Lineage::under(parent, lineage),
                );
                self.set_rebis_run_working_dir(child, working_dir.clone());
                if let Some(process) = &parent_process {
                    if let Some(run) = self.rebis_runs.iter().find(|run| run.id == child) {
                        if let (Some(sandbox), Some(mut manifest)) = (
                            run.sandbox.clone(),
                            run.sandbox
                                .as_ref()
                                .and_then(kaos_core::sandbox::Sandbox::manifest),
                        ) {
                            manifest.parent = Some(process.clone());
                            manifest.label = kaos_core::nest::label(&asked, parent);
                            let _ = sandbox.write_manifest(&manifest);
                        }
                    }
                }
                if let Some(run) = self.rebis_runs.iter_mut().find(|run| run.id == parent) {
                    run.output.push(format!(
                        "nested      \u{2325} run #{child} \u{2014} {}",
                        kaos_core::nest::label(&asked, parent)
                    ));
                }
            }
        }
    }

    fn prune_rebis_run_history(&mut self) {
        // A run is evidence, especially when it failed. Automatic history
        // pruning used to erase the oldest terminal run once the list reached
        // 128 entries, taking its checkpoint, trace, and chat context with it.
        // Retention is now user-owned: `u`/Delete is the sole removal path.
        self.clamp_rebis_run_choice();
    }

    fn has_active_jobs(&self) -> bool {
        self.job.is_some()
            || self.sigil_chat_job.is_some()
            || !self.parallel_jobs.is_empty()
            || self.rebis_runs.iter().any(|run| {
                !run.parallel
                    && run.state == RebisRunState::Running
                    && run.paused
                    && self.job_for_run(run.id).is_none()
            })
    }

    fn rebis_run_views(&self) -> Vec<RebisRunView<'_>> {
        rebis_run_views_for(&self.rebis_runs, &self.queue, &self.parallel_gate_queue)
    }

    fn rebis_run_max_top(&self) -> usize {
        let (panel_width, panel_height) = self
            .rebis
            .as_ref()
            .or(self.suspended_rebis.as_ref())
            .and_then(|workspace| workspace.panel_inner)
            .map_or((80, 3), |(_, _, width, height)| (width, height));
        let row_count = rebis_run_display_rows(&self.rebis_run_views(), panel_width as usize).len();
        if row_count == 0 {
            return 0;
        }
        let visible = row_count
            .min(panel_height.saturating_sub(2) as usize)
            .max(1);
        row_count.saturating_sub(visible)
    }

    fn scroll_rebis_runs(&mut self, delta: isize) {
        let max_top = self.rebis_run_max_top();
        self.rebis_run_top = self
            .rebis_run_top
            .min(max_top)
            .saturating_add_signed(delta)
            .min(max_top);
    }

    fn clamp_rebis_run_choice(&mut self) {
        self.rebis_run_choice = if self.rebis_runs.is_empty() {
            0
        } else {
            self.rebis_run_choice.min(self.rebis_runs.len() - 1)
        };
    }

    fn focus_selected_rebis_run(&mut self) {
        self.clamp_rebis_run_choice();
        let views = self.rebis_run_views();
        let panel_width = self
            .rebis
            .as_ref()
            .or(self.suspended_rebis.as_ref())
            .and_then(|workspace| workspace.panel_inner)
            .map_or(80, |(_, _, width, _)| width as usize);
        let rows = rebis_run_display_rows(&views, panel_width);
        let header = rows
            .iter()
            .position(
                |row| matches!(row, RebisRunTreeRow::Header(run) if *run == self.rebis_run_choice),
            )
            .unwrap_or(0);
        self.rebis_run_top = header;
    }

    fn describe_rebis_run_choice(&mut self) {
        self.clamp_rebis_run_choice();
        self.focus_selected_rebis_run();
        let message = self.rebis_runs.get(self.rebis_run_choice).map(|run| {
            let state = match run.state {
                RebisRunState::AwaitingPermission => {
                    "awaiting authority · y once · a sigil · n deny"
                }
                // A queued run has not been paid for yet, which makes it the
                // one moment the price is worth showing. `kaos_core::cost`
                // counts it off the source; a program whose cost the run decides
                // says so rather than reporting a number it cannot stand behind.
                RebisRunState::Queued => &queued_price(&run.request.source),
                RebisRunState::Running
                    if run.paused
                        && run
                            .pause_reason
                            .as_deref()
                            .and_then(crate::rebis_inlet::awaited_port)
                            .is_some() =>
                {
                    "awaiting input · Enter responds · Esc/p leaves it paused · ^C cancels"
                }
                RebisRunState::Running if run.paused => {
                    "paused · p resumes · Tab stream · ↑/↓ scroll · ^C cancels the run"
                }
                RebisRunState::Running => {
                    "running · p pauses · Tab stream · ↑/↓ scroll · ⇧↑ top · ⇧↓ tail · ^C stops the run"
                }
                RebisRunState::Complete => {
                    "complete · Tab stream · ↑/↓ scroll · ⇧↑ top · ⇧↓ tail · Pg scroll · u/Delete removes"
                }
                RebisRunState::Abstained => {
                    "abstained · the work is done and the gate refused it · Tab stream · u/Delete removes"
                }
                RebisRunState::Cancelled => {
                    "cancelled · p resumes from interrupted step · Tab stream · ↑/↓ scroll · u/Delete removes"
                }
            };
            format!(
                "Rebis {} {}/{}{} · {} · {state}",
                run.scope.label(),
                self.rebis_run_choice + 1,
                self.rebis_runs.len(),
                if run.parallel { " · parallel" } else { "" },
                rebis_run_timer(run)
            )
        });
        if let (Some(workspace), Some(message)) = (&mut self.rebis, message) {
            workspace.message = message;
        }
    }

    fn toggle_selected_rebis_run(&mut self) -> bool {
        self.clamp_rebis_run_choice();
        let Some(run) = self.rebis_runs.get_mut(self.rebis_run_choice) else {
            return false;
        };
        run.expanded = !run.expanded;
        self.describe_rebis_run_choice();
        true
    }

    /// The subprocess of the run with `id`, whether it is the active serial job
    /// or one of the independent parallel jobs.
    fn job_for_run(&self, id: u64) -> Option<&Job> {
        if let Some(job) = &self.job {
            if job.rebis_run_id == Some(id) {
                return Some(job);
            }
        }
        self.parallel_jobs
            .iter()
            .find(|job| job.rebis_run_id == Some(id))
    }

    /// Suspend or resume the selected run with `p`. A live child receives
    /// SIGSTOP/SIGCONT. If an interrupted child has already exited, `p` launches
    /// a replacement from the captured request; its prompt journal replays every
    /// completed answer and retries the first unfinished prompt.
    fn toggle_pause_selected_rebis_run(&mut self) -> bool {
        self.clamp_rebis_run_choice();
        let Some(selected) = self.rebis_runs.get(self.rebis_run_choice) else {
            return false;
        };
        // An already-paused run is always allowed through, whatever its state
        // says — the same exemption `kaos-visual` carries, and for the same
        // reason. Only one of the two surfaces had it.
        //
        // Two cases this refused. A checkpoint RESTORED from disk arrives
        // `paused` and not `Running`, and the panel tells the reader "/runs
        // then p resumes" — which p then declined. And a run that failed while
        // stopped is marked terminal, so it could never be woken again, which
        // is exactly the run someone is trying to rescue.
        let resumable_terminal = matches!(
            selected.state,
            RebisRunState::Cancelled | RebisRunState::Complete | RebisRunState::Abstained
        );
        if !selected.paused && !resumable_terminal && selected.state != RebisRunState::Running {
            if let Some(workspace) = &mut self.rebis {
                workspace.message = "this run is queued and has not started yet".to_string();
            }
            return false;
        }
        let id = selected.id;
        let resume = selected.paused || resumable_terminal;
        let request = selected.request.clone();
        let parallel = selected.parallel;
        if resume && self.job_for_run(id).is_none() {
            let checkpoint_path = self
                .rebis_runs
                .iter()
                .find(|run| run.id == id)
                .map(|run| run.checkpoint_path.clone());
            let dropped = checkpoint_path.map_or(0, |path| {
                kaos_workspace::rebis_checkpoint::PromptJournal::at(path).discard_unanswered_tail()
            });
            if let Some(run) = self.rebis_runs.iter_mut().find(|run| run.id == id) {
                resume_rebis_run_clock(run);
                run.output.push(if dropped == 0 {
                    "resumed     ▶ replaying completed steps · retrying interrupted step".to_string()
                } else {
                    format!("resumed     ▶ replaying completed steps · retrying {dropped} unfinished step(s)")
                });
            }
            self.start_rebis_run(id, request, parallel);
            if let Some(workspace) = &mut self.rebis {
                workspace.message =
                    "run resumed from its last completed prompt · failed prompt will retry"
                        .to_string();
            }
            return true;
        }
        let Some(job) = self.job_for_run(id) else {
            if let Some(workspace) = &mut self.rebis {
                workspace.message = "this run has no live subprocess to pause".to_string();
            }
            return false;
        };
        let pid = job
            .child
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .id();
        let owns_process_group = job.owns_process_group;
        // No signal crate: `kill` sends SIGSTOP/SIGCONT to the child or its
        // hosted process group.
        let signal = if resume { "-CONT" } else { "-STOP" };
        let sent = signal_process(pid, owns_process_group, signal);
        if !sent {
            if let Some(workspace) = &mut self.rebis {
                workspace.message = "could not signal the run's subprocess".to_string();
            }
            return false;
        }
        if let Some(run) = self.rebis_runs.iter_mut().find(|run| run.id == id) {
            if resume {
                resume_rebis_run_clock(run);
            } else {
                pause_rebis_run_clock(run, "paused manually");
            }
            run.output.push(if resume {
                "resumed     ▶ run continues at the current prompt".to_string()
            } else {
                "paused      ⏸ run suspended · p resumes".to_string()
            });
        }
        if let Some(workspace) = &mut self.rebis {
            workspace.message = if resume {
                "run resumed".to_string()
            } else {
                "run paused · p resumes".to_string()
            };
        }
        if !resume {
            let _ = self.persist_rebis_run(id);
        }
        true
    }

    /// The selected run and the port it is stopped awaiting input on, if any.
    ///
    /// A run parks at `(& port …)` through the pause protocol with an
    /// `awaiting input on port …` reason; that is what distinguishes it from a
    /// transient or manual pause.
    fn selected_awaiting_input(&self) -> Option<(u64, String)> {
        let run = self.rebis_runs.get(self.rebis_run_choice)?;
        if run.state != RebisRunState::Running || !run.paused {
            return None;
        }
        let reason = run.pause_reason.as_deref()?;
        crate::rebis_inlet::awaited_port(reason).map(|port| (run.id, port.to_string()))
    }

    /// Open input mode on the selected run if it is awaiting input. Returns
    /// whether input mode was entered, so the caller can stop handling the key.
    fn begin_rebis_input(&mut self) -> bool {
        let Some((run, port)) = self.selected_awaiting_input() else {
            return false;
        };
        if let Some(workspace) = &mut self.rebis {
            workspace.message = format!("input for `{port}` · type, Enter delivers, Esc cancels");
        }
        self.rebis_input = Some(RebisInput {
            run,
            port,
            buffer: String::new(),
        });
        true
    }

    /// Route one key into an open input line: type, delete, deliver, or cancel.
    fn on_rebis_input_key(&mut self, code: KeyCode) {
        match code {
            KeyCode::Char(c) => {
                if let Some(input) = &mut self.rebis_input {
                    input.buffer.push(c);
                }
            }
            KeyCode::Backspace => {
                if let Some(input) = &mut self.rebis_input {
                    input.buffer.pop();
                }
            }
            KeyCode::Esc => {
                self.rebis_input = None;
                if let Some(workspace) = &mut self.rebis {
                    workspace.message = "input cancelled · the run stays paused".to_string();
                }
            }
            KeyCode::Enter => self.deliver_rebis_input(),
            _ => {}
        }
    }

    /// Deliver the typed value to the awaiting run's port and resume it.
    fn deliver_rebis_input(&mut self) {
        let Some(input) = self.rebis_input.take() else {
            return;
        };
        let Some(run) = self.rebis_runs.iter().find(|run| run.id == input.run) else {
            return;
        };
        let inlet_path = run.inlet_path.clone();
        if let Err(error) = crate::rebis_inlet::deliver(&inlet_path, &input.port, &input.buffer) {
            if let Some(workspace) = &mut self.rebis {
                workspace.message = format!("could not deliver input: {error}");
            }
            return;
        }
        if let Some(run) = self.rebis_runs.iter_mut().find(|run| run.id == input.run) {
            run.output
                .push(format!("input       → {} · {}", input.port, input.buffer));
        }
        match self.resume_rebis_run_by_id(input.run) {
            Ok(()) => {
                if let Some(workspace) = &mut self.rebis {
                    workspace.message = format!("delivered input to `{}` · resumed", input.port);
                }
            }
            Err(error) => {
                if let Some(workspace) = &mut self.rebis {
                    workspace.message = error;
                }
            }
        }
    }

    /// Reconcile the run browser with background work owned by the filesystem
    /// registry rather than this process.
    ///
    /// This runs once during startup and then periodically. It adopts every
    /// live run left by an earlier Visual/TUI/CLI session, tails new bytes from
    /// its durable log, and asks the OS—not the stale record—whether it ended.
    fn sync_detached_runs(&mut self) {
        const SCAN_EVERY: Duration = Duration::from_secs(1);
        if self
            .last_detached_scan
            .is_some_and(|last| last.elapsed() < SCAN_EVERY)
        {
            return;
        }
        self.last_detached_scan = Some(Instant::now());

        let records = kaos_core::processes::list();
        let visible_records = kaos_core::processes::canonical(records.clone());
        let mut adopted = 0usize;
        // Oldest first. `list` answers newest-first, which is the right order
        // to READ a registry and the wrong one to rebuild a tree from: a child
        // adopted before its parent has no row to be seated under, so every
        // nested run came back as a root of its own and the tree flattened on
        // the first reopen. A run is always started after the run that asked
        // for it, so age is the order the tree can be rebuilt in.
        for record in visible_records.iter().rev() {
            // The run's own directory, which is the one name a record and a row
            // can both be sure of. Read once per record, and used first: a row
            // this app is already streaming from a pipe has no registry id of
            // its own until its child registers, so a match on `detached` alone
            // could never recognise it and the sweep seated a duplicate.
            let record_sandbox =
                kaos_core::processes::control(&record.id, kaos_core::processes::SANDBOX_CONTROL);
            let existing = self.rebis_runs.iter().position(|run| {
                run.detached.as_deref() == Some(record.id.as_str())
                    || run.registry.as_deref() == Some(record.id.as_str())
                    || (run.detached_pid == Some(record.pid) && run.detached.is_some())
                    || record_sandbox.as_deref().is_some_and(|dir| {
                        run.sandbox
                            .as_ref()
                            .is_some_and(|sandbox| sandbox.dir() == dir)
                    })
            });
            let adopted_now = existing.is_none();
            let index = if let Some(index) = existing {
                let run = &mut self.rebis_runs[index];
                // Identity always; control only for a row that has no pipe.
                //
                // A row matched by its own directory may be an ATTACHED run
                // this app is streaming right now. Marking that one `detached`
                // would hand its stop button to the registry and start
                // replaying its output from a log the pipe is already
                // delivering — so the two are set apart, and only a row that
                // was already detached has its stream re-seated.
                run.registry = Some(record.id.clone());
                if run.detached.is_some() && run.detached.as_deref() != Some(record.id.as_str()) {
                    run.detached = Some(record.id.clone());
                    run.detached_log_read = 0;
                    run.output.clear();
                }
                index
            } else {
                // Ended history is already represented by the run that owned
                // it. On reopening, adopt only work that is genuinely alive.
                if !record.alive() {
                    continue;
                }
                // The run's own directory, when it has one. This is the whole
                // of what a second Kaos knows about a run it never launched,
                // and it is the difference between a row that can only be
                // watched and one that can be resumed, answered and understood.
                let sandbox = kaos_core::sandbox::Sandbox::of_process(&record.id);
                let manifest = sandbox
                    .as_ref()
                    .and_then(kaos_core::sandbox::Sandbox::manifest);
                // The program as it was launched, not as an argv reads. The
                // last argument IS the source for a run this Kaos started, but
                // it is whatever the launcher put there for anything else, and
                // a resume from it would re-run the wrong text.
                let source = sandbox
                    .as_ref()
                    .and_then(kaos_core::sandbox::Sandbox::source)
                    .unwrap_or_else(|| {
                        record
                            .argv
                            .last()
                            .cloned()
                            .unwrap_or_else(|| record.argv.join(" "))
                    });
                let request = RunRequest {
                    source,
                    input: String::new(),
                    scope: RunScope::Program,
                    think: None,
                    chat: false,
                    sudo: false,
                    // Where this run's imports resolve, as recorded when it
                    // was launched. Adoption used to leave this empty on the
                    // grounds that nothing here relaunches the process — but
                    // Resume does, from this row, and without the root it
                    // relaunched against whatever directory Kaos happened to
                    // be opened in. That is the failure that reads as a pile
                    // of undefined macros rather than as a missing directory.
                    program_root: manifest
                        .as_ref()
                        .and_then(kaos_core::sandbox::Manifest::resolved_program_root),
                };
                // Under whichever run asked for it. The parent is named by its
                // registry id — the one name that means the same thing in
                // every Kaos — and resolved to whatever row is holding it here.
                let lineage = manifest
                    .as_ref()
                    .and_then(|manifest| manifest.parent.as_deref())
                    .and_then(|parent| {
                        self.rebis_runs
                            .iter()
                            .find(|run| {
                                run.registry.as_deref() == Some(parent)
                                    || run.detached.as_deref() == Some(parent)
                            })
                            .map(|run| (run.id, run.lineage))
                    })
                    .map_or_else(kaos_core::run_model::Lineage::root, |(id, lineage)| {
                        kaos_core::run_model::Lineage::under(id, lineage)
                    });
                let id =
                    self.register_rebis_run_under(&request, RebisRunState::Running, false, lineage);
                let index = self
                    .rebis_runs
                    .iter()
                    .position(|run| run.id == id)
                    .expect("newly registered run exists");
                let run = &mut self.rebis_runs[index];
                run.detached = Some(record.id.clone());
                run.registry = Some(record.id.clone());
                run.detached_pid = Some(record.pid);
                // Registering minted a fresh sandbox for a run that already has
                // one. Take the real one — its journal, its directive, and the
                // file the process is actually writing its nested-run requests
                // into — and drop the empty one rather than leaving it behind.
                if let Some(sandbox) = sandbox {
                    if let Some(unused) = run.sandbox.replace(sandbox.clone()) {
                        unused.discard();
                    }
                    run.checkpoint_path = manifest
                        .as_ref()
                        .and_then(|manifest| manifest.checkpoint.clone())
                        .unwrap_or_else(|| sandbox.checkpoint());
                    run.directive_path = sandbox.directive();
                    run.inlet_path = sandbox.inlet();
                    run.nest_path = sandbox.nest();
                    run.working_dir = manifest
                        .as_ref()
                        .map(|manifest| manifest.working_dir(&sandbox))
                        .unwrap_or_else(|| record.cwd.clone());
                }
                if let Some(path) =
                    kaos_core::processes::control(&record.id, kaos_core::processes::INLET_CONTROL)
                {
                    run.inlet_path = path;
                }
                run.preview = record.label.clone();
                let age = Duration::from_secs(record.age());
                run.queued_at = Instant::now().checked_sub(age).unwrap_or_else(Instant::now);
                run.started_at = Some(run.queued_at);
                adopted += 1;
                index
            };

            let run = &mut self.rebis_runs[index];
            run.detached_pid = Some(record.pid);
            if let Some(path) =
                kaos_core::processes::control(&record.id, kaos_core::processes::INLET_CONTROL)
            {
                run.inlet_path = path;
            }
            let path = record.log();
            if let Ok(mut file) = std::fs::File::open(path) {
                use std::io::{Seek, SeekFrom};
                if file.seek(SeekFrom::Start(run.detached_log_read)).is_ok() {
                    let mut fresh = String::new();
                    if file.read_to_string(&mut fresh).is_ok() && !fresh.is_empty() {
                        run.detached_log_read += fresh.len() as u64;
                        // What the batch ENDS on, not what it passes through.
                        //
                        // A marker records a MOMENT, not a state. Applying each
                        // one as it is read is right while following a live
                        // stream a line at a time and wrong as soon as a batch
                        // is longer than that — and a row picked up on startup
                        // reads from byte zero, so this replayed the entire log
                        // and settled on whatever pause it happened to walk
                        // over. A run that stopped for input, was answered
                        // three lines later and has worked ever since came back
                        // reading PAUSED on that answered question.
                        let mut ends_paused: Option<String> = None;
                        let mut said_anything = false;
                        for line in fresh.lines() {
                            if let Some(reason) = crate::pause::marker_reason(line) {
                                ends_paused = Some(reason.to_string());
                                run.output.push(format!(
                                    "paused      \u{23f8} {reason} \u{00b7} p resumes"
                                ));
                            } else {
                                // A stopped process cannot write, so any output
                                // is proof the run was continued — past a port
                                // wait included, which a delivery this line may
                                // be reporting is what answers.
                                ends_paused = None;
                                said_anything = true;
                                if let Some(path) =
                                    crate::run_graph_view::announced(&strip_ansi(line))
                                {
                                    run.graph = Some(path);
                                }
                                run.output.push(strip_ansi(line));
                            }
                        }
                        match ends_paused {
                            Some(reason) => pause_rebis_run_clock(run, &reason),
                            None if said_anything && run.paused => {
                                resume_rebis_run_clock(run);
                            }
                            None => {}
                        }
                    }
                }
            }
            // The operating system's answer, after the log's.
            //
            // Everything above is read from what the run WROTE, and a marker in
            // a log is a record of a moment, not a state: a run that parked, was
            // continued, and went back to work still has that marker as the last
            // thing it said. Reopening the terminal app therefore replayed the
            // whole log and settled on the last pause in it, so a background run
            // came back reading PAUSED whatever it was actually doing.
            if record.alive() {
                let question = run
                    .pause_reason
                    .as_deref()
                    .is_some_and(|reason| crate::rebis_inlet::awaited_port(reason).is_some());
                if !record.paused() {
                    // Working. A port wait is the child's own protocol and
                    // outlives a momentary disagreement with `ps`, so only a
                    // delivery clears one — everything else is stale.
                    if run.paused && !question {
                        resume_rebis_run_clock(run);
                    }
                } else if adopted_now && !question {
                    // Stopped, with nobody left to continue it.
                    //
                    // `crate::pause::current_run` parks a run with `kill -STOP`
                    // and waits for its host. A background run's host is a Kaos
                    // that has since exited, so every pause but a QUESTION is one
                    // nobody can answer, and the run sits in state `T` for as
                    // long as the app is closed. A question is left parked: it
                    // has an answer coming through the inlet, and continuing it
                    // would make the program carry on WITHOUT the value it
                    // stopped to ask for.
                    //
                    // Only for a run adopted on this pass. A pause somebody made
                    // deliberately a moment ago has to survive the next scan.
                    if kaos_core::processes::resume(&record.id).is_ok() {
                        resume_rebis_run_clock(run);
                        run.output
                            .push("resumed      background run continued \u{00b7} nothing was left to answer it".to_string());
                    }
                }
            }
            if !record.alive() && run.state == RebisRunState::Running && !run.paused {
                finish_rebis_run_clock(run);
                run.state = RebisRunState::Complete;
                run.output
                    .push("finished     background process ended".to_string());
            }
        }
        // Reap/forget may remove a record between scans. A recovered row must
        // not claim RUNNING forever once the registry can no longer identify
        // any process behind it.
        for run in &mut self.rebis_runs {
            let Some(process) = run.detached.as_deref() else {
                continue;
            };
            if run.state == RebisRunState::Running
                && !records.iter().any(|record| record.id == process)
            {
                finish_rebis_run_clock(run);
                run.state = RebisRunState::Complete;
                run.paused = false;
                run.pause_reason = None;
                run.output
                    .push("finished     background record no longer exists".to_string());
            }
        }
        if adopted > 0 {
            self.note(&format!(
                "picked up {adopted} background run{} from the previous Kaos · /runs opens {}",
                if adopted == 1 { "" } else { "s" },
                if adopted == 1 { "it" } else { "them" }
            ));
        }
    }

    /// `/processes` — the detached runs, in the terminal.
    ///
    /// The same registry `kaos processes` and the visual editor read, so all
    /// three agree about what is running without talking to each other.
    /// `/pleroma …`, which is `kaos pleroma …` without leaving the app.
    fn universe_command(&mut self, args: &[String]) {
        let words: Vec<String> = args.get(1..).unwrap_or_default().to_vec();
        match crate::universe_cmd::run_text(&words, kaos_universe::command::Ink::plain()) {
            Ok(text) => {
                for line in text.lines() {
                    self.note(line);
                }
            }
            Err(error) => {
                for line in error.lines() {
                    self.note(line);
                }
            }
        }
    }

    fn processes_command(&mut self, args: &[String]) {
        use kaos_core::processes;
        match args.get(1).map(String::as_str) {
            Some(verb @ ("pause" | "resume" | "continue")) => {
                let Some(id) = args.get(2) else {
                    self.note(&format!("usage: /processes {verb} <id>"));
                    return;
                };
                let (operation, done) = if verb == "pause" {
                    (processes::pause as fn(&str) -> Result<(), String>, "paused")
                } else {
                    (
                        processes::resume as fn(&str) -> Result<(), String>,
                        "resumed",
                    )
                };
                match operation(id) {
                    Ok(()) => self.note(&format!("{done} {id}")),
                    Err(error) => self.note(&error),
                }
            }
            Some("input" | "answer") => {
                let (Some(id), Some(port)) = (args.get(2), args.get(3)) else {
                    self.note("usage: /processes input <id> <port> <value>");
                    return;
                };
                let value = args.get(4..).unwrap_or_default().join(" ");
                if value.is_empty() {
                    self.note("usage: /processes input <id> <port> <value>");
                    return;
                }
                let result = processes::control(id, processes::INLET_CONTROL)
                    .ok_or_else(|| "that run has no recoverable input channel".to_string())
                    .and_then(|inlet| {
                        crate::rebis_inlet::deliver(&inlet, port, &value)
                            .map_err(|error| error.to_string())
                    })
                    .and_then(|()| processes::resume(id));
                match result {
                    Ok(()) => self.note(&format!("delivered {port} to {id} and resumed it")),
                    Err(error) => self.note(&error),
                }
            }
            Some("stop" | "kill") => match args.get(2) {
                Some(id) => match processes::stop(id) {
                    Ok(()) => self.note(&format!("stopped {id}")),
                    Err(error) => self.note(&error),
                },
                None => self.note("usage: /processes stop <id>"),
            },
            Some("log" | "tail") => match args.get(2) {
                Some(id) => match processes::get(id) {
                    Some(record) => {
                        self.note(&format!(
                            "{} \u{00b7} {} \u{00b7} {}",
                            record.id,
                            record.state().label(),
                            record.log().display()
                        ));
                        for line in record.tail(60).lines() {
                            self.note(&format!("  {line}"));
                        }
                    }
                    None => self.note(&format!("no process called {id}")),
                },
                None => self.note("usage: /processes log <id>"),
            },
            Some("forget" | "rm") => match args.get(2) {
                Some(id) => match processes::forget(id) {
                    Ok(()) => self.note(&format!("forgot {id}")),
                    Err(error) => self.note(&error),
                },
                None => self.note("usage: /processes forget <id>"),
            },
            Some("reap") => {
                let dropped = processes::reap();
                self.note(&format!("dropped {dropped} ended record(s)"));
            }
            None | Some("list" | "ls") => {
                let records = processes::canonical(processes::list());
                if records.is_empty() {
                    self.note(
                        "no detached runs \u{00b7} /background on, then run a program, and it \
                         keeps going after Kaos closes",
                    );
                    return;
                }
                for record in &records {
                    self.note(&format!(
                        "{:<12} {:<8} pid {:<7} {}",
                        record.id,
                        record.state().label(),
                        record.pid,
                        record.label
                    ));
                }
                let running = records.iter().filter(|r| r.alive()).count();
                self.note(&format!(
                    "{running} running, {} ended \u{00b7} /processes log <id> \u{00b7} \
                     /processes pause <id> · /processes resume <id> · /processes stop <id>",
                    records.len() - running
                ));
            }
            Some(other) => self.note(&format!(
                "unknown process command: {other} · /processes \
                 [list|pause|resume|stop|log|forget|reap] [id] · /processes input <id> <port> <value>"
            )),
        }
    }

    /// Start a run detached, so it outlives this app.
    ///
    /// Returns whether it was launched. The registry owns it after launch; the
    /// next reconciliation pass adopts it into the ordinary run browser.
    fn launch_detached_run(&mut self, request: &RunRequest) -> bool {
        use kaos_core::processes;
        let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("kaos"));
        // Everything this run is, in a directory of its own, written BEFORE it
        // starts. A detached run is precisely the one that will be picked up by
        // a Kaos that never saw it launched — a different terminal, a different
        // directory, days later — and the only thing that Kaos will hold is a
        // registry record. Without the sandbox that record is a pid and an
        // argv: enough to watch the run and stop it, and not enough to resume
        // it, answer its questions, or know what it is running against.
        let sandbox = match kaos_core::sandbox::Sandbox::create() {
            Ok(sandbox) => sandbox,
            Err(error) => {
                self.note(&format!("could not prepare the run directory: {error}"));
                return false;
            }
        };
        let mut argv = vec![
            "rebis".to_string(),
            "run".to_string(),
            "--allow-tools".to_string(),
        ];
        // A config.rebis governs how this program runs: leave this app's stance
        // out, or the child would read it as typed flags that outrank the file.
        let configured = kaos_core::config::governed_by_program_config(
            request
                .program_root
                .as_ref()
                .map(|root| absolute_run_path(root, &self.cwd))
                .as_deref(),
        );
        if !configured && self.chaos_mode {
            argv.push("--chaos".to_string());
        }
        // A detached run is the case full auto is most for: nobody is watching
        // it, and this app holds no pipe to heal it from. The flag hands the
        // healing to the child's own restart supervisor.
        if !configured && self.auto_mode {
            argv.push("--auto".to_string());
        }
        // The level, so a run started at `low` or `max` is launched at the one
        // it was queued with rather than a flattened switch. Kept even for a
        // configured program: here it is only ever a level typed on `/run`.
        match request.think {
            Some(kaos_core::think::Think::Off) => argv.push("--no-think".to_string()),
            Some(level) => argv.push(format!("--think={}", level.label())),
            None => {}
        }
        // Same reason as the attached path: the argument is buffer text, so the
        // child cannot infer where the program's own modules live. Made
        // absolute against the directory Kaos is standing in NOW, because that
        // is the only moment the relative form means anything — read back in
        // another terminal it would resolve somewhere else entirely.
        let program_root = request
            .program_root
            .as_ref()
            .map(|root| absolute_run_path(root, &self.cwd));
        if let Some(root) = &program_root {
            argv.push(format!("--program-root={}", root.display()));
        }
        argv.push(request.source.clone());
        let label = request
            .source
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty() && !line.starts_with(';'))
            .unwrap_or("(empty)")
            .chars()
            .take(60)
            .collect::<String>();
        // The run, written down before it exists. Whoever opens Kaos next reads
        // this instead of guessing from an argv.
        if let Err(error) = sandbox.write_program(&request.source).and_then(|()| {
            sandbox.write_manifest(&kaos_core::sandbox::Manifest {
                cwd: self.cwd.clone(),
                program_root: program_root.clone(),
                source_path: None,
                checkpoint: Some(sandbox.checkpoint()),
                // A run a person started. Nesting is recorded by the child's
                // own launcher, not here.
                parent: None,
                label: label.clone(),
                flags: Vec::new(),
                model: None,
            })
        }) {
            self.note(&format!("could not prepare the run directory: {error}"));
            return false;
        }
        // Nothing a previous process left in the channels: an inlet still
        // holding a value would be read as the answer to a question this run
        // has not asked yet.
        sandbox.clear_channels();
        // The session's stance travels with it: a detached run started from a
        // chaos session is still a chaos run when nobody is watching.
        //
        // Every channel a detached run needs, and it needs all four. It used to
        // be given only the inlet — so a background run kept no journal (a
        // resume repaid every prompt it had already answered), could not be
        // sent a directive, and, having no nest file, could not open a run
        // beneath itself at all: the one shape of run most likely to want to,
        // since nobody is watching it to do it by hand.
        let env = vec![
            ("KAOS_MODEL".to_string(), self.model.clone()),
            (
                kaos_core::chaos::ENABLE_ENV.to_string(),
                kaos_core::chaos::export(self.chaos_mode).to_string(),
            ),
            (
                kaos_core::auto::ENABLE_ENV.to_string(),
                kaos_core::auto::export(self.auto_mode).to_string(),
            ),
            (crate::pause::ENABLE_ENV.to_string(), "1".to_string()),
            (crate::pause::PROCESS_GROUP_ENV.to_string(), "1".to_string()),
            (
                crate::rebis_inlet::INLET_PATH_ENV.to_string(),
                sandbox.inlet().display().to_string(),
            ),
            (
                crate::rebis_checkpoint::PATH_ENV.to_string(),
                sandbox.checkpoint().display().to_string(),
            ),
            (
                crate::rebis_supervisor::DIRECTIVE_PATH_ENV.to_string(),
                sandbox.directive().display().to_string(),
            ),
            (
                kaos_core::nest::NEST_PATH_ENV.to_string(),
                sandbox.nest().display().to_string(),
            ),
            (
                kaos_core::sandbox::PATH_ENV.to_string(),
                sandbox.dir().display().to_string(),
            ),
        ];
        match processes::spawn_detached(&exe, &argv, &self.cwd, &label, &env) {
            Ok(record) => {
                if let Err(error) =
                    processes::set_control(&record.id, processes::INLET_CONTROL, &sandbox.inlet())
                        .and_then(|()| sandbox.attach(&record.id))
                {
                    let _ = processes::stop(&record.id);
                    self.note(&format!("could not preserve the run controls: {error}"));
                    return false;
                }
                self.note(&format!(
                    "detached {} (pid {}) \u{00b7} it keeps going after Kaos closes",
                    record.id, record.pid
                ));
                self.note(&format!(
                    "  /processes log {} \u{00b7} /processes stop {}",
                    record.id, record.id
                ));
                self.last_detached_scan = None;
                self.sync_detached_runs();
                true
            }
            Err(error) => {
                self.note(&format!("could not detach the run: {error}"));
                false
            }
        }
    }

    /// Raise the browser question before the first run that could browse.
    ///
    /// Returns whether a question was raised, so the caller can hold the run
    /// until it is answered. Silent when there is nothing to ask about: no
    /// browser provisioned means no window is possible either way, and asking
    /// would be offering a choice that does not exist.
    #[cfg(feature = "browser")]
    fn ask_browser_stance(&mut self, label: &str) -> bool {
        if self.browser_asked || self.pending_browser.is_some() {
            return false;
        }
        // Never on top of a question that decides whether the run may act at
        // all. That one is answered first; this one waits for a later run.
        if self.pending_rebis.is_some() || self.pending.is_some() {
            return false;
        }
        if !kaos_browser::ready() {
            // Nothing to choose between. Remember that, so a later run does not
            // ask either.
            self.browser_asked = true;
            return false;
        }
        self.pending_browser = Some(PendingBrowser {
            question: kaos_browser::Question::new(),
            label: label.to_string(),
        });
        true
    }

    /// Route one key into the browser question. Returns whether it was used.
    #[cfg(feature = "browser")]
    fn on_browser_key(&mut self, code: KeyCode) -> bool {
        let Some(pending) = &self.pending_browser else {
            return false;
        };
        let key = match code {
            KeyCode::Char(c) => c,
            KeyCode::Enter => '\r',
            // Escape takes the default too. There is no "cancel" here: the run
            // is going to happen, and the only question is whether you watch.
            KeyCode::Esc => '\r',
            _ => return true,
        };
        let Some(choice) = pending.question.answer(key) else {
            return true;
        };
        self.pending_browser = None;
        self.browser_asked = true;
        // Exported rather than persisted: this is a decision about this
        // session, and a run started from it inherits the stance. `/browser`
        // is how you make it durable.
        std::env::set_var(
            kaos_browser::visibility::VISIBLE_ENV,
            kaos_browser::config::export(choice.visibility.visible()),
        );
        let note = choice.note();
        if choice.visibility.visible() && !kaos_browser::can_watch() {
            self.note(&format!(
                "{note} \u{2014} but the full browser is not provisioned, so pages will \
                 still render headlessly. /browser install after /browser watch fetches it"
            ));
        } else {
            self.note(&note);
        }
        true
    }

    /// Raise the fork screen if this pause is a run stopped at a door.
    ///
    /// Every fork pause is an ordinary awaiting-input pause whose port happens
    /// to name a fork, so this shares the whole detection path with typed input
    /// and differs only in what it puts on screen.
    fn open_rebis_fork(&mut self, run: u64, reason: &str) {
        let Some(port) = crate::rebis_inlet::awaited_port(reason) else {
            return;
        };
        let Some(fork) = kaos_core::binary::parse(port) else {
            return;
        };
        let port = port.to_string();
        // A fork owns the screen, so nothing else may be holding it. A half
        // typed input line belongs to a different, still-paused run and is
        // dropped rather than left invisible underneath.
        self.rebis_input = None;
        self.rebis_fork = Some(RebisFork {
            run,
            port,
            fork,
            // The left door starts under the hand. Not a preference — a
            // starting side has to exist, and `%` reads its branches left to
            // right, so the screen and the source agree on which is first.
            left: true,
        });
    }

    /// Route one key into the fork screen. Returns whether the key was consumed.
    fn on_rebis_fork_key(&mut self, code: KeyCode) -> bool {
        let Some(fork) = &mut self.rebis_fork else {
            return false;
        };
        match code {
            // `h`/`l` beside the arrows because the workspace this run was
            // launched from is modal-vim, and a hand already there should not
            // have to move.
            KeyCode::Left | KeyCode::Char('h') => fork.left = true,
            KeyCode::Right | KeyCode::Char('l') => fork.left = false,
            // Tab flips rather than moving, so one key can be pressed twice to
            // compare the two captions without deciding anything.
            KeyCode::Tab => fork.left = !fork.left,
            KeyCode::Enter | KeyCode::Char(' ') => self.deliver_rebis_fork(),
            // Leaving does not answer. The run stays parked exactly where it
            // was, and the screen comes back with `f` — a fork is the one pause
            // whose question cannot expire.
            KeyCode::Esc => {
                self.rebis_fork = None;
                if let Some(workspace) = &mut self.rebis {
                    workspace.message =
                        "fork left open · the run stays paused · f reopens it".to_string();
                }
            }
            _ => {}
        }
        true
    }

    /// Reopen the fork screen for the selected run, if it is stopped at one.
    fn reopen_rebis_fork(&mut self) -> bool {
        let Some((run, port)) = self.selected_awaiting_input() else {
            return false;
        };
        let reason = crate::rebis_inlet::await_reason(&port);
        self.open_rebis_fork(run, &reason);
        self.rebis_fork.is_some()
    }

    /// Open the door under the hand: deliver its token and let the run go on.
    fn deliver_rebis_fork(&mut self) {
        let Some(fork) = self.rebis_fork.take() else {
            return;
        };
        let Some(run) = self.rebis_runs.iter().find(|run| run.id == fork.run) else {
            return;
        };
        let inlet_path = run.inlet_path.clone();
        let token = kaos_core::binary::Fork::token(fork.left);
        let chosen = fork.fork.caption(fork.left).to_string();
        if let Err(error) = crate::rebis_inlet::deliver(&inlet_path, &fork.port, token) {
            if let Some(workspace) = &mut self.rebis {
                workspace.message = format!("could not open the door: {error}");
            }
            // The delivery failed, so the question still stands. Put the screen
            // back rather than leaving the run parked with nothing asking.
            self.rebis_fork = Some(fork);
            return;
        }
        if let Some(run) = self.rebis_runs.iter_mut().find(|run| run.id == fork.run) {
            // The door NOT taken is named too. A lazy `%` never expands it, so
            // this line is the only record that there was ever a choice here.
            run.output.push(format!(
                "door        → {chosen} · not {}",
                fork.fork.caption(!fork.left)
            ));
        }
        match self.resume_rebis_run_by_id(fork.run) {
            Ok(()) => {
                if let Some(workspace) = &mut self.rebis {
                    workspace.message = format!("opened `{chosen}` · resumed");
                }
            }
            Err(error) => {
                if let Some(workspace) = &mut self.rebis {
                    workspace.message = error;
                }
            }
        }
    }

    /// Pick the door a click landed on, and open it.
    ///
    /// A click decides. The two targets are half a screen each and the screen
    /// only exists while a program is waiting on this question, so there is
    /// nothing else a click in it could have meant.
    fn on_rebis_fork_click(&mut self, column: u16, row: u16, size: (u16, u16)) -> bool {
        let Some(fork) = &mut self.rebis_fork else {
            return false;
        };
        let point = Position::new(column, row);
        let area = Rect::new(0, 0, size.0, size.1);
        let [left, right] = fork_doors(area);
        if left.contains(point) {
            fork.left = true;
        } else if right.contains(point) {
            fork.left = false;
        } else {
            // Inside the screen but on neither door: the title or the key hint.
            // Consumed, so it cannot fall through to the browser underneath.
            return true;
        }
        self.deliver_rebis_fork();
        true
    }

    /// Remove the selected waiting or finished Rebis run without disturbing
    /// chat work, the active subprocess, or any other queued request.
    fn remove_selected_rebis_run(&mut self) -> bool {
        self.clamp_rebis_run_choice();
        let Some(selected) = self.rebis_runs.get(self.rebis_run_choice) else {
            return false;
        };
        if selected.state == RebisRunState::Running {
            if let Some(workspace) = &mut self.rebis {
                workspace.message =
                    "the active run cannot be removed · cancel it first".to_string();
            }
            return false;
        }
        let id = selected.id;
        let scope = selected.scope;
        let checkpoint_path = selected.checkpoint_path.clone();
        let directive_path = selected.directive_path.clone();
        // The run's whole directory goes with the run. This is the ONLY route
        // that deletes one — the registry's own reaper deliberately leaves
        // sandboxes alone, because a dead record is the ordinary end of a
        // background run and its journal is what makes it resumable.
        let sandbox = selected.sandbox.clone();
        let durable_checkpoint = selected.saved_checkpoint_path.as_ref() == Some(&checkpoint_path);
        let was_queued = selected.state == RebisRunState::Queued;
        let was_awaiting_permission = selected.state == RebisRunState::AwaitingPermission;
        if was_awaiting_permission {
            if self.pending_rebis.as_ref().map(|pending| pending.id) != Some(id) {
                return false;
            }
            self.pending_rebis = None;
        } else if was_queued {
            if let Some(queue_index) = self.queue.iter().position(
                |work| matches!(work, QueuedWork::Rebis { id: queued, .. } if *queued == id),
            ) {
                let _ = self.queue.remove(queue_index);
            } else if let Some(queue_index) = self
                .parallel_gate_queue
                .iter()
                .position(|pending| pending.id == id)
            {
                self.parallel_gate_queue.remove(queue_index);
            } else {
                return false;
            }
        }
        self.rebis_runs.remove(self.rebis_run_choice);
        if !durable_checkpoint {
            let _ = std::fs::remove_file(checkpoint_path);
        }
        let _ = std::fs::remove_file(directive_path);
        if let Some(sandbox) = sandbox {
            sandbox.discard();
        }
        self.clamp_rebis_run_choice();
        let label = format!("Rebis {}", scope.label());
        if was_awaiting_permission || was_queued {
            let remaining = self
                .rebis_runs
                .iter()
                .filter(|run| {
                    matches!(
                        run.state,
                        RebisRunState::AwaitingPermission | RebisRunState::Queued
                    )
                })
                .count();
            self.push_line(Line::from(vec![
                Span::styled("↶ unqueued ", Style::new().fg(C_ACCENT())),
                Span::styled(label.clone(), Style::new().fg(C_BONE())),
            ]));
            if let Some(workspace) = &mut self.rebis {
                workspace.message = if remaining == 0 {
                    format!("{label} removed from the queue")
                } else {
                    format!("{label} removed · {remaining} queued Rebis run(s) remain")
                };
            }
        } else if let Some(workspace) = &mut self.rebis {
            workspace.message = format!("{label} removed from run history");
        }
        if was_awaiting_permission {
            self.advance_rebis_gate_queue();
            self.drain_queue();
        }
        true
    }

    /// Append a plain line to the transcript — into the open fold's body if one is
    /// receiving stream output, else at top level.
    fn push_line(&mut self, line: Line<'static>) {
        match self.open_fold {
            Some(i) => {
                if let Some(Entry::Fold(f)) = self.transcript.get_mut(i) {
                    f.body.push(line);
                    return;
                }
                // The open fold vanished (drained) — fall through to top level.
                self.open_fold = None;
                self.transcript.push(Entry::Line(line));
            }
            None => self.transcript.push(Entry::Line(line)),
        }
    }

    /// Route a wheel step through the pane geometry captured by the last draw.
    /// Source scrolling detaches from the stationary edit cursor; keyboard
    /// input reattaches it. Every vertical target clamps at its real end.
    fn on_mouse_scroll(
        &mut self,
        delta: isize,
        column: u16,
        row: u16,
        modifiers: KeyModifiers,
        size: (u16, u16),
    ) {
        self.text_selection = None;
        if self.rebis.is_none() {
            if delta < 0 {
                self.scroll_up(3);
            } else {
                self.scroll_down(3);
            }
            return;
        }
        if self
            .rebis
            .as_mut()
            .is_some_and(RebisWorkspace::dismiss_chaos_star)
        {
            return;
        }
        let position = Position { x: column, y: row };
        let pane = self
            .text_panes
            .iter()
            .find(|pane| point_in_rect(position, pane.area))
            .map(|pane| (pane.kind, pane.content_area()))
            .unwrap_or_else(|| {
                let workspace = self.rebis.as_ref().expect("checked above");
                let kind = if mouse_over_rebis_graph(workspace, column, row, size) {
                    TextPaneKind::RebisPanel
                } else {
                    TextPaneKind::RebisSource
                };
                (kind, Rect::new(0, 0, size.0.max(1), size.1.max(1)))
            });
        let vertical_amount = delta.saturating_mul(3);
        let horizontal_amount = delta.saturating_mul(4);
        match pane.0 {
            TextPaneKind::Chat => {
                if delta < 0 {
                    self.scroll_up(3);
                } else {
                    self.scroll_down(3);
                }
            }
            TextPaneKind::RebisPanel => {
                let runs_visible = self
                    .rebis
                    .as_ref()
                    .is_some_and(|workspace| workspace.runs_visible);
                if modifiers.contains(KeyModifiers::SHIFT) {
                    if let Some(workspace) = &mut self.rebis {
                        workspace.graph_left = workspace
                            .graph_left
                            .saturating_add_signed(horizontal_amount);
                    }
                } else if runs_visible {
                    if let Some(workspace) = &mut self.rebis {
                        workspace.graph_focus = true;
                    }
                    self.scroll_rebis_runs(vertical_amount);
                } else if let Some(workspace) = &mut self.rebis {
                    workspace.scroll_graph_vertical(vertical_amount, pane.1.height as usize);
                }
            }
            TextPaneKind::RebisSource => {
                if let Some(workspace) = &mut self.rebis {
                    if modifiers.contains(KeyModifiers::SHIFT) {
                        workspace
                            .scroll_source_horizontal(horizontal_amount, pane.1.width as usize);
                    } else {
                        workspace.scroll_source_vertical(vertical_amount, pane.1.height as usize);
                    }
                }
            }
        }
    }

    /// Drain every input event the terminal has already buffered, then draw
    /// once.
    ///
    /// Auto-repeat outruns a full redraw: hold a scroll key and the terminal
    /// queues repeats far faster than `draw` + `pump` can retire them. Handling
    /// one event per frame turned that backlog into motion that continued after
    /// the key was released — the scroll kept going on its own. Coalescing the
    /// burst into a single frame makes a held key track the key and stop with
    /// it, and costs nothing when events arrive one at a time.
    ///
    /// The drain is bounded so a paste storm or a stuck key cannot starve
    /// rendering: past the cap we redraw and pick the rest up next frame.
    fn run_loop(&mut self, terminal: &mut DefaultTerminal) -> io::Result<()> {
        /// Events retired per frame before rendering wins the argument.
        const DRAIN_CAP: usize = 256;
        while !self.quit {
            if let Err(e) = terminal.draw(|f| self.draw(f)) {
                if is_transient_io_error(&e) {
                    continue;
                }
                return Err(e);
            }
            self.pump();
            let has_events = match event::poll(Duration::from_millis(50)) {
                Ok(has_events) => has_events,
                Err(e) if is_transient_io_error(&e) => false,
                Err(e) => return Err(e),
            };
            if has_events {
                let mut drained = 0;
                loop {
                    match event::read() {
                        Ok(event) => self.handle_event(event),
                        Err(e) if is_transient_io_error(&e) => break,
                        Err(e) => return Err(e),
                    }
                    drained += 1;
                    let more = match event::poll(Duration::ZERO) {
                        Ok(more) => more,
                        Err(e) if is_transient_io_error(&e) => false,
                        Err(e) => return Err(e),
                    };
                    if self.quit
                        || self.confirmation.is_some()
                        || drained >= DRAIN_CAP
                        || !more
                    {
                        break;
                    }
                }
            }
        }
        Ok(())
    }

    /// Dispatch one terminal event. Split out of [`Self::run_loop`] so the
    /// per-frame drain has a single place to send each event.
    fn handle_event(&mut self, event: Event) {
        if self.confirmation.is_some() && !matches!(event, Event::Key(_) | Event::Resize(..)) {
            return;
        }
        if self.run_graph_view.is_some() && matches!(event, Event::Mouse(_)) {
            return;
        }
        if let Event::Mouse(mouse) = &event {
            if self.cwd_edit.is_some() {
                return;
            }
            if mouse.kind == MouseEventKind::Down(MouseButton::Left)
                && self
                    .cwd_button
                    .contains(Position::new(mouse.column, mouse.row))
            {
                self.text_selection = None;
                self.disarm_quit();
                let mut editor = rebis_workspace::Editor::new(self.cwd.display().to_string());
                editor.set_cursor(editor.source().chars().count());
                self.cwd_edit = Some(editor);
                self.cwd_error = None;
                return;
            }
        }
        match event {
            Event::Key(k) if k.kind == KeyEventKind::Press => {
                self.on_key(k.code, k.modifiers);
            }
            Event::Paste(text) => self.on_paste(&text),
            Event::Mouse(m) => match m.kind {
                MouseEventKind::ScrollUp => self.on_mouse_scroll(
                    -1,
                    m.column,
                    m.row,
                    m.modifiers,
                    crossterm::terminal::size().unwrap_or((80, 24)),
                ),
                MouseEventKind::ScrollDown => self.on_mouse_scroll(
                    1,
                    m.column,
                    m.row,
                    m.modifiers,
                    crossterm::terminal::size().unwrap_or((80, 24)),
                ),
                MouseEventKind::Down(MouseButton::Left) => {
                    // A raised fork is the whole screen, so it answers the
                    // click before anything below it is consulted. On press
                    // rather than release: the doors are not text to select,
                    // and a game that waits for the button to come back up
                    // does not feel like one.
                    if !self.on_rebis_fork_click(
                        m.column,
                        m.row,
                        crossterm::terminal::size().unwrap_or((80, 24)),
                    ) {
                        // The entry star remains a one-event veil. Once it
                        // is gone, defer pane clicks until mouse-up so a drag
                        // can become a clipped text selection instead.
                        let star_visible = self
                            .rebis
                            .as_ref()
                            .is_some_and(RebisWorkspace::chaos_star_visible);
                        if star_visible
                            || (!self.begin_pane_selection(m.column, m.row) && self.rebis.is_some())
                        {
                            self.on_rebis_click(
                                m.column,
                                m.row,
                                crossterm::terminal::size().unwrap_or((80, 24)),
                            );
                        }
                    }
                }
                MouseEventKind::Drag(MouseButton::Left) => {
                    self.drag_pane_selection(m.column, m.row);
                }
                MouseEventKind::Up(MouseButton::Left) => {
                    if let Some((dragged, pane, text)) = self.finish_pane_selection(m.column, m.row)
                    {
                        if dragged {
                            let copied = text.is_empty() || self.copy_to_clipboard(&text).is_ok();
                            self.announce_pane_copy(pane, &text, copied);
                        } else if self.rebis.is_some() {
                            self.on_rebis_click(
                                m.column,
                                m.row,
                                crossterm::terminal::size().unwrap_or((80, 24)),
                            );
                        }
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }

    // ── rendering ──────────────────────────────────────────────────

    fn draw(&mut self, f: &mut Frame) {
        if let Some(view) = &mut self.run_graph_view {
            view.tick();
            view.render(f, f.area());
            if let Some(confirmation) = &self.confirmation {
                confirmation.draw(f);
            }
            return;
        }
        self.draw_content(f);
        let area = f.area();
        let path = short_path(&self.cwd);
        let label = format!(" dir: {path} [change] ");
        let mut maximum = area.width / 2;
        if self.rebis.is_some() {
            // Keep the language legend visible when the directory badge can
            // fit beside it. New operators must not hide the final symbols.
            let legend = 16 + Line::raw(rebis_workspace::REBIS_SYMBOLS.join(" ")).width();
            let available = usize::from(area.width).saturating_sub(legend);
            if available >= 16 {
                maximum = maximum.min(available as u16);
            }
        }
        let width = (Line::raw(&label).width().min(u16::MAX as usize) as u16).min(maximum);
        let room = usize::from(width.saturating_sub(16));
        let mut tail = path.as_str();
        while !tail.is_empty() && Line::raw(tail).width() > room {
            tail = &tail[tail.chars().next().unwrap().len_utf8()..];
        }
        let label = if tail.len() < path.len() {
            format!(" dir: …{tail} [change] ")
        } else {
            label
        };
        self.cwd_button = Rect::new(
            area.right().saturating_sub(width),
            area.y,
            width,
            area.height.min(1),
        );
        f.render_widget(Clear, self.cwd_button);
        f.render_widget(
            Paragraph::new(label).style(
                Style::new()
                    .fg(C_ACCENT())
                    .bg(c_ground())
                    .add_modifier(Modifier::UNDERLINED),
            ),
            self.cwd_button,
        );
        if let Some(editor) = &self.cwd_edit {
            let width = area.width.min(90);
            let height = area.height.min(7);
            let popup = Rect::new(
                area.x + area.width.saturating_sub(width) / 2,
                area.y + area.height.saturating_sub(height) / 2,
                width,
                height,
            );
            let block = Block::default()
                .borders(Borders::ALL)
                .title(" Working directory ")
                .style(Style::new().bg(c_ground()).fg(C_BONE()));
            let inner = block.inner(popup);
            f.render_widget(Clear, popup);
            f.render_widget(block, popup);
            let cursor_width = Line::raw(
                editor
                    .source()
                    .chars()
                    .take(editor.cursor())
                    .collect::<String>(),
            )
            .width();
            let offset = cursor_width.saturating_sub(inner.width.saturating_sub(1) as usize);
            let input = Rect::new(inner.x, inner.y, inner.width, inner.height.min(1));
            f.render_widget(
                Paragraph::new(editor.source()).scroll((0, offset.min(u16::MAX as usize) as u16)),
                input,
            );
            if inner.height > 2 {
                f.render_widget(
                    Paragraph::new("Enter apply · Esc cancel · Ctrl-U clear")
                        .style(Style::new().fg(C_ASH())),
                    Rect::new(inner.x, inner.y + 2, inner.width, 1),
                );
            }
            if let Some(error) = &self.cwd_error {
                if inner.height > 3 {
                    f.render_widget(
                        Paragraph::new(error.as_str()).style(Style::new().fg(C_DANGER())),
                        Rect::new(inner.x, inner.y + 3, inner.width, 1),
                    );
                }
            }
            if input.width > 0 && input.height > 0 {
                f.set_cursor_position((input.x + (cursor_width - offset) as u16, input.y));
            }
        }
        if let Some(confirmation) = &self.confirmation {
            confirmation.draw(f);
        }
    }

    fn draw_content(&mut self, f: &mut Frame) {
        // Paint the ground first. Without this the app inherits whatever the
        // terminal is set to, so light mode would put dark ink on a dark
        // background — the one thing a light theme must not do.
        f.render_widget(
            Block::default().style(Style::new().bg(c_ground()).fg(c_ink())),
            f.area(),
        );
        // The browser question, drawn over whatever is there. Small rather than
        // fullscreen: unlike a fork it is not the work, it is a setting that
        // must be answered before the work starts.
        #[cfg(feature = "browser")]
        if let Some(pending) = &self.pending_browser {
            render_browser_question(f, pending);
            return;
        }
        // A raised fork is the screen. Drawn before the workspace is consulted
        // at all, so nothing underneath can paint over it or capture a pane.
        if let Some(fork) = &self.rebis_fork {
            render_rebis_fork(f, fork);
            return;
        }
        let queue_len = self.queue.len();
        self.clamp_rebis_run_choice();
        let rebis_runs =
            rebis_run_views_for(&self.rebis_runs, &self.queue, &self.parallel_gate_queue);
        let selected_model = self.model.clone();
        let config_editor = self.config_editor;
        if let Some(workspace) = &mut self.rebis {
            let pane_areas = draw_rebis_workspace(
                workspace,
                queue_len,
                &rebis_runs,
                self.rebis_run_choice,
                self.rebis_run_top,
                RebisWorkspaceChrome {
                    selected_model: &selected_model,
                    config_document: config_editor,
                },
                f,
            );
            self.capture_text_panes(f, &pane_areas);
            return;
        }
        // The input field grows as you type or paste. Embedded newlines become
        // real rows and long lines hard-wrap; when the prompt is taller than the
        // screen, a viewport follows the cursor instead of clipping its tail.
        const PROMPT: &str = "❯ ";
        let full_w = f.area().width.max(1) as usize;
        let mut input_cells: Vec<(char, Style)> =
            PROMPT.chars().map(|c| (c, primary_bold())).collect();
        let bone = Style::new().fg(C_BONE());
        input_cells.extend(self.input.chars().map(|c| (c, bone)));
        let input_rows = hard_wrap(&input_cells, full_w);
        let cursor_cell = PROMPT.chars().count() + self.cursor;
        let (cursor_row, cursor_column) = wrapped_cursor(&input_cells, cursor_cell, full_w);
        // Keep at least one transcript row plus the title and footer. Very long
        // prompts use the remaining surface and scroll within it.
        let max_input_h = f.area().height.saturating_sub(3).max(1) as usize;
        let input_h = input_rows.len().min(max_input_h).max(1) as u16;
        let input_top = cursor_row
            .saturating_add(1)
            .saturating_sub(input_h as usize)
            .min(input_rows.len().saturating_sub(input_h as usize));

        let rows = Layout::vertical([
            Constraint::Length(1),       // title
            Constraint::Min(1),          // transcript
            Constraint::Length(input_h), // input (grows with the text)
            Constraint::Length(1),       // status
        ])
        .split(f.area());

        // Title bar.
        let mind = crate::provider::Spec::parse(&self.model).label();
        let mut title_spans = vec![
            Span::styled("Kaos", primary_bold()),
            Span::raw("   "),
            Span::styled(format!("mind:{mind}"), Style::new().fg(C_ASH())),
        ];
        // The whole session's cost so far, across every job this window has
        // run — the two numbers that answer "how much has this chat cost".
        //
        // Split rather than summed: prompt tokens and output tokens are bought
        // at different prices on every metered provider, so a single total is
        // not a cost, and the ratio between them is what says whether a
        // conversation is carrying too much context or writing too much.
        // The output side carries the in-flight estimate, which is what a
        // streaming reply is adding to.
        let mut session = self.session_tokens.total();
        session.output += self.job_tokens.live_estimate();
        if !session.is_empty() {
            title_spans.push(Span::raw("   "));
            title_spans.push(Span::styled(
                format!(
                    "\u{26a1} {}{}",
                    if self.session_tokens.estimating() || self.job_tokens.estimating() {
                        "~"
                    } else {
                        ""
                    },
                    session.summary()
                ),
                Style::new().fg(C_ASH()),
            ));
        }
        f.render_widget(Paragraph::new(Line::from(title_spans)), rows[0]);

        // Transcript. Pre-wrap each line to the body width into display rows (styles
        // preserved), so long output flows onto new lines AND the scroll offset stays
        // exact (1 row per rendered line).
        let body_h = rows[1].height;
        self.view_h = body_h;
        let width = rows[1].width as usize;
        let rendered = self.rendered_lines();
        let wrapped: Vec<Line> = rendered.iter().flat_map(|l| wrap_line(l, width)).collect();
        self.content_rows = wrapped.len() as u16;
        let max_scroll = self.content_rows.saturating_sub(body_h);
        if self.follow {
            self.scroll = max_scroll;
        } else {
            self.scroll = self.scroll.min(max_scroll);
        }
        let body = Paragraph::new(Text::from(wrapped)).scroll((self.scroll, 0));
        f.render_widget(body, rows[1]);

        f.render_widget(
            Paragraph::new(Text::from(input_rows)).scroll((input_top as u16, 0)),
            rows[2],
        );
        let suggestions = if self.input.starts_with('/') {
            main_completions(&self.input)
        } else {
            Vec::new()
        };
        if !suggestions.is_empty() {
            let height = (suggestions.len().min(7) + 2) as u16;
            let width = rows[1].width.min(34);
            let area = Rect::new(
                rows[1].x,
                rows[1].y + rows[1].height.saturating_sub(height),
                width,
                height.min(rows[1].height),
            );
            clear_to_ground(f, area);
            let selected = self.command_choice.min(suggestions.len() - 1);
            let visible = suggestions.len().min(7);
            let start = selected.saturating_sub(visible.saturating_sub(1));
            let lines = suggestions
                .iter()
                .skip(start)
                .take(visible)
                .enumerate()
                .map(|(index, command)| {
                    let index = start + index;
                    Line::from(Span::styled(
                        format!("/{}", command.display),
                        if index == selected {
                            Style::new()
                                .fg(c_ground())
                                .bg(C_SECONDARY())
                                .add_modifier(Modifier::BOLD)
                        } else {
                            Style::new().fg(C_BONE())
                        },
                    ))
                })
                .collect::<Vec<_>>();
            f.render_widget(
                Paragraph::new(lines)
                    .block(Block::default().borders(Borders::ALL).title(" COMMANDS ")),
                area,
            );
        }
        f.set_cursor_position(Position {
            x: rows[2].x + cursor_column as u16,
            y: rows[2].y + cursor_row.saturating_sub(input_top) as u16,
        });

        // Status bar: the yolo question takes precedence, then the live spinner.
        let status = if self.pending.is_some() {
            Line::from(vec![
                Span::styled("grant full authority?  ", primary_bold()),
                Span::styled(
                    "[y] unbound   [n] edits only   [Esc] cancel",
                    Style::new().fg(C_ASH()),
                ),
            ])
        } else {
            self.status_line(&rows, max_scroll)
        };
        render_footer_with_model(f, rows[3], status, &selected_model);
        self.capture_text_panes(f, &[TextPaneRegion::full(TextPaneKind::Chat, rows[1])]);
    }

    /// The normal (non-pending) status line: spinner while working, else hints.
    fn status_line(&self, rows: &[ratatui::layout::Rect], max_scroll: u16) -> Line<'static> {
        match (&self.job, self.job_start) {
            (Some(job), Some(start)) => {
                if let Some(run) = job.rebis_run_id.and_then(|id| {
                    self.rebis_runs
                        .iter()
                        .find(|run| run.id == id && run.paused)
                }) {
                    return Line::from(vec![
                        Span::styled(
                            "Ⅱ paused  ",
                            Style::new().fg(C_ACCENT()).add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(job.label.clone(), Style::new().fg(C_BONE())),
                        Span::styled(
                            format!(
                                "  {} · p resumes",
                                run.pause_reason.as_deref().unwrap_or("waiting")
                            ),
                            Style::new().fg(C_ASH()),
                        ),
                    ]);
                }
                let elapsed = job
                    .rebis_run_id
                    .and_then(|id| self.rebis_runs.iter().find(|run| run.id == id))
                    .map_or_else(|| start.elapsed(), active_rebis_run_elapsed);
                let frame = spin_frame(elapsed);
                let secs = kaos_core::run_model::clock(elapsed);
                // Budget the activity text to the remaining width so it never wraps.
                let queued = if self.queue.is_empty() {
                    String::new()
                } else {
                    format!("  ⧗{}", self.queue.len())
                };
                let parallel = if self.parallel_jobs.is_empty() {
                    String::new()
                } else {
                    format!("  ∥{}", self.parallel_jobs.len())
                };
                let live_tokens = self.job_tokens.live_estimate();
                let live_step =
                    self.chat_step_clock
                        .active()
                        .map_or_else(String::new, |(label, elapsed)| {
                            format!(
                                "  STEP {} {}{}",
                                kaos_core::run_model::clock(elapsed),
                                label,
                                if live_tokens > 0 {
                                    format!(
                                        " \u{00b7} ~{}tok",
                                        kaos_core::tokens::thousands(live_tokens)
                                    )
                                } else {
                                    String::new()
                                }
                            )
                        });
                let head = format!(
                    "{frame} {}  {secs}{parallel}{queued}{live_step}  ",
                    job.label
                );
                let room = (rows[3].width as usize).saturating_sub(head.chars().count() + 3);
                let act = truncate(&self.activity, room.max(4));
                Line::from(vec![
                    Span::styled(format!("{frame} "), primary_bold()),
                    Span::styled(job.label.clone(), Style::new().fg(C_BONE())),
                    Span::styled(format!("  {secs}"), Style::new().fg(C_ASH())),
                    Span::styled(parallel, Style::new().fg(C_SECONDARY())),
                    Span::styled(queued, Style::new().fg(C_ASH())),
                    Span::styled(live_step, Style::new().fg(C_SECONDARY())),
                    Span::styled(
                        "  ".to_string() + &act,
                        Style::new().fg(C_ASH()).add_modifier(Modifier::ITALIC),
                    ),
                ])
            }
            _ if !self.parallel_jobs.is_empty() => Line::from(vec![
                Span::styled(
                    "∥ ",
                    Style::new().fg(C_SECONDARY()).add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!(
                        "{} parallel Rebis run{} active",
                        self.parallel_jobs.len(),
                        if self.parallel_jobs.len() == 1 {
                            ""
                        } else {
                            "s"
                        }
                    ),
                    Style::new().fg(C_BONE()),
                ),
                Span::styled(
                    format!("  ⧗{} serial", self.queue.len()),
                    Style::new().fg(C_ASH()),
                ),
            ]),
            _ if !self.follow => {
                // Scrolled up into the backlog — make it obvious and how to return.
                let above = self.scroll;
                let below = max_scroll.saturating_sub(self.scroll);
                Line::from(vec![
                    Span::styled("\u{25b2} scrollback ", primary_bold()),
                    Span::styled(
                        format!("{above} above · {below} below — PgDn / End to return to live"),
                        Style::new().fg(C_ASH()),
                    ),
                ])
            }
            _ => {
                let folds = self.fold_indices().len();
                let hint = if folds > 0 {
                    format!(
                        "{}   Tab select · Enter fold · ^E all ({folds}) · ↑↓ history · ^L clear · ^C cancel/quit",
                        short_path(&self.cwd)
                    )
                } else {
                    format!(
                        "{}   ↑↓ history · wheel/PgUp scroll · ^L clear · ^C cancel · Esc quit",
                        short_path(&self.cwd)
                    )
                };
                Line::from(Span::styled(hint, Style::new().fg(C_ASH())))
            }
        }
    }

    // ── streaming ──────────────────────────────────────────────────

    fn pump(&mut self) {
        #[cfg(not(test))]
        self.sync_detached_runs();
        self.handle_workspace_events();
        self.open_requested_rebis_runs();
        let mut live_run_changed = false;
        let sigil_chat_poll = self.sigil_chat_job.as_ref().map(|turn| poll_job(&turn.job));
        if let Some(poll) = sigil_chat_poll {
            for line in poll.lines {
                let rendered = match crate::fold::classify(&line) {
                    // Preserve the fold wire format in the source-bound chat
                    // history. The renderer turns these into a collapsible
                    // God-channel outline; flattening them here would make
                    // Tab/Ctrl-E appear to work while leaving no fold to act on.
                    crate::fold::Marker::Open(summary) => Some(format!(
                        "\u{1e}FOLD_OPEN\u{1f}god     ▶ {}",
                        strip_ansi(summary)
                    )),
                    crate::fold::Marker::Close => Some("\u{1e}FOLD_CLOSE".to_string()),
                    // Kept as a marker, so the outline renderer puts it at the
                    // top level rather than inside whatever section is open.
                    crate::fold::Marker::Loud(said) => {
                        Some(format!("\u{1e}FOLD_SAY\u{1f}{}", strip_ansi(said)))
                    }
                    crate::fold::Marker::Line(content) => {
                        let content = strip_ansi(content);
                        (!content.trim().is_empty()).then(|| format!("god     {content}"))
                    }
                };
                if let (Some(workspace), Some(rendered)) =
                    (self.background_rebis_workspace(), rendered)
                {
                    workspace.push_sigil_chat_line(rendered);
                }
            }
            if let Some(code) = poll.done {
                let turn = self
                    .sigil_chat_job
                    .take()
                    .expect("polled sigil-chat job must exist");
                match turn.step {
                    SigilChatStep::Plan => self.finish_sigil_chat_plan(turn, code),
                    SigilChatStep::Act { .. } => self.finish_sigil_chat_turn(turn, code),
                }
            }
        }

        let primary_poll = self.job.as_ref().map(poll_job);
        if let Some(poll) = primary_poll {
            let run_id = self.job.as_ref().and_then(|job| job.rebis_run_id);
            let abraxas_job = self
                .job
                .as_ref()
                .is_some_and(|job| job.label.starts_with("abraxas"));
            if abraxas_job && self.abraxas_said.len() < ABRAXAS_SAID_BYTES {
                for line in &poll.lines {
                    self.abraxas_said.push_str(line);
                    self.abraxas_said.push('\n');
                }
            }
            live_run_changed |= run_id.is_some() && (!poll.lines.is_empty() || poll.done.is_some());
            for line in poll.lines {
                if self.handle_rebis_pause_marker(run_id, &line) {
                    continue;
                }
                self.retain_rebis_stream(run_id, &line, false);
                self.record_reply_line(&line);
                if self.progress.due.is_some() {
                    self.progress.record(&line);
                }
                self.push_stream_line(&line);
            }
            if let Some(code) = poll.done {
                let job = self.job.take().expect("polled primary job must exist");
                // Anything left in this turn's inbox was never taken — the
                // turn ended before reaching another tool boundary, or it ran
                // on a subscription CLI whose own tool loop Kaos does not
                // drive and which therefore has no boundary to offer. Those
                // words have to go somewhere, so they become the next turn.
                self.reclaim_unread(job.inbox.as_deref());
                // The turn is over: fold the streamed reply into the session
                // and persist, so a crash loses nothing already answered.
                self.save_session();
                self.finish_rebis_subprocess(job.rebis_run_id, code, false);
                self.job_start = None;
                self.activity.clear();
                self.status.clear();
                self.chat_step_clock.clear();
                self.job_tokens.clear();
                self.open_fold = None;
                self.fold_depth = 0;
                self.in_code_fence = false;
                let resumable = code != 0 && job.rebis_run_id.is_some();
                let note = if code == 0 {
                    Span::styled("  ● done", Style::new().fg(C_DONE()))
                } else if resumable {
                    Span::styled(
                        "  Ⅱ paused · p retries the unfinished prompt",
                        Style::new().fg(C_ACCENT()),
                    )
                } else {
                    Span::styled(format!("  ● exited ({code})"), Style::new().fg(C_DANGER()))
                };
                self.push_line(Line::from(note));
                self.push_line(Line::raw(""));
                let said = std::mem::take(&mut self.abraxas_said);
                if abraxas_job {
                    if let Some(choice) = kaos_universe::abraxas::choice::of(&said) {
                        self.offer_abraxas_choice(choice);
                    }
                }
            }
        }
        self.pump_progress();
        self.collect_abraxas_btw();

        let parallel_polls = self
            .parallel_jobs
            .iter()
            .enumerate()
            .map(|(index, job)| (index, job.rebis_run_id, job.run_chat_id, poll_job(job)))
            .collect::<Vec<_>>();
        let mut completed = Vec::new();
        for (index, run_id, run_chat_id, poll) in parallel_polls {
            if run_chat_id.is_some() {
                live_run_changed |= !poll.lines.is_empty() || poll.done.is_some();
            }
            live_run_changed |= run_id.is_some() && (!poll.lines.is_empty() || poll.done.is_some());
            for line in poll.lines {
                if let Some(chat_id) = run_chat_id {
                    self.record_run_chat_line(chat_id, &line);
                    self.push_run_chat_stream_line(chat_id, &line);
                    continue;
                }
                if self.handle_rebis_pause_marker(run_id, &line) {
                    continue;
                }
                self.retain_rebis_stream(run_id, &line, true);
                if let Some(run_id) = run_id {
                    self.push_parallel_stream_line(run_id, &line);
                }
            }
            if let Some(code) = poll.done {
                completed.push((index, code));
            }
        }
        for (index, code) in completed.into_iter().rev() {
            let job = self.parallel_jobs.remove(index);
            if let Some(chat_id) = job.run_chat_id {
                self.finish_run_chat(chat_id, code);
                // Same reserved-id rule as the stream prefix: a btw is not a
                // numbered run chat, so it gets its own completion note.
                let label = if chat_id == BTW_ID {
                    "btw".to_string()
                } else {
                    format!("chat run #{chat_id}")
                };
                let note = if code == 0 {
                    Span::styled(format!("  {label} done"), Style::new().fg(C_DONE()))
                } else {
                    Span::styled(
                        format!("  {label} exited ({code})"),
                        Style::new().fg(C_DANGER()),
                    )
                };
                self.push_line(Line::from(note));
                continue;
            }
            self.finish_rebis_subprocess(job.rebis_run_id, code, true);
            let id = job.rebis_run_id.unwrap_or_default();
            let note = if code == 0 {
                Span::styled(format!("  ∥ run #{id} done"), Style::new().fg(C_DONE()))
            } else {
                Span::styled(
                    format!("  ∥ run #{id} paused ({code}) · p retries"),
                    Style::new().fg(C_ACCENT()),
                )
            };
            self.push_line(Line::from(note));
        }

        self.drain_queue();
        // Peer bots keep running while the bound bot is inspected. Refresh the
        // shared snapshot atomically so the God Agent can reread current traces.
        if live_run_changed {
            self.refresh_sigil_chat_run_context();
        }
    }

    /// A Plan subagent finished. Either the turn is already over — Plan
    /// decided nothing needs to change, and its own answer IS the reply —
    /// or exactly one Act subagent gets launched to carry out what Plan
    /// named. Never both a full explanation AND an edit from the same
    /// small call: that split is the whole point of two steps instead of
    /// one.
    fn finish_sigil_chat_plan(&mut self, turn: SigilChatJob, code: i32) {
        if code != 0 {
            if let Some(workspace) = self.background_rebis_workspace() {
                workspace.push_sigil_chat_line(format!(
                    "system  god agent's planning step stopped ({code}); nothing was changed"
                ));
                workspace.set_sigil_chat_busy(false);
            }
            if let Some(id) = turn.run_id.filter(|_| turn.resume_after) {
                self.resume_stopped_run(id);
            }
            return;
        }
        let plan_path = turn.bridge_dir.join(SIGIL_CHAT_PLAN_FILE);
        let decision = std::fs::read_to_string(&plan_path)
            .map_err(|error| format!("could not read {}: {error}", plan_path.display()))
            .and_then(|source| parse_sigil_chat_plan(&source));
        match decision {
            Err(error) => {
                if let Some(workspace) = self.background_rebis_workspace() {
                    workspace.push_sigil_chat_line(format!(
                        "system  god agent's plan was rejected: {error}"
                    ));
                    workspace.set_sigil_chat_busy(false);
                }
                if let Some(id) = turn.run_id.filter(|_| turn.resume_after) {
                    self.resume_stopped_run(id);
                }
            }
            Ok(SigilChatPlanDecision::NoChange(answer)) => {
                if let Some(workspace) = self.background_rebis_workspace() {
                    workspace.push_sigil_chat_line(format!("god     {answer}"));
                    workspace.set_sigil_chat_busy(false);
                }
                if let Some(id) = turn.run_id.filter(|_| turn.resume_after) {
                    self.resume_stopped_run(id);
                }
            }
            Ok(SigilChatPlanDecision::Change(instruction)) => {
                if let Some(workspace) = self.background_rebis_workspace() {
                    workspace.push_sigil_chat_line(format!("system  plan: {instruction} · acting"));
                }
                let task = sigil_chat_act_task(&instruction);
                let launched = self.launch_sigil_chat_subagent(
                    task,
                    SigilChatStep::Act { instruction },
                    turn.base_source,
                    turn.bridge_dir,
                    turn.run_id,
                    turn.resume_after,
                    turn.message,
                );
                if !launched {
                    if let Some(workspace) = self.background_rebis_workspace() {
                        workspace.push_sigil_chat_line(
                            "system  god agent's acting step could not be launched",
                        );
                        workspace.set_sigil_chat_busy(false);
                    }
                    if let Some(id) = turn.run_id.filter(|_| turn.resume_after) {
                        self.resume_stopped_run(id);
                    }
                }
            }
        }
    }

    fn finish_sigil_chat_turn(&mut self, turn: SigilChatJob, code: i32) {
        let source_path = turn.bridge_dir.join("sigil.rebis");
        let proposed = std::fs::read_to_string(&source_path);
        let mut applied_source = None;
        if code != 0 {
            if let Some(workspace) = self.background_rebis_workspace() {
                workspace.push_sigil_chat_line(format!(
                    "system  god agent stopped ({code}); live source was not changed"
                ));
            }
        } else {
            match proposed {
                Err(error) => {
                    if let Some(workspace) = self.background_rebis_workspace() {
                        workspace.push_sigil_chat_line(format!(
                            "system  could not read the proposed source: {error}"
                        ));
                    }
                }
                Ok(proposed) if proposed == turn.base_source => {
                    if let Some(workspace) = self.background_rebis_workspace() {
                        workspace.push_sigil_chat_line("system  source unchanged");
                    }
                }
                Ok(proposed) => {
                    let current_matches = self
                        .background_rebis_workspace()
                        .is_some_and(|workspace| workspace.editor.source() == turn.base_source);
                    if !current_matches {
                        if let Some(workspace) = self.background_rebis_workspace() {
                            workspace.push_sigil_chat_line(format!(
                                "system  source conflict: the editor changed during this turn; proposal retained at {}",
                                source_path.display()
                            ));
                        }
                    } else if let Err(error) = rebis_lang::parse(&proposed) {
                        if let Some(workspace) = self.background_rebis_workspace() {
                            workspace.push_sigil_chat_line(format!(
                                "system  rejected invalid Rebis ({error}); proposal retained at {}",
                                source_path.display()
                            ));
                        }
                    } else {
                        if let Some(workspace) = self.background_rebis_workspace() {
                            workspace.editor.replace(proposed.clone());
                            workspace.refresh();
                            workspace.push_sigil_chat_line(
                                "system  ✓ valid source revision applied to the live editor",
                            );
                        }
                        applied_source = Some(proposed);
                    }
                }
            }
        }

        if let (Some(id), Some(source)) = (turn.run_id, applied_source.as_deref()) {
            self.rewrite_rebis_run_source(id, source);
            self.retire_rebis_child_for_rewrite(id);
            let _ = self.persist_rebis_run(id);
        }

        if turn.resume_after {
            if let Some(id) = turn.run_id {
                if applied_source.is_some() {
                    if let Some(run) = self.rebis_runs.iter().find(|run| run.id == id) {
                        let request = run.request.clone();
                        let parallel = run.parallel;
                        if let Some(run) = self.rebis_runs.iter_mut().find(|run| run.id == id) {
                            run.output.push(
                                "resumed     ▶ source revised · rebuilding from retained prompts"
                                    .to_string(),
                            );
                        }
                        self.start_rebis_run(id, request, parallel);
                    }
                } else {
                    self.resume_stopped_run(id);
                }
            }
        }
        if code == 0 {
            self.apply_sigil_chat_run_controls(&turn.bridge_dir);
        }
        if let Some(workspace) = self.background_rebis_workspace() {
            workspace.set_sigil_chat_busy(false);
        }
    }

    /// Replace every not-yet-launched copy of a run request as well as the
    /// durable browser entry. Completed prompt answers remain in the journal;
    /// exact prompts replay, and the first changed prompt truncates only its
    /// divergent tail.
    fn rewrite_rebis_run_source(&mut self, id: u64, source: &str) {
        if let Some(run) = self.rebis_runs.iter_mut().find(|run| run.id == id) {
            run.request.source = source.to_string();
            run.preview = rebis_source_preview(source);
            pause_rebis_run_clock(run, "source revised by sigil chat");
            run.output.push(
                "source      god-agent revision installed · prompt journal retained".to_string(),
            );
        }
        for work in &mut self.queue {
            if let QueuedWork::Rebis {
                id: queued,
                request,
            } = work
            {
                if *queued == id {
                    request.source = source.to_string();
                }
            }
        }
        if let Some(pending) = &mut self.pending_rebis {
            if pending.id == id {
                pending.request.source = source.to_string();
            }
        }
        for pending in &mut self.parallel_gate_queue {
            if pending.id == id {
                pending.request.source = source.to_string();
            }
        }
    }

    /// A stopped interpreter cannot adopt new syntax in-place. Retire only its
    /// process, deliberately leaving the run state and atomic prompt journal
    /// alive for immediate reconstruction.
    fn retire_rebis_child_for_rewrite(&mut self, id: u64) {
        if self
            .job
            .as_ref()
            .is_some_and(|job| job.rebis_run_id == Some(id))
        {
            let job = self.job.take().expect("checked primary run child");
            let mut child = job
                .child
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if job.owns_process_group {
                let _ = signal_process(child.id(), true, "-KILL");
            } else {
                let _ = child.kill();
            }
            self.job_start = None;
        }
        if let Some(index) = self
            .parallel_jobs
            .iter()
            .position(|job| job.rebis_run_id == Some(id))
        {
            let job = self.parallel_jobs.remove(index);
            let mut child = job
                .child
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if job.owns_process_group {
                let _ = signal_process(child.id(), true, "-KILL");
            } else {
                let _ = child.kill();
            }
        }
    }

    /// Consume the private child-to-parent pause protocol. The control marker
    /// never leaks into user output; the run tree receives one readable event.
    fn handle_rebis_pause_marker(&mut self, run_id: Option<u64>, line: &str) -> bool {
        let Some(reason) = crate::pause::marker_reason(line) else {
            return false;
        };
        let Some(run_id) = run_id else {
            return true;
        };
        let reason = reason.to_string();
        if let Some(run) = self.rebis_runs.iter_mut().find(|run| run.id == run_id) {
            pause_rebis_run_clock(run, &reason);
            run.output
                .push(format!("paused      ⏸ {reason} · p resumes"));
        }
        // A fork raises its screen the moment the run reaches it. Waiting for a
        // keypress first would mean the one question the program cannot proceed
        // without is the one thing the user has to go looking for.
        self.open_rebis_fork(run_id, &reason);
        if let Some(workspace) = self.background_rebis_workspace() {
            workspace.message = format!("Rebis run paused · {reason} · p resumes");
        }
        let _ = self.persist_rebis_run(run_id);
        true
    }

    /// Open the run-graph view: for `spec` (`latest`, a pid, a path) when
    /// given, otherwise for the run selected in the browser, otherwise the
    /// latest graph on this machine.
    fn open_run_graph(&mut self, spec: Option<&str>) {
        let path = match spec.map(str::trim).filter(|s| !s.is_empty()) {
            Some(spec) => kaos_core::run_graph::locate(spec),
            None => self
                .rebis_runs
                .get(self.rebis_run_choice)
                .and_then(|run| {
                    run.graph.clone().filter(|p| p.is_file()).or_else(|| {
                        run.detached_pid
                            .and_then(|pid| kaos_core::run_graph::locate(&pid.to_string()))
                    })
                })
                .or_else(|| {
                    // Only fall back to the newest graph when no run is
                    // selected: the wrong run's graph would be worse than none.
                    self.rebis_runs
                        .is_empty()
                        .then(|| kaos_core::run_graph::locate("latest"))
                        .flatten()
                }),
        };
        match path {
            Some(path) => {
                self.run_graph_view = Some(crate::run_graph_view::RunGraphView::open(&path));
            }
            None => {
                let message = match spec {
                    Some(spec) => format!("watch: no run graph for `{spec}`"),
                    None => "watch: this run has not announced a run graph".to_string(),
                };
                match self.rebis.as_mut() {
                    Some(workspace) => workspace.message = message,
                    None => self.note(&message),
                }
            }
        }
    }

    fn retain_rebis_stream(&mut self, run_id: Option<u64>, line: &str, parallel: bool) {
        let Some(run_id) = run_id else {
            return;
        };
        let plain = strip_ansi(line);
        if let Some(run) = self.rebis_runs.iter_mut().find(|run| run.id == run_id) {
            if let Some(path) = crate::run_graph_view::announced(&plain) {
                run.graph = Some(path);
            }
            run.step_clock.observe(line);
            run.token_ledger.observe(line);
            // Ordinary output after a transient marker proves the armed retry
            // resumed. Clear the stale UI pause without waiting for a person.
            if run.paused
                && run
                    .pause_reason
                    .as_deref()
                    .is_some_and(crate::pause::retryable_model_error)
            {
                resume_rebis_run_clock(run);
                run.output
                    .push("recovered   ▶ provider connection restored".to_string());
            }
            run.output.push(plain.clone());
        }
        if !parallel {
            if let Some(workspace) = self.background_rebis_workspace() {
                workspace.push_run_output(&plain);
            }
        }
    }

    fn finish_rebis_subprocess(&mut self, run_id: Option<u64>, code: i32, parallel: bool) {
        let Some(run_id) = run_id else {
            return;
        };
        let terminal = matches!(code, 0 | kaos_core::outcome::ABSTAINED_EXIT);
        if let Some(run) = self.rebis_runs.iter_mut().find(|run| run.id == run_id) {
            // An abstention is a run that FINISHED. Treating a non-zero exit as
            // "the child stopped unexpectedly" would report the one outcome this
            // exists to distinguish as a crash — which is the exact confusion
            // `kaos_core::outcome` gives it a separate exit code to prevent.
            if terminal {
                finish_rebis_run_clock(run);
                run.state = if code == 0 {
                    RebisRunState::Complete
                } else {
                    RebisRunState::Abstained
                };
                let _ = std::fs::remove_file(&run.directive_path);
            } else {
                let reason = format!("child stopped unexpectedly ({code})");
                pause_rebis_run_clock(run, &reason);
                run.output.push(format!(
                    "paused      ⏸ {reason} · p retries the first unfinished prompt"
                ));
            }
        }
        // Every retained run remains reconstructible, including a completed
        // or abstained one. Explicit removal owns deleting its run/checkpoint
        // pair; process completion only updates the durable snapshot.
        let _ = self.persist_rebis_run(run_id);
        if !parallel {
            if let Some(workspace) = self.background_rebis_workspace() {
                if terminal {
                    workspace.finish_run(code);
                } else {
                    workspace.pause_run(&format!(
                        "child stopped unexpectedly ({code}) · p retries the unfinished prompt"
                    ));
                }
            }
        }
    }

    /// Parallel subprocesses keep fold markers isolated in their own retained
    /// run trees. The shared chat transcript receives tagged plain activity so
    /// one run can never close or capture another run's fold.
    /// Keep the working chat's progress paragraph on its clock: deliver one
    /// that arrived, ask for the next when it is due, and forget it all once
    /// the turn is over.
    fn pump_progress(&mut self) {
        if self.job.is_none() {
            if self.progress.due.is_some() || self.progress.pending.is_some() {
                self.progress = Progress::default();
            }
            return;
        }
        if let Some(paragraph) = self.progress.take_ready() {
            // Out of the fold, like the agent's own narration: an update
            // folded away inside the step trace is an update nobody reads.
            let held = self.open_fold.take();
            self.push_line(Line::default());
            self.push_line(Line::from(vec![
                Span::styled(
                    "⟡ progress  ",
                    Style::new().fg(C_SECONDARY()).add_modifier(Modifier::BOLD),
                ),
                Span::styled(paragraph, Style::new().fg(C_BONE())),
            ]));
            self.push_line(Line::default());
            self.open_fold = held;
        }
        let request = self
            .session
            .turns
            .iter()
            .rev()
            .find(|turn| turn.role == crate::sessions::Role::User)
            .map_or("", |turn| turn.text.as_str());
        self.progress.poll_due(Instant::now(), &self.model, request);
    }

    fn push_parallel_stream_line(&mut self, run_id: u64, line: &str) {
        let prefix = || {
            Span::styled(
                format!("∥ #{run_id}  "),
                Style::new().fg(C_SECONDARY()).add_modifier(Modifier::BOLD),
            )
        };
        // Already top level here: this path never nests, it tags each line
        // with the run it came from.
        match crate::fold::classify(line) {
            crate::fold::Marker::Open(summary) => {
                let text = format!("▶ {}", strip_ansi(summary));
                if !text.trim().is_empty() {
                    self.push_line(Line::from(vec![
                        prefix(),
                        Span::styled(text, Style::new().fg(C_ASH())),
                    ]));
                }
            }
            crate::fold::Marker::Close => {}
            crate::fold::Marker::Loud(said) => {
                let text = narration_body(&strip_ansi(said));
                if !text.is_empty() {
                    self.push_line(Line::from(vec![
                        prefix(),
                        Span::styled(
                            text,
                            Style::new().fg(C_ACCENT()).add_modifier(Modifier::BOLD),
                        ),
                    ]));
                }
            }
            crate::fold::Marker::Line(said) => {
                let text = strip_ansi(said);
                if !text.trim().is_empty() {
                    self.push_line(Line::from(vec![
                        prefix(),
                        Span::styled(text, Style::new().fg(C_ASH())),
                    ]));
                }
            }
        }
    }

    fn record_run_chat_line(&mut self, id: u64, line: &str) {
        let text = match crate::fold::classify(line) {
            // Keep the wire markers in the private reply buffer. The final
            // answer extractor removes them, while the live transcript uses
            // them to build a collapsible run-chat outline.
            crate::fold::Marker::Open(_)
            | crate::fold::Marker::Close
            | crate::fold::Marker::Loud(_) => line.to_string(),
            crate::fold::Marker::Line(content) => strip_ansi(content),
        };
        if matches!(crate::fold::classify(line), crate::fold::Marker::Line(_))
            && text.trim().is_empty()
        {
            return;
        }
        let reply = self.run_chat_replies.entry(id).or_default();
        if reply.len() >= MAX_RUN_CHAT_REPLY_BYTES {
            return;
        }
        let room = MAX_RUN_CHAT_REPLY_BYTES.saturating_sub(reply.len());
        let mut keep = text.len().min(room.saturating_sub(1));
        while !text.is_char_boundary(keep) {
            keep -= 1;
        }
        reply.push_str(&text[..keep]);
        reply.push('\n');
        if keep < text.len() {
            reply.push_str("[... chat reply truncated ...]\n");
        }
    }

    fn push_run_chat_stream_line(&mut self, id: u64, line: &str) {
        // A btw shares this renderer under the reserved BTW_ID; a raw u64
        // would print as `chat #18446744073709551615`, so label it `btw`.
        let label = if id == BTW_ID {
            "btw".to_string()
        } else {
            format!("chat #{id}")
        };
        let prefix = || {
            Span::styled(
                format!("{label}  "),
                Style::new().fg(C_SECONDARY()).add_modifier(Modifier::BOLD),
            )
        };
        match crate::fold::classify(line) {
            crate::fold::Marker::Open(summary) => {
                if let Some((index, depth)) = self.run_chat_folds.get_mut(&id) {
                    *depth += 1;
                    if let Some(Entry::Fold(fold)) = self.transcript.get_mut(*index) {
                        fold.body.push(Line::from(vec![
                            Span::raw("  "),
                            prefix(),
                            Span::styled(
                                format!("▶ {}", strip_ansi(summary)),
                                Style::new().fg(C_ASH()),
                            ),
                        ]));
                    }
                } else {
                    let summary = ansi_first_line(&format!("{label}  ▶ {}", strip_ansi(summary)));
                    self.transcript.push(Entry::Fold(Fold {
                        summary,
                        body: Vec::new(),
                        collapsed: true,
                    }));
                    self.run_chat_folds
                        .insert(id, (self.transcript.len() - 1, 1));
                }
            }
            crate::fold::Marker::Close => {
                let Some((_, depth)) = self.run_chat_folds.get_mut(&id) else {
                    return;
                };
                *depth = depth.saturating_sub(1);
                if *depth == 0 {
                    self.run_chat_folds.remove(&id);
                }
            }
            // At the top level of the transcript, never inside this run
            // chat's fold: it is a status line, and one folded away is one
            // nobody reads.
            crate::fold::Marker::Loud(said) => {
                let text = narration_body(&strip_ansi(said));
                if text.is_empty() {
                    return;
                }
                // Its own message, bold and full ink weight, spaced off from
                // whatever came before it — not one more `C_ASH()` row.
                self.transcript.push(Entry::Line(Line::default()));
                self.transcript.push(Entry::Line(Line::from(vec![
                    prefix(),
                    Span::styled(
                        text,
                        Style::new().fg(C_ACCENT()).add_modifier(Modifier::BOLD),
                    ),
                ])));
                self.transcript.push(Entry::Line(Line::default()));
            }
            crate::fold::Marker::Line(content) => {
                let text = strip_ansi(content);
                if text.trim().is_empty() {
                    return;
                }
                let rendered =
                    Line::from(vec![prefix(), Span::styled(text, Style::new().fg(C_ASH()))]);
                if let Some((index, _)) = self.run_chat_folds.get(&id).copied() {
                    if let Some(Entry::Fold(fold)) = self.transcript.get_mut(index) {
                        fold.body.push(rendered);
                        return;
                    }
                    self.run_chat_folds.remove(&id);
                }
                // Keep a parallel run chat visible at top level when it has no
                // active section; do not accidentally nest it in the primary
                // serial job's fold.
                self.transcript.push(Entry::Line(rendered));
            }
        }
    }

    fn finish_run_chat(&mut self, id: u64, code: i32) {
        self.run_chat_folds.remove(&id);
        let stream = self.run_chat_replies.remove(&id).unwrap_or_default();
        let answer = if code == 0 {
            kaos_core::chat::extract_chat_reply(&stream)
        } else {
            String::new()
        };
        // A btw rides the same machinery under the reserved BTW_ID, but its
        // turns live in `btw_history`, not `run_chat_history` — write the
        // finished answer where the next `/btw` will actually read it.
        let turns = if id == BTW_ID {
            Some(&mut self.btw_history)
        } else {
            self.run_chat_history.get_mut(&id)
        };
        if let Some(turn) = turns.and_then(|turns| turns.last_mut()) {
            turn.answer = if code != 0 {
                format!("chat subprocess exited with status {code}")
            } else {
                answer
            };
        }
        // The btw conversation trims under the same limits, so a long side
        // chat cannot grow without bound either.
        let turns = if id == BTW_ID {
            Some(&mut self.btw_history)
        } else {
            self.run_chat_history.get_mut(&id)
        };
        if let Some(turns) = turns {
            while turns.len() > MAX_RUN_CHAT_TURNS
                || turns
                    .iter()
                    .map(|turn| turn.question.len() + turn.answer.len())
                    .sum::<usize>()
                    > MAX_RUN_CHAT_REPLY_BYTES
            {
                turns.remove(0);
            }
        }
    }

    /// Handle one streamed line from a running command, interpreting the fold
    /// protocol ([`crate::fold`]): FOLD_OPEN starts a collapsible group, FOLD_CLOSE
    /// ends it, everything else is content routed into the open fold (if any).
    fn push_stream_line(&mut self, s: &str) {
        self.chat_step_clock.observe(s);
        self.job_tokens.observe(s);
        self.session_tokens.observe(s);
        match crate::fold::classify(s) {
            crate::fold::Marker::Open(summary) => {
                self.fold_depth += 1;
                if self.fold_depth > 1 {
                    // A nested fold: render its summary as a body header rather than a
                    // second collapsible level (we render one level deep).
                    self.push_ansi_as_lines(summary);
                } else {
                    let sum_line = ansi_first_line(summary);
                    // Collapsed, except for the composed program. A chaos turn
                    // produces a program, and the argument for the whole stance
                    // is that its cost can be read before it is paid — which a
                    // section nobody thought to expand does not deliver. It is
                    // still a section, so it collapses like any other once read.
                    let composed = kaos_core::chaos::is_composed_section(&strip_ansi(summary));
                    self.transcript.push(Entry::Fold(Fold {
                        summary: sum_line,
                        body: Vec::new(),
                        collapsed: !composed,
                    }));
                    self.open_fold = Some(self.transcript.len() - 1);
                }
            }
            crate::fold::Marker::Close => {
                if self.fold_depth > 0 {
                    self.fold_depth -= 1;
                }
                if self.fold_depth == 0 {
                    self.open_fold = None;
                }
            }
            crate::fold::Marker::Loud(said) => {
                if let Some((title, source)) = kaos_agent::progress::rebis_source(said) {
                    self.transcript.push(Entry::Fold(Fold {
                        summary: Line::from(title),
                        body: source.split('\n').map(|s| Line::from(s.to_owned())).collect(),
                        collapsed: true,
                    }));
                } else {
                    // Out of the fold, whatever is open. `push_line` appends to the
                    // open fold's body, so the narration a turn writes about itself
                    // — written from inside the step trace, because that is where
                    // the facts are — landed in a collapsed section nobody had
                    // expanded. A status line nobody sees is not a status line.
                    let plain = narration_body(&strip_ansi(said));
                    if !plain.is_empty() {
                        self.status.said(&plain);
                        self.activity = self.status.text().to_string();
                    }
                    let held = self.open_fold.take();
                    // A message that arrived, not a row that scrolled past: full
                    // ink weight and bold, blank lines on either side so it reads
                    // as its own thing rather than one more line in the trace —
                    // the same distinction `dim(ASH(), …)` used to erase by
                    // stacking an actual dim attribute on an already-faint tone.
                    if !plain.is_empty() {
                        self.push_line(Line::default());
                        self.push_line(Line::from(Span::styled(
                            plain,
                            Style::new().fg(C_ACCENT()).add_modifier(Modifier::BOLD),
                        )));
                        self.push_line(Line::default());
                    }
                    // Restored, not discarded: the section is still open on the
                    // wire and its remaining lines still belong to it.
                    self.open_fold = held;
                }
            }
            crate::fold::Marker::Line(content) => {
                // Only what the run says about itself, or a known action in
                // prose — never a raw trace line: those are commands, scripts
                // and output, and belong to the trace. See `progress::Status`.
                self.status.line(&strip_ansi(content));
                if !self.status.text().is_empty() {
                    self.activity = self.status.text().to_string();
                }
                match self.markdown_of(content) {
                    Some(line) => self.push_line(line),
                    None => self.push_ansi_as_lines(content),
                }
            }
        }
        // Keep the transcript bounded even while the reader is scrolled up.
        // A paused viewport must not turn an endless subprocess into an endless
        // allocation; the generous low-water trim keeps shifts very rare.
        if self.transcript.len() > 50_000 {
            self.transcript.drain(0..10_000);
            // Indices shifted by 10_000 — rebase or drop the open-fold pointer.
            self.open_fold = self.open_fold.and_then(|i| i.checked_sub(10_000));
            self.sel_fold = None;
        }
        // NB: do NOT force follow here. If the user has scrolled up to read old
        // commands, streaming output must not yank them back to the bottom.
    }

    /// The Markdown reading of a streamed line, when there is one to have.
    ///
    /// Three conditions, and each rules out a line that is not an answer.
    /// Inside a fold is the mechanical trace, which is not prose. A line
    /// carrying escapes was already painted by whatever wrote it, and
    /// restyling it would fight that. A line leading with a protocol tag is
    /// the record rather than the answer — see [`protocol_tag`].
    /// What is left at the top level with none of those is the answer itself.
    fn markdown_of(&mut self, content: &str) -> Option<Line<'static>> {
        if self.fold_depth > 0 || content.contains('\u{1b}') || protocol_tag(content).is_some() {
            // A fence opened inside the answer and still open when a fold
            // arrives would otherwise stay open forever. Nothing here can
            // close it, so the state is simply not advanced by lines this
            // reading does not own.
            return None;
        }
        let fence = content.trim_start().starts_with("```");
        let line = markdown_line(content, self.in_code_fence);
        if fence {
            self.in_code_fence = !self.in_code_fence;
        }
        Some(line)
    }

    /// Parse ANSI content into styled lines and append them (via [`Self::push_line`],
    /// so they land in the open fold's body when one is active).
    fn push_ansi_as_lines(&mut self, s: &str) {
        if !s.contains('\u{1b}') {
            if let Some(tone) = stream_tone(s) {
                self.push_line(Line::from(Span::styled(
                    s.to_string(),
                    Style::new().fg(tone),
                )));
                return;
            }
        }
        match s.into_text() {
            Ok(text) => {
                for line in text.lines {
                    self.push_line(line);
                }
            }
            Err(_) => self.push_line(Line::raw(s.to_string())),
        }
    }

    // ── folds ──────────────────────────────────────────────────────

    /// Transcript indices of every fold, in order (their ordinal is the selection id).
    fn fold_indices(&self) -> Vec<usize> {
        self.transcript
            .iter()
            .enumerate()
            .filter(|(_, e)| matches!(e, Entry::Fold(_)))
            .map(|(i, _)| i)
            .collect()
    }

    /// Move the fold selection by `delta` (+1 next, −1 previous), wrapping. With no
    /// selection yet, the newest fold is chosen — the one a reader most likely wants.
    fn move_fold_selection(&mut self, delta: isize) {
        let n = self.fold_indices().len();
        if n == 0 {
            return;
        }
        let next = match self.sel_fold {
            None => n - 1,
            Some(cur) => {
                let m = n as isize;
                (((cur as isize + delta) % m + m) % m) as usize
            }
        };
        self.sel_fold = Some(next);
        self.follow = false; // reviewing folds means the reader has left the live tail
    }

    /// Toggle the selected fold (collapsed ⇄ expanded). If nothing is selected, act on
    /// the newest fold.
    fn toggle_selected_fold(&mut self) {
        let folds = self.fold_indices();
        if folds.is_empty() {
            return;
        }
        let ord = self
            .sel_fold
            .unwrap_or(folds.len() - 1)
            .min(folds.len() - 1);
        self.sel_fold = Some(ord);
        if let Some(Entry::Fold(f)) = self.transcript.get_mut(folds[ord]) {
            f.collapsed = !f.collapsed;
        }
    }

    /// Expand every fold if any is collapsed, else collapse them all — an outline
    /// toggle for the whole transcript.
    fn toggle_all_folds(&mut self) {
        let any_collapsed = self
            .transcript
            .iter()
            .any(|e| matches!(e, Entry::Fold(f) if f.collapsed));
        for e in &mut self.transcript {
            if let Entry::Fold(f) = e {
                f.collapsed = !any_collapsed;
            }
        }
    }

    /// Flatten the entry list into the styled lines to render, expanding folds that
    /// are open and drawing a caret + line-count header for every fold. The selected
    /// fold's header is marked so the reader can see what a toggle will act on.
    /// A rendered line's text, without its styling.
    fn summary_text(line: &Line<'static>) -> String {
        line.spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect()
    }

    fn rendered_lines(&self) -> Vec<Line<'static>> {
        let sel_idx = self
            .sel_fold
            .and_then(|ord| self.fold_indices().get(ord).copied());
        let mut out = Vec::new();
        for (i, entry) in self.transcript.iter().enumerate() {
            match entry {
                Entry::Line(l) => out.push(l.clone()),
                Entry::Fold(f) => {
                    let selected = Some(i) == sel_idx;
                    let caret = if f.collapsed { "▸" } else { "▾" };
                    let head_style = if selected {
                        primary_bold()
                    } else {
                        Style::new().fg(C_ASH()).add_modifier(Modifier::BOLD)
                    };
                    let mut spans = vec![Span::styled(format!("{caret} "), head_style)];
                    spans.extend(f.summary.spans.iter().cloned());
                    if f.collapsed {
                        spans.push(Span::styled(
                            format!("   ({} lines)", f.body.len()),
                            Style::new().fg(C_ASH()),
                        ));
                    }
                    out.push(Line::from(spans));
                    // Closed, a section still shows its opening lines. A bare
                    // summary — "model turn 3 · 40 lines" — says a step happened
                    // and nothing about what it was, so following a working turn
                    // meant expanding every section in case it was the one that
                    // mattered, and collapsing it again. Painted in ash, so the
                    // eye can tell a preview from the section proper without
                    // reading either: one of them is complete and the other is
                    // not.
                    // A section still being written, and the one carrying the
                    // model's own text, preview their END. Everywhere else the
                    // opening lines say what a step WAS, which is what you want
                    // of something finished; something still arriving is
                    // interesting at the other end, and previewing its first
                    // lines would pin the view to what it said a minute ago and
                    // never move again.
                    let newest = self.open_fold == Some(i)
                        || kaos_core::fold::is_stream_section(&Self::summary_text(&f.summary));
                    let shown: &[Line<'static>] = if !f.collapsed {
                        &f.body
                    } else if Self::summary_text(&f.summary).starts_with(kaos_agent::progress::SOURCE_TITLE) {
                        &[]
                    } else if newest {
                        &f.body[f.body.len().saturating_sub(kaos_core::fold::PREVIEW_LINES)..]
                    } else {
                        &f.body[..f.body.len().min(kaos_core::fold::PREVIEW_LINES)]
                    };
                    for b in shown {
                        // Indent body lines so the group reads as one unit.
                        let mut s = vec![Span::raw("  ")];
                        if f.collapsed {
                            s.push(Span::styled(
                                kaos_core::fold::preview_line(
                                    &b.spans
                                        .iter()
                                        .map(|span| span.content.as_ref())
                                        .collect::<String>(),
                                ),
                                Style::new().fg(C_ASH()),
                            ));
                        } else {
                            s.extend(b.spans.iter().cloned());
                        }
                        out.push(Line::from(s));
                    }
                    if f.collapsed && f.body.len() > shown.len() {
                        out.push(Line::from(Span::styled(
                            format!(
                                "  \u{2026} {} {} \u{00b7} Enter to expand",
                                f.body.len() - shown.len(),
                                if newest { "earlier" } else { "more" }
                            ),
                            Style::new().fg(C_ASH()),
                        )));
                    }
                }
            }
        }
        out
    }

    // ── input ──────────────────────────────────────────────────────

    fn on_key(&mut self, code: KeyCode, mods: KeyModifiers) {
        if self.on_confirmation_key(code, mods) {
            return;
        }
        if let Some(view) = &mut self.run_graph_view {
            if view.key(code, mods) == crate::run_graph_view::Action::Close {
                self.run_graph_view = None;
            }
            return;
        }
        if let Some(editor) = &mut self.cwd_edit {
            match code {
                KeyCode::Esc => {
                    self.cwd_edit = None;
                    self.cwd_error = None;
                }
                KeyCode::Enter => {
                    let path = editor.source().to_string();
                    match self.apply_directory(&path) {
                        Ok(()) => {
                            self.cwd_edit = None;
                            self.cwd_error = None;
                        }
                        Err(error) => self.cwd_error = Some(error),
                    }
                }
                KeyCode::Char('u') if mods.contains(KeyModifiers::CONTROL) => {
                    editor.replace(String::new());
                    self.cwd_error = None;
                }
                KeyCode::Tab => {}
                _ => {
                    if let Some(key) = terminal_edit_key(code) {
                        handle_edit_key(
                            editor,
                            &mut RebisMode::Insert,
                            false,
                            key,
                            EditModifiers {
                                ctrl: mods.contains(KeyModifiers::CONTROL),
                                shift: mods.contains(KeyModifiers::SHIFT),
                            },
                        );
                        self.cwd_error = None;
                    }
                }
            }
            return;
        }
        if selection_copy_shortcut(code, mods) {
            self.copy_active_pane_selection();
            return;
        }
        if ctrl_c_shortcut(code, mods) {
            // Ctrl-C opens a confirmation before stopping work or exiting.
            if self.rebis.is_some() {
                self.workspace_ctrl_c();
            } else {
                self.chat_ctrl_c();
            }
            return;
        }
        // Any key other than ^C answers "stay" to a pending quit confirmation.
        // The key still performs its normal action below.
        self.disarm_quit();
        // A raised fork owns the keyboard as completely as it owns the screen.
        // Ahead of every other modal state because it is the only one whose
        // run cannot make progress on its own: an authority question can be
        // left standing while its run keeps streaming, a fork cannot.
        if self.on_rebis_fork_key(code) {
            return;
        }
        if self.pending_rebis.is_some() {
            let shift = mods.contains(KeyModifiers::SHIFT);
            match code {
                KeyCode::Char('y') | KeyCode::Char('Y') => self.approve_rebis_authority(false),
                KeyCode::Char('a') | KeyCode::Char('A') => self.approve_rebis_authority(true),
                KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                    self.deny_rebis_authority()
                }
                // Raising the authority question also opens the run browser and
                // focuses it, so the question is read there — and the text it is
                // asked about may not fit. Reading has no bearing on the answer,
                // so scrolling stays live while the question stands. Only these
                // keys: everything else waits, since no answer has been given.
                KeyCode::Down if shift => self.rebis_run_top = self.rebis_run_max_top(),
                KeyCode::Up if shift => self.rebis_run_top = 0,
                KeyCode::Down => self.scroll_rebis_runs(1),
                KeyCode::Up => self.scroll_rebis_runs(-1),
                KeyCode::PageDown => self.scroll_rebis_runs(10),
                KeyCode::PageUp => self.scroll_rebis_runs(-10),
                KeyCode::Home => self.rebis_run_top = 0,
                KeyCode::End => self.rebis_run_top = self.rebis_run_max_top(),
                _ => {}
            }
            return;
        }
        // The browser question comes after the authority one: authority decides
        // whether a run may act at all, this only decides whether you watch it,
        // and a question about watching must never sit on top of a question
        // about permission.
        #[cfg(feature = "browser")]
        if self.on_browser_key(code) {
            return;
        }
        if self.rebis.is_some() {
            self.on_rebis_key(code, mods);
            return;
        }
        let ctrl = mods.contains(KeyModifiers::CONTROL);
        // A pending yolo question captures the keyboard until answered.
        if self.pending.is_some() {
            match code {
                KeyCode::Char('y') | KeyCode::Char('Y') => self.decide_yolo(true),
                KeyCode::Char('n') | KeyCode::Char('N') => self.decide_yolo(false),
                KeyCode::Esc => {
                    self.pending = None;
                    self.note("cancelled.");
                }
                _ => {}
            }
            return;
        }
        // Chat keeps `/` as its command prefix. Ctrl-K (or the legacy Ctrl-/)
        // is a convenient way to open that same palette without first clearing
        // the input manually.
        if command_palette_shortcut(code, mods) {
            self.input = "/".to_string();
            self.cursor = 1;
            self.command_choice = 0;
            return;
        }
        if self.input.starts_with('/') {
            let suggestions = main_completions(&self.input);
            if !suggestions.is_empty() {
                match code {
                    KeyCode::Up => {
                        self.command_choice = self.command_choice.saturating_sub(1);
                        return;
                    }
                    KeyCode::Down => {
                        self.command_choice = (self.command_choice + 1).min(suggestions.len() - 1);
                        return;
                    }
                    KeyCode::Tab | KeyCode::BackTab => {
                        let command =
                            suggestions[self.command_choice.min(suggestions.len() - 1)].clone();
                        self.input = format!("/{}", command.insert);
                        self.cursor = self.input.chars().count();
                        return;
                    }
                    KeyCode::Enter => {
                        let command =
                            suggestions[self.command_choice.min(suggestions.len() - 1)].clone();
                        if missing_command_argument(&self.input, &command) {
                            self.input = format!("/{}", command.insert);
                            self.cursor = self.input.chars().count();
                            return;
                        }
                        if !self
                            .input
                            .trim_start_matches('/')
                            .starts_with(command.insert.as_ref())
                        {
                            self.input = format!("/{}", command.insert);
                            self.cursor = self.input.chars().count();
                        }
                        self.submit();
                        return;
                    }
                    _ => {}
                }
            }
        }
        match code {
            KeyCode::Char('d') if ctrl => self.request_quit(),
            KeyCode::Char('l') if ctrl => self.request_clear_transcript(),
            KeyCode::Char('e') if ctrl => self.toggle_all_folds(),
            KeyCode::Char('u') if ctrl => {
                self.request_clear_input();
            }
            // Fold navigation lives on Tab / Shift-Tab; toggling on Enter when the
            // input line is empty (otherwise Enter submits the command).
            KeyCode::Tab => self.move_fold_selection(1),
            KeyCode::BackTab => self.move_fold_selection(-1),
            KeyCode::Esc => self.request_quit(),
            KeyCode::Char(c) if !ctrl => {
                let byte_idx = self.byte_at(self.cursor);
                self.input.insert(byte_idx, c);
                self.cursor += 1;
                self.command_choice = 0;
            }
            KeyCode::Backspace => {
                if self.cursor > 0 {
                    let start = self.byte_at(self.cursor - 1);
                    let end = self.byte_at(self.cursor);
                    self.input.replace_range(start..end, "");
                    self.cursor -= 1;
                    self.command_choice = 0;
                }
            }
            KeyCode::Delete => {
                if self.cursor < self.char_len() {
                    let start = self.byte_at(self.cursor);
                    let end = self.byte_at(self.cursor + 1);
                    self.input.replace_range(start..end, "");
                }
            }
            KeyCode::Left => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Right => self.cursor = (self.cursor + 1).min(self.char_len()),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => {
                // When scrolled up into the backlog, End snaps back to live output;
                // otherwise it moves the input cursor to the end of the line.
                if !self.follow {
                    self.follow = true;
                } else {
                    self.cursor = self.char_len();
                }
            }
            KeyCode::Up => self.history_prev(),
            KeyCode::Down => self.history_next(),
            KeyCode::PageUp => self.scroll_up(self.view_h.max(1)),
            KeyCode::PageDown => self.scroll_down(self.view_h.max(1)),
            KeyCode::Enter => {
                // Empty input + a fold in view → Enter toggles the selected fold;
                // otherwise it submits the command as usual.
                if self.input.is_empty() && !self.fold_indices().is_empty() {
                    self.toggle_selected_fold();
                } else {
                    self.submit();
                }
            }
            _ => {}
        }
    }

    fn on_paste(&mut self, text: &str) {
        if self.confirmation.is_some() {
            return;
        }
        if let Some(editor) = &mut self.cwd_edit {
            let text = text.replace(['\r', '\n'], "");
            handle_edit_key(
                editor,
                &mut RebisMode::Insert,
                false,
                EditKey::Paste(text),
                EditModifiers::default(),
            );
            self.cwd_error = None;
            return;
        }
        if let Some(workspace) = &mut self.rebis {
            // Like a key press, the first paste only dismisses the entry veil.
            if !text.is_empty() && workspace.dismiss_chaos_star() {
                return;
            }
            workspace.follow_source_cursor();
            match workspace.mode {
                RebisMode::Command | RebisMode::KaosCommand => {
                    workspace.command.push_str(text);
                }
                _ => {
                    let effect = handle_edit_key(
                        &mut workspace.editor,
                        &mut workspace.mode,
                        workspace.vim_enabled,
                        EditKey::Paste(text.to_string()),
                        EditModifiers::default(),
                    );
                    if !effect.handled {
                        workspace.message = "enter insert mode with i before pasting".to_string();
                    }
                }
            }
            workspace.refresh();
            return;
        }
        let byte = self.byte_at(self.cursor);
        self.input.insert_str(byte, text);
        self.cursor += text.chars().count();
    }

    /// Route keys to the full-screen Rebis editor. Parsing and graph lowering
    /// happen in `RebisWorkspace::refresh`, which calls `rebis_lang::parse`.
    /// A left click focuses the Rebis pane under the pointer — the mouse
    /// counterpart of Ctrl-W h/l, and the only focus path without vim.
    fn on_rebis_click(&mut self, column: u16, row: u16, size: (u16, u16)) {
        let rebis_runs =
            rebis_run_views_for(&self.rebis_runs, &self.queue, &self.parallel_gate_queue);
        let Some(workspace) = &mut self.rebis else {
            return;
        };
        if workspace.dismiss_chaos_star() {
            return;
        }
        let over_graph = mouse_over_rebis_graph(workspace, column, row, size);
        if over_graph && workspace.runs_visible && !rebis_runs.is_empty() {
            if let Some(panel) = workspace
                .panel_inner
                .map(|(x, y, width, height)| Rect::new(x, y, width, height))
            {
                let run_rows = rebis_run_display_rows(&rebis_runs, panel.width as usize);
                if let Some((area, start, visible)) =
                    rebis_run_browser_layout(panel, run_rows.len(), self.rebis_run_top)
                {
                    let inside = column >= area.x
                        && column < area.right()
                        && row >= area.y
                        && row < area.bottom();
                    if inside {
                        let first_row = area.y + 1;
                        if row >= first_row && (row - first_row) < visible as u16 {
                            let tree_index = start + (row - first_row) as usize;
                            self.rebis_run_choice = match run_rows.get(tree_index) {
                                Some(RebisRunTreeRow::Header(run))
                                | Some(RebisRunTreeRow::Section { run, .. })
                                | Some(RebisRunTreeRow::Output { run, .. }) => *run,
                                None => self.rebis_run_choice,
                            };
                        }
                        workspace.graph_focus = true;
                        let selected = self.rebis_run_choice.min(rebis_runs.len() - 1);
                        workspace.message = format!(
                            "Rebis {} {}/{} · Tab stream · ↑/↓ scroll · ⇧↑ top · ⇧↓ tail · Pg scroll · u/Delete remove",
                            rebis_runs[selected].entry.scope.label(),
                            selected + 1,
                            rebis_runs.len()
                        );
                        return;
                    }
                }
            }
        }
        // A click on a sigil row opens that sigil directly.
        if workspace.click_sigil(column, row) {
            return;
        }
        if over_graph == workspace.graph_focus {
            if !over_graph {
                workspace.follow_source_cursor();
            }
            return;
        }
        workspace.graph_focus = over_graph;
        if !over_graph {
            workspace.follow_source_cursor();
        }
        workspace.message = if over_graph {
            "mandala focus · click the source pane to return".to_string()
        } else {
            "source focus".to_string()
        };
    }

    fn on_rebis_key(&mut self, code: KeyCode, mods: KeyModifiers) {
        if self.on_confirmation_key(code, mods) {
            return;
        }
        if selection_copy_shortcut(code, mods) {
            self.copy_active_pane_selection();
            return;
        }
        if ctrl_c_shortcut(code, mods) {
            self.workspace_ctrl_c();
            return;
        }
        // Any key other than ^C answers "stay" to a pending quit confirmation.
        self.disarm_quit();
        // On first entry the star is a modal, one-interaction veil over the
        // empty editor. Ordinary keys and commands are consumed when it lifts;
        // the global Ctrl-C exit remains immediate.
        if self
            .rebis
            .as_mut()
            .is_some_and(RebisWorkspace::dismiss_chaos_star)
        {
            return;
        }
        let ctrl = mods.contains(KeyModifiers::CONTROL);
        let shift = mods.contains(KeyModifiers::SHIFT);
        if command_palette_shortcut(code, mods) {
            let Some(workspace) = self.rebis.as_mut() else {
                return;
            };
            if workspace.vim_enabled && workspace.mode == RebisMode::Insert {
                workspace.editor.end_insert_session();
            }
            if matches!(workspace.mode, RebisMode::Visual | RebisMode::VisualLine) {
                let linewise = workspace.mode == RebisMode::VisualLine;
                workspace.run_selection = workspace.editor.visual_range(linewise);
                workspace.editor.end_visual();
            }
            workspace.mode = RebisMode::KaosCommand;
            workspace.command.clear();
            workspace.command_choice = 0;
            workspace.editor.clear_pending();
            return;
        }
        // While answering an awaiting run, the keyboard belongs to that input
        // line until the value is delivered or cancelled.
        if self.rebis_input.is_some() {
            self.on_rebis_input_key(code);
            return;
        }
        let rebis_run_count = self.rebis_runs.len();
        let browsing_runs = rebis_run_count > 0
            && self.rebis.as_ref().is_some_and(|workspace| {
                workspace.runs_visible
                    && workspace.graph_focus
                    && !matches!(workspace.mode, RebisMode::Command | RebisMode::KaosCommand)
            });
        if browsing_runs {
            match code {
                // Enter answers whichever kind of question the selected run is
                // stopped on. A fork raises its screen; anything else opens the
                // typed input line.
                KeyCode::Enter => {
                    if self.reopen_rebis_fork() || self.begin_rebis_input() {
                        return;
                    }
                }
                // `f` reopens a fork screen that was dismissed with Esc, from
                // anywhere in the browser rather than only on the selected run's
                // Enter — a parked fork is the one thing in the list that stops
                // the whole run, so it should be one key away.
                KeyCode::Char('f') => {
                    if self.reopen_rebis_fork() {
                        return;
                    }
                }
                KeyCode::Char('j') => {
                    self.rebis_run_choice = (self.rebis_run_choice + 1).min(rebis_run_count - 1);
                    self.describe_rebis_run_choice();
                    return;
                }
                KeyCode::Char('k') => {
                    self.rebis_run_choice = self.rebis_run_choice.saturating_sub(1);
                    self.describe_rebis_run_choice();
                    return;
                }
                KeyCode::Down if shift => {
                    self.rebis_run_top = self.rebis_run_max_top();
                    return;
                }
                KeyCode::Down => {
                    self.scroll_rebis_runs(1);
                    return;
                }
                KeyCode::Up if shift => {
                    self.rebis_run_top = 0;
                    return;
                }
                KeyCode::Up => {
                    self.scroll_rebis_runs(-1);
                    return;
                }
                KeyCode::Tab | KeyCode::BackTab => {
                    self.toggle_selected_rebis_run();
                    return;
                }
                KeyCode::PageDown => {
                    self.scroll_rebis_runs(10);
                    return;
                }
                KeyCode::PageUp => {
                    self.scroll_rebis_runs(-10);
                    return;
                }
                KeyCode::Char('g') | KeyCode::Home => {
                    self.rebis_run_top = 0;
                    return;
                }
                KeyCode::End => {
                    self.rebis_run_top = self.rebis_run_max_top();
                    return;
                }
                KeyCode::Char('p') if !ctrl => {
                    self.toggle_pause_selected_rebis_run();
                    return;
                }
                KeyCode::Char('G') if !ctrl => {
                    self.open_run_graph(None);
                    return;
                }
                KeyCode::Char('c') if !ctrl => {
                    let id = self.rebis_runs[self.rebis_run_choice].id;
                    self.show_run_chat_snapshot(id);
                    let Some(workspace) = self.rebis.as_mut() else {
                        return;
                    };
                    workspace.mode = RebisMode::KaosCommand;
                    workspace.command = format!("chat run {id} ");
                    workspace.command_choice = 0;
                    workspace.message =
                        "run chat · type a question and press Enter · source/output snapshot included"
                            .to_string();
                    return;
                }
                KeyCode::Char('u') if !ctrl => {
                    self.request_remove_rebis_run();
                    return;
                }
                KeyCode::Delete | KeyCode::Backspace => {
                    self.request_remove_rebis_run();
                    return;
                }
                _ => {}
            }
        }
        let mut action = WorkspaceAction::None;
        let mut destructive_workspace_command = None;
        let Some(workspace) = self.rebis.as_mut() else {
            return;
        };

        if workspace.sigil_chat_visible()
            && workspace.graph_focus
            && !matches!(workspace.mode, RebisMode::Command | RebisMode::KaosCommand)
        {
            let visible_rows = workspace
                .panel_inner
                .map_or(1, |(_, _, _, height)| height.saturating_sub(3) as usize);
            match code {
                KeyCode::Esc => {
                    workspace.graph_focus = false;
                    workspace.message =
                        "source focus · /sigil chat returns to the channel".to_string();
                }
                KeyCode::Tab | KeyCode::BackTab => workspace.toggle_sigil_chat_fold(false),
                KeyCode::Char('e') if ctrl => workspace.toggle_sigil_chat_fold(true),
                KeyCode::Enter => {
                    if let Some(message) = workspace.take_sigil_chat_message() {
                        action = WorkspaceAction::SigilChat(message);
                    }
                }
                KeyCode::Char('u') if ctrl => workspace.clear_sigil_chat_input(),
                KeyCode::Char(character) if !ctrl => workspace.insert_sigil_chat_char(character),
                KeyCode::Backspace | KeyCode::Delete => workspace.backspace_sigil_chat(),
                KeyCode::Up => workspace.scroll_graph_vertical(-1, visible_rows),
                KeyCode::Down => workspace.scroll_graph_vertical(1, visible_rows),
                KeyCode::PageUp => workspace.scroll_graph_vertical(-10, visible_rows),
                KeyCode::PageDown => workspace.scroll_graph_vertical(10, visible_rows),
                KeyCode::Home if ctrl || shift => workspace.graph_top = 0,
                KeyCode::End if ctrl || shift => workspace.graph_top = usize::MAX,
                _ => {}
            }
            self.handle_rebis_action(action);
            return;
        }

        if !workspace.graph_focus
            && !matches!(workspace.mode, RebisMode::Command | RebisMode::KaosCommand)
        {
            workspace.follow_source_cursor();
        }

        if workspace.literal_next {
            workspace.literal_next = false;
            if let KeyCode::Char(character) = code {
                workspace.editor.insert(character);
                workspace.refresh();
                workspace.message = format!("inserted literal {character:?}");
            }
            return;
        }
        if ctrl
            && code == KeyCode::Char('v')
            && workspace.mode == RebisMode::Insert
            && !workspace.graph_focus
        {
            workspace.literal_next = true;
            workspace.message = "literal insert · press the next character".to_string();
            return;
        }

        if workspace.window_prefix {
            workspace.window_prefix = false;
            match code {
                KeyCode::Char('l') | KeyCode::Right => {
                    workspace.panel_visible = true;
                    workspace.graph_focus = true;
                    workspace.message = "mandala focus · Ctrl-W h returns to source".to_string();
                }
                KeyCode::Char('h') | KeyCode::Left => {
                    workspace.graph_focus = false;
                    workspace.message = "source focus · Ctrl-W l opens mandala".to_string();
                }
                _ => workspace.message = "unknown Ctrl-W window motion".to_string(),
            }
            return;
        }
        if ctrl && code == KeyCode::Char('w') && !matches!(workspace.mode, RebisMode::Insert) {
            workspace.window_prefix = true;
            workspace.message = "Ctrl-W: h source · l mandala".to_string();
            return;
        }

        if workspace.graph_focus
            && !matches!(workspace.mode, RebisMode::Command | RebisMode::KaosCommand)
        {
            match code {
                KeyCode::Esc => {
                    workspace.graph_focus = false;
                    workspace.message = "source focus".to_string();
                }
                KeyCode::Char(':') => {
                    workspace.mode = RebisMode::Command;
                    workspace.command.clear();
                }
                // In the sigil browser, vertical motion moves the selection
                // and Enter opens it; other views scroll as before.
                KeyCode::Char('j') | KeyCode::Down
                    if workspace.visualization == Visualization::Sigils =>
                {
                    workspace.move_sigil_choice(1);
                }
                KeyCode::Char('k') | KeyCode::Up
                    if workspace.visualization == Visualization::Sigils =>
                {
                    workspace.move_sigil_choice(-1);
                }
                KeyCode::Enter if workspace.visualization == Visualization::Sigils => {
                    workspace.open_selected_sigil();
                }
                KeyCode::Tab | KeyCode::BackTab
                    if workspace.visualization == Visualization::Sigils =>
                {
                    workspace.toggle_selected_folder();
                }
                KeyCode::Char('j') | KeyCode::Down => workspace.graph_top += 1,
                KeyCode::Char('k') | KeyCode::Up => {
                    workspace.graph_top = workspace.graph_top.saturating_sub(1)
                }
                KeyCode::Char('l') | KeyCode::Right => workspace.graph_left += 4,
                KeyCode::Char('h') | KeyCode::Left => {
                    workspace.graph_left = workspace.graph_left.saturating_sub(4)
                }
                KeyCode::PageDown => workspace.graph_top += 10,
                KeyCode::PageUp => workspace.graph_top = workspace.graph_top.saturating_sub(10),
                KeyCode::Home => workspace.graph_left = 0,
                KeyCode::Char('g') => workspace.graph_top = 0,
                _ => {}
            }
            return;
        }

        match workspace.mode {
            RebisMode::Command => match code {
                KeyCode::Esc => {
                    workspace.command.clear();
                    workspace.mode = if workspace.vim_enabled {
                        RebisMode::Normal
                    } else {
                        RebisMode::Insert
                    };
                }
                KeyCode::Char('[') if ctrl => {
                    workspace.command.clear();
                    workspace.mode = if workspace.vim_enabled {
                        RebisMode::Normal
                    } else {
                        RebisMode::Insert
                    };
                }
                KeyCode::Enter => action = workspace.execute_command(),
                KeyCode::Backspace => {
                    workspace.command.pop();
                }
                KeyCode::Char(character) if !ctrl => workspace.command.push(character),
                _ => {}
            },
            RebisMode::KaosCommand => match code {
                KeyCode::Esc => {
                    workspace.command.clear();
                    workspace.mode = if workspace.vim_enabled {
                        RebisMode::Normal
                    } else {
                        RebisMode::Insert
                    };
                }
                KeyCode::Char('[') if ctrl => {
                    workspace.command.clear();
                    workspace.mode = if workspace.vim_enabled {
                        RebisMode::Normal
                    } else {
                        RebisMode::Insert
                    };
                }
                KeyCode::Up => {
                    let count = rebis_completions(&workspace.command).len();
                    if count > 0 {
                        workspace.command_choice = workspace.command_choice.saturating_sub(1);
                    }
                }
                KeyCode::Down => {
                    let count = rebis_completions(&workspace.command).len();
                    if count > 0 {
                        workspace.command_choice = (workspace.command_choice + 1).min(count - 1);
                    }
                }
                KeyCode::Tab | KeyCode::BackTab => {
                    let choices = rebis_completions(&workspace.command);
                    if !choices.is_empty() {
                        workspace.command = choices
                            [workspace.command_choice.min(choices.len() - 1)]
                        .insert
                        .to_string();
                    }
                }
                KeyCode::Enter => {
                    let choices = rebis_completions(&workspace.command);
                    if !choices.is_empty() {
                        let command =
                            choices[workspace.command_choice.min(choices.len() - 1)].clone();
                        if missing_command_argument(&workspace.command, &command) {
                            workspace.command = command.insert.to_string();
                            return;
                        }
                        if !workspace.command.starts_with(command.insert.as_ref()) {
                            workspace.command = command.insert.to_string();
                        }
                    }
                    let command = workspace.command.trim();
                    if command.starts_with("dream forget ") || matches!(command, "format!" | "fmt!")
                    {
                        destructive_workspace_command = Some(command.to_string());
                    } else {
                        action = workspace.execute_kaos_command();
                    }
                }
                KeyCode::Backspace => {
                    workspace.command.pop();
                    workspace.command_choice = 0;
                }
                KeyCode::Char(character) if !ctrl => {
                    workspace.command.push(character);
                    workspace.command_choice = 0;
                }
                _ => {}
            },
            _ => {
                if let Some(key) = terminal_edit_key(code) {
                    let effect = handle_edit_key(
                        &mut workspace.editor,
                        &mut workspace.mode,
                        workspace.vim_enabled,
                        key,
                        EditModifiers { ctrl, shift },
                    );
                    if effect.yanked {
                        workspace.message = "selection yanked".to_string();
                    }
                    if effect.command {
                        workspace.command.clear();
                    }
                    if effect.save {
                        workspace.command = "w".to_string();
                        action = workspace.execute_command();
                    }
                    if effect.unmatched_parenthesis {
                        workspace.message = "no matching structural parenthesis".to_string();
                    }
                }
            }
        }

        if let Some(command) = destructive_workspace_command {
            let (title, message) = if command.starts_with("dream forget ") {
                (
                    "Delete memories?",
                    format!("Permanently delete the saved memories requested by /{command}?"),
                )
            } else {
                (
                    "Discard source comments?",
                    "Format the source and discard its comments?".to_string(),
                )
            };
            self.request_confirmation(title, message, move |app| {
                if let Some(workspace) = &mut app.rebis {
                    workspace.command = command;
                    let action = workspace.execute_kaos_command();
                    app.handle_rebis_action(action);
                }
            });
            return;
        }

        // Motions do not change the AST, but compiling them is cheap and keeping a
        // single refresh point prevents a future edit verb from forgetting it.
        workspace.refresh();
        self.handle_rebis_action(action);
    }

    fn open_rebis(&mut self, path: Option<&str>) {
        if path.is_none() {
            if let Some(workspace) = self.suspended_rebis.take() {
                self.rebis = Some(workspace);
                return;
            }
        }
        match RebisWorkspace::open(self.cwd.clone(), path) {
            Ok(workspace) => self.rebis = Some(workspace),
            Err(error) => self.note(&error),
        }
    }

    fn open_config(&mut self, restore: bool) {
        let path = if restore {
            crate::config::restore_defaults()
        } else {
            crate::config::load().map_err(|error| {
                format!(
                    "could not open {}: {error}",
                    crate::config::path().display()
                )
            })
        };
        match path {
            Ok(path) => self.open_config_path(path, restore),
            Err(error) => self.note(&error),
        }
    }

    /// Open the real Kaos config in the existing editor without destroying an
    /// in-progress Rebis document. `:q` returns to exactly the previous surface.
    fn open_config_path(&mut self, path: PathBuf, restored: bool) {
        let previous = self.rebis.take();
        let was_config_editor = self.config_editor;
        match RebisWorkspace::open(self.cwd.clone(), path.to_str()) {
            Ok(mut workspace) => {
                if !was_config_editor {
                    self.config_return_rebis = previous;
                }
                workspace.panel_visible = false;
                workspace.graph_focus = false;
                workspace.message = if restored {
                    "all defaults restored · edit if needed · :w saves · :q returns · restart Kaos to apply"
                        .to_string()
                } else {
                    "Kaos config · :w saves · :q returns · restart Kaos to apply".to_string()
                };
                self.rebis = Some(workspace);
                self.config_editor = true;
            }
            Err(error) => {
                self.rebis = previous;
                self.note(&error);
            }
        }
    }

    fn leave_config_editor(&mut self) {
        self.rebis = self.config_return_rebis.take();
        self.config_editor = false;
    }

    /// The config document may temporarily occupy `self.rebis`, but run state
    /// belongs to the actual Rebis workspace parked underneath it.
    fn background_rebis_workspace(&mut self) -> Option<&mut RebisWorkspace> {
        if self.config_editor {
            self.config_return_rebis
                .as_mut()
                .or(self.suspended_rebis.as_mut())
        } else {
            self.rebis.as_mut().or(self.suspended_rebis.as_mut())
        }
    }

    fn handle_workspace_events(&mut self) {
        loop {
            let event = self
                .background_rebis_workspace()
                .and_then(RebisWorkspace::take_host_event);
            match event {
                Some(WorkspaceEvent::SigilSaved(name)) => self.save_sigil_run_state(&name),
                Some(WorkspaceEvent::SigilOpened(name)) => self.restore_sigil_run_state(&name),
                None => break,
            }
        }
    }

    fn save_sigil_run_state(&mut self, name: &str) {
        let paths = self
            .background_rebis_workspace()
            .map(|workspace| workspace.sigil_resume_paths(name));
        let Some((run_path, checkpoint_path)) = paths else {
            return;
        };
        let matching = self.rebis_runs.iter().rposition(|run| {
            run.state == RebisRunState::Running && run.sigil.as_deref() == Some(name)
        });
        let selected = self
            .rebis_runs
            .get(self.rebis_run_choice)
            .filter(|run| run.state == RebisRunState::Running)
            .map(|_| self.rebis_run_choice);
        let fallback = self
            .rebis_runs
            .iter()
            .rposition(|run| run.state == RebisRunState::Running);
        let Some(index) = matching.or(selected).or(fallback) else {
            let _ = std::fs::remove_file(&run_path);
            let _ = std::fs::remove_file(&checkpoint_path);
            if let Some(workspace) = self.background_rebis_workspace() {
                workspace
                    .message
                    .push_str(" · no unfinished run to checkpoint");
            }
            return;
        };
        let id = self.rebis_runs[index].id;
        self.rebis_runs[index].sigil = Some(name.to_string());
        self.rebis_runs[index].saved_run_path = Some(run_path);
        self.rebis_runs[index].saved_checkpoint_path = Some(checkpoint_path);
        match self.persist_rebis_run(id) {
            Ok(()) => {
                if let Some(workspace) = self.background_rebis_workspace() {
                    workspace
                        .message
                        .push_str(" · resumable step, record, trace, and prompt journal saved");
                }
            }
            Err(error) => {
                if let Some(workspace) = self.background_rebis_workspace() {
                    workspace
                        .message
                        .push_str(&format!(" · could not save resumable step: {error}"));
                }
            }
        }
    }

    fn persist_rebis_run(&self, id: u64) -> Result<(), String> {
        let run = self
            .rebis_runs
            .iter()
            .find(|run| run.id == id)
            .ok_or_else(|| format!("run #{id} no longer exists"))?;
        let run_path = run
            .saved_run_path
            .as_ref()
            .ok_or_else(|| "run has no saved sigil metadata path".to_string())?;
        let saved_checkpoint = run
            .saved_checkpoint_path
            .as_ref()
            .ok_or_else(|| "run has no saved sigil checkpoint path".to_string())?;
        let saved = SavedRebisRun {
            source: run.request.source.clone(),
            input: run.request.input.clone(),
            scope: run.scope,
            parallel: run.parallel,
            chaos: run.chaos,
            think: run.request.think,
            output: run.output.to_vec(),
            elapsed: active_rebis_run_elapsed(run),
            pause_reason: run
                .pause_reason
                .clone()
                .unwrap_or_else(|| "saved at the last completed prompt".to_string()),
            working_dir: Some(Self::rebis_run_working_dir(run)),
            program_root: run
                .request
                .program_root
                .as_ref()
                .map(|root| absolute_run_path(root, &Self::rebis_run_working_dir(run))),
        };
        atomic_write(run_path, &encode_saved_rebis_run(&saved))
            .map_err(|error| format!("could not write {}: {error}", run_path.display()))?;
        if run.checkpoint_path != *saved_checkpoint {
            match std::fs::read(&run.checkpoint_path) {
                Ok(checkpoint) => atomic_write(saved_checkpoint, &checkpoint).map_err(|error| {
                    format!("could not write {}: {error}", saved_checkpoint.display())
                })?,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    let _ = std::fs::remove_file(saved_checkpoint);
                }
                Err(error) => {
                    return Err(format!(
                        "could not read {}: {error}",
                        run.checkpoint_path.display()
                    ));
                }
            }
        }
        Ok(())
    }

    fn restore_sigil_run_state(&mut self, name: &str) {
        if let Some(index) = self.rebis_runs.iter().position(|run| {
            run.state == RebisRunState::Running && run.sigil.as_deref() == Some(name)
        }) {
            self.rebis_run_choice = index;
            let resident_id = self.rebis_runs[index].id;
            if let Some(workspace) = self.background_rebis_workspace() {
                workspace.message.push_str(&format!(
                    " · unfinished run #{resident_id} is still resident · /runs then p resumes"
                ));
            }
            return;
        }
        let Some((run_path, checkpoint_path)) = self
            .background_rebis_workspace()
            .map(|workspace| workspace.sigil_resume_paths(name))
        else {
            return;
        };
        let encoded = match std::fs::read(&run_path) {
            Ok(encoded) => encoded,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return,
            Err(error) => {
                if let Some(workspace) = self.background_rebis_workspace() {
                    workspace.message.push_str(&format!(
                        " · could not read saved run {}: {error}",
                        run_path.display()
                    ));
                }
                return;
            }
        };
        let saved = match decode_saved_rebis_run(&encoded) {
            Ok(saved) => saved,
            Err(error) => {
                if let Some(workspace) = self.background_rebis_workspace() {
                    workspace
                        .message
                        .push_str(&format!(" · saved run ignored: {error}"));
                }
                return;
            }
        };
        // A V1/V2 saved run had no directory field. V3 had a directory but
        // no separately recorded module root. Keep their historical
        // fallback for those files; every new save carries this exact path.
        let working_dir = saved
            .working_dir
            .clone()
            .unwrap_or_else(|| self.cwd.clone());
        let program_source = self
            .background_rebis_workspace()
            .map(|workspace| workspace.editor.source().to_string())
            .unwrap_or_else(|| saved.source.clone());
        let source = if saved.scope == RunScope::Program {
            program_source
        } else {
            saved.source.clone()
        };
        let workspace_root = saved.program_root.clone().or_else(|| {
            self.background_rebis_workspace()
                .and_then(|workspace| workspace.program_root())
        });
        if let Err(error) = rebis_lang::parse(&source) {
            if let Some(workspace) = self.background_rebis_workspace() {
                workspace
                    .message
                    .push_str(&format!(" · saved run source is invalid: {error}"));
            }
            return;
        }
        let request = RunRequest {
            source,
            input: saved.input,
            scope: saved.scope,
            think: saved.think,
            chat: false,
            sudo: false,
            // The source above came from the open workspace's buffer, so its
            // modules resolve against the same file's directory.
            program_root: workspace_root,
        };
        let id =
            self.register_rebis_run_with_mode(&request, RebisRunState::Running, saved.parallel);
        let now = Instant::now();
        if let Some(run) = self.rebis_runs.iter_mut().find(|run| run.id == id) {
            run.sigil = Some(name.to_string());
            run.saved_run_path = Some(run_path);
            run.saved_checkpoint_path = Some(checkpoint_path.clone());
            run.checkpoint_path = checkpoint_path;
            run.working_dir = working_dir.clone();
            if let Some(sandbox) = &run.sandbox {
                if let Some(mut manifest) = sandbox.manifest() {
                    manifest.cwd = working_dir;
                    manifest.checkpoint = Some(run.checkpoint_path.clone());
                    let _ = sandbox.write_manifest(&manifest);
                }
            }
            run.chaos = saved.chaos;
            run.output = saved.output.into();
            run.output.push(
                "restored    Ⅱ saved sigil checkpoint · p reconstructs the unfinished prompt"
                    .to_string(),
            );
            run.expanded = true;
            run.started_at = now.checked_sub(saved.elapsed).or(Some(now));
            run.elapsed = None;
            run.paused = true;
            run.paused_at = Some(now);
            run.paused_total = Duration::ZERO;
            run.pause_reason = Some(saved.pause_reason);
        }
        if let Some(workspace) = self.background_rebis_workspace() {
            workspace.message.push_str(&format!(
                " · run #{id} restored at its last completed prompt · /runs then p resumes"
            ));
        }
    }

    fn handle_rebis_action(&mut self, action: WorkspaceAction) {
        if action == WorkspaceAction::Discard {
            self.request_confirmation(
                "Discard workspace?",
                "Close this workspace and discard its unsaved source and edits?",
                |app| {
                    app.handle_rebis_action_confirmed(WorkspaceAction::Discard);
                },
            );
            return;
        }
        self.handle_rebis_action_confirmed(action);
    }

    fn handle_rebis_action_confirmed(&mut self, action: WorkspaceAction) {
        match action {
            WorkspaceAction::None => {}
            WorkspaceAction::Suspend => {
                if self.config_editor {
                    self.leave_config_editor();
                } else {
                    self.suspended_rebis = self.rebis.take();
                }
            }
            WorkspaceAction::Discard => {
                if self.sigil_chat_job.is_some() {
                    if let Some(workspace) = &mut self.rebis {
                        workspace.message =
                            "god agent is still working · ^C cancels before :q!".to_string();
                    }
                    return;
                }
                if self.config_editor {
                    self.leave_config_editor();
                } else {
                    self.rebis = None;
                    self.suspended_rebis = None;
                }
            }
            WorkspaceAction::Run(request) => {
                self.load_rebis_workspace_settings();
                self.submit_rebis_run(request, false);
            }
            WorkspaceAction::RunParallel(request) => {
                self.load_rebis_workspace_settings();
                self.submit_rebis_run(request, true);
            }
            WorkspaceAction::BrowseRuns => {
                if let Some(workspace) = &mut self.rebis {
                    workspace.hide_sigil_chat();
                    workspace.panel_visible = true;
                    workspace.runs_visible = true;
                    workspace.graph_focus = true;
                }
                if self.rebis_runs.is_empty() {
                    if let Some(workspace) = &mut self.rebis {
                        workspace.message = "no Rebis runs yet".to_string();
                    }
                } else {
                    self.rebis_run_choice = self
                        .rebis_runs
                        .iter()
                        .position(|run| run.state == RebisRunState::Running)
                        .unwrap_or(self.rebis_runs.len() - 1);
                    self.focus_selected_rebis_run();
                    self.describe_rebis_run_choice();
                }
            }
            WorkspaceAction::OpenSigilChat => self.open_sigil_chat_channel(),
            WorkspaceAction::SigilChat(message) => self.submit_sigil_chat_message(message),
            WorkspaceAction::RunChat { id, question } => self.submit_run_chat(id, &question),
            WorkspaceAction::Kaos(command) => {
                // These commands report into the terminal transcript. Keep the
                // editor parked so their output and errors are actually visible.
                if matches!(
                    command.split_whitespace().next(),
                    Some(
                        "processes"
                            | "ps"
                            | "auth"
                            | "login"
                            | "sessions"
                            | "collection"
                            | "models"
                            | "web"
                            | "telegram"
                    )
                ) {
                    self.handle_rebis_action(WorkspaceAction::Suspend);
                }
                let transcript_start = self.transcript.len();
                self.dispatch(&format!("/{command}"));
                let feedback = self.transcript.get(transcript_start..).and_then(|entries| {
                    entries.iter().rev().find_map(|entry| match entry {
                        Entry::Line(line) => Some(
                            line.spans
                                .iter()
                                .map(|span| span.content.as_ref())
                                .collect::<String>()
                                .trim()
                                .to_string(),
                        ),
                        Entry::Fold(_) => None,
                    })
                });
                let mouse_captured = self.mouse_captured;
                if let Some(workspace) = &mut self.rebis {
                    // `set_model` already reports whether the selection persisted.
                    if command.starts_with("chaos") {
                        workspace.message = if self.chaos_mode {
                            "CHAOS mode · chats compose a Rebis program first; each Rebis prompt uses the Kaos Conductor pipeline"
                                .to_string()
                        } else {
                            "DIRECT mode · chats answer directly; one tool agent per Rebis prompt"
                                .to_string()
                        };
                    } else if command.starts_with("auto") {
                        workspace.message = if self.auto_mode {
                            "FULL AUTO \u{00b7} failures are retried from the checkpoint instead of pausing; an `&` port and a refused gate still stop"
                                .to_string()
                        } else {
                            "SUPERVISED \u{00b7} work that fails pauses and waits for you"
                                .to_string()
                        };
                    } else if command.starts_with("config") {
                        // Opening the config sets a more useful editor-specific
                        // message than the generic `/<command> executed` notice.
                    } else if !command.starts_with("model") {
                        workspace.message = if command.starts_with("mouse") {
                            if mouse_captured {
                                "mouse captured — drag copies within one pane · /mouse off uses raw terminal selection".to_string()
                            } else {
                                "mouse released — raw terminal selection may cross panes · /mouse on clips drags".to_string()
                            }
                        } else {
                            feedback.unwrap_or_else(|| format!("/{command} executed"))
                        };
                    }
                }
            }
        }
    }

    fn sigil_chat_run_context(&self, bound_id: Option<u64>) -> String {
        let live = self
            .rebis_runs
            .iter()
            .filter(|run| {
                matches!(
                    run.state,
                    RebisRunState::AwaitingPermission
                        | RebisRunState::Queued
                        | RebisRunState::Running
                )
            })
            .collect::<Vec<_>>();
        let mut context = format!(
            "GLOBAL LIVE BOT SNAPSHOT\nlive bots: {}\nbound mutation target: {}\npeer sources and state are read-only unless run-control.txt contains an explicit validated action\n",
            live.len(),
            bound_id.map_or_else(|| "none".to_string(), |id| format!("run #{id}"))
        );
        if live.is_empty() {
            context.push_str("\nNO LIVE, PAUSED, QUEUED, OR PERMISSION-GATED REBIS BOTS\n");
            return context;
        }
        for run in live {
            let role = if Some(run.id) == bound_id {
                "BOUND SOURCE/MUTATION TARGET"
            } else {
                "READ-ONLY PEER BOT"
            };
            let child = if self.job_for_run(run.id).is_some() {
                "resident child"
            } else {
                "no resident child"
            };
            let checkpoint = std::fs::read(&run.checkpoint_path).map_or_else(
                |_| "(no completed prompt checkpoint yet)".to_string(),
                |bytes| String::from_utf8_lossy(&bytes).into_owned(),
            );
            let directive = crate::rebis_supervisor::read_directive(&run.directive_path)
                .unwrap_or_else(|| "(none)".to_string());
            let trace = if run.output.is_empty() {
                "(no retained trace yet)".to_string()
            } else {
                run.output.join("\n")
            };
            context.push_str(&format!(
                "\n===== RUN #{} · {role} =====\nstate: {:?}\npaused: {}\npause reason: {}\nchild: {child}\nsigil: {}\nscope: {}\nmode: {}\nparallel: {}\ntimer: {}\ncheckpoint path: {}\ndirective path: {}\n\nCURRENT SUPERVISOR DIRECTIVE\n{}\n\nCAPTURED SOURCE\n{}\n\nCAPTURED RECORD / INPUT\n{}\n\nPROMPT CHECKPOINT JOURNAL\n{}\n\nFULL RETAINED TRACE\n{}\n===== END RUN #{} =====\n",
                run.id,
                run.state,
                run.paused,
                run.pause_reason.as_deref().unwrap_or("none"),
                run.sigil.as_deref().unwrap_or("unsaved"),
                run.scope.label(),
                if run.chaos { "CHAOS" } else { "DIRECT" },
                run.parallel,
                rebis_run_timer(run),
                run.checkpoint_path.display(),
                run.directive_path.display(),
                directive,
                run.request.source,
                run.request.input,
                checkpoint,
                trace,
                run.id
            ));
        }
        context
    }

    fn run_chat_context(&self, id: u64, question: &str) -> Option<String> {
        let history = self
            .run_chat_history
            .get(&id)
            .map(|turns| {
                turns
                    .iter()
                    .map(|turn| (turn.question.clone(), turn.answer.clone()))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        self.with_run_snapshot(id, |snapshot| {
            kaos_core::chat::run_chat_transport(snapshot, &history, question)
        })
    }

    fn with_run_snapshot<T>(
        &self,
        id: u64,
        render: impl FnOnce(&kaos_core::chat::RunSnapshot<'_>) -> T,
    ) -> Option<T> {
        let child = self.job_for_run(id).is_some();
        let run = self.rebis_runs.iter().find(|run| run.id == id)?;
        let timer = rebis_run_timer(run);
        let snapshot = kaos_core::chat::RunSnapshot {
            id: run.id,
            state: run.state.label(run.paused),
            paused: run.paused,
            pause_reason: run.pause_reason.as_deref().unwrap_or("none"),
            scope: run.scope.label(),
            mode: if run.chaos { "CHAOS" } else { "DIRECT" },
            lane: if run.parallel { "parallel" } else { "serial" },
            timer: &timer,
            child: if child { "yes" } else { "no" },
            source: &run.request.source,
            input: &run.request.input,
            output: run.output.as_slice(),
        };
        Some(render(&snapshot))
    }

    fn show_run_chat_snapshot(&mut self, id: u64) {
        if !self.run_chat_context_shown.insert(id) {
            return;
        }
        let Some(snapshot) = self.with_run_snapshot(id, kaos_core::chat::render_run_snapshot)
        else {
            self.run_chat_context_shown.remove(&id);
            return;
        };
        self.push_line(Line::from(Span::styled(
            format!("run chat  #{id} · retained run content"),
            Style::new().fg(C_SILVER()).add_modifier(Modifier::BOLD),
        )));
        for line in snapshot.lines() {
            self.push_line(Line::from(vec![
                Span::styled("  ", Style::new().fg(C_SECONDARY())),
                Span::styled(line.to_string(), Style::new().fg(C_ASH())),
            ]));
        }
        self.push_line(Line::raw(""));
    }

    /// The transcript this turn carries, as [`kaos_core::recall`] reads it:
    /// whatever this conversation has kept, then the newest turns in full, then
    /// an index of everything older that the `recall` tool can fetch from. The windowing loop that used to live here
    /// was one of three copies; it is now one function in the core.
    fn session_history_text(&self, current: &str) -> String {
        let mut end = self.session.turns.len();
        // The question being asked has already been pushed, and it is about to
        // be sent as the question. Carrying it as history too would show the
        // model its own prompt twice.
        if self
            .session
            .turns
            .last()
            .is_some_and(|turn| turn.role == crate::sessions::Role::User && turn.text == current)
        {
            end -= 1;
        }
        let budget = kaos_agent::provider::Spec::parse(&self.session.model)
            .conversation_budget(current.len())
            .history_bytes;
        kaos_core::recall::remembered(&self.session.id, &self.session.turns[..end], budget).render()
    }

    fn submit_run_chat(&mut self, id: u64, question: &str) {
        let question = question.trim();
        if question.is_empty() {
            self.note("usage: /chat run ID QUESTION");
            return;
        }
        if self
            .parallel_jobs
            .iter()
            .any(|job| job.run_chat_id == Some(id))
        {
            self.note(&format!("chat for run #{id} is already working"));
            return;
        }
        let Some(task) = self.run_chat_context(id, question) else {
            self.note(&format!("run #{id} is no longer retained"));
            return;
        };
        let resume = self
            .run_chat_history
            .get(&id)
            .is_some_and(|turns| !turns.is_empty());
        let session_id = self
            .run_chat_sessions
            .entry(id)
            .or_insert_with(gen_uuid)
            .clone();
        self.show_run_chat_snapshot(id);
        let launched = self.spawn_job_with_session(
            vec!["code".to_string(), RAW_CHAT_TASK_ARG.to_string(), task],
            None,
            None,
            Some(false),
            true,
            None,
            Some(session_id),
            Some(resume),
            Some(id),
        );
        if launched {
            self.run_chat_history
                .entry(id)
                .or_default()
                .push(RunChatTurn {
                    question: question.to_string(),
                    answer: String::new(),
                });
            self.run_chat_replies.insert(id, String::new());
            self.push_line(Line::from(Span::styled(
                format!("chat    run #{id} · live snapshot captured; answer streaming below"),
                Style::new().fg(C_SECONDARY()),
            )));
        }
    }

    /// Stop Abraxas wherever its turn runs — this TUI's `/abraxas` job, the
    /// window's, Telegram's or a schedule's — and pause its follow-ups. Off
    /// the frame: a supervised turn is given a few seconds to stop cleanly.
    /// This TUI's job sees its child end and finishes as it always does.
    fn stop_abraxas(&mut self) {
        let sessions = kaos_universe::root::Root::active().sessions();
        std::thread::spawn(move || {
            let _ = kaos_universe::abraxas::worker::stop_now(&sessions);
        });
        self.note("stopping Abraxas \u{2014} follow-ups are paused until your next message");
    }

    /// Abraxas asked a question with fixed answers: show them numbered.
    fn offer_abraxas_choice(&mut self, choice: kaos_universe::abraxas::choice::Choice) {
        let question = if choice.question.is_empty() {
            "Abraxas asks"
        } else {
            choice.question.as_str()
        };
        self.push_line(Line::from(Span::styled(
            format!("  ? {question}"),
            Style::new().fg(C_ACCENT()).add_modifier(Modifier::BOLD),
        )));
        for option in choice.numbered() {
            self.push_line(Line::from(Span::styled(
                format!("    {option}"),
                Style::new().fg(C_BONE()),
            )));
        }
        self.push_line(Line::from(Span::styled(
            "    type the number, or /pick N",
            Style::new().fg(C_ASH()),
        )));
        self.push_line(Line::raw(""));
        self.follow = true;
        self.abraxas_choice = Some(choice);
    }

    /// Answer Abraxas's question with option `n` (1-based), as an `/abraxas`
    /// message — queued like one when something is already working.
    fn pick_abraxas(&mut self, n: usize) {
        let Some(answer) = self
            .abraxas_choice
            .as_ref()
            .and_then(|choice| choice.answer(n.wrapping_sub(1)))
        else {
            self.note(if self.abraxas_choice.is_some() {
                "no such option"
            } else {
                "Abraxas has asked nothing to pick from"
            });
            return;
        };
        self.abraxas_choice = None;
        // The line goes through the same parser as anything typed, which
        // reads quotes: keep the answer's own out of its way.
        self.input = format!("/abraxas {}", answer.replace(['"', '\''], "\u{2019}"));
        self.cursor = self.input.len();
        self.submit();
    }

    /// A side question to Abraxas, answered beside its running turn and kept
    /// out of its conversation. See `kaos_universe::abraxas::btw`.
    fn ask_abraxas_btw(&mut self, question: &str) {
        let question = question.trim();
        if question.is_empty() {
            self.note(
                "usage: /abraxas btw QUESTION \u{2014} a side question; the turn keeps going",
            );
            return;
        }
        if self.abraxas_btw.is_some() {
            self.note("an Abraxas btw is already on its way");
            return;
        }
        let sessions = kaos_universe::root::Root::active().sessions();
        let registry = kaos_universe::Catalog::open()
            .and_then(|catalog| catalog.open_one().registry())
            .map(|registry| registry.root)
            .unwrap_or_else(|_| kaos_universe::universe_dir());
        let live = if self
            .job
            .as_ref()
            .is_some_and(|job| job.label.starts_with("abraxas"))
        {
            self.activity.clone()
        } else {
            String::new()
        };
        let answer = kaos_universe::abraxas::btw::spawn_in_thread(
            &sessions,
            &registry,
            &live,
            &self.model,
            question,
            self.abraxas_btw_thread.clone(),
        );
        self.abraxas_btw = Some((question.to_string(), answer));
        self.push_line(Line::from(Span::styled(
            format!("btw     · asking Abraxas on the side: {question}"),
            Style::new().fg(C_SECONDARY()),
        )));
    }

    fn collect_abraxas_btw(&mut self) {
        let Some((_, answer)) = &self.abraxas_btw else {
            return;
        };
        let result = match answer.try_recv() {
            Ok(result) => result,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err("the answer was lost".into()),
        };
        let (question, _) = self.abraxas_btw.take().unwrap();
        match result {
            Ok(text) => {
                self.abraxas_btw_thread.push((question, text.clone()));
                self.push_line(Line::from(Span::styled(
                    "btw · Abraxas",
                    Style::new().fg(C_SECONDARY()),
                )));
                for line in text.lines() {
                    self.push_line(Line::raw(format!("  {line}")));
                }
                self.push_line(Line::raw(""));
            }
            Err(error) => self.note(&format!("btw: {error}")),
        }
    }

    /// A `/btw QUESTION` opens a side-conversation that runs in parallel with
    /// the main chat instead of inside it. It reuses the parallel run-chat
    /// machinery — same spawn path, same streaming folds, same reply
    /// extraction — under the reserved [`BTW_ID`], with its own session UUID
    /// and its own turn history. Each btw turn reads the main conversation as
    /// it stands at that moment (see [`kaos_core::chat::side_chat_history`]),
    /// so it can be asked about the work in flight; nothing it says is added
    /// to the main conversation.
    fn submit_btw(&mut self, question: &str) {
        let question = question.trim();
        if question.is_empty() {
            self.note("usage: /btw QUESTION");
            return;
        }
        if self
            .parallel_jobs
            .iter()
            .any(|job| job.run_chat_id == Some(BTW_ID))
        {
            self.note("btw is already working — one side-conversation at a time");
            return;
        }
        let history = self
            .btw_history
            .iter()
            .map(|turn| (turn.question.clone(), turn.answer.clone()))
            .collect::<Vec<_>>();
        let side_text = history
            .iter()
            .map(|(question, answer)| format!("USER: {question}\n\nASSISTANT: {answer}\n"))
            .collect::<Vec<_>>()
            .join("\n");
        // The main conversation, as it stands right now, as the btw's context:
        // the btw runs beside it and is asked about it. Half the history
        // budget; the newest turns verbatim and the rest as a memory index.
        let budget = kaos_agent::provider::Spec::parse(&self.session.model)
            .conversation_budget(question.len())
            .history_bytes
            / 2;
        let main =
            kaos_core::recall::remembered(&self.session.id, &self.session.turns, budget).render();
        let working = self
            .job
            .as_ref()
            .is_some_and(|job| job.run_chat_id.is_none());
        let history_text = kaos_core::chat::side_chat_history(&main, working, &side_text);
        let task = kaos_core::chat::DEFAULT_CONTEXT.render_conversation(&history_text, question);
        let resume = !self.btw_history.is_empty();
        let session_id = self.btw_session.get_or_insert_with(gen_uuid).clone();
        let launched = self.spawn_job_with_session(
            vec!["code".to_string(), RAW_CHAT_TASK_ARG.to_string(), task],
            None,
            None,
            Some(false),
            true,
            None,
            Some(session_id),
            Some(resume),
            Some(BTW_ID),
        );
        if launched {
            self.btw_history.push(RunChatTurn {
                question: question.to_string(),
                answer: String::new(),
            });
            self.run_chat_replies.insert(BTW_ID, String::new());
            self.push_line(Line::from(Span::styled(
                "btw     · side-conversation live; answer streams below",
                Style::new().fg(C_SECONDARY()),
            )));
        }
    }

    fn write_sigil_chat_control_bridge(&self, bridge_dir: &std::path::Path) -> Result<(), String> {
        let control = b"# GOD AGENT RUN CONTROL\n# Write only actions explicitly requested in the current USER TURN.\n# Valid actions: PAUSE ID, RESUME ID, APPLY_DIRECTIVE ID, CLEAR_DIRECTIVE ID\n# For APPLY_DIRECTIVE, first edit runs/ID/directive.txt.\n# Cancellation and deletion are intentionally unavailable.\n";
        atomic_write(&bridge_dir.join("run-control.txt"), control)
            .map_err(|error| format!("could not create run control manifest: {error}"))?;
        for run in self.rebis_runs.iter().filter(|run| {
            matches!(
                run.state,
                RebisRunState::AwaitingPermission | RebisRunState::Queued | RebisRunState::Running
            )
        }) {
            let directory = bridge_dir.join("runs").join(run.id.to_string());
            std::fs::create_dir_all(&directory)
                .map_err(|error| format!("could not create {}: {error}", directory.display()))?;
            atomic_write(
                &directory.join("source.rebis"),
                run.request.source.as_bytes(),
            )
            .map_err(|error| format!("could not snapshot run #{} source: {error}", run.id))?;
            atomic_write(&directory.join("input.txt"), run.request.input.as_bytes())
                .map_err(|error| format!("could not snapshot run #{} input: {error}", run.id))?;
            atomic_write(
                &directory.join("trace.txt"),
                run.output.join("\n").as_bytes(),
            )
            .map_err(|error| format!("could not snapshot run #{} trace: {error}", run.id))?;
            let directive =
                crate::rebis_supervisor::read_directive(&run.directive_path).unwrap_or_default();
            atomic_write(&directory.join("directive.txt"), directive.as_bytes()).map_err(
                |error| format!("could not snapshot run #{} directive: {error}", run.id),
            )?;
        }
        Ok(())
    }

    fn refresh_sigil_chat_run_context(&self) {
        let Some(turn) = &self.sigil_chat_job else {
            return;
        };
        let workspace = self.rebis.as_ref().or(self.suspended_rebis.as_ref());
        let source_label =
            workspace.map_or_else(|| "[unavailable]".to_string(), RebisWorkspace::path_label);
        let channel_history = workspace.map_or_else(String::new, |workspace| {
            plain_sigil_chat_history(workspace.sigil_chat_lines())
        });
        let run_context = self.sigil_chat_run_context(turn.run_id);
        let context = format!(
            "SIGIL: {source_label}\nMODEL: {}\n\n{run_context}\nCHANNEL HISTORY\n{channel_history}\n",
            self.model
        );
        let _ = atomic_write(&turn.bridge_dir.join("run-context.txt"), context.as_bytes());
    }

    /// Bind the panel channel to the selected unfinished run when possible.
    /// Completed runs remain immutable evidence; with none unfinished, the god
    /// agent can still revise the editor source for the next run.
    fn open_sigil_chat_channel(&mut self) {
        if let Some(run_id) = self.sigil_chat_job.as_ref().map(|turn| turn.run_id) {
            if let Some(workspace) = &mut self.rebis {
                workspace.bind_sigil_chat_run(run_id);
                workspace.open_sigil_chat();
            }
            return;
        }
        let selected = self
            .rebis_runs
            .get(self.rebis_run_choice)
            .filter(|run| {
                matches!(
                    run.state,
                    RebisRunState::AwaitingPermission
                        | RebisRunState::Queued
                        | RebisRunState::Running
                )
            })
            .map(|run| run.id);
        let run_id = selected.or_else(|| {
            self.rebis_runs
                .iter()
                .rev()
                .find(|run| {
                    matches!(
                        run.state,
                        RebisRunState::AwaitingPermission
                            | RebisRunState::Queued
                            | RebisRunState::Running
                    )
                })
                .map(|run| run.id)
        });
        if let Some(workspace) = &mut self.rebis {
            workspace.bind_sigil_chat_run(run_id);
            workspace.open_sigil_chat();
        }
    }

    /// Stop a live interpreter while its supervisor reasons over an exact
    /// source/trace snapshot. This is SIGSTOP, not cancellation: the prompt
    /// journal and process remain intact unless a valid source edit requires a
    /// checkpoint reconstruction.
    fn pause_rebis_run_by_id(&mut self, id: u64, reason: &str) -> Result<(), String> {
        let Some(run) = self.rebis_runs.iter().find(|run| run.id == id) else {
            return Err(format!("run #{id} does not exist"));
        };
        if run.state != RebisRunState::Running || run.paused {
            return Err(format!("run #{id} is not an unpaused running bot"));
        }
        if let Some(process) = run.detached.clone() {
            kaos_core::processes::pause(&process)?;
            if let Some(run) = self.rebis_runs.iter_mut().find(|run| run.id == id) {
                pause_rebis_run_clock(run, reason);
                run.output.push(format!("paused      \u{23f8} {reason}"));
            }
            return Ok(());
        }
        let Some(job) = self.job_for_run(id) else {
            return Err(format!("run #{id} has no resident child to pause"));
        };
        let pid = job
            .child
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .id();
        let owns_process_group = job.owns_process_group;
        if !signal_process(pid, owns_process_group, "-STOP") {
            return Err(format!("could not pause run #{id}"));
        }
        if let Some(run) = self.rebis_runs.iter_mut().find(|run| run.id == id) {
            pause_rebis_run_clock(run, reason);
            run.output.push(format!("paused      ⏸ {reason}"));
        }
        Ok(())
    }

    fn resume_rebis_run_by_id(&mut self, id: u64) -> Result<(), String> {
        let Some(run) = self.rebis_runs.iter().find(|run| run.id == id) else {
            return Err(format!("run #{id} does not exist"));
        };
        if run.state != RebisRunState::Running || !run.paused {
            return Err(format!("run #{id} is not a paused running bot"));
        }
        let request = run.request.clone();
        let parallel = run.parallel;
        if let Some(process) = run.detached.clone() {
            kaos_core::processes::resume(&process)?;
            if let Some(run) = self.rebis_runs.iter_mut().find(|run| run.id == id) {
                resume_rebis_run_clock(run);
                run.output
                    .push("resumed     \u{25b6} background process continued".to_string());
            }
            return Ok(());
        }
        if let Some(job) = self.job_for_run(id) {
            let pid = job
                .child
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .id();
            if !signal_process(pid, job.owns_process_group, "-CONT") {
                return Err(format!("could not resume run #{id}"));
            }
            if let Some(run) = self.rebis_runs.iter_mut().find(|run| run.id == id) {
                resume_rebis_run_clock(run);
                run.output
                    .push("resumed     ▶ god-agent run control".to_string());
            }
        } else {
            if let Some(run) = self.rebis_runs.iter_mut().find(|run| run.id == id) {
                resume_rebis_run_clock(run);
                run.output
                    .push("resumed     ▶ god-agent control rebuilding from checkpoint".to_string());
            }
            self.start_rebis_run(id, request, parallel);
        }
        Ok(())
    }

    fn pause_run_for_sigil_chat(&mut self, id: u64) -> bool {
        self.pause_rebis_run_by_id(id, "god agent inspecting source and global run context")
            .is_ok()
    }

    fn apply_sigil_chat_run_controls(&mut self, bridge_dir: &std::path::Path) {
        let control_path = bridge_dir.join("run-control.txt");
        let source = match std::fs::read_to_string(&control_path) {
            Ok(source) => source,
            Err(error) => {
                if let Some(workspace) = self.background_rebis_workspace() {
                    workspace.push_sigil_chat_line(format!(
                        "system  run control ignored: could not read {}: {error}",
                        control_path.display()
                    ));
                }
                return;
            }
        };
        let controls = match parse_sigil_run_controls(&source) {
            Ok(controls) => controls,
            Err(error) => {
                if let Some(workspace) = self.background_rebis_workspace() {
                    workspace.push_sigil_chat_line(format!(
                        "system  all run controls rejected: {error}"
                    ));
                }
                return;
            }
        };
        for control in controls {
            let id = match control {
                SigilRunControl::Pause(id)
                | SigilRunControl::Resume(id)
                | SigilRunControl::ApplyDirective(id)
                | SigilRunControl::ClearDirective(id) => id,
            };
            let live = self.rebis_runs.iter().any(|run| {
                run.id == id
                    && matches!(
                        run.state,
                        RebisRunState::AwaitingPermission
                            | RebisRunState::Queued
                            | RebisRunState::Running
                    )
            });
            if !live {
                if let Some(workspace) = self.background_rebis_workspace() {
                    workspace.push_sigil_chat_line(format!(
                        "system  control rejected: run #{id} is not live"
                    ));
                }
                continue;
            }
            let result = match control {
                SigilRunControl::Pause(_) => self
                    .pause_rebis_run_by_id(id, "paused by explicit god-agent run control")
                    .map(|()| format!("run #{id} paused")),
                SigilRunControl::Resume(_) => self
                    .resume_rebis_run_by_id(id)
                    .map(|()| format!("run #{id} resumed")),
                SigilRunControl::ApplyDirective(_) => {
                    let draft = bridge_dir
                        .join("runs")
                        .join(id.to_string())
                        .join("directive.txt");
                    match std::fs::read_to_string(&draft) {
                        Ok(directive) if !directive.trim().is_empty() => {
                            let directive = directive.trim().to_string();
                            let runtime_path = self
                                .rebis_runs
                                .iter()
                                .find(|run| run.id == id)
                                .map(|run| run.directive_path.clone())
                                .expect("live run checked");
                            atomic_write(&runtime_path, directive.as_bytes())
                                .map_err(|error| {
                                    format!("could not set directive for run #{id}: {error}")
                                })
                                .map(|()| {
                                    if let Some(run) =
                                        self.rebis_runs.iter_mut().find(|run| run.id == id)
                                    {
                                        run.output.push(format!(
                                            "directive   god agent set {} byte(s) of guidance",
                                            directive.len()
                                        ));
                                    }
                                    format!(
                                        "run #{id} directive applied · affects its next unfinished prompt"
                                    )
                                })
                        }
                        Ok(_) => Err(format!(
                            "run #{id} directive is empty; use CLEAR_DIRECTIVE to remove guidance"
                        )),
                        Err(error) => Err(format!(
                            "could not read directive draft for run #{id}: {error}"
                        )),
                    }
                }
                SigilRunControl::ClearDirective(_) => {
                    let runtime_path = self
                        .rebis_runs
                        .iter()
                        .find(|run| run.id == id)
                        .map(|run| run.directive_path.clone())
                        .expect("live run checked");
                    match std::fs::remove_file(&runtime_path) {
                        Ok(()) => Ok(()),
                        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                        Err(error) => {
                            Err(format!("could not clear directive for run #{id}: {error}"))
                        }
                    }
                    .map(|()| {
                        if let Some(run) = self.rebis_runs.iter_mut().find(|run| run.id == id) {
                            run.output
                                .push("directive   god-agent guidance cleared".to_string());
                        }
                        format!("run #{id} directive cleared")
                    })
                }
            };
            if let Some(workspace) = self.background_rebis_workspace() {
                workspace.push_sigil_chat_line(match result {
                    Ok(message) => format!("system  ✓ {message}"),
                    Err(error) => format!("system  control rejected: {error}"),
                });
            }
        }
    }

    fn submit_sigil_chat_message(&mut self, message: String) {
        if self.sigil_chat_job.is_some() {
            if let Some(workspace) = &mut self.rebis {
                workspace.push_sigil_chat_line("system  one god-agent turn is already running");
                workspace.set_sigil_chat_busy(true);
            }
            return;
        }
        let Some(workspace) = &self.rebis else {
            return;
        };
        let base_source = workspace.editor.source().to_string();
        let source_label = workspace.path_label();
        let run_id = workspace.sigil_chat_run_id();
        let channel_history = plain_sigil_chat_history(workspace.sigil_chat_lines());
        let resume_after = run_id.is_some_and(|id| self.pause_run_for_sigil_chat(id));

        let bridge_dir = std::env::temp_dir().join(format!("kaos-sigil-chat-{}", self.session_id));
        if let Err(error) = std::fs::create_dir_all(&bridge_dir) {
            if let Some(workspace) = &mut self.rebis {
                workspace.push_sigil_chat_line(format!(
                    "system  could not create isolated source bridge: {error}"
                ));
            }
            if let Some(id) = run_id.filter(|_| resume_after) {
                self.resume_stopped_run(id);
            }
            return;
        }
        let source_path = bridge_dir.join("sigil.rebis");
        let context_path = bridge_dir.join("run-context.txt");
        let run_context = self.sigil_chat_run_context(run_id);
        let context = format!(
            "SIGIL: {source_label}\nMODEL: {}\n\n{run_context}\nCHANNEL HISTORY\n{channel_history}\n",
            self.model
        );
        let write_result = std::fs::write(&source_path, &base_source)
            .and_then(|()| std::fs::write(&context_path, context))
            .map_err(|error| error.to_string())
            .and_then(|()| self.write_sigil_chat_control_bridge(&bridge_dir));
        if let Err(error) = write_result {
            if let Some(workspace) = &mut self.rebis {
                workspace.push_sigil_chat_line(format!(
                    "system  could not capture source and run context: {error}"
                ));
            }
            if let Some(id) = run_id.filter(|_| resume_after) {
                self.resume_stopped_run(id);
            }
            return;
        }

        let chat_turn = kaos_core::chat::render_chat_prompt(&channel_history, &message);
        let task = sigil_chat_plan_task(&chat_turn);
        let launched = self.launch_sigil_chat_subagent(
            task,
            SigilChatStep::Plan,
            base_source,
            bridge_dir.clone(),
            run_id,
            resume_after,
            message,
        );
        if !launched {
            if let Some(workspace) = &mut self.rebis {
                workspace.push_sigil_chat_line("system  god agent could not be launched");
                workspace.set_sigil_chat_busy(false);
            }
            if let Some(id) = run_id.filter(|_| resume_after) {
                self.resume_stopped_run(id);
            }
            return;
        }
        if let Some(workspace) = &mut self.rebis {
            workspace.set_sigil_chat_busy(true);
            let live_count = self
                .rebis_runs
                .iter()
                .filter(|run| {
                    matches!(
                        run.state,
                        RebisRunState::AwaitingPermission
                            | RebisRunState::Queued
                            | RebisRunState::Running
                    )
                })
                .count();
            workspace.push_sigil_chat_line(match run_id {
                Some(id) if resume_after => {
                    format!("system  run #{id} paused · god agent sees all {live_count} live bots")
                }
                Some(id) => format!(
                    "system  bound to run #{id} · god agent sees all {live_count} live bots"
                ),
                None => format!("system  inspecting current source and all {live_count} live bots"),
            });
        }
    }

    /// Spawn one small subagent job for a turn already in progress, and
    /// install it as `self.sigil_chat_job` on success — the one place a
    /// [`SigilChatJob`] is actually constructed, for either step.
    #[allow(clippy::too_many_arguments)]
    fn launch_sigil_chat_subagent(
        &mut self,
        task: String,
        step: SigilChatStep,
        base_source: String,
        bridge_dir: PathBuf,
        run_id: Option<u64>,
        resume_after: bool,
        message: String,
    ) -> bool {
        let before = self.parallel_jobs.len();
        let launched = self.spawn_job_with_input(
            vec!["code".to_string(), RAW_CHAT_TASK_ARG.to_string(), task],
            None,
            None,
            Some(false),
            true,
            Some(bridge_dir.clone()),
        );
        if !launched || self.parallel_jobs.len() != before + 1 {
            return false;
        }
        let job = self
            .parallel_jobs
            .pop()
            .expect("new god-agent subagent job");
        self.sigil_chat_job = Some(SigilChatJob {
            job,
            base_source,
            bridge_dir,
            run_id,
            resume_after,
            step,
            message,
        });
        true
    }

    /// Continue a child that was stopped only to take a coherent supervisory
    /// snapshot and whose source did not need interpreter reconstruction.
    fn resume_stopped_run(&mut self, id: u64) -> bool {
        let Some(job) = self.job_for_run(id) else {
            return false;
        };
        let pid = job
            .child
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .id();
        let owns_process_group = job.owns_process_group;
        if !signal_process(pid, owns_process_group, "-CONT") {
            return false;
        }
        if let Some(run) = self.rebis_runs.iter_mut().find(|run| run.id == id) {
            resume_rebis_run_clock(run);
            run.output
                .push("resumed     ▶ god-agent inspection complete".to_string());
        }
        true
    }

    /// The chat a `run chat` opens on the run it just started.
    ///
    /// Not a question about the program — a place to be while it runs. Every
    /// `&` in a Rebis program is a question for a person, and a headless run
    /// can only block in its input seam waiting for one. That is the right
    /// shape for a supervised job and the wrong one for anything where
    /// answering IS the work: `std/genesis` asks what to build, shows a draft,
    /// asks what is wrong with it, and asks again, and none of that is
    /// something to read afterwards.
    const RUN_CHAT_OPENING: &'static str =
        "This run is starting. Watch it, answer anything it asks through its \
         input seam, and tell me what it is doing.";

    /// The Rebis program `genesis` runs. One call, so the seed lives in std and
    /// this names it rather than restating it.
    const GENESIS_SOURCE: &'static str = "((# std/genesis) (std-genesis))";

    /// Open the workspace on the genesis seed and run it as a chat.
    ///
    /// The buffer is seeded rather than the program run invisibly, because the
    /// point is that it is ORDINARY REBIS: a reader can see what it is, edit it
    /// before running, and keep whatever it produced. A button that hid its own
    /// program would be a feature; this is a starting point.
    fn begin_genesis(&mut self) {
        self.open_rebis(None);
        if let Some(workspace) = &mut self.rebis {
            workspace.editor.replace(Self::GENESIS_SOURCE.to_string());
            workspace.message =
                "genesis · answer what to build, correct the draft, then run it".to_string();
        }
        self.submit_rebis_run(
            RunRequest {
                source: Self::GENESIS_SOURCE.to_string(),
                input: String::new(),
                scope: RunScope::Program,
                think: None,
                chat: true,
                sudo: false,
                // A seeded buffer, not a file: it imports `std/` only, which
                // the fetched collection answers.
                program_root: None,
            },
            false,
        );
    }

    /// Seed this process's environment from the open workspace's own
    /// `settings.env`, before a run built from its buffer is spawned.
    ///
    /// A program carries settings beside itself — `rebis/settings.env`'s own
    /// header explains why — and `kaos rebis run some/program.rebis` finds
    /// them because it is handed the file directly. A run started from the
    /// Source tab never was: `RunRequest.source` is the buffer's text, and
    /// `start_rebis_run` writes it to whatever tab/window this app happens to
    /// be pointed at rather than to the file it came from, so the child never
    /// discovers the settings unless this app's own cwd happens to equal that
    /// file's directory. That was the whole restriction: a program was only
    /// runnable from the one directory that doubled as its module resolver's
    /// `<cwd>/modules` fallback, which is the failure mode `REBIS_COLLECTION_PATH`
    /// exists to avoid. Loading here, from the workspace's own path, fixes
    /// that regardless of which directory this app was launched from.
    fn load_rebis_workspace_settings(&self) {
        let Some(workspace) = &self.rebis else {
            return;
        };
        let Some(path) = &workspace.path else {
            return;
        };
        if let Err(error) = crate::config::load_beside(path) {
            eprintln!("kaos: could not read program settings: {error}");
        }
    }

    fn submit_rebis_run(&mut self, request: RunRequest, parallel: bool) {
        // A live run may reach for the web, so the stance is settled before it
        // starts rather than in the middle of it. Once per session, and never
        // for a dry run, which fires nothing and so browses nothing.
        #[cfg(feature = "browser")]
        {
            let label = format!("this Rebis {}", request.scope.label());
            let _ = self.ask_browser_stance(&label);
        }
        // Detached: nothing here will be watching, so the run is handed to the
        // operating system and recorded rather than queued into the panes.
        if self.background_runs {
            self.launch_detached_run(&request);
            return;
        }
        if !parallel
            && (self.has_active_jobs() || self.pending.is_some() || self.pending_rebis.is_some())
        {
            let label = format!("Rebis {}", request.scope.label());
            let id = self.register_rebis_run(&request, RebisRunState::Queued);
            self.queue.push(QueuedWork::Rebis { id, request });
            self.focus_selected_rebis_run();
            let position = self.queue.len();
            if let Some(workspace) = &mut self.rebis {
                workspace.panel_visible = true;
                workspace.runs_visible = true;
                workspace.message =
                    format!("{label} queued · {position} in line — runs when the working ends");
            }
            self.push_line(Line::from(vec![
                Span::styled(
                    "⧗ queued ",
                    Style::new().fg(C_ASH()).add_modifier(Modifier::BOLD),
                ),
                Span::styled(label, Style::new().fg(C_BONE())),
                Span::styled(format!("   ({position} in line)"), Style::new().fg(C_ASH())),
            ]));
            return;
        }

        let id = self.register_rebis_run_with_mode(&request, RebisRunState::Queued, parallel);
        let as_chat = request.chat;
        if let Some(workspace) = &mut self.rebis {
            workspace.panel_visible = true;
            workspace.runs_visible = true;
            workspace.graph_focus = true;
        }
        self.gate_rebis_run(id, request, parallel);
        // `run chat`: be in a conversation with the run rather than reading it
        // afterwards. The chat attaches to the run that was just started, so
        // the seam questions arrive as turns and an answer goes straight back
        // in — which is what makes a program built out of `&` usable at all.
        if as_chat {
            // Step out of the workspace first. A chat run writes its turns into
            // the main transcript, and the Rebis workspace covers that — so the
            // questions arrived somewhere the person had not been sent, which
            // reads exactly like the chat never opened. The buffer is suspended
            // rather than discarded, so it is one keystroke back.
            if self.rebis.is_some() {
                self.suspended_rebis = self.rebis.take();
            }
            self.submit_run_chat(id, Self::RUN_CHAT_OPENING);
        }
    }

    /// Capture or release the terminal mouse. Captured drags select and copy
    /// inside one pane; released drags use the terminal's row-oriented selection.
    fn set_mouse_capture(&mut self, on: bool) {
        self.mouse_captured = on;
        self.text_selection = None;
        // Under test there is no terminal — writing the control sequences would
        // leak escape codes into the test runner's output.
        #[cfg(not(test))]
        {
            if on {
                let _ = execute!(io::stdout(), EnableMouseCapture);
            } else {
                let _ = execute!(io::stdout(), DisableMouseCapture);
            }
        }
        if on {
            self.note("mouse captured — drag copies within one pane · /mouse off uses raw terminal selection");
        } else {
            self.note(
                "mouse released — raw terminal selection may cross panes · /mouse on clips drags",
            );
        }
    }

    /// Scroll the transcript up by `n` lines (into the backlog); stops following.
    fn scroll_up(&mut self, n: u16) {
        self.follow = false;
        self.scroll = self.scroll.saturating_sub(n);
    }

    /// Scroll down by `n`; re-follows the live tail once it reaches the bottom.
    fn scroll_down(&mut self, n: u16) {
        let max = self.content_rows.saturating_sub(self.view_h);
        self.scroll = (self.scroll + n).min(max);
        if self.scroll >= max {
            self.follow = true;
        }
    }

    // ── durable chat sessions ───────────────────────────────────────────────

    /// Write the conversation out. Called on every exit path, and after each
    /// completed turn so a hard kill loses at most the turn in flight.
    /// Silent on failure: a session that cannot be saved must never take the
    /// app down or interrupt the reader.
    fn save_session(&mut self) {
        self.flush_reply();
        if self.session.is_empty() {
            return;
        }
        let _ = crate::sessions::Store::default_store().save(&self.session);
    }

    /// Fold whatever the running job streamed into one model turn.
    fn flush_reply(&mut self) {
        let streamed = std::mem::take(&mut self.session_reply);
        let trace = kaos_core::chat::extract_chat_trace(&streamed);
        let reply = kaos_core::chat::extract_chat_reply(&streamed);
        if reply.trim().is_empty() {
            return;
        }
        self.session
            .push_with_trace(crate::sessions::Role::Model, reply.clone(), trace);
    }

    /// Fold what a STOPPED turn managed to produce into the conversation.
    ///
    /// Interrupting is not undoing. The turn never reached its final-answer
    /// delimiter, so [`Self::flush_reply`] would find no answer and keep
    /// nothing — which left the reader with their own question followed by
    /// silence, and minutes of real model work discarded. What it did before
    /// the stop is kept instead: its work trace, and whatever it had said,
    /// marked plainly as stopped so nothing here is mistaken for a finished
    /// answer. A turn that produced nothing at all still records the stop, so
    /// the conversation never has a question with no reply under it.
    fn flush_interrupted_reply(&mut self, reason: &str) {
        let streamed = std::mem::take(&mut self.session_reply);
        // Only a conversation waiting on an answer gets one. `cancel_all_work`
        // is also the gesture that stops a Rebis run and that tears the app
        // down on quit; neither is a chat turn, and neither should leave a
        // message in somebody's saved conversation.
        let awaiting = matches!(
            self.session.turns.last(),
            Some(turn) if turn.role == crate::sessions::Role::User
        );
        if !awaiting {
            return;
        }
        let trace = kaos_core::chat::extract_chat_trace(&streamed);
        let said = kaos_core::chat::extract_chat_reply(&streamed);
        let note = format!("{STOPPED_MARK} by {reason}");
        let reply = if said.trim().is_empty() {
            note
        } else {
            format!("{said}\n\n{note}")
        };
        self.session
            .push_with_trace(crate::sessions::Role::Model, reply, trace);
    }

    /// Rebuild completed model work as collapsed terminal folds when a saved
    /// conversation is reopened. The live transcript already has these
    /// entries; persisted traces need the same presentation after the process
    /// that produced them is gone.
    fn push_saved_trace(&mut self, trace: &str) {
        for line in trace.lines() {
            self.push_stream_line(line);
        }
        self.open_fold = None;
        self.fold_depth = 0;
        self.in_code_fence = false;
    }

    /// Record a line of model output for the session. The live transcript keeps
    /// the raw fold markers; [`flush_reply`] removes visible work sections and
    /// persists only the final answer.
    fn record_reply_line(&mut self, text: &str) {
        if !text.is_empty() {
            self.session_reply.push_str(text);
            self.session_reply.push('\n');
        }
    }

    /// `/chat sessions` — list what can be resumed.
    fn list_sessions(&mut self) {
        let store = crate::sessions::Store::default_store();
        let list = store.list();
        if list.is_empty() {
            self.push_line(Line::from("no saved sessions yet"));
            return;
        }
        self.push_line(Line::from(vec![Span::styled(
            "sessions",
            Style::default()
                .fg(C_PRIMARY())
                .add_modifier(Modifier::BOLD),
        )]));
        for (i, s) in list.iter().enumerate().take(30) {
            self.push_line(Line::from(format!(
                "  {:>2}  {}  {:>3} turns  {}",
                i + 1,
                s.id,
                s.turns,
                s.title
            )));
        }
        self.push_line(Line::from("resume with /chat resume [N | id]"));
    }

    /// `/chat resume [what]` — reopen a stored conversation.
    fn resume_session(&mut self, what: &str) {
        // Keep the current conversation before replacing it.
        self.save_session();
        let store = crate::sessions::Store::default_store();
        let Some(found) = store.resolve(what) else {
            let msg = if what.trim().is_empty() {
                "no saved sessions to resume".to_string()
            } else {
                format!("no session matching '{}'", what.trim())
            };
            self.push_line(Line::from(msg));
            return;
        };
        match store.load(&found.id) {
            Ok(session) => {
                self.transcript.clear();
                self.open_fold = None;
                self.fold_depth = 0;
                self.in_code_fence = false;
                self.sel_fold = None;
                self.push_line(Line::from(vec![Span::styled(
                    format!("resumed {}  ({})", found.id, session.title()),
                    Style::default()
                        .fg(C_PRIMARY())
                        .add_modifier(Modifier::BOLD),
                )]));
                for turn in &session.turns {
                    let (tag, colour) = match turn.role {
                        crate::sessions::Role::User => ("you", C_PRIMARY()),
                        crate::sessions::Role::Model => ("model", C_ASH()),
                    };
                    for (i, line) in turn.text.lines().enumerate() {
                        let prefix = if i == 0 { tag } else { "" };
                        self.push_line(Line::from(vec![
                            Span::styled(format!("{prefix:<7}"), Style::default().fg(colour)),
                            Span::raw(line.to_string()),
                        ]));
                    }
                    if turn.role == crate::sessions::Role::Model && !turn.trace.is_empty() {
                        self.push_saved_trace(&turn.trace);
                    }
                }
                self.session = session;
                self.session_reply.clear();
                self.follow = true;
            }
            Err(error) => self.push_line(Line::from(format!("could not resume: {error}"))),
        }
    }

    fn submit(&mut self) {
        let line = self.input.trim().to_string();
        self.input.clear();
        self.cursor = 0;
        self.hist_nav = None;
        if line.is_empty() {
            return;
        }
        if self.history.last().map(|h| h != &line).unwrap_or(true) {
            self.history.push(line.clone());
            append_history(&line);
        }
        // A bare number answers the question Abraxas asked with options.
        if let Some(n) = self
            .abraxas_choice
            .as_ref()
            .and_then(|_| line.parse::<usize>().ok())
        {
            self.pick_abraxas(n);
            return;
        }

        // A working already underway: LOCAL commands (they touch only app state)
        // still run at once; anything that would spawn a job is QUEUED and runs,
        // in order, as jobs finish — type ahead freely.
        // A bare line typed while a conversation is working goes INTO that
        // conversation. The agent takes it at its next tool boundary, so a
        // correction written while it is still reading arrives in time to
        // change what it reads next; see [`kaos_core::inbox`]. Only a bare
        // line: a slash-command is app control, and one of those really does
        // have to wait for the working to end.
        if self.has_active_jobs() && !line.starts_with('/') && self.say_to_working(&line) {
            self.flush_reply();
            // Recorded as said, because it was: the transcript is what both
            // sides refer back to, and a message the mind heard but the
            // transcript never saw is one the conversation cannot mention.
            self.session.push(crate::sessions::Role::User, line.clone());
            self.push_line(Line::from(vec![
                Span::styled(
                    "\u{2192} sent ",
                    Style::new().fg(C_ACCENT()).add_modifier(Modifier::BOLD),
                ),
                Span::styled(line, Style::new().fg(C_BONE())),
                Span::styled(
                    "   (reaches the working mind at its next action)",
                    Style::new().fg(C_ASH()),
                ),
            ]));
            self.follow = true;
            return;
        }
        if self.has_active_jobs() && !is_local_command(&line) {
            self.queue.push(QueuedWork::Line(line.clone()));
            self.push_line(Line::from(vec![
                Span::styled(
                    "⧗ queued ",
                    Style::new().fg(C_ASH()).add_modifier(Modifier::BOLD),
                ),
                Span::styled(line, Style::new().fg(C_BONE())),
                Span::styled(
                    format!(
                        "   ({} in line — runs when the working ends)",
                        self.queue.len()
                    ),
                    Style::new().fg(C_ASH()),
                ),
            ]));
            self.follow = true;
            return;
        }

        // A bare line is something said to the model, so it belongs in the
        // session. Slash-commands are app control, not conversation.
        if !line.starts_with('/') {
            self.flush_reply();
            self.session.push(crate::sessions::Role::User, line.clone());
        }
        self.echo_prompt(&line);
        self.dispatch(&line);
    }

    /// Take back what a finished turn never read, and send it properly.
    ///
    /// Handing a message over recorded it as said, on the assumption the turn
    /// would take it. It did not, so the transcript is holding a line the mind
    /// never heard; it is un-recorded here and queued, and the ordinary path
    /// records it again in its real place.
    fn reclaim_unread(&mut self, inbox: Option<&std::path::Path>) {
        let Some(path) = inbox else {
            return;
        };
        let unread = kaos_core::inbox::drain(path);
        let _ = std::fs::remove_file(path);
        if unread.is_empty() {
            return;
        }
        for message in unread.iter().rev() {
            if let Some(index) =
                self.session.turns.iter().rposition(|turn| {
                    turn.role == crate::sessions::Role::User && turn.text == *message
                })
            {
                self.session.turns.remove(index);
            }
            // At the front, in reverse, so the original order survives ahead of
            // anything typed since.
            self.queue.insert(0, QueuedWork::Line(message.clone()));
        }
        self.push_line(Line::from(Span::styled(
            format!(
                "\u{21ba} {} message(s) the turn never read \u{2014} sent as the next turn",
                unread.len()
            ),
            Style::new().fg(C_ACCENT()),
        )));
    }

    /// Hand a message to the conversation that is working right now.
    ///
    /// Answers whether it was taken. `false` when nothing running is a
    /// conversation — a Rebis run, a listing, a conclave — in which case the
    /// line belongs in the queue as it always did. The serial job is preferred
    /// over a parallel one: it is the conversation the reader is looking at.
    fn say_to_working(&mut self, message: &str) -> bool {
        let path = self
            .job
            .as_ref()
            .and_then(|job| job.inbox.clone())
            .or_else(|| self.parallel_jobs.iter().find_map(|job| job.inbox.clone()));
        let Some(path) = path else {
            return false;
        };
        kaos_core::inbox::send(&path, message).is_ok()
    }

    /// Echo a submitted/dequeued line into the transcript as the prompt row.
    fn echo_prompt(&mut self, line: &str) {
        self.push_line(Line::from(vec![
            Span::styled("❯ ", primary_bold()),
            Span::styled(line.to_string(), Style::new().fg(C_BONE())),
        ]));
        self.follow = true;
    }

    /// Route one input line: bare lines are intents for the agent, slash-lines are
    /// commands. (Shared by direct submission and the queue drain.)
    fn dispatch(&mut self, line: &str) {
        if let Some(body) = line.strip_prefix('/') {
            let args = shell_split(body);
            let head = args.first().map(String::as_str).unwrap_or("");
            let sub = args.get(1).map(String::as_str).unwrap_or("");
            let target = args.get(2).map(String::as_str).unwrap_or("");
            let prompt = match (head, sub) {
                ("quit" | "exit" | "q", _) => {
                    self.request_quit();
                    return;
                }
                ("clear" | "cls", _) => {
                    self.request_clear_transcript();
                    return;
                }
                ("auth" | "login", "forget") if !target.is_empty() => Some((
                    "Forget credential?",
                    format!("Delete the saved credential for {target}?"),
                )),
                ("config", "restore") => Some((
                    "Restore defaults?",
                    "Replace the saved configuration with its documented defaults?".to_string(),
                )),
                ("browser", "remove" | "uninstall") => Some((
                    "Uninstall browser?",
                    "Remove Kaos's Chromium installation? Browser tools will fall back to HTTP."
                        .to_string(),
                )),
                ("processes" | "ps", "stop" | "kill") if !target.is_empty() => Some((
                    "Stop process?",
                    format!("Stop process {target} and everything it started?"),
                )),
                ("processes" | "ps", "forget" | "rm") if !target.is_empty() => Some((
                    "Forget process?",
                    format!("Permanently delete process {target}'s record and log?"),
                )),
                ("processes" | "ps", "reap") => Some((
                    "Reap processes?",
                    "Permanently delete all ended process records and their logs?".to_string(),
                )),
                ("forget-session", _) => {
                    let store = crate::sessions::Store::default_store();
                    if let Some(session) = store.resolve(&args[1..].join(" ")) {
                        let id = session.id;
                        self.request_confirmation(
                            "Delete session?",
                            format!("Permanently delete saved session {id}?"),
                            move |app| {
                                app.note(
                                    &match crate::sessions::Store::default_store().delete(&id) {
                                        Ok(()) => format!("deleted session {id}"),
                                        Err(error) => format!("could not delete: {error}"),
                                    },
                                );
                            },
                        );
                        return;
                    }
                    None
                }
                ("dream", "forget") => Some((
                    "Delete memories?",
                    format!("Permanently delete the requested dream memories ({target})?"),
                )),
                _ => None,
            };
            if let Some((title, message)) = prompt {
                let command = line.to_string();
                self.request_confirmation(title, message, move |app| {
                    app.dispatch_confirmed(&command)
                });
                return;
            }
        }
        self.dispatch_confirmed(line);
    }

    fn dispatch_confirmed(&mut self, line: &str) {
        // A bare line (no slash) is an INTENT for the agent — it works the current
        // directory with real tools. Only slash-lines are commands. This is the
        // difference between "do the task" (code) and "cast a one-shot" (/cast).
        let Some(body) = line.strip_prefix('/') else {
            // A chat line is always chaos — `self.chaos_mode` still decides
            // the stance for a queued Rebis run or a `/code` job spawned some
            // other way, where direct remains a real choice, but an ordinary
            // conversational turn composes first unconditionally. The `true`
            // that used to be written here is gone with the parameter: this
            // surface had already stopped choosing, and now the call cannot.
            let task = kaos_core::chat::DEFAULT_CONTEXT
                .render_conversation(&self.session_history_text(line), line);
            self.request_job(vec!["code".into(), RAW_CHAT_TASK_ARG.into(), task]);
            return;
        };

        let args = shell_split(body);
        let head = args.first().map(|s| s.as_str()).unwrap_or("");
        match head {
            "quit" | "exit" | "q" => self.quit_from_ctrl_c(),
            "clear" | "cls" => self.clear_transcript(),
            "mouse" | "select" => {
                let capture = match args.get(1).map(|s| s.as_str()) {
                    Some("on" | "capture") => true,
                    Some("off" | "release") => false,
                    _ => !self.mouse_captured,
                };
                self.set_mouse_capture(capture);
            }
            "cd" => self.change_dir(args.get(1).map(|s| s.as_str()).unwrap_or("")),
            "model" | "bind" => self.set_model(&args[1..].join(" ")),
            "think" => self.set_thinking(&args[1..].join(" ")),
            // Provider credentials, the same store `kaos auth` writes. This
            // existed as a CLI subcommand and a visual action but not here,
            // which left the TUI the one surface where a key could be needed
            // and not set — you had to leave the app to bind a provider you
            // were about to select from inside it.
            //
            // A key is never echoed back: `/auth` reports presence only, so a
            // status check cannot put a secret into the transcript or a
            // screen-share.
            "auth" | "login" => match (args.get(1).map(String::as_str), args.get(2)) {
                // Presence only — never the key, so a status check cannot put a
                // secret into the transcript or a screen-share.
                (None, _) => {
                    let summary = kaos_agent::auth::status()
                        .into_iter()
                        .map(|(name, var, live, saved)| {
                            let state = match (live, saved) {
                                (true, true) => "set",
                                (true, false) => "set (env only)",
                                (false, true) => "saved, not in this env",
                                (false, false) => "unset",
                            };
                            format!("{name} {state} ({var})")
                        })
                        .collect::<Vec<_>>()
                        .join(" · ");
                    self.note(&summary);
                }
                (Some("forget"), Some(provider)) => {
                    self.note(&match kaos_agent::auth::forget(provider) {
                        Ok(var) => format!("forgot {provider} ({var})"),
                        Err(error) => format!("could not forget: {error}"),
                    });
                }
                (Some(provider), Some(key)) => {
                    self.note(&match kaos_agent::auth::store(provider, key) {
                        Ok((var, path)) => {
                            format!("stored {provider} as {var} in {}", path.display())
                        }
                        Err(error) => format!("could not store: {error}"),
                    });
                }
                (Some(_), None) => {
                    self.note("usage: /auth · /auth <provider> <key> · /auth forget <provider>")
                }
            },
            "config" => match args.get(1).map(String::as_str) {
                None => self.open_config(false),
                Some("restore") if args.len() == 2 => self.open_config(true),
                _ => self.note("usage: /config or /config restore"),
            },
            // The browser stance: watch a window, or read headlessly. Persisted
            // like every other preference, and the same setting both frontends
            // read — see `kaos_browser::visibility`.
            #[cfg(feature = "browser")]
            "browser" => {
                use kaos_browser::Visibility;
                let current = Visibility::configured();
                // Provisioning is its own verb, never a side effect: a tool
                // that downloaded 150 MB because a page happened to need
                // rendering would be a surprise on a tethered connection.
                if matches!(
                    args.get(1).map(String::as_str),
                    Some("install" | "download")
                ) {
                    self.install_browser();
                    return;
                }
                if matches!(
                    args.get(1).map(String::as_str),
                    Some("remove" | "uninstall")
                ) {
                    match kaos_browser::provision::remove(kaos_browser::CHROMIUM_VERSION) {
                        Ok(()) => {
                            self.note("browser removed \u{2014} pages will be read over HTTP only")
                        }
                        Err(error) => self.note(&format!("could not remove it: {error}")),
                    }
                    return;
                }
                let wanted = match args.get(1).map(String::as_str) {
                    Some("watch" | "visible" | "on" | "show") => Visibility::Visible,
                    Some("headless" | "hidden" | "off") => Visibility::Headless,
                    None => current.flipped(),
                    Some("status") => current,
                    Some(other) => {
                        self.note(&format!(
                            "unknown browser command {other:?} \u{2014} use watch, headless, \
                             install, uninstall, or status"
                        ));
                        return;
                    }
                };
                if args.get(1).map(String::as_str) == Some("status") {
                    self.note(&kaos_agent::browsing::status());
                    return;
                }
                match kaos_core::config::set_value(
                    kaos_browser::visibility::VISIBLE_ENV,
                    kaos_browser::config::export(wanted.visible()),
                ) {
                    Ok(_) => {
                        // Exported too, so runs already spawned from this
                        // session inherit the stance without a restart.
                        std::env::set_var(
                            kaos_browser::visibility::VISIBLE_ENV,
                            kaos_browser::config::export(wanted.visible()),
                        );
                        self.note(if wanted.visible() {
                            "browser WATCHED \u{2014} a window opens when a page needs rendering"
                        } else {
                            "browser HEADLESS \u{2014} pages are rendered with no window"
                        });
                    }
                    Err(error) => self.note(&format!("could not save the setting: {error}")),
                }
            }
            // Detached runs: the ones that outlive this app. See
            // `kaos_core::processes`.
            "processes" | "ps" => self.processes_command(&args),
            // The Universe: Gods, laws, rituals, vigils and the memory they
            // leave. File-only and instant, so it runs here rather than in a
            // child, and `kaos pleroma` in a shell prints the same text.
            "universe" | "multiverse" | "pleroma" => {
                self.universe_command(&args)
            }
            // Abraxas calls a model, so it goes where every slow thing goes:
            // a job, streaming into the transcript.
            "pick" => match args.get(1).and_then(|n| n.parse::<usize>().ok()) {
                Some(n) => self.pick_abraxas(n),
                None => {
                    self.note("usage: /pick N \u{2014} answer Abraxas's question with option N")
                }
            },
            "abraxas" if args.get(1).is_some_and(|a| a == "btw") => {
                let question = args.get(2..).map(|rest| rest.join(" ")).unwrap_or_default();
                self.ask_abraxas_btw(&question);
            }
            "abraxas" if args.len() == 2 && matches!(args[1].as_str(), "stop" | "kill") => {
                self.stop_abraxas();
            }
            "abraxas" => {
                if args.len() < 2 {
                    self.note(
                        "/abraxas <what you need> \u{2014} full agent; --plan previews a ritual; /abraxas btw QUESTION asks on the side; /abraxas stop ends its turn",
                    );
                } else {
                    let mut request = args.clone();
                    request[0] = "abraxas".into();
                    self.spawn_job(request);
                }
            }
            // The tick box, as a toggle: while it is on, a submitted run is
            // detached instead of streamed into the panes.
            "background" | "bg" => {
                self.background_runs = match args.get(1).map(String::as_str) {
                    Some("on" | "yes" | "1") => true,
                    Some("off" | "no" | "0") => false,
                    _ => !self.background_runs,
                };
                self.note(if self.background_runs {
                    "BACKGROUND on \u{2014} runs detach and keep going after Kaos closes \u{00b7} /processes lists them"
                } else {
                    "BACKGROUND off \u{2014} runs stream into the panes and stop when Kaos does"
                });
            }
            "chaos" => {
                self.chaos_mode = match args.get(1).map(String::as_str) {
                    Some("on" | "yes" | "1") => true,
                    Some("off" | "no" | "0") => false,
                    _ => !self.chaos_mode,
                };
                self.note(if self.chaos_mode {
                    "CHAOS mode enabled · every chat is composed into a Rebis program before it runs, and every Rebis prompt uses the Kaos Conductor pipeline"
                } else {
                    "DIRECT mode enabled · chats are answered directly, one tool agent per Rebis prompt"
                });
            }
            // Persisted the same way `/think` is: an env var for this session's
            // own child processes, plus `config::set_value` so a restart keeps
            // it. `kaos_core::chaos::depth`/`attempts` already read env first,
            // then config — this is the write half of that same precedence.
            "depth" => self.set_chaos_depth(args.get(1).map(String::as_str)),
            "attempts" => self.set_chaos_attempts(args.get(1).map(String::as_str)),
            // The stance, before the work starts. Deliberately the same shape
            // as `/chaos`: both answer "how is this run going to behave", both
            // reach every child, and a person who knows one knows the other.
            "auto" => {
                self.auto_mode = match args.get(1).map(String::as_str) {
                    Some("on" | "yes" | "1") => true,
                    Some("off" | "no" | "0") => false,
                    _ => !self.auto_mode,
                };
                self.note(if self.auto_mode {
                    "FULL AUTO enabled \u{00b7} authority is granted up front and work that fails is retried from its checkpoint instead of pausing for you \u{00b7} an `&` port and a refused gate still stop"
                } else {
                    "SUPERVISED \u{00b7} work that fails pauses and waits for you"
                });
            }
            "new" | "forget" => {
                // Keep the old conversation before starting a clean one.
                self.save_session();
                self.session = crate::sessions::Session::new(
                    self.model.clone(),
                    self.cwd.display().to_string(),
                );
                self.session_reply.clear();
                self.session_id = gen_uuid();
                self.rebis_authority = false;
                self.note("a fresh sigil — the adept remembers nothing prior.");
            }
            "theme" => {
                let want = args.get(1).map(String::as_str).unwrap_or("");
                match crate::theme::Mode::parse(want) {
                    Some(mode) => match crate::theme::set_mode(mode) {
                        // Persisted for both this app and `kaos visual`; every
                        // colour helper reads the live setting, so the next
                        // frame repaints this terminal too.
                        Ok(()) => self.note(&format!("theme {}", mode.name())),
                        Err(error) => self.note(&format!("theme: {error}")),
                    },
                    None => self.note(&format!(
                        "theme is {} · use /theme dark or /theme light",
                        crate::theme::mode().name()
                    )),
                }
            }
            "sessions" => self.list_sessions(),
            "resume" => {
                let what = args.get(1..).map(|r| r.join(" ")).unwrap_or_default();
                self.resume_session(&what);
            }
            "forget-session" => {
                let what = args.get(1..).map(|r| r.join(" ")).unwrap_or_default();
                let store = crate::sessions::Store::default_store();
                match store.resolve(&what) {
                    Some(found) => match store.delete(&found.id) {
                        Ok(()) => self.note(&format!("deleted session {}", found.id)),
                        Err(error) => self.note(&format!("could not delete: {error}")),
                    },
                    None => self.note("no matching session"),
                }
            }
            "rebis" => self.open_rebis(args.get(1).map(String::as_str)),
            "runs" => {
                self.open_rebis(None);
                self.handle_rebis_action(WorkspaceAction::BrowseRuns);
            }
            "watch" => self.open_run_graph(args.get(1).map(String::as_str)),
            "panel" | "panel toggle" => {
                if self.rebis.is_none() {
                    self.open_rebis(None);
                }
                let action = self.rebis.as_mut().map(|workspace| {
                    workspace.command = "panel toggle".to_string();
                    workspace.execute_kaos_command()
                });
                if let Some(action) = action {
                    self.handle_rebis_action(action);
                }
            }
            "chat" if args.get(1).map(String::as_str) == Some("run") => {
                let Some(raw_id) = args.get(2) else {
                    self.note("usage: /chat run ID QUESTION");
                    return;
                };
                let Ok(id) = raw_id.parse::<u64>() else {
                    self.note("chat run: ID must be a number");
                    return;
                };
                let question = args.get(3..).map(|rest| rest.join(" ")).unwrap_or_default();
                self.submit_run_chat(id, &question);
            }
            // A side-conversation: same parallel-chat machinery as a run chat,
            // its own session UUID and history, reading the main chat as
            // context — so it runs beside the main chat without touching it.
            "btw" => {
                let question = args.get(1..).map(|rest| rest.join(" ")).unwrap_or_default();
                // While Abraxas is working, a btw is asked of Abraxas: answered
                // beside its turn, which keeps going, and kept out of its
                // conversation. Otherwise it is this chat's side-conversation.
                let abraxas_working = self
                    .job
                    .as_ref()
                    .is_some_and(|job| job.label.starts_with("abraxas"));
                if abraxas_working && !question.trim().is_empty() {
                    self.ask_abraxas_btw(&question);
                } else {
                    self.submit_btw(&question);
                }
            }
            // The whole of it: seed the buffer and run it as a conversation.
            // Nothing about genesis is readable afterwards — it asks what to
            // build, shows a draft, asks what is wrong with it, and asks again.
            "genesis" => self.begin_genesis(),
            "sigils" => {
                self.open_rebis(None);
                if let Some(workspace) = &mut self.rebis {
                    workspace.command = if args.len() > 1 {
                        format!("sigils {}", args[1..].join(" "))
                    } else {
                        "sigils".to_string()
                    };
                    workspace.execute_kaos_command();
                }
            }
            _ => self.request_job(args),
        }
    }

    /// Run the next queued message, command, or captured Rebis evaluation.
    fn drain_queue(&mut self) {
        if self.confirmation.is_some()
            || self.has_active_jobs()
            || self.pending.is_some()
            || self.pending_rebis.is_some()
            || !self.parallel_gate_queue.is_empty()
            || self.queue.is_empty()
        {
            return;
        }
        let work = self.queue.remove(0);
        self.push_line(Line::from(Span::styled(
            format!("⧗ from the queue ({} remain):", self.queue.len()),
            Style::new().fg(C_ASH()),
        )));
        match work {
            QueuedWork::Line(line) => {
                self.echo_prompt(&line);
                self.dispatch(&line);
            }
            QueuedWork::Rebis { id, request } => {
                self.push_line(Line::from(Span::styled(
                    format!("Rebis {}", request.scope.label()),
                    Style::new().fg(C_BONE()),
                )));
                self.gate_rebis_run(id, request, false);
            }
        }
    }

    fn gate_rebis_run(&mut self, id: u64, request: RunRequest, parallel: bool) {
        if self.rebis_authority {
            if let Some(run) = self.rebis_runs.iter_mut().find(|run| run.id == id) {
                run.expanded = true;
                run.output
                    .push("permission  granted · remembered for this sigil".to_string());
            }
            self.start_rebis_run(id, request, parallel);
            return;
        }
        if self.pending_rebis.is_some() {
            if let Some(run) = self.rebis_runs.iter_mut().find(|run| run.id == id) {
                run.state = RebisRunState::Queued;
                run.expanded = true;
                run.output = vec![
                    "permission  waiting behind an earlier Rebis authority decision".to_string(),
                ]
                .into();
            }
            self.parallel_gate_queue.push(PendingRebisRun {
                id,
                request,
                parallel,
            });
            let permission_count = self.parallel_gate_queue.len();
            if let Some(workspace) = self.background_rebis_workspace() {
                workspace.panel_visible = true;
                workspace.runs_visible = true;
                workspace.graph_focus = true;
                workspace.message = format!(
                    "parallel Rebis run waiting for authority · {permission_count} permission request(s) queued"
                );
            }
            self.focus_selected_rebis_run();
            return;
        }
        let scope = request.scope;
        if let Some(run) = self.rebis_runs.iter_mut().find(|run| run.id == id) {
            run.state = RebisRunState::AwaitingPermission;
            run.expanded = true;
            run.output = vec![
                format!(
                    "permission  Rebis {} agents may read, edit, and write files and run commands",
                    scope.label()
                ),
                "permission  agree to these changes? [y] once · [a] remember for this sigil · [n/Esc] deny"
                    .to_string(),
            ]
            .into();
        }
        self.pending_rebis = Some(PendingRebisRun {
            id,
            request,
            parallel,
        });
        let message = format!(
            "Rebis {} agents may read/edit/write/run commands · y once · a remember for this sigil · n deny",
            scope.label()
        );
        if let Some(workspace) = self.background_rebis_workspace() {
            workspace.panel_visible = true;
            workspace.runs_visible = true;
            workspace.graph_focus = true;
            workspace.message = message;
        }
        self.focus_selected_rebis_run();
    }

    fn approve_rebis_authority(&mut self, remember: bool) {
        let Some(pending) = self.pending_rebis.take() else {
            return;
        };
        if remember {
            self.rebis_authority = true;
        }
        if let Some(run) = self.rebis_runs.iter_mut().find(|run| run.id == pending.id) {
            run.output.push(if remember {
                "permission  granted · remembered for this sigil".to_string()
            } else {
                "permission  granted · this run only".to_string()
            });
        }
        if let Some(workspace) = self.background_rebis_workspace() {
            workspace.message = if remember {
                "Rebis agent authority remembered for this sigil".to_string()
            } else {
                "Rebis agent authority granted for this run".to_string()
            };
        }
        self.start_rebis_run(pending.id, pending.request, pending.parallel);
        self.advance_rebis_gate_queue();
    }

    fn deny_rebis_authority(&mut self) {
        let Some(pending) = self.pending_rebis.take() else {
            return;
        };
        if let Some(run) = self.rebis_runs.iter_mut().find(|run| run.id == pending.id) {
            finish_rebis_run_clock(run);
            run.state = RebisRunState::Cancelled;
            run.expanded = true;
            run.output
                .push("permission  denied · no agent or tool was launched".to_string());
        }
        if let Some(workspace) = self.background_rebis_workspace() {
            workspace.message = "Rebis run denied · no agent or tool was launched".to_string();
        }
        self.advance_rebis_gate_queue();
        self.drain_queue();
    }

    fn advance_rebis_gate_queue(&mut self) {
        if self.pending_rebis.is_some() || self.parallel_gate_queue.is_empty() {
            return;
        }
        if self.rebis_authority {
            let queued = std::mem::take(&mut self.parallel_gate_queue);
            for pending in queued {
                if let Some(run) = self.rebis_runs.iter_mut().find(|run| run.id == pending.id) {
                    run.output
                        .push("permission  granted · remembered for this sigil".to_string());
                }
                self.start_rebis_run(pending.id, pending.request, pending.parallel);
            }
        } else {
            let pending = self.parallel_gate_queue.remove(0);
            self.gate_rebis_run(pending.id, pending.request, pending.parallel);
        }
    }

    /// Start a Rebis request only after it reaches the head of the shared FIFO.
    /// The request is already a source/input snapshot, so execution is insulated
    /// from edits made while it waited.
    fn start_rebis_run(&mut self, id: u64, request: RunRequest, parallel: bool) {
        let scope = request.scope;
        let chaos = self
            .rebis_runs
            .iter()
            .find(|run| run.id == id)
            .is_some_and(|run| run.chaos);
        let working_dir = self
            .rebis_runs
            .iter()
            .find(|run| run.id == id)
            .map(Self::rebis_run_working_dir);
        if let Some(run) = self.rebis_runs.iter_mut().find(|run| run.id == id) {
            let restarting = run.started_at.is_some();
            if !restarting {
                if let Some(saved_checkpoint) = run.saved_checkpoint_path.clone() {
                    // Plain `/run` is fresh even for a sigil with an older
                    // unfinished snapshot. Once launched, however, write new
                    // prompt boundaries directly to the durable journal.
                    if let Some(saved_run) = &run.saved_run_path {
                        let _ = std::fs::remove_file(saved_run);
                    }
                    let _ = std::fs::remove_file(&saved_checkpoint);
                    run.checkpoint_path = saved_checkpoint;
                }
            }
            run.state = RebisRunState::Running;
            if !restarting {
                run.started_at = Some(Instant::now());
            }
            run.elapsed = None;
            run.expanded = true;
            resume_rebis_run_clock(run);
            run.output.push(if restarting {
                "checkpoint  reconstructing interpreter · completed prompts replay locally"
                    .to_string()
            } else if chaos {
                "mode        CHAOS · Kaos tool-agent expansion enabled".to_string()
            } else {
                "mode        DIRECT · one tool agent per prompt".to_string()
            });
        }
        let _ = self.persist_rebis_run(id);
        let mut args = vec!["rebis".to_string(), "run".to_string()];
        args.push("--allow-tools".to_string());
        // A config.rebis governs how this program runs: this app's stance would
        // reach the child as typed flags and outrank the file, so leave it out.
        let configured =
            kaos_core::config::governed_by_program_config(request.program_root.as_deref());
        if !configured && chaos {
            args.push("--chaos".to_string());
        }
        // `request.source` is the BUFFER, so the child has no file to infer a
        // module root from and a program that carries its own `loki/` modules
        // resolves none of them. The request carries where it came from; state
        // it. See `RunRequest::program_root`.
        if let Some(root) = &request.program_root {
            args.push(format!("--program-root={}", root.display()));
        }
        match request.think {
            Some(kaos_core::think::Think::Off) => args.push("--no-think".to_string()),
            Some(level) => args.push(format!("--think={}", level.label())),
            None => {}
        }
        args.push(request.source);
        let launched = self.spawn_job_with_input(
            args,
            Some(request.input),
            Some(id),
            Some(chaos),
            parallel,
            working_dir,
        );
        let parallel_count = self.parallel_jobs.len();
        if let Some(workspace) = self.background_rebis_workspace() {
            if launched {
                if parallel {
                    workspace.panel_visible = true;
                    workspace.runs_visible = true;
                    workspace.graph_focus = true;
                    workspace.message = format!(
                        "parallel Rebis {} started · {} concurrent run(s)",
                        scope.label(),
                        parallel_count
                    );
                } else {
                    workspace.begin_run(scope);
                }
            } else {
                workspace.message = format!("could not launch Rebis {}", scope.label());
            }
        }
        if !launched {
            if let Some(run) = self.rebis_runs.iter_mut().find(|run| run.id == id) {
                pause_rebis_run_clock(run, "could not launch replacement child");
                run.output.push(
                    "paused      ⏸ child launch failed · p retries from the last completed prompt"
                        .to_string(),
                );
            }
        }
        self.focus_selected_rebis_run();
    }

    /// Gate a job: coding tasks (`code`/`forge`) may run shell as the adept, so the
    /// first one raises the yolo question and is held in `pending` until answered.
    /// Everything else runs at once.
    fn request_job(&mut self, args: Vec<String>) {
        if self.has_active_jobs() {
            self.note("a working is already underway — ^C stops it.");
            return;
        }
        let needs_authority = matches!(
            args.first().map(|s| s.as_str()),
            Some("code") | Some("forge")
        );
        if needs_authority && self.yolo.is_none() {
            self.pending = Some(args);
            self.push_line(Line::from(Span::styled(
                "  ⚠ the adept will act on these files. grant full authority?",
                Style::new().fg(C_DANGER()).add_modifier(Modifier::BOLD),
            )));
            self.push_line(Line::from(Span::styled(
                "     [y] unbound — it may run shell (tests, git, anything)     [n] edits only",
                Style::new().fg(C_ASH()),
            )));
            self.follow = true;
        } else {
            self.spawn_job(args);
        }
    }

    /// Answer the yolo question: remember the choice and release the held job.
    fn decide_yolo(&mut self, yolo: bool) {
        self.yolo = Some(yolo);
        self.note(if yolo {
            "bound: unbound — the adept may run shell (change with a restart)"
        } else {
            "bound: edits only — the adept edits files but runs no shell"
        });
        if let Some(args) = self.pending.take() {
            self.spawn_job(args);
        }
    }

    fn history_prev(&mut self) {
        if self.history.is_empty() {
            return;
        }
        let idx = match self.hist_nav {
            None => {
                self.stash = self.input.clone();
                self.history.len() - 1
            }
            Some(0) => 0,
            Some(i) => i - 1,
        };
        self.hist_nav = Some(idx);
        self.input = self.history[idx].clone();
        self.cursor = self.char_len();
    }

    fn history_next(&mut self) {
        if let Some(i) = self.hist_nav {
            if i + 1 < self.history.len() {
                self.hist_nav = Some(i + 1);
                self.input = self.history[i + 1].clone();
            } else {
                self.hist_nav = None;
                self.input = self.stash.clone();
            }
            self.cursor = self.char_len();
        }
    }

    // ── commands ───────────────────────────────────────────────────

    fn spawn_job(&mut self, args: Vec<String>) {
        let _ = self.spawn_job_with_input(args, None, None, None, false, None);
    }

    fn spawn_job_with_input(
        &mut self,
        args: Vec<String>,
        input: Option<String>,
        rebis_run_id: Option<u64>,
        authority_override: Option<bool>,
        parallel: bool,
        working_dir: Option<PathBuf>,
    ) -> bool {
        self.spawn_job_with_session(
            args,
            input,
            rebis_run_id,
            authority_override,
            parallel,
            working_dir,
            None,
            None,
            None,
        )
    }

    /// Every option one spawned child can carry. The arguments are independent
    /// of each other and each has exactly one meaning, so bundling them into a
    /// struct would move the same list somewhere else rather than remove it.
    /// The three callers above pass the defaults they do not need.
    #[allow(clippy::too_many_arguments)]
    fn spawn_job_with_session(
        &mut self,
        args: Vec<String>,
        input: Option<String>,
        rebis_run_id: Option<u64>,
        authority_override: Option<bool>,
        parallel: bool,
        working_dir: Option<PathBuf>,
        session_override: Option<String>,
        resume_override: Option<bool>,
        run_chat_id: Option<u64>,
    ) -> bool {
        let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("kaos"));
        let mut cmd = Command::new(exe);
        let transport = prepare_child_transport(args, input);
        let session_id = session_override.unwrap_or_else(|| {
            if parallel {
                gen_uuid()
            } else {
                self.session_id.clone()
            }
        });
        let resume = resume_override.unwrap_or(false);
        cmd.args(&transport.args)
            .current_dir(working_dir.as_deref().unwrap_or(&self.cwd))
            .env("KAOS_MODEL", &self.model)
            .env(
                "KAOS_ALLOW_TOOLS",
                if authority_override.unwrap_or(self.yolo == Some(true)) {
                    "1"
                } else {
                    "0"
                },
            )
            .env("KAOS_SESSION", &session_id)
            .env("KAOS_RESUME", if resume { "1" } else { "0" })
            // Exported unconditionally, including when off: this app may itself
            // have been launched with `KAOS_CHAOS=1` in the environment, and a
            // child that merely INHERITED that would be in chaos mode after
            // `/chaos off`. Writing "0" is what makes the toggle authoritative.
            .env(
                kaos_core::chaos::ENABLE_ENV,
                kaos_core::chaos::export(self.chaos_mode),
            )
            // Unconditional for the same reason, and `/auto off` has to be able
            // to say so: this app may have been launched under `KAOS_AUTO=1`.
            .env(
                kaos_core::auto::ENABLE_ENV,
                kaos_core::auto::export(self.auto_mode),
            )
            // Tell the child to emit fold markers so its detailed trace renders as
            // collapsible groups here instead of a flat wall of output.
            .env("KAOS_FOLD", "1")
            // Chat history keeps only the final answer, while the live transcript
            // receives the model/tool work as collapsible sections.
            .env("KAOS_CHAT_TRACE", "1")
            .stdin(if transport.stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if transport.args.first().is_some_and(|arg| arg == "code") {
            // A coding job launched by the interactive app is the `/chat` mind
            // (including an explicit `/code`). Give it Kaos's compiled Rebis
            // cookbook so it can explain, repair, and author the language.
        }
        if transport.raw_chat_task {
            cmd.env(RAW_CHAT_TASK_ENV, "1");
            cmd.env("KAOS_CHAT_OUTPUT", "1");
        }
        let owns_process_group = rebis_run_id.is_some() && cfg!(unix);
        if rebis_run_id.is_some() {
            cmd.env(crate::pause::ENABLE_ENV, "1");
            // The run's own directory, so the child can file it against the
            // identity it is about to register for itself. This app does not
            // claim that identity — the child mints it — so this is the only
            // route by which an ATTACHED run becomes findable as work rather
            // than as a pid. A rebis child leads its own process group and so
            // survives a terminal closing on top of it; without the link, the
            // next Kaos adopted it with nothing but an argv.
            if let Some(sandbox) = rebis_run_id.and_then(|id| {
                self.rebis_runs
                    .iter()
                    .find(|run| run.id == id)
                    .and_then(|run| run.sandbox.clone())
            }) {
                cmd.env(kaos_core::sandbox::PATH_ENV, sandbox.dir());
            }
            if let Some(checkpoint_path) = rebis_run_id.and_then(|id| {
                self.rebis_runs
                    .iter()
                    .find(|run| run.id == id)
                    .map(|run| run.checkpoint_path.clone())
            }) {
                cmd.env(crate::rebis_checkpoint::PATH_ENV, checkpoint_path);
            }
            if let Some(directive_path) = rebis_run_id.and_then(|id| {
                self.rebis_runs
                    .iter()
                    .find(|run| run.id == id)
                    .map(|run| run.directive_path.clone())
            }) {
                cmd.env(crate::rebis_supervisor::DIRECTIVE_PATH_ENV, directive_path);
            }
            // The channel for runs the child asks to open beneath itself, given
            // only while nesting is still allowed at this depth — the limit is
            // enforced by withholding the channel, not by trusting the child.
            if let Some(nest_path) = rebis_run_id.and_then(|id| {
                self.rebis_runs
                    .iter()
                    .find(|run| run.id == id)
                    .filter(|run| run.lineage.may_nest())
                    .map(|run| run.nest_path.clone())
            }) {
                let _ = std::fs::remove_file(&nest_path);
                cmd.env(kaos_core::nest::NEST_PATH_ENV, nest_path);
            }
            if let Some(inlet_path) = rebis_run_id.and_then(|id| {
                self.rebis_runs
                    .iter()
                    .find(|run| run.id == id)
                    .map(|run| run.inlet_path.clone())
            }) {
                cmd.env(crate::rebis_inlet::INLET_PATH_ENV, inlet_path);
            }
            if owns_process_group {
                cmd.env(crate::pause::PROCESS_GROUP_ENV, "1");
            }
        }
        #[cfg(unix)]
        // An inbox for the jobs somebody talks to while they work — the `code`
        // conversations. The path is per job, so a message typed at one
        // conversation cannot be taken by another running beside it.
        let inbox = transport
            .args
            .first()
            .is_some_and(|arg| arg == "code")
            .then(|| {
                let path = std::env::temp_dir().join(format!(
                    "kaos-tui-inbox-{}-{}",
                    std::process::id(),
                    self.job_serial
                ));
                self.job_serial += 1;
                // A leftover from a previous process holding this pid would be read
                // by this child as things said to IT.
                let _ = std::fs::remove_file(&path);
                let _ = std::fs::remove_file(path.with_extension("taking"));
                path
            });
        if let Some(path) = &inbox {
            cmd.env(kaos_core::inbox::PATH_ENV, path);
        }
        if owns_process_group {
            cmd.process_group(0);
        }
        match cmd.spawn() {
            Ok(mut child) => {
                if let (Some(input), Some(mut stdin)) = (transport.stdin, child.stdin.take()) {
                    thread::spawn(move || {
                        let _ = stdin.write_all(input.as_bytes());
                    });
                }
                let Some(stdout) = child.stdout.take() else {
                    let _ = child.kill();
                    self.note("could not capture child stdout");
                    return false;
                };
                let Some(stderr) = child.stderr.take() else {
                    let _ = child.kill();
                    self.note("could not capture child stderr");
                    return false;
                };
                let (tx, rx) = mpsc::sync_channel(PROCESS_EVENT_QUEUE_CAPACITY);
                let reading = Arc::new(());
                spawn_reader(stdout, tx.clone(), false, Arc::clone(&reading));
                spawn_reader(stderr, tx.clone(), true, Arc::clone(&reading));
                let child = Arc::new(Mutex::new(child));
                {
                    let child = child.clone();
                    thread::spawn(move || {
                        let code = loop {
                            {
                                let mut c = child
                                    .lock()
                                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                                if let Ok(Some(status)) = c.try_wait() {
                                    break status.code().unwrap_or(-1);
                                }
                            }
                            thread::sleep(Duration::from_millis(30));
                        };
                        let settle = Instant::now() + PROCESS_STREAM_SETTLE;
                        while Arc::strong_count(&reading) > 1 && Instant::now() < settle {
                            thread::sleep(Duration::from_millis(5));
                        }
                        let _ = tx.send(Msg::Done(code));
                    });
                }
                let job = Job {
                    child,
                    rx,
                    label: transport.label,
                    rebis_run_id,
                    run_chat_id,
                    owns_process_group,
                    inbox,
                };
                if parallel {
                    self.parallel_jobs.push(job);
                } else {
                    // Only a conversation gets progress paragraphs; a
                    // listing or a Rebis run has its own surface.
                    if job.inbox.is_some() {
                        self.progress.start(Instant::now());
                    } else {
                        self.progress = Progress::default();
                    }
                    self.job = Some(job);
                    self.job_start = Some(Instant::now());
                    self.chat_step_clock.clear();
                    self.job_tokens.clear();
                }
                self.activity = "starting…".to_string();
                self.status.clear();
                true
            }
            Err(e) => {
                self.note(&format!("could not launch: {e}"));
                false
            }
        }
    }

    fn quit_from_ctrl_c(&mut self) {
        // Dropping `Child` does not terminate it. Kill active work first so an
        // unconditional UI exit cannot leave an agent running in the background.
        let _ = self.cancel_job();
        self.quit = true;
    }

    /// Ctrl-C asks to stop live work, or to quit when idle.
    fn workspace_ctrl_c(&mut self) {
        if self.has_active_jobs()
            || !self.queue.is_empty()
            || self.pending_rebis.is_some()
            || !self.parallel_gate_queue.is_empty()
        {
            self.request_confirmation(
                "Stop all work?",
                "Stop active runs and model processes and discard queued work? Completed output and checkpoints will be kept.",
                |app| {
                    app.cancel_all_work("stopped by user");
                    if let Some(workspace) = app.rebis.as_mut() {
                        workspace.message = "work stopped".to_string();
                    }
                },
            );
        } else {
            self.request_quit();
        }
    }

    fn request_quit(&mut self) {
        if self.confirmation.is_some() {
            return;
        }
        self.confirm_quit = true;
        self.request_confirmation(
            "Quit Kaos?",
            "Exit Kaos, stop active model processes, and discard unsaved drafts and edits?",
            Self::quit_from_ctrl_c,
        );
    }

    fn disarm_quit(&mut self) -> bool {
        if !self.confirm_quit {
            return false;
        }
        self.confirm_quit = false;
        self.confirmation = None;
        true
    }

    fn chat_ctrl_c(&mut self) {
        if self.has_active_jobs()
            || !self.queue.is_empty()
            || self.pending_rebis.is_some()
            || !self.parallel_gate_queue.is_empty()
        {
            self.workspace_ctrl_c();
        } else if self.pending.is_some() {
            self.request_confirmation(
                "Cancel pending task?",
                "Discard the task awaiting permission?",
                |app| {
                    app.pending = None;
                },
            );
        } else if !self.input.is_empty() {
            self.request_clear_input();
        } else {
            self.request_quit();
        }
    }

    fn cancel_job(&mut self) -> usize {
        self.cancel_all_work("Kaos exited")
    }

    fn cancel_all_work(&mut self, reason: &str) -> usize {
        // A saved sigil treats app cancellation as "left here": snapshot the
        // last completed prompt before any process or temporary file is torn
        // down. Explicit removal of the saved sidecars is a separate action.
        let durable_ids = self
            .rebis_runs
            .iter()
            .filter(|run| run.state == RebisRunState::Running && run.saved_run_path.is_some())
            .map(|run| run.id)
            .collect::<Vec<_>>();
        for id in durable_ids {
            let _ = self.persist_rebis_run(id);
        }
        let mut cancelled_any = false;
        let mut scattered = 0;
        if let Some(job) = self.job.take() {
            cancelled_any = true;
            // Killing the child alone could leave tools it started outside
            // its group, and a schedule free to start the next turn.
            if job.label.starts_with("abraxas") {
                let sessions = kaos_universe::root::Root::active().sessions();
                std::thread::spawn(move || {
                    let _ = kaos_universe::abraxas::worker::stop_now(&sessions);
                });
            }
            let active_rebis = job.rebis_run_id;
            let mut child = job
                .child
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if job.owns_process_group {
                let _ = signal_process(child.id(), true, "-KILL");
            } else {
                let _ = child.kill();
            }
            drop(child);
            self.job_start = None;
            self.activity.clear();
            self.status.clear();
            self.chat_step_clock.clear();
            self.job_tokens.clear();
            // A stopped chat never reached its final-answer delimiter, so what
            // it streamed is not an answer — but it is not nothing either, and
            // discarding it left the reader's question with no reply beneath
            // it. Keep the work, marked as stopped.
            self.flush_interrupted_reply(reason);
            // A cancel can land mid-stream with a fold still open; close it (as the
            // Done path does) or every later line vanishes into the dead fold's body.
            self.open_fold = None;
            self.fold_depth = 0;
            self.in_code_fence = false;
            if let Some(id) = active_rebis {
                if let Some(run) = self.rebis_runs.iter_mut().find(|run| run.id == id) {
                    finish_rebis_run_clock(run);
                    run.state = RebisRunState::Cancelled;
                    run.output.push(format!("cancelled   {reason}"));
                    // The checkpoint SURVIVES a cancellation. It used to be
                    // deleted here unless the run happened to be a saved sigil,
                    // which meant an ordinary cancelled run lost every completed
                    // prompt and a re-run paid for all of them again — the exact
                    // work the journal exists to make unnecessary.
                    //
                    // A cancelled run is the case a resume is FOR. It is removed
                    // when the run is removed from the list, and replaced when a
                    // run starts fresh; neither of those is this.
                    run.output.push(
                        "resumable   completed prompts kept · rerun continues from the cut"
                            .to_string(),
                    );
                }
            }
        }

        if let Some(turn) = self.sigil_chat_job.take() {
            cancelled_any = true;
            let mut child = turn
                .job
                .child
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if turn.job.owns_process_group {
                let _ = signal_process(child.id(), true, "-KILL");
            } else {
                let _ = child.kill();
            }
            drop(child);
            if let Some(workspace) = self.background_rebis_workspace() {
                workspace.push_sigil_chat_line(format!("system  god agent cancelled · {reason}"));
                workspace.set_sigil_chat_busy(false);
            }
        }

        // Parallel children are independent jobs, but Ctrl-C is the global exit
        // gesture: every one must be terminated before the terminal is restored.
        for job in std::mem::take(&mut self.parallel_jobs) {
            cancelled_any = true;
            let mut child = job
                .child
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if job.owns_process_group {
                let _ = signal_process(child.id(), true, "-KILL");
            } else {
                let _ = child.kill();
            }
            drop(child);
            if let Some(chat_id) = job.run_chat_id {
                self.finish_run_chat(chat_id, -1);
            }
            if let Some(id) = job.rebis_run_id {
                if let Some(run) = self.rebis_runs.iter_mut().find(|run| run.id == id) {
                    finish_rebis_run_clock(run);
                    run.state = RebisRunState::Cancelled;
                    run.output.push(format!("cancelled   {reason}"));
                    // The checkpoint SURVIVES a cancellation. It used to be
                    // deleted here unless the run happened to be a saved sigil,
                    // which meant an ordinary cancelled run lost every completed
                    // prompt and a re-run paid for all of them again — the exact
                    // work the journal exists to make unnecessary.
                    //
                    // A cancelled run is the case a resume is FOR. It is removed
                    // when the run is removed from the list, and replaced when a
                    // run starts fresh; neither of those is this.
                    run.output.push(
                        "resumable   completed prompts kept · rerun continues from the cut"
                            .to_string(),
                    );
                }
            }
        }

        if let Some(pending) = self.pending_rebis.take() {
            cancelled_any = true;
            if let Some(run) = self.rebis_runs.iter_mut().find(|run| run.id == pending.id) {
                finish_rebis_run_clock(run);
                run.state = RebisRunState::Cancelled;
                run.output
                    .push(format!("permission  cancelled \u{2014} {reason}"));
            }
        }
        for pending in std::mem::take(&mut self.parallel_gate_queue) {
            cancelled_any = true;
            if let Some(run) = self.rebis_runs.iter_mut().find(|run| run.id == pending.id) {
                finish_rebis_run_clock(run);
                run.state = RebisRunState::Cancelled;
                run.output
                    .push(format!("permission  cancelled \u{2014} {reason}"));
            }
        }

        // Every CHILD is dead by now. That is not the same as every process:
        // a background run adopted from an earlier Kaos has no resident `Job`,
        // so nothing above this reaches it, and it is still running.
        //
        // This loop used to mark every remaining `Running` row cancelled and
        // annotate it "no subprocess" — which is true of a paused run whose
        // replacement child never launched, and false of a detached one. So
        // ^C, and quitting Kaos, retired the ROW of a background run and left
        // its process alive: still holding its model, invisible to the next
        // Kaos except through a registry record, and unreachable by any later
        // cancel once that record was gone. Cancelling has to free the run,
        // not just stop displaying it.
        //
        // The registry first, then the pid the row itself kept, because those
        // fail independently — `stop` cannot act on a record that has gone
        // missing under a live process, and the row is then the only thing
        // that still knows where the run is.
        let stranded = self
            .rebis_runs
            .iter()
            .filter(|run| run.state == RebisRunState::Running)
            .map(|run| (run.id, run.detached.clone(), run.detached_pid))
            .collect::<Vec<_>>();
        for (id, detached, detached_pid) in stranded {
            cancelled_any = true;
            let mut freed = None;
            if let Some(record) = &detached {
                freed = Some(kaos_core::processes::stop(record).is_ok());
            }
            // Guarded on the pid still looking like a Kaos run: a pid this row
            // wrote down hours ago may since have been recycled onto something
            // else, and signalling that kills a stranger.
            if freed != Some(true) {
                if let Some(pid) =
                    detached_pid.filter(|pid| kaos_core::processes::looks_like_kaos(*pid))
                {
                    freed = Some(kaos_core::processes::stop_pid(pid).is_ok());
                }
            }
            if let Some(run) = self.rebis_runs.iter_mut().find(|run| run.id == id) {
                finish_rebis_run_clock(run);
                run.state = RebisRunState::Cancelled;
                run.output.push(match freed {
                    Some(true) => format!("cancelled   {reason} \u{2014} background run stopped"),
                    Some(false) => {
                        format!("cancelled   {reason} \u{2014} BACKGROUND RUN COULD NOT BE STOPPED")
                    }
                    None => format!("cancelled   {reason} \u{2014} no subprocess"),
                });
            }
        }

        // ^C means STOP — silently launching queued intents next would betray
        // that, so scatter the shared FIFO whether the active lane was serial or
        // parallel.
        if !self.queue.is_empty() {
            scattered = self.queue.len();
            let queued_ids = self
                .queue
                .iter()
                .filter_map(|work| match work {
                    QueuedWork::Rebis { id, .. } => Some(*id),
                    QueuedWork::Line(_) => None,
                })
                .collect::<Vec<_>>();
            self.queue.clear();
            self.rebis_runs.retain(|run| !queued_ids.contains(&run.id));
            self.clamp_rebis_run_choice();
        }

        if cancelled_any {
            self.note("cancelled all active work.");
        }
        if scattered > 0 {
            self.note(&format!("{scattered} queued item(s) scattered with it."));
        }
        scattered
    }

    fn change_dir(&mut self, path: &str) {
        if path.is_empty() {
            self.note(&format!("cwd: {}", self.cwd.display()));
            return;
        }
        if let Err(error) = self.apply_directory(path) {
            self.note(&error);
        }
    }

    fn apply_directory(&mut self, path: &str) -> Result<(), String> {
        if path.is_empty() {
            return Err("enter a directory".to_string());
        }
        let target = if std::path::Path::new(path).is_absolute() {
            PathBuf::from(path)
        } else if path == "~" {
            dirs_home()
        } else if let Some(rest) = path.strip_prefix("~/") {
            dirs_home().join(rest)
        } else {
            self.cwd.join(path)
        };
        let directory = target
            .canonicalize()
            .map_err(|error| format!("{path}: {error}"))?;
        if !directory.is_dir() {
            return Err(format!("not a directory: {path}"));
        }
        std::env::set_current_dir(&directory).map_err(|error| format!("{path}: {error}"))?;
        self.cwd = directory;
        for workspace in [
            &mut self.rebis,
            &mut self.suspended_rebis,
            &mut self.config_return_rebis,
        ]
        .into_iter()
        .flatten()
        {
            workspace.set_working_directory(self.cwd.clone());
            workspace.message = format!("cwd → {}", self.cwd.display());
        }
        self.note(&format!("cwd → {}", self.cwd.display()));
        Ok(())
    }

    fn set_model(&mut self, arg: &str) {
        let arg = arg.trim();
        if arg.is_empty() {
            let spec = crate::provider::Spec::parse(&self.model);
            let message = format!("model bound: {}", spec.label());
            self.note(&format!("bound: {}   (anthropic[:sonnet|opus|haiku|fable|model] · openai[:model] · openrouter[:vendor/model] · ollama:m · sim — /model <prefix> completes the live catalogue)", spec.label()));
            if let Some(workspace) = self.rebis.as_mut().or(self.suspended_rebis.as_mut()) {
                workspace.message = message;
            }
            return;
        }
        // "openai gpt-4o" → "openai:gpt-4o" so the parser reads the model.
        let spec = crate::provider::Spec::parse(&arg.replacen(' ', ":", 1));
        let warn = spec.readiness().err();
        let canonical = spec.canonical();
        self.model = canonical.clone();
        self.note(&format!("bound: {}", spec.label()));
        // Unit tests exercise the selector without touching the user's real
        // config. The production path writes the same canonical value passed to
        // every child process, so the next Kaos session starts on this model.
        let persistence = if cfg!(not(test)) {
            crate::config::set_value("KAOS_MODEL", &canonical).map(|_| ())
        } else {
            Ok(())
        };
        let status = match persistence {
            Ok(()) => {
                self.note("model remembered in the Kaos config");
                format!("model bound: {canonical} · remembered")
            }
            Err(error) => {
                self.note(&format!("could not remember model: {error}"));
                format!("model bound: {canonical} · could not remember: {error}")
            }
        };
        if let Some(workspace) = self.rebis.as_mut().or(self.suspended_rebis.as_mut()) {
            workspace.message = status;
        }
        if let Some(w) = warn {
            self.note(&format!(
                "● but {w} — the mind will not answer until it is set"
            ));
        }
    }

    fn set_thinking(&mut self, arg: &str) {
        let current = crate::config::think();
        let Some(level) = kaos_core::think::Think::from_command(arg, current) else {
            self.note(kaos_core::think::Think::USAGE);
            return;
        };
        std::env::set_var("KAOS_THINK", level.label());
        let persistence = if cfg!(not(test)) {
            crate::config::set_value("KAOS_THINK", level.label()).map(|_| ())
        } else {
            Ok(())
        };
        match persistence {
            Ok(()) => self.note(&level.notice()),
            Err(error) => self.note(&format!(
                "thinking set to {} for this session, but could not save it: {error}",
                level.label()
            )),
        }
    }

    /// `/depth [escalate|panel|full|adaptive|generative]` — how much of chaos mode's own
    /// panel/judge machinery a turn runs. Only meaningful when chaos is on;
    /// unset or unrecognized reads as `panel`, exactly as
    /// `kaos_core::chaos::depth` already reads it.
    fn set_chaos_depth(&mut self, arg: Option<&str>) {
        const USAGE: &str = "usage: /depth [escalate|panel|full|adaptive|generative]";
        let Some(word) = arg else {
            let current = match kaos_core::chaos::depth() {
                kaos_core::chaos::Depth::Panel => "panel",
                kaos_core::chaos::Depth::Full => "full",
                kaos_core::chaos::Depth::Adaptive => "adaptive",
                kaos_core::chaos::Depth::Generative => "generative",
                kaos_core::chaos::Depth::Escalate => "escalate",
            };
            self.note(&format!("depth {current} \u{00b7} {USAGE}"));
            return;
        };
        let normalized = word.trim().to_ascii_lowercase();
        if !["escalate", "panel", "full", "adaptive", "generative"].contains(&normalized.as_str()) {
            self.note(USAGE);
            return;
        }
        std::env::set_var(kaos_core::chaos::DEPTH_ENV, &normalized);
        let persistence = if cfg!(not(test)) {
            crate::config::set_value(kaos_core::chaos::DEPTH_ENV, &normalized).map(|_| ())
        } else {
            Ok(())
        };
        match persistence {
            Ok(()) => self.note(&format!("chaos depth set to {normalized}")),
            Err(error) => self.note(&format!(
                "depth set to {normalized} for this session, but could not save it: {error}"
            )),
        }
    }

    /// `/attempts N` — how many independent attempts `panel`/`full` depth
    /// runs before a judge picks one. Ignored at `adaptive` depth, which
    /// fires no pre-run attempts, exactly as `kaos_core::chaos::attempts`
    /// documents.
    fn set_chaos_attempts(&mut self, arg: Option<&str>) {
        const USAGE: &str = "usage: /attempts N (a positive integer)";
        let Some(word) = arg else {
            self.note(&format!(
                "attempts {} \u{00b7} {USAGE}",
                kaos_core::chaos::attempts()
            ));
            return;
        };
        let Ok(n) = word.trim().parse::<usize>() else {
            self.note(USAGE);
            return;
        };
        if n == 0 {
            self.note(USAGE);
            return;
        }
        let value = n.to_string();
        std::env::set_var(kaos_core::chaos::ATTEMPTS_ENV, &value);
        let persistence = if cfg!(not(test)) {
            crate::config::set_value(kaos_core::chaos::ATTEMPTS_ENV, &value).map(|_| ())
        } else {
            Ok(())
        };
        match persistence {
            Ok(()) => self.note(&format!("chaos attempts set to {n}")),
            Err(error) => self.note(&format!(
                "attempts set to {n} for this session, but could not save it: {error}"
            )),
        }
    }

    /// Download and unpack Kaos's own Chromium.
    ///
    /// Blocking, and it says so before it starts: this is one large download,
    /// and a UI that froze silently for two minutes would read as a hang. It is
    /// never called except by an explicit `/browser install`, so the wait is
    /// always something the reader asked for.
    #[cfg(feature = "browser")]
    fn install_browser(&mut self) {
        if kaos_browser::ready() {
            let size = kaos_browser::provision::installed_size(kaos_browser::CHROMIUM_VERSION);
            self.note(&format!(
                "the browser is already provisioned ({} MB) \u{2014} /browser uninstall drops it",
                size / 1_000_000
            ));
            return;
        }
        self.note("provisioning Chromium \u{2014} this downloads once and blocks until it is done");
        // Collected rather than printed from inside, because the draw loop does
        // not run while this blocks; showing them afterwards is honest about
        // when they happened.
        let mut steps: Vec<String> = Vec::new();
        // One full Chromium serves both hidden and watched CDP sessions.
        let outcome = kaos_browser::provision::ensure(
            kaos_browser::chromium::Build::Full,
            kaos_browser::CHROMIUM_VERSION,
            |step| steps.push(step.to_string()),
        );
        for step in steps {
            self.note(&format!("  {step}"));
        }
        match outcome {
            Ok(path) => self.note(&format!(
                "browser ready at {} \u{2014} pages that need JavaScript will now render",
                path.display()
            )),
            Err(error) => self.note(&format!(
                "could not provision a browser: {error} \u{2014} pages will be read over HTTP only"
            )),
        }
    }

    fn note(&mut self, s: &str) {
        self.push_line(Line::from(Span::styled(
            format!("  {s}"),
            Style::new().fg(C_ASH()),
        )));
        self.follow = true;
    }

    /// Clear the transcript and all fold state, and re-follow the live tail.
    fn clear_transcript(&mut self) {
        self.transcript.clear();
        self.open_fold = None;
        self.fold_depth = 0;
        self.in_code_fence = false;
        self.sel_fold = None;
        self.follow = true;
    }

    // ── small helpers ──────────────────────────────────────────────

    fn char_len(&self) -> usize {
        self.input.chars().count()
    }

    fn byte_at(&self, char_idx: usize) -> usize {
        self.input
            .char_indices()
            .nth(char_idx)
            .map(|(b, _)| b)
            .unwrap_or(self.input.len())
    }
}

fn mouse_over_rebis_graph(
    workspace: &RebisWorkspace,
    column: u16,
    row: u16,
    (width, height): (u16, u16),
) -> bool {
    if !workspace.panel_visible {
        return false;
    }
    // Prefer the rectangle actually rendered. Percentage reconstruction can
    // disagree by a row/column after terminal resizing or narrow-layout
    // rounding, causing wheel events to reach the wrong pane.
    if let Some((x, y, panel_width, panel_height)) = workspace.panel_inner {
        let left = x.saturating_sub(1);
        let top = y.saturating_sub(1);
        let right = x.saturating_add(panel_width).saturating_add(1);
        let bottom = y.saturating_add(panel_height).saturating_add(1);
        return column >= left && column < right && row >= top && row < bottom;
    }
    if width >= 78 {
        column >= width.saturating_mul(56) / 100
    } else {
        let content_height = height.saturating_sub(3);
        row > content_height.saturating_mul(55) / 100
    }
}

fn point_in_rect(position: Position, area: Rect) -> bool {
    position.x >= area.x
        && position.x < area.right()
        && position.y >= area.y
        && position.y < area.bottom()
}

fn clamp_to_rect(position: Position, area: Rect) -> Position {
    Position {
        x: position.x.clamp(area.x, area.right().saturating_sub(1)),
        y: position.y.clamp(area.y, area.bottom().saturating_sub(1)),
    }
}

fn snapshot_text_pane(buffer: &Buffer, region: TextPaneRegion) -> TextPane {
    let TextPaneRegion {
        kind,
        area,
        content_left,
    } = region;
    let rows = (area.y..area.bottom())
        .map(|y| {
            (area.x..area.right())
                .map(|x| {
                    buffer
                        .cell((x, y))
                        .map(|cell| cell.symbol().to_string())
                        .unwrap_or_default()
                })
                .collect()
        })
        .collect();
    TextPane {
        kind,
        area,
        content_left,
        rows,
    }
}

fn ordered_selection(selection: &PaneSelection) -> (Position, Position) {
    if (selection.anchor.y, selection.anchor.x) <= (selection.head.y, selection.head.x) {
        (selection.anchor, selection.head)
    } else {
        (selection.head, selection.anchor)
    }
}

fn selection_span_on_row(area: Rect, selection: &PaneSelection, y: u16) -> Option<(u16, u16)> {
    let (start, end) = ordered_selection(selection);
    if y < start.y || y > end.y {
        return None;
    }
    let left = if y == start.y { start.x } else { area.x };
    let right = if y == end.y {
        end.x
    } else {
        area.right().saturating_sub(1)
    };
    Some((left, right))
}

fn selected_pane_text(pane: &TextPane, selection: &PaneSelection) -> String {
    let (start, end) = ordered_selection(selection);
    (start.y..=end.y)
        .filter_map(|y| {
            let (left, right) = selection_span_on_row(pane.content_area(), selection, y)?;
            let row = pane.rows.get((y - pane.area.y) as usize)?;
            let mut text = String::new();
            for x in left..=right {
                if let Some(symbol) = row.get((x - pane.area.x) as usize) {
                    text.push_str(symbol);
                }
            }
            Some(text.trim_end().to_string())
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn highlight_pane_selection(buffer: &mut Buffer, area: Rect, selection: &PaneSelection) {
    if !selection.dragged {
        return;
    }
    let (start, end) = ordered_selection(selection);
    for y in start.y..=end.y {
        let Some((left, right)) = selection_span_on_row(area, selection, y) else {
            continue;
        };
        for x in left..=right {
            if let Some(cell) = buffer.cell_mut((x, y)) {
                cell.set_style(
                    Style::new()
                        .fg(c_ground())
                        .bg(C_SECONDARY())
                        .add_modifier(Modifier::BOLD),
                );
            }
        }
    }
}

fn copy_to_terminal_clipboard(text: &str) -> io::Result<()> {
    #[cfg(not(test))]
    {
        let encoded = base64::engine::general_purpose::STANDARD.encode(text);
        let mut stdout = io::stdout();
        write!(stdout, "\x1b]52;c;{encoded}\x07")?;
        stdout.flush()
    }
    #[cfg(test)]
    {
        let _ = text;
        Ok(())
    }
}

fn signal_process(pid: u32, process_group: bool, signal: &str) -> bool {
    let target = if process_group {
        format!("-{pid}")
    } else {
        pid.to_string()
    };
    Command::new("kill")
        .arg(signal)
        .arg("--")
        .arg(target)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

fn pause_rebis_run_clock(run: &mut RebisRunEntry, reason: &str) {
    if !run.paused {
        run.paused = true;
        run.paused_at = Some(Instant::now());
    }
    run.pause_reason = Some(reason.to_string());
}

fn resume_rebis_run_clock(run: &mut RebisRunEntry) {
    if let Some(paused_at) = run.paused_at.take() {
        run.paused_total = run.paused_total.saturating_add(paused_at.elapsed());
    }
    run.paused = false;
    run.pause_reason = None;
}

fn active_rebis_run_elapsed(run: &RebisRunEntry) -> Duration {
    let origin = run.started_at.unwrap_or(run.queued_at);
    let current_pause = run.paused_at.map_or(Duration::ZERO, |at| at.elapsed());
    origin
        .elapsed()
        .saturating_sub(run.paused_total.saturating_add(current_pause))
}

fn finish_rebis_run_clock(run: &mut RebisRunEntry) {
    run.elapsed = Some(active_rebis_run_elapsed(run));
    resume_rebis_run_clock(run);
}

fn format_run_duration(duration: Duration) -> String {
    let seconds = duration.as_secs();
    if seconds < 60 {
        format!("{seconds}.{}s", duration.subsec_millis() / 100)
    } else {
        format!("{}m {:02}s", seconds / 60, seconds % 60)
    }
}

/// What a queued run will cost, beside how to act on it.
///
/// The payoff of the whole cost-readability design, and the smallest place it
/// shows: a queued program has not been paid for, so this is the one moment the
/// number is still useful. Exact when the source says so; a program whose price
/// the run decides reports the floor and says it is a floor, because a confident
/// wrong number would be worse than an admitted unknown.
fn queued_price(source: &str) -> String {
    let price = rebis_lang::parse(source)
        .ok()
        .map(|expression| crate::cost::of(&expression));
    match price {
        Some(price) => format!(
            "queued · {} · u/Delete removes · Tab expands",
            price.summary()
        ),
        // A source that does not parse has no price, and the run will say so
        // itself the moment it starts. Nothing is gained by saying it twice.
        None => "queued · u/Delete removes · Tab expands".to_string(),
    }
}

fn rebis_run_timer(run: &RebisRunEntry) -> String {
    if run.paused && run.state == RebisRunState::Running {
        return "PAUSED".to_string();
    }
    match run.state {
        RebisRunState::AwaitingPermission | RebisRunState::Queued => {
            format!("WAIT {}", format_run_duration(run.queued_at.elapsed()))
        }
        RebisRunState::Running => format!(
            "TIME {}",
            format_run_duration(active_rebis_run_elapsed(run))
        ),
        RebisRunState::Complete | RebisRunState::Abstained | RebisRunState::Cancelled => {
            let duration = run
                .elapsed
                .unwrap_or_else(|| run.started_at.unwrap_or(run.queued_at).elapsed());
            let label = if run.started_at.is_some() {
                "TIME"
            } else {
                "WAIT"
            };
            format!("{label} {}", format_run_duration(duration))
        }
    }
}

fn rebis_run_views_for<'a>(
    runs: &'a [RebisRunEntry],
    queue: &[QueuedWork],
    parallel_gate_queue: &[PendingRebisRun],
) -> Vec<RebisRunView<'a>> {
    // As a tree, by the shared ordering the visual editor uses: a run an agent
    // opened is listed under the run that opened it, indented one step.
    let shape = kaos_core::run_model::tree_order(
        &runs
            .iter()
            .map(|entry| (entry.id, entry.lineage.parent))
            .collect::<Vec<_>>(),
    );
    shape
        .into_iter()
        .filter_map(|(depth, id)| Some((depth, runs.iter().find(|entry| entry.id == id)?)))
        .map(|(nesting, entry)| {
            let queue_position = queue
                .iter()
                .enumerate()
                .find_map(|(index, work)| {
                    matches!(work, QueuedWork::Rebis { id, .. } if *id == entry.id)
                        .then_some(index + 1)
                })
                .or_else(|| {
                    parallel_gate_queue
                        .iter()
                        .position(|pending| pending.id == entry.id)
                        .map(|index| index + 1)
                });
            RebisRunView {
                entry,
                queue_position,
                nesting,
            }
        })
        .collect()
}

fn rebis_run_tree_rows(runs: &[RebisRunView<'_>]) -> Vec<RebisRunTreeRow> {
    let mut rows = Vec::new();
    for (index, run) in runs.iter().enumerate() {
        rows.push(RebisRunTreeRow::Header(index));
        if run.entry.expanded {
            if run.entry.output.is_empty() {
                let text = match run.entry.state {
                    RebisRunState::AwaitingPermission => "(waiting for agent authority)",
                    RebisRunState::Queued => "(waiting — no stream output yet)",
                    RebisRunState::Running => "(waiting for stream output…)",
                    _ => "(no text stream output)",
                };
                rows.push(RebisRunTreeRow::Output {
                    run: index,
                    depth: 0,
                    text: text.to_string(),
                    loud: false,
                });
            } else {
                let mut depth = 0usize;
                // The retained stream is already bounded by the shared log
                // budget and carries an omission marker when that budget is
                // reached. Do not add a second presentation cap here: the
                // terminal run browser is the place where the complete
                // retained trace is reviewed.
                for line in run.entry.output.iter() {
                    match crate::fold::classify(line) {
                        crate::fold::Marker::Open(title) => {
                            let title = title.trim();
                            let kind = if title.starts_with("Rebis agent ") {
                                RebisRunSectionKind::Agent
                            } else if title.starts_with("model turn ") {
                                RebisRunSectionKind::Model
                            } else {
                                RebisRunSectionKind::Step
                            };
                            rows.push(RebisRunTreeRow::Section {
                                run: index,
                                depth,
                                kind,
                                title: title.to_string(),
                            });
                            depth += 1;
                        }
                        crate::fold::Marker::Close => depth = depth.saturating_sub(1),
                        // At depth zero whatever section it was written from:
                        // the run browser is a tree of the work, and a status
                        // line belongs beside the tree rather than in it. Blank
                        // rows on either side and `loud: true` are what keep it
                        // from reading as one more line in this tree.
                        crate::fold::Marker::Loud(text) => {
                            let text = narration_body(text);
                            if !text.is_empty() {
                                rows.push(RebisRunTreeRow::Output {
                                    run: index,
                                    depth: 0,
                                    text: String::new(),
                                    loud: false,
                                });
                                rows.push(RebisRunTreeRow::Output {
                                    run: index,
                                    depth: 0,
                                    text,
                                    loud: true,
                                });
                                rows.push(RebisRunTreeRow::Output {
                                    run: index,
                                    depth: 0,
                                    text: String::new(),
                                    loud: false,
                                });
                            }
                        }
                        crate::fold::Marker::Line(text) => {
                            rows.push(RebisRunTreeRow::Output {
                                run: index,
                                depth,
                                text: text.to_string(),
                                loud: false,
                            });
                        }
                    }
                }
            }
        }
    }
    rows
}

/// Expand logical run-output lines into pane-width display rows. The durable
/// history remains byte-for-byte intact; only this projection wraps it, so code
/// and model text continue below the right edge instead of disappearing there.
fn rebis_run_display_rows(runs: &[RebisRunView<'_>], panel_width: usize) -> Vec<RebisRunTreeRow> {
    let content_width = panel_width.saturating_sub(2).max(1); // inner RUNS border
    let mut display = Vec::new();
    for row in rebis_run_tree_rows(runs) {
        match row {
            RebisRunTreeRow::Section {
                run,
                depth,
                kind,
                title,
            } => {
                // Rendering adds the tree rail, indentation, and `◆ AGENT` or
                // `◇ STEP`. Wrap the title itself so long prompts do not vanish.
                let prefix_width = 15usize.saturating_add(depth.saturating_mul(2));
                let available = content_width.saturating_sub(prefix_width).max(1);
                let characters = title.chars().collect::<Vec<_>>();
                for chunk in characters.chunks(available) {
                    display.push(RebisRunTreeRow::Section {
                        run,
                        depth,
                        kind,
                        title: chunk.iter().collect(),
                    });
                }
            }
            RebisRunTreeRow::Output {
                run,
                depth,
                text,
                loud,
            } => {
                // Rendering adds `    │ ` and two spaces per fold level.
                let prefix_width = 6usize.saturating_add(depth.saturating_mul(2));
                let available = content_width.saturating_sub(prefix_width).max(1);
                let characters = text.chars().collect::<Vec<_>>();
                if characters.is_empty() {
                    display.push(RebisRunTreeRow::Output {
                        run,
                        depth,
                        text: String::new(),
                        loud,
                    });
                } else {
                    // Wrapped like anything else here — nothing is truncated —
                    // and `loud` carries through every wrapped chunk so a
                    // narration message that spans several rows still reads
                    // as one message, not just its first row.
                    for chunk in characters.chunks(available) {
                        display.push(RebisRunTreeRow::Output {
                            run,
                            depth,
                            text: chunk.iter().collect(),
                            loud,
                        });
                    }
                }
            }
            other => display.push(other),
        }
    }
    display
}

/// Full-panel run browser. `top` scrolls over the flattened run/output tree,
/// so expanded streams remain fully explorable without covering another
/// selected projection such as the mandala.
fn rebis_run_browser_layout(
    panel: Rect,
    row_count: usize,
    top: usize,
) -> Option<(Rect, usize, usize)> {
    if row_count == 0 || panel.width < 4 || panel.height < 3 {
        return None;
    }
    let visible = row_count
        .min(panel.height.saturating_sub(2) as usize)
        .max(1);
    let start = top.min(row_count.saturating_sub(visible));
    Some((panel, start, visible))
}

enum SigilChatItem {
    Line(String),
    /// The god agent's own progress narration (`Marker::Loud`), rendered as
    /// its own message rather than one more `Line`. See `narration_body`.
    Loud(String),
    Fold {
        line: usize,
        title: String,
        body: Vec<SigilChatItem>,
    },
}

fn sigil_chat_items(lines: &[String]) -> Vec<SigilChatItem> {
    let mut roots = Vec::new();
    let mut stack: Vec<(usize, String, Vec<SigilChatItem>)> = Vec::new();
    for (line, raw) in lines.iter().enumerate() {
        match crate::fold::classify(raw) {
            crate::fold::Marker::Open(title) => {
                stack.push((line, strip_ansi(title), Vec::new()));
            }
            crate::fold::Marker::Close => {
                let Some((line, title, body)) = stack.pop() else {
                    continue;
                };
                let item = SigilChatItem::Fold { line, title, body };
                if let Some((_, _, parent)) = stack.last_mut() {
                    parent.push(item);
                } else {
                    roots.push(item);
                }
            }
            // A root item whatever is open around it, which is the whole
            // difference between this and an ordinary line.
            crate::fold::Marker::Loud(text) => {
                let text = narration_body(&strip_ansi(text));
                if !text.is_empty() {
                    roots.push(SigilChatItem::Loud(text));
                }
            }
            crate::fold::Marker::Line(text) => {
                let text = strip_ansi(text);
                if text.trim().is_empty() {
                    continue;
                }
                if let Some((_, _, body)) = stack.last_mut() {
                    body.push(SigilChatItem::Line(text));
                } else {
                    roots.push(SigilChatItem::Line(text));
                }
            }
        }
    }
    while let Some((line, title, body)) = stack.pop() {
        let item = SigilChatItem::Fold { line, title, body };
        if let Some((_, _, parent)) = stack.last_mut() {
            parent.push(item);
        } else {
            roots.push(item);
        }
    }
    roots
}

fn sigil_chat_line(line: &str) -> Line<'static> {
    let style = if line.starts_with("you     ") {
        Style::new().fg(C_ACCENT()).add_modifier(Modifier::BOLD)
    } else if line.starts_with("system  ") || line == "GOD CHANNEL" {
        Style::new().fg(C_SECONDARY()).add_modifier(Modifier::BOLD)
    } else {
        Style::new().fg(C_BONE())
    };
    Line::from(Span::styled(line.to_string(), style))
}

fn sigil_chat_body_rows(items: &[SigilChatItem], workspace: &RebisWorkspace) -> usize {
    items
        .iter()
        .map(|item| match item {
            SigilChatItem::Line(_) => 1,
            // Spaced by a blank row on either side, so it counts as three.
            SigilChatItem::Loud(_) => 3,
            SigilChatItem::Fold { line, body, .. } => {
                1 + if workspace.sigil_chat_fold_expanded(*line) {
                    sigil_chat_body_rows(body, workspace)
                } else {
                    0
                }
            }
        })
        .sum()
}

fn render_sigil_chat_items(
    items: &[SigilChatItem],
    workspace: &RebisWorkspace,
    output: &mut Vec<Line<'static>>,
    indent: usize,
) {
    for item in items {
        match item {
            SigilChatItem::Line(line) => {
                let mut rendered = vec![Span::raw("  ".repeat(indent))];
                rendered.extend(sigil_chat_line(line).spans);
                output.push(Line::from(rendered));
            }
            // Its own message: bold, full ink weight, spaced off from
            // whatever came before and after it.
            SigilChatItem::Loud(text) => {
                output.push(Line::default());
                output.push(Line::from(vec![
                    Span::raw("  ".repeat(indent)),
                    Span::styled(
                        text.clone(),
                        Style::new().fg(C_ACCENT()).add_modifier(Modifier::BOLD),
                    ),
                ]));
                output.push(Line::default());
            }
            SigilChatItem::Fold { line, title, body } => {
                let expanded = workspace.sigil_chat_fold_expanded(*line);
                let caret = if expanded { "▾" } else { "▸" };
                let count = sigil_chat_body_rows(body, workspace);
                output.push(Line::from(vec![
                    Span::raw("  ".repeat(indent)),
                    Span::styled(
                        format!("{caret} "),
                        Style::new().fg(C_ASH()).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        title.clone(),
                        Style::new().fg(C_ASH()).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        format!(
                            "   ({} line{} · Tab toggles)",
                            count,
                            if count == 1 { "" } else { "s" }
                        ),
                        Style::new().fg(C_ASH()),
                    ),
                ]));
                if expanded {
                    render_sigil_chat_items(body, workspace, output, indent + 1);
                }
            }
        }
    }
}

fn rendered_sigil_chat_lines(workspace: &RebisWorkspace) -> Vec<Line<'static>> {
    let items = sigil_chat_items(workspace.sigil_chat_lines());
    let mut output = Vec::new();
    render_sigil_chat_items(&items, workspace, &mut output, 0);
    output
}

/// The name of the file a Plan subagent writes its one decision to, read
/// back by `finish_sigil_chat_plan`.
const SIGIL_CHAT_PLAN_FILE: &str = "plan.txt";

/// `Plan`'s own task: read the turn, decide, write one line — nothing about
/// editing `sigil.rebis`, run control, or the rest of the full God Agent
/// brief belongs here, since a call that is only ever asked to decide has
/// no use for instructions about acting.
fn sigil_chat_plan_task(chat_turn: &str) -> String {
    format!(
        "You are the GOD AGENT'S PLANNER, one small step of a larger turn. \
         ./run-context.txt is a snapshot of every live Rebis bot, and \
         ./sigil.rebis is the current program of the one BOUND run, if any \
         — read whichever the USER TURN actually concerns you with. Decide \
         exactly one thing: does answering this turn require changing \
         ./sigil.rebis or controlling a live bot, or does it not?\n\n\
         Write your decision as the first line of ./{SIGIL_CHAT_PLAN_FILE}, \
         in exactly one of these two forms and nothing else:\n\
         NO_CHANGE: <the direct answer to give the user>\n\
         CHANGE: <one crisp, specific instruction naming the single next \
         edit or control action to take>\n\n\
         Do not edit ./sigil.rebis yourself, and do not write \
         ./run-control.txt yourself — planning only. A vague CHANGE \
         instruction costs the step after this one more than it saves this \
         one; be as specific as what you already know allows.\n\n\
         USER TURN:\n{chat_turn}"
    )
}

/// `Act`'s own task: the smallest amount of the original God Agent brief
/// that actually matters to CARRYING OUT one already-decided change —
/// Plan's own reasoning is not re-litigated here, only executed.
fn sigil_chat_act_task(instruction: &str) -> String {
    format!(
        "You are the GOD AGENT'S ACTOR, the second small step of a turn \
         whose planner already decided what to do. Carry out exactly this, \
         and nothing beyond it:\n\n{instruction}\n\n\
         The current editor program is ./sigil.rebis; ./run-context.txt is \
         a snapshot of every live Rebis bot, and per-run inspection files \
         live under ./runs/ID/. Preserve unrelated source and comments; the \
         host rejects invalid Rebis and editor conflicts. A valid edit \
         reconstructs the bound run from its prompt journal, preserving \
         identical completed prompts.\n\n\
         Only if the instruction calls for controlling a live bot, write \
         validated actions to ./run-control.txt, one per line: PAUSE ID, \
         RESUME ID, APPLY_DIRECTIVE ID, or CLEAR_DIRECTIVE ID (for \
         APPLY_DIRECTIVE, first write the guidance to \
         ./runs/ID/directive.txt). Never invent actions, never target a \
         completed or cancelled run, and never request cancellation or \
         deletion. Do not directly launch, kill, or signal processes. \
         Never claim an edit or control action unless you actually wrote \
         the corresponding file."
    )
}

/// Remove UI-only fold framing before the source-bound God agent receives the
/// conversation again. The live panel keeps the markers so it can collapse the
/// work, but model context should contain readable channel text rather than
/// control characters from the renderer protocol.
fn plain_sigil_chat_history(lines: &[String]) -> String {
    lines
        .iter()
        .filter_map(|line| match crate::fold::classify(line) {
            crate::fold::Marker::Open(title) => Some(strip_ansi(title).to_string()),
            crate::fold::Marker::Close => None,
            // Dropped from model context deliberately. Its own progress
            // narration is for the person watching; feeding it back would have
            // the mind reading its own status lines as history.
            crate::fold::Marker::Loud(_) => None,
            crate::fold::Marker::Line(line) => Some(strip_ansi(line)),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Draw the dedicated Rebis source/graph workspace. Both panes are views over a
/// single parsed `rebis_lang::Expr`; the right pane never reparses text.
fn draw_rebis_workspace(
    workspace: &mut RebisWorkspace,
    queue_len: usize,
    rebis_runs: &[RebisRunView<'_>],
    run_choice: usize,
    run_top: usize,
    chrome: RebisWorkspaceChrome<'_>,
    f: &mut Frame,
) -> Vec<TextPaneRegion> {
    let RebisWorkspaceChrome {
        selected_model,
        config_document,
    } = chrome;
    let rows = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(4),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .split(f.area());

    let modified = if workspace.editor.dirty() { " [+]" } else { "" };
    let title_spans = if config_document {
        vec![
            Span::styled("⚙ CONFIG", primary_bold()),
            Span::raw("   "),
            Span::styled(workspace.path_label(), Style::new().fg(C_ASH())),
            Span::styled(modified, Style::new().fg(C_ACCENT())),
        ]
    } else {
        let mut spans = vec![
            Span::styled(
                "Rebis",
                Style::new().fg(C_SECONDARY()).add_modifier(Modifier::BOLD),
            ),
            Span::styled("  REBIS", primary_bold()),
            Span::raw("   "),
        ];
        for symbol in rebis_workspace::REBIS_SYMBOLS {
            spans.push(Span::styled(format!("{symbol} "), rebis_operator_style()));
        }
        spans.extend([
            Span::raw("  "),
            Span::styled(workspace.path_label(), Style::new().fg(C_ASH())),
            Span::styled(modified, Style::new().fg(C_ACCENT())),
        ]);
        spans
    };
    f.render_widget(Paragraph::new(Line::from(title_spans)), rows[0]);

    let panes = workspace.panel_visible.then(|| {
        if rows[1].width >= 78 {
            Layout::horizontal([Constraint::Percentage(56), Constraint::Percentage(44)])
                .split(rows[1])
        } else {
            Layout::vertical([Constraint::Percentage(55), Constraint::Percentage(45)])
                .split(rows[1])
        }
    });
    let editor_area = panes.as_ref().map_or(rows[1], |areas| areas[0]);
    let graph_area = panes.as_ref().map(|areas| areas[1]);

    let editor_block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::new().fg(C_OX()))
        .title(Span::styled(
            if config_document {
                " KAOS CONFIG "
            } else {
                " SOURCE "
            },
            Style::new().fg(C_ACCENT()),
        ));
    let editor_inner = editor_block.inner(editor_area);
    f.render_widget(editor_block, editor_area);
    let editor_cursor = render_rebis_source(workspace, f, editor_inner);
    let source_content_left = editor_inner
        .x
        .saturating_add(rebis_source_number_width(workspace) as u16 + 2)
        .min(editor_inner.right());
    let mut selectable_panes = vec![TextPaneRegion {
        kind: TextPaneKind::RebisSource,
        area: editor_inner,
        content_left: source_content_left,
    }];

    let visualization_title = if workspace.sigil_chat_visible() {
        " SIGIL CHAT · GOD AGENT "
    } else if workspace.runs_visible {
        " BACKGROUND RUNS "
    } else {
        match workspace.visualization {
            Visualization::Mandala => " o-[M]-o · ~[f] MANDALA ",
            Visualization::Tree => " EXPRESSION TREE ",
            Visualization::Sigils => " SAVED SIGILS · SEARCH RESULTS ",
            Visualization::Music => " ♒ SOUND · TIME IS INDENTATION ",
        }
    };
    workspace.panel_inner = None;
    let mut sigil_chat_cursor = None;
    if let Some(graph_area) = graph_area {
        let graph_block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::new().fg(if workspace.graph_focus {
                C_ACCENT()
            } else {
                C_OX()
            }))
            .title(Span::styled(
                visualization_title,
                Style::new().fg(C_SILVER()),
            ));
        let graph_inner = graph_block.inner(graph_area);
        selectable_panes.push(TextPaneRegion::full(TextPaneKind::RebisPanel, graph_inner));
        workspace.panel_inner = Some((
            graph_inner.x,
            graph_inner.y,
            graph_inner.width,
            graph_inner.height,
        ));
        f.render_widget(graph_block, graph_area);
        if workspace.sigil_chat_visible() {
            let chat_areas =
                Layout::vertical([Constraint::Min(1), Constraint::Length(3)]).split(graph_inner);
            let history_width = chat_areas[0].width.saturating_sub(1) as usize;
            let history = rendered_sigil_chat_lines(workspace)
                .into_iter()
                .flat_map(|line| wrap_line(&line, history_width.max(1)))
                .collect::<Vec<_>>();
            let visible = chat_areas[0].height as usize;
            let max_top = history.len().saturating_sub(visible.max(1));
            workspace.graph_top = workspace.graph_top.min(max_top);
            f.render_widget(
                Paragraph::new(Text::from(history)).scroll((workspace.graph_top as u16, 0)),
                chat_areas[0],
            );
            let input_title = if workspace.sigil_chat_busy() {
                " GOD WORKING · streaming above "
            } else {
                " MESSAGE · Enter send · Esc source "
            };
            let input_block = Block::default()
                .borders(Borders::ALL)
                .border_style(Style::new().fg(if workspace.sigil_chat_busy() {
                    C_SECONDARY()
                } else {
                    C_ACCENT()
                }))
                .title(Span::styled(input_title, Style::new().fg(C_ACCENT())));
            let input_inner = input_block.inner(chat_areas[1]);
            f.render_widget(input_block, chat_areas[1]);
            f.render_widget(
                Paragraph::new(workspace.sigil_chat_input().to_string()),
                input_inner,
            );
            if workspace.graph_focus && input_inner.width > 0 {
                sigil_chat_cursor = Some(Position {
                    x: input_inner
                        .x
                        .saturating_add(workspace.sigil_chat_input().chars().count() as u16)
                        .min(input_inner.right().saturating_sub(1)),
                    y: input_inner.y,
                });
            }
        } else if !workspace.runs_visible {
            // Sound draws its own projection: it needs the panel's width to
            // size the wave and `&mut` to read the playhead off the player.
            let graph_lines = if workspace.visualization == Visualization::Music {
                workspace.music_lines(graph_inner.width as usize, graph_inner.height as usize)
            } else {
                workspace.graph_lines(graph_inner.width as usize, graph_inner.height as usize)
            };
            let graph_text = graph_lines
                .into_iter()
                .map(|line| {
                    let style = if is_braille(&line) {
                        // The wave itself, in the accent: it is the one thing
                        // in the panel that is a picture rather than a reading.
                        Style::new().fg(C_ACCENT())
                    } else if line.starts_with("Rebis") {
                        Style::new().fg(C_SECONDARY()).add_modifier(Modifier::BOLD)
                    } else if matches!(line.as_str(), "REGION TREE" | "DIRECTED FLOW") {
                        Style::new().fg(C_ACCENT()).add_modifier(Modifier::BOLD)
                    } else if line.contains('→') || line.contains('←') {
                        Style::new().fg(C_SECONDARY()).add_modifier(Modifier::BOLD)
                    } else if line.contains('[') {
                        Style::new().fg(C_SECONDARY())
                    } else {
                        Style::new().fg(C_BONE())
                    };
                    Line::from(Span::styled(line, style))
                })
                .collect::<Vec<_>>();
            f.render_widget(Paragraph::new(Text::from(graph_text)), graph_inner);
        }

        let run_rows = rebis_run_display_rows(rebis_runs, graph_inner.width as usize);
        let run_layout = if workspace.runs_visible {
            rebis_run_browser_layout(graph_inner, run_rows.len(), run_top)
        } else {
            None
        };
        if let Some((area, start, visible)) = run_layout {
            clear_to_ground(f, area);
            let selected = run_choice.min(rebis_runs.len() - 1);
            let lines = run_rows
                .iter()
                .skip(start)
                .take(visible)
                .map(|row| match row {
                    RebisRunTreeRow::Header(index) => {
                        let run = &rebis_runs[*index];
                        let marker = if *index == selected { "❯" } else { " " };
                        let caret = if run.entry.expanded { "▾" } else { "▸" };
                        let lane = if run.entry.parallel { "∥" } else { "" };
                        let state = match run.entry.state {
                            RebisRunState::AwaitingPermission => "⚠ PERMISSION".to_string(),
                            RebisRunState::Queued => {
                                format!("⧗{} QUEUED", run.queue_position.unwrap_or_default())
                            }
                            RebisRunState::Running if run.entry.paused => "Ⅱ PAUSED".to_string(),
                            // The star stands in for the whole mark-and-word.
                            // Every other state is a still thing that can be
                            // named; this one is the only row where something
                            // is happening, and the star shows it happening.
                            // Each run turns on its OWN clock, so a list of
                            // them does not turn in lockstep.
                            RebisRunState::Running => {
                                kaos_core::star::at(active_rebis_run_elapsed(run.entry))
                            }
                            RebisRunState::Complete => "✓ DONE".to_string(),
                            // Its own mark. A tick would say it shipped and a
                            // cross would say it broke; it did neither.
                            RebisRunState::Abstained => "⊘ ABSTAINED".to_string(),
                            RebisRunState::Cancelled => "× CANCELLED".to_string(),
                        };
                        let state_tone = match run.entry.state {
                            RebisRunState::AwaitingPermission => C_SECONDARY(),
                            RebisRunState::Queued => C_ASH(),
                            RebisRunState::Running if run.entry.paused => C_SECONDARY(),
                            RebisRunState::Running | RebisRunState::Complete => C_ACCENT(),
                            // Neither the accent of a shipped run nor the danger
                            // of a broken one, because it is neither.
                            RebisRunState::Abstained => C_SECONDARY(),
                            RebisRunState::Cancelled => C_DANGER(),
                        };
                        let timer = rebis_run_timer(run.entry);
                        let duration = timer
                            .split_once(' ')
                            .map_or(timer.as_str(), |(_, duration)| duration);
                        // A run an agent opened is stepped in under whichever
                        // opened it, so the tree is legible without reading ids.
                        let nesting = if run.nesting > 0 {
                            format!("{}\u{2514} ", "  ".repeat(run.nesting - 1))
                        } else {
                            String::new()
                        };
                        let background = run
                            .entry
                            .detached_pid
                            .map_or(String::new(), |pid| format!(" bg:{pid}"));
                        // The step in flight has no exact usage yet — every
                        // HTTP provider is asked with `"stream": false` —
                        // so this is an estimate that moves as its output
                        // streams in, replaced by the exact figure the
                        // moment the step's own completion line arrives.
                        let live_tokens = run.entry.token_ledger.live_estimate();
                        let live_step = run.entry.step_clock.active().map_or_else(
                            String::new,
                            |(label, elapsed)| {
                                format!(
                                    " STEP {} {}{} ·",
                                    kaos_core::run_model::clock(elapsed),
                                    truncate(label, 24),
                                    if live_tokens > 0 {
                                        format!(" ~{}tok", kaos_core::tokens::thousands(live_tokens))
                                    } else {
                                        String::new()
                                    }
                                )
                            },
                        );
                        // The whole run's cost so far: every completed step's
                        // exact usage plus the one in flight's estimate, kept
                        // as the in/out split it was bought as. Compact, since
                        // this is a row competing with the run's own preview.
                        let mut running = run.entry.token_ledger.total();
                        running.output += live_tokens;
                        let run_tokens = if running.is_empty() {
                            String::new()
                        } else {
                            format!(" \u{26a1}{}{}", if run.entry.token_ledger.estimating() { "~" } else { "" }, running.compact_summary())
                        };
                        let label = format!(
                            "{marker}{caret}{lane} {nesting}{state}{background} {} {:<7}{live_step}{run_tokens} {}",
                            duration,
                            run.entry.scope.label().to_ascii_uppercase(),
                            run.entry.preview
                        );
                        Line::from(Span::styled(
                            truncate(&label, area.width.saturating_sub(2) as usize),
                            if *index == selected {
                                Style::new()
                                    .fg(c_ground())
                                    .bg(C_ACCENT())
                                    .add_modifier(Modifier::BOLD)
                            } else {
                                Style::new().fg(state_tone)
                            },
                        ))
                    }
                    RebisRunTreeRow::Section {
                        run,
                        depth,
                        kind,
                        title,
                    } => {
                        let indent = "  ".repeat(*depth);
                        let (section, title) = match kind {
                            RebisRunSectionKind::Agent => (
                                "◆ AGENT",
                                title.strip_prefix("Rebis agent ").unwrap_or(title),
                            ),
                            RebisRunSectionKind::Model => ("◇ MODEL", title.as_str()),
                            RebisRunSectionKind::Step => (
                                "◇ STEP",
                                title
                                    .strip_prefix("⋯ step ")
                                    .or_else(|| title.strip_prefix("... step "))
                                    .unwrap_or(title),
                            ),
                        };
                        Line::from(Span::styled(
                            format!("    │ {indent}{section}  {title}"),
                            if *run == selected {
                                Style::new()
                                    .fg(if *kind == RebisRunSectionKind::Agent {
                                        C_SECONDARY()
                                    } else {
                                        C_ACCENT()
                                    })
                                    .add_modifier(Modifier::BOLD)
                            } else {
                                Style::new().fg(C_ASH())
                            },
                        ))
                    }
                    RebisRunTreeRow::Output {
                        depth,
                        text,
                        loud,
                        ..
                    } => Line::from(Span::styled(
                        format!("    │ {}{text}", "  ".repeat(*depth)),
                        // Narration uses bold accent ink; ordinary output uses
                        // the neutral text colour.
                        if *loud {
                            Style::new().fg(C_ACCENT()).add_modifier(Modifier::BOLD)
                        } else {
                            Style::new().fg(C_ASH())
                        },
                    )),
                })
                .collect::<Vec<_>>();
            let border = if workspace.graph_focus {
                C_ACCENT()
            } else {
                C_OX()
            };
            f.render_widget(
                Paragraph::new(lines).scroll((0, 0)).block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_style(Style::new().fg(border))
                        .title(Span::styled(
                            " RUNS · j/k RUN · c CHAT · ↑/↓ SCROLL · ⇧↓ TAIL · Pg SCROLL · Tab OPEN ",
                            Style::new().fg(C_ACCENT()).add_modifier(Modifier::BOLD),
                        )),
                ),
                area,
            );
        }
    }

    if workspace.mode == RebisMode::KaosCommand {
        let suggestions = rebis_completions(&workspace.command);
        if !suggestions.is_empty() {
            let visible = suggestions.len().min(7);
            let height = (visible + 2) as u16;
            let width = rows[1].width.min(42);
            let area = Rect::new(
                rows[1].x,
                rows[1].y + rows[1].height.saturating_sub(height),
                width,
                height.min(rows[1].height),
            );
            clear_to_ground(f, area);
            let selected = workspace.command_choice.min(suggestions.len() - 1);
            let start = selected.saturating_sub(visible.saturating_sub(1));
            let lines = suggestions
                .iter()
                .skip(start)
                .take(visible)
                .enumerate()
                .map(|(offset, command)| {
                    let index = start + offset;
                    Line::from(Span::styled(
                        format!("/{}", command.display),
                        if index == selected {
                            Style::new()
                                .fg(c_ground())
                                .bg(C_SECONDARY())
                                .add_modifier(Modifier::BOLD)
                        } else {
                            Style::new().fg(C_BONE())
                        },
                    ))
                })
                .collect::<Vec<_>>();
            f.render_widget(
                Paragraph::new(lines).block(
                    Block::default()
                        .borders(Borders::ALL)
                        .title(" KAOS COMMANDS "),
                ),
                area,
            );
        }
    }

    let diagnostic = if config_document {
        Line::from(vec![
            Span::styled(
                "⚙ CONFIG  ",
                Style::new().fg(C_SILVER()).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "plain key/value file · provider credentials remain separate",
                Style::new().fg(C_ASH()),
            ),
        ])
    } else if workspace.chaos_star_visible() {
        Line::raw("")
    } else if workspace.diagnostic().is_some() {
        // Placed, not just described: a parser message on its own makes the
        // reader hunt for the character it is talking about. Same value the
        // visual editor shows, so the two frontends read alike.
        let detail =
            kaos_workspace::rebis_workspace::SourceState::of(workspace.editor.source()).detail();
        Line::from(vec![
            Span::styled(
                "✗ INVALID  ",
                Style::new().fg(C_DANGER()).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                truncate(&detail, rows[2].width.saturating_sub(11) as usize),
                Style::new().fg(C_DANGER()),
            ),
        ])
    } else {
        let canonical = workspace.canonical().unwrap_or_default();
        Line::from(vec![
            Span::styled(
                "✓ VALID  ",
                Style::new().fg(C_DONE()).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                truncate(canonical, rows[2].width.saturating_sub(9) as usize),
                Style::new().fg(C_ASH()),
            ),
        ])
    };
    f.render_widget(Paragraph::new(diagnostic), rows[2]);

    let (row, column) = workspace.editor.row_col();
    let status = if matches!(workspace.mode, RebisMode::Command | RebisMode::KaosCommand) {
        Line::from(vec![
            Span::styled(
                if workspace.mode == RebisMode::Command {
                    ":"
                } else {
                    "/"
                },
                primary_bold(),
            ),
            Span::styled(workspace.command.clone(), Style::new().fg(C_BONE())),
        ])
    } else {
        let hint = if config_document {
            "  :w save · :q return · restart Kaos to apply"
        } else {
            "  Ctrl-K commands · /graph scroll · /panel hide · v/V visual · :w/:q"
        };
        let queued = if queue_len == 0 {
            String::new()
        } else {
            format!("  ⧗{queue_len}")
        };
        let message_width = rows[3]
            .width
            .saturating_sub(24 + queued.chars().count() as u16)
            as usize;
        Line::from(vec![
            Span::styled(
                format!(
                    " {:<7} ",
                    if workspace.vim_enabled {
                        workspace.mode.label()
                    } else {
                        "EDIT"
                    }
                ),
                if workspace.mode == RebisMode::Insert {
                    Style::new()
                        .fg(c_ground())
                        .bg(C_SECONDARY())
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::new()
                        .fg(C_BONE())
                        .bg(C_OX())
                        .add_modifier(Modifier::BOLD)
                },
            ),
            Span::styled(
                format!("  {}:{}  ", row + 1, column + 1),
                Style::new().fg(C_ASH()),
            ),
            Span::styled(
                queued,
                Style::new().fg(C_ACCENT()).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                truncate(&workspace.message, message_width),
                Style::new().fg(C_ASH()),
            ),
            Span::styled(hint, Style::new().fg(C_ASH())),
        ])
    };
    let status_area = render_footer_with_model(f, rows[3], status, selected_model);

    if status_area.width > 0
        && matches!(workspace.mode, RebisMode::Command | RebisMode::KaosCommand)
    {
        let x = rows[3]
            .x
            .saturating_add(1)
            .saturating_add(workspace.command.chars().count() as u16)
            .min(status_area.right().saturating_sub(1));
        f.set_cursor_position(Position { x, y: rows[3].y });
    } else if let Some(position) = sigil_chat_cursor {
        f.set_cursor_position(position);
    } else if workspace.mode == RebisMode::Insert {
        if let Some(position) = editor_cursor {
            f.set_cursor_position(position);
        }
    }
    selectable_panes
}

fn rebis_source_number_width(workspace: &RebisWorkspace) -> usize {
    workspace.editor.line_count().to_string().len().max(2)
}

fn render_rebis_source(
    workspace: &mut RebisWorkspace,
    f: &mut Frame,
    area: Rect,
) -> Option<Position> {
    let show_star = workspace.chaos_star_visible();
    if show_star {
        render_mark(f, area);
        return None;
    }
    let number_width = rebis_source_number_width(workspace);
    let code_width = (area.width as usize)
        .saturating_sub(number_width + 2)
        .max(1);
    if workspace.source_follows_cursor() {
        workspace.ensure_visible(area.height as usize, code_width);
    }

    let source = workspace.editor.source();
    let chars: Vec<char> = source.chars().collect();
    let colours = rebis_workspace::highlights(source);
    let matched = workspace.editor.matching_parentheses();
    let error = workspace.error_char();
    let visual = match workspace.mode {
        RebisMode::Visual => workspace.editor.visual_range(false),
        RebisMode::VisualLine => workspace.editor.visual_range(true),
        _ => None,
    };
    let block = if workspace.mode == RebisMode::VisualBlock {
        workspace.editor.visual_block_range()
    } else {
        None
    };
    let cursor = workspace.editor.cursor();
    let (cursor_row, cursor_column) = workspace.editor.row_col();

    let mut starts = vec![0usize];
    for (index, character) in chars.iter().enumerate() {
        if *character == '\n' {
            starts.push(index + 1);
        }
    }
    // A long line wraps onto the next screen row instead of running off the right
    // edge, so a screen row and a source line are no longer the same thing. The
    // gutter is what keeps them distinguishable: the row that starts a line
    // carries its number, a row continuing it carries blank space of the same
    // width. Vertical scrolling stays in SOURCE lines, so `view_top` keeps its
    // meaning and the wheel still moves by lines rather than by fragments.
    let rows = rebis_workspace::wrapped_rows(source, code_width);
    let first = rows
        .iter()
        .position(|row| row.line >= workspace.view_top)
        .unwrap_or(rows.len());
    let mut rendered = Vec::new();
    for screen_row in 0..area.height as usize {
        let Some(row) = rows.get(first + screen_row) else {
            rendered.push(Line::raw(""));
            continue;
        };
        let line_start = starts.get(row.line).copied().unwrap_or(0);
        let line_end = chars[line_start..]
            .iter()
            .position(|character| *character == '\n')
            .map_or(chars.len(), |offset| line_start + offset);
        let mut spans = vec![
            Span::styled(
                if row.continues {
                    // Blank, not a repeat of the number: the eye reads "still the
                    // same line" from the absence.
                    " ".repeat(number_width + 1)
                } else {
                    format!("{:>number_width$} ", row.line + 1)
                },
                Style::new().fg(if row.line == cursor_row {
                    C_ACCENT()
                } else {
                    C_ASH()
                }),
            ),
            Span::styled("│", Style::new().fg(C_OX())),
        ];
        for index in row.start..row.end {
            let mut style = rebis_highlight_style(colours[index]);
            if matched.is_some_and(|(left, right)| index == left || index == right) {
                style = style.bg(C_OX()).add_modifier(Modifier::BOLD);
            }
            if error == Some(index) {
                style = style.fg(C_DANGER()).add_modifier(Modifier::UNDERLINED);
            }
            if visual.is_some_and(|(start, end)| index >= start && index <= end) {
                style = style.bg(C_SECONDARY()).add_modifier(Modifier::BOLD);
            }
            if block.is_some_and(|(top, bottom, left, right)| {
                // Block selection is a rectangle over the SOURCE, so its columns
                // are measured from the line's own start, not the screen row's.
                let column = index - line_start;
                row.line >= top && row.line <= bottom && column >= left && column <= right
            }) {
                style = style.bg(C_SECONDARY()).add_modifier(Modifier::BOLD);
            }
            if workspace.mode == RebisMode::Normal && cursor == index {
                style = style.add_modifier(Modifier::REVERSED);
            }
            spans.push(Span::styled(chars[index].to_string(), style));
        }
        // Give an insertion point at end-of-line (and a visible normal cursor on
        // empty lines) without altering the source. Only on the row that actually
        // ends the line — a wrapped line ends on its last fragment.
        let ends_line = row.end == line_end;
        if row.line == cursor_row && cursor == line_end && ends_line {
            let style = if workspace.mode == RebisMode::Normal {
                Style::new().fg(C_BONE()).add_modifier(Modifier::REVERSED)
            } else {
                Style::new().fg(C_BONE())
            };
            spans.push(Span::styled(" ", style));
        }
        rendered.push(Line::from(spans));
    }
    f.render_widget(Paragraph::new(Text::from(rendered)), area);

    let (cursor_visual_row, visible_column) = rebis_workspace::row_of_offset(&rows, cursor);
    let visible_row = cursor_visual_row.checked_sub(first)?;
    if visible_row >= area.height as usize || visible_column > code_width {
        return None;
    }
    let _ = cursor_column;
    Some(Position {
        x: area.x + number_width as u16 + 2 + visible_column as u16,
        y: area.y + visible_row as u16,
    })
}

/// Paint the browser question: what it is, and the two answers.
#[cfg(feature = "browser")]
fn render_browser_question(f: &mut Frame, pending: &PendingBrowser) {
    let area = f.area();
    f.render_widget(Clear, area);
    f.render_widget(
        Block::default().style(Style::new().bg(c_ground()).fg(c_ink())),
        area,
    );
    let rows = Layout::vertical([
        Constraint::Length(2),
        Constraint::Min(4),
        Constraint::Length(1),
    ])
    .split(area);

    f.render_widget(
        Paragraph::new(Text::from(vec![
            Line::from(Span::styled("\u{25cf} the browser", primary_bold())),
            Line::from(Span::styled(
                format!("before {}", pending.label),
                Style::new().fg(C_ASH()),
            )),
        ])),
        rows[0],
    );

    let mut lines: Vec<Line> = vec![
        Line::from(Span::styled(
            kaos_browser::Question::text(),
            Style::new().fg(c_ink()),
        )),
        Line::from(""),
    ];
    for answer in pending.question.answers() {
        let default = answer.visibility == pending.question.default;
        lines.push(Line::from(vec![
            Span::styled(format!("  {}  ", answer.key), primary_bold()),
            Span::styled(answer.label, Style::new().fg(c_ink())),
            Span::styled(
                if default { "   (enter)" } else { "" },
                Style::new().fg(C_ASH()),
            ),
        ]));
    }
    f.render_widget(
        Paragraph::new(Text::from(lines)).wrap(ratatui::widgets::Wrap { trim: true }),
        rows[1],
    );

    f.render_widget(
        Paragraph::new(Line::from(Span::styled(
            "asked once a session \u{00b7} /browser makes it durable",
            Style::new().fg(C_ASH()),
        ))),
        rows[2],
    );
}

/// Paint the fork screen: a question, two doors, and the keys that open them.
///
/// It takes the whole frame. Not for drama — a lazy `%` means the branch behind
/// each door has not been expanded yet, so there is genuinely nothing else to
/// show, and a run browser underneath would only be offering the past of a
/// program that is asking about its future.
fn render_rebis_fork(f: &mut Frame, fork: &RebisFork) {
    let area = f.area();
    f.render_widget(Clear, area);
    f.render_widget(
        Block::default().style(Style::new().bg(c_ground()).fg(c_ink())),
        area,
    );
    let rows = Layout::vertical([
        Constraint::Length(2),
        Constraint::Min(3),
        Constraint::Length(1),
    ])
    .split(area);

    f.render_widget(
        Paragraph::new(Text::from(vec![
            Line::from(Span::styled("● which way", primary_bold())),
            Line::from(Span::styled(
                format!("run #{} is waiting on this", fork.run),
                Style::new().fg(C_ASH()),
            )),
        ])),
        rows[0],
    );

    for (index, door) in fork_doors(area).into_iter().enumerate() {
        let is_left = index == 0;
        let chosen = is_left == fork.left;
        // The hand is shown by making one door BRIGHTER, never by dimming the
        // other into unreadability. Both captions have to stay legible or the
        // screen is asking you to choose between a sentence and a smudge.
        let (border, caption) = if chosen {
            (
                Style::new().fg(C_PRIMARY()).add_modifier(Modifier::BOLD),
                Style::new().fg(c_ink()).add_modifier(Modifier::BOLD),
            )
        } else {
            (Style::new().fg(C_ASH()), Style::new().fg(C_SILVER()))
        };
        let arrow = if is_left { "←" } else { "→" };
        let title = if chosen {
            format!(" {arrow} open ")
        } else {
            format!(" {arrow} ")
        };
        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(border)
            .title(Span::styled(title, border));
        let inner = block.inner(door);
        f.render_widget(block, door);
        // Centre the caption in its door rather than resting it on the top
        // edge, so the two read as a pair of choices side by side.
        let lines: Vec<Line> = wrap_line(
            &Line::from(Span::styled(
                fork.fork.caption(is_left).to_string(),
                caption,
            )),
            inner.width.max(1) as usize,
        );
        let top = inner.height.saturating_sub(lines.len() as u16) / 2;
        let body = Rect {
            y: inner.y.saturating_add(top),
            height: inner.height.saturating_sub(top),
            ..inner
        };
        f.render_widget(
            Paragraph::new(Text::from(lines)).alignment(Alignment::Center),
            body,
        );
    }

    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("← →", primary_bold()),
            Span::styled(" choose   ", Style::new().fg(C_ASH())),
            Span::styled("enter", primary_bold()),
            Span::styled(" or click opens it   ", Style::new().fg(C_ASH())),
            Span::styled("esc", primary_bold()),
            Span::styled(" decides later", Style::new().fg(C_ASH())),
        ])),
        rows[2],
    );
}

fn render_mark(f: &mut Frame, area: Rect) {
    clear_to_ground(f, area);
    let wordmark = "Kaos";
    let width = (wordmark.chars().count() as u16).min(area.width);
    let mark_area = Rect::new(
        area.x + area.width.saturating_sub(width) / 2,
        area.y + area.height.saturating_sub(1) / 2,
        width,
        1,
    );
    f.render_widget(
        Paragraph::new(Line::from(Span::styled(
            wordmark,
            Style::new().fg(C_BONE()),
        ))),
        mark_area,
    );
}

fn rebis_highlight_style(highlight: Highlight) -> Style {
    match highlight {
        // Code is the ink. Operators are bold, so the eye finds the structure
        // by weight rather than by hue.
        Highlight::Atom => Style::new().fg(C_SYMBOL()),
        Highlight::Prompt => Style::new().fg(C_BONE()),
        Highlight::Forward
        | Highlight::Mediate
        | Highlight::Import
        | Highlight::Invert
        | Highlight::Model
        | Highlight::Backflow
        | Highlight::Parenthesis => rebis_operator_style(),
        Highlight::Whitespace => Style::new().fg(C_BONE()),
        Highlight::Comment => Style::new().fg(C_ASH()).add_modifier(Modifier::ITALIC),
        Highlight::Invalid => Style::new()
            .fg(C_DANGER())
            .add_modifier(Modifier::UNDERLINED),
    }
}

/// Operators and delimiters are bold in the flow tone, as the language legend
/// in the top bar is.
fn rebis_operator_style() -> Style {
    Style::new().fg(C_SECONDARY()).add_modifier(Modifier::BOLD)
}

const PROCESS_EVENT_QUEUE_CAPACITY: usize = 64;
const PROCESS_STREAM_SETTLE: Duration = Duration::from_millis(750);

fn spawn_reader(
    r: impl Read + Send + 'static,
    tx: SyncSender<Msg>,
    is_err: bool,
    reading: Arc<()>,
) {
    thread::spawn(move || {
        let _reading = reading;
        let mut br = BufReader::new(r);
        loop {
            match kaos_core::retained::read_bounded_line(
                &mut br,
                kaos_core::retained::DEFAULT_MAX_LINE_BYTES,
            ) {
                Ok(None) => break,
                Ok(Some(line)) => {
                    // \r progress: show only what a terminal would (after the last \r).
                    let line = line.rsplit('\r').next().unwrap_or(&line);
                    let payload = if is_err {
                        {
                            let (r, g, b) = theme::current().faint;
                            format!("\x1b[2;38;2;{r};{g};{b}m{line}\x1b[0m")
                        }
                    } else {
                        line.to_string()
                    };
                    if tx.send(Msg::Line(payload)).is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    });
}

/// Wrap one styled `Line` to `width` columns, preserving each span's style and
/// breaking at the last space in the row when possible (else a hard break). Returns
/// one row when it already fits (or width is 0/unknown).
fn wrap_line(line: &Line<'static>, width: usize) -> Vec<Line<'static>> {
    if width == 0 {
        return vec![line.clone()];
    }
    // Flatten to (char, style), tracking display columns.
    let mut cells: Vec<(char, Style)> = Vec::new();
    for span in &line.spans {
        for ch in span.content.chars() {
            cells.push((ch, span.style));
        }
    }
    if cells.len() <= width && !cells.iter().any(|(character, _)| *character == '\n') {
        return vec![line.clone()];
    }

    let mut rows: Vec<Vec<(char, Style)>> = Vec::new();
    let mut cur: Vec<(char, Style)> = Vec::new();
    for cell in cells {
        if cell.0 == '\n' {
            rows.push(std::mem::take(&mut cur));
            continue;
        }
        cur.push(cell);
        if cur.len() >= width {
            // Prefer a word break: split after the last space, keep it flowing.
            if let Some(pos) = cur.iter().rposition(|(c, _)| *c == ' ') {
                if pos > 0 && pos + 1 < cur.len() {
                    let rest = cur.split_off(pos + 1);
                    rows.push(std::mem::take(&mut cur));
                    cur = rest;
                    continue;
                }
            }
            rows.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() || rows.is_empty() {
        rows.push(cur);
    }

    rows.into_iter().map(row_to_line).collect()
}

/// Hard-wrap a cell sequence into rows of exactly `width` columns (no word break),
/// so cursor row/col math stays exact. Always returns at least one row.
fn hard_wrap(cells: &[(char, Style)], width: usize) -> Vec<Line<'static>> {
    if width == 0 {
        return vec![row_to_line(cells.to_vec())];
    }
    if cells.is_empty() {
        return vec![Line::default()];
    }
    let mut rows = Vec::new();
    let mut current = Vec::new();
    let mut ended_at_boundary = false;
    for cell in cells {
        if cell.0 == '\n' {
            rows.push(row_to_line(std::mem::take(&mut current)));
            ended_at_boundary = true;
            continue;
        }
        current.push(*cell);
        ended_at_boundary = false;
        if current.len() == width {
            rows.push(row_to_line(std::mem::take(&mut current)));
            ended_at_boundary = true;
        }
    }
    if !current.is_empty() || ended_at_boundary {
        rows.push(row_to_line(current));
    }
    rows
}

/// Cursor row and column within [`hard_wrap`]. `cursor_cell` is the number of
/// cells before the cursor; newlines reset the column instead of consuming it.
fn wrapped_cursor(cells: &[(char, Style)], cursor_cell: usize, width: usize) -> (usize, usize) {
    let width = width.max(1);
    let mut row = 0usize;
    let mut column = 0usize;
    for (character, _) in cells.iter().take(cursor_cell) {
        if *character == '\n' {
            row += 1;
            column = 0;
        } else {
            column += 1;
            if column == width {
                row += 1;
                column = 0;
            }
        }
    }
    (row, column)
}

/// Rebuild one row of (char, style) cells into a `Line`, merging equal-style runs.
fn row_to_line(row: Vec<(char, Style)>) -> Line<'static> {
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut it = row.into_iter();
    if let Some((c0, s0)) = it.next() {
        let mut style = s0;
        let mut buf = String::new();
        buf.push(c0);
        for (c, s) in it {
            if s == style {
                buf.push(c);
            } else {
                spans.push(Span::styled(std::mem::take(&mut buf), style));
                style = s;
                buf.push(c);
            }
        }
        spans.push(Span::styled(buf, style));
    }
    Line::from(spans)
}

/// Commands that only touch app state and are safe (and useful) to run while a
/// job streams — everything else spawns a subprocess and therefore queues.
fn is_local_command(line: &str) -> bool {
    let Some(body) = line.strip_prefix('/') else {
        return false;
    };
    matches!(
        body.split_whitespace().next().unwrap_or(""),
        "quit"
            | "exit"
            | "q"
            | "clear"
            | "cls"
            | "cd"
            | "model"
            | "bind"
            | "think"
            | "new"
            | "forget"
            | "rebis"
            | "runs"
            // Opens the run-graph view over the app; it reads a file and
            // never waits behind running work.
            | "watch"
            | "chat"
            | "btw"
            | "config"
            | "chaos"
            // Local for the same reason `/chaos` is: it changes only this app's
            // stance. It also has to work WHILE something is running, which is
            // when a person decides they would rather not be woken by it.
            | "auto"
            | "depth"
            | "attempts"
            | "processes"
            | "ps"
            // File-only and instant: it never spawns anything, and a person
            // asking what the Universe looks like while work streams is
            // exactly when the answer matters.
            | "universe"
            | "pleroma"
    )
}

/// Whether a terminal key event represents the command-palette chord.
///
/// The canonical binding is `Ctrl-K` (a plain `0x0B` control byte that every
/// terminal, including macOS Terminal.app, delivers reliably). The historical
/// `Ctrl-/` chord is still accepted for muscle memory: modern keyboard
/// protocols preserve `/` (or its shifted `_` spelling), while the legacy ASCII
/// unit-separator byte is normalized by Crossterm to `Ctrl-7`.
fn command_palette_shortcut(code: KeyCode, modifiers: KeyModifiers) -> bool {
    (modifiers.contains(KeyModifiers::CONTROL)
        && matches!(code, KeyCode::Char('k' | 'K' | '/' | '_' | '7')))
        || code == KeyCode::Char('\u{1f}')
}

/// Plain `Ctrl-C` is the one global exit chord. Shift is deliberately excluded
/// because `Ctrl-Shift-C` remains pane-local copy.
fn ctrl_c_shortcut(code: KeyCode, modifiers: KeyModifiers) -> bool {
    modifiers.contains(KeyModifiers::CONTROL)
        && !modifiers.contains(KeyModifiers::SHIFT)
        && code == KeyCode::Char('c')
}

/// `Ctrl-Shift-C` as reported by both enhanced and partially-normalized
/// terminal keyboard protocols. An uppercase `C` carries the shift intent even
/// when the terminal omits the explicit SHIFT modifier.
fn selection_copy_shortcut(code: KeyCode, modifiers: KeyModifiers) -> bool {
    modifiers.contains(KeyModifiers::CONTROL)
        && (matches!(code, KeyCode::Char('C'))
            || (modifiers.contains(KeyModifiers::SHIFT)
                && matches!(code, KeyCode::Char('c' | 'C'))))
}

fn terminal_edit_key(code: KeyCode) -> Option<EditKey> {
    match code {
        KeyCode::Char(character) => Some(EditKey::Char(character)),
        KeyCode::Esc => Some(EditKey::Escape),
        KeyCode::Enter => Some(EditKey::Enter),
        KeyCode::Tab => Some(EditKey::Tab),
        KeyCode::Backspace => Some(EditKey::Backspace),
        KeyCode::Delete => Some(EditKey::Delete),
        KeyCode::Left => Some(EditKey::Left),
        KeyCode::Right => Some(EditKey::Right),
        KeyCode::Up => Some(EditKey::Up),
        KeyCode::Down => Some(EditKey::Down),
        KeyCode::Home => Some(EditKey::Home),
        KeyCode::End => Some(EditKey::End),
        _ => None,
    }
}

/// A minimal shell-style splitter honouring "double" and 'single' quotes.
fn shell_split(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut any = false;
    for c in s.chars() {
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                } else {
                    cur.push(c);
                }
            }
            None => {
                if c == '"' || c == '\'' {
                    quote = Some(c);
                    any = true;
                } else if c.is_whitespace() {
                    if any || !cur.is_empty() {
                        out.push(std::mem::take(&mut cur));
                        any = false;
                    }
                } else {
                    cur.push(c);
                    any = true;
                }
            }
        }
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(n.saturating_sub(1)).collect();
        t.push('\u{2026}');
        t
    }
}

/// A compact, stable label for a captured run. Prefer the first meaningful
/// form or prompt over comments and outer grouping delimiters.
fn rebis_source_preview(source: &str) -> String {
    source
        .lines()
        .map(str::trim)
        .find(|line| {
            !line.is_empty() && !line.starts_with(';') && !matches!(*line, "(" | ")" | "[" | "]")
        })
        .unwrap_or("(empty source)")
        .to_string()
}

fn dirs_home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default()
}

/// A v4-format UUID (claude requires a valid UUID for --session-id). Seeded from
/// the clock + pid; uniqueness per session is all we need, not cryptographic rigor.
fn gen_uuid() -> String {
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0)
        ^ ((std::process::id() as u64) << 17);
    let mut r = crate::rng::Rng::new(seed);
    let a = r.next_u64();
    let b = r.next_u64();
    format!(
        "{:08x}-{:04x}-4{:03x}-{:x}{:03x}-{:012x}",
        (a >> 32) as u32,
        ((a >> 16) & 0xffff) as u16,
        (a & 0x0fff) as u16,
        8 + (b & 0x3), // variant nibble: 8..b
        ((b >> 2) & 0x0fff) as u16,
        (b >> 16) & 0xffff_ffff_ffff,
    )
}

/// A path a run can still resolve after Kaos has been reopened somewhere else.
///
/// A relative path means "against the directory the app is standing in", which
/// is a fact with a shelf life of one session: the same string read back in
/// another terminal names a different place, or nothing. Anything a run keeps —
/// its module root, its working directory — is pinned here, at the moment the
/// relative form still means what it was written to mean.
///
/// Canonicalised when the path exists, so two spellings of one directory do not
/// read as two directories; joined onto `cwd` when it does not, because a root
/// that has not been created yet is still better named absolutely than left to
/// whatever the reader's shell was in.
fn absolute_run_path(path: &std::path::Path, cwd: &std::path::Path) -> PathBuf {
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.join(path)
    };
    std::fs::canonicalize(&joined).unwrap_or(joined)
}

fn short_path(p: &std::path::Path) -> String {
    let s = p.display().to_string();
    let home = dirs_home().display().to_string();
    if !home.is_empty() && s.starts_with(&home) {
        s.replacen(&home, "~", 1)
    } else {
        s
    }
}

fn history_file() -> PathBuf {
    dirs_home().join(".kaos_history")
}

fn load_history() -> Vec<String> {
    std::fs::read_to_string(history_file())
        .map(|contents| decode_history(&contents))
        .unwrap_or_default()
}

fn decode_history(contents: &str) -> Vec<String> {
    contents
        .lines()
        .map(|entry| serde_json::from_str::<String>(entry).unwrap_or_else(|_| entry.to_string()))
        .collect()
}

fn append_history(line: &str) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(history_file())
    {
        if let Ok(encoded) = serde_json::to_string(line) {
            let _ = writeln!(f, "{encoded}");
        }
    }
}

#[cfg(test)]
mod ui_e2e;

#[cfg(test)]
mod tests {
    use super::*;

    /// The terminal reads an answer as the Markdown the harness asked for.
    ///
    /// Asserted on the SPANS rather than on a rendered string, because the
    /// whole point is that the markers stop being characters: a test that
    /// checked the text would pass on a line that still showed its hashes.
    #[test]
    fn an_answer_is_read_as_markdown_and_source_is_left_alone() {
        let plain = |line: &Line<'_>| -> String {
            line.spans
                .iter()
                .map(|span| span.content.to_string())
                .collect()
        };

        let heading = markdown_line("## What changed", false);
        assert_eq!(plain(&heading), "What changed");
        assert!(heading.spans[0].style.add_modifier.contains(Modifier::BOLD));

        let bullet = markdown_line("- **first** and `code`", false);
        let rendered = plain(&bullet);
        assert!(rendered.contains("\u{2022} first and code"), "{rendered}");
        assert!(
            bullet
                .spans
                .iter()
                .any(|span| span.content == "first"
                    && span.style.add_modifier.contains(Modifier::BOLD)),
            "the strong run kept its markers instead of its weight"
        );
        assert!(!rendered.contains('*') && !rendered.contains('`'));

        // Ordered lists and quotes are lists and quotes too.
        assert_eq!(plain(&markdown_line("2. second", false)), "  2. second");
        assert!(plain(&markdown_line("> quoted", false)).contains("quoted"));

        // Inside a fence the same line is source: a leading dash is a diff, an
        // asterisk is a dereference, and neither is prose.
        let source = markdown_line("- *ptr = value;", true);
        assert_eq!(plain(&source).trim(), "- *ptr = value;");

        // A lone asterisk in prose is a lone asterisk.
        let star = markdown_line("3 * 4 is twelve", false);
        assert_eq!(plain(&star), "3 * 4 is twelve");
    }

    /// Only the answer is read that way. The trace is not Markdown.
    ///
    /// Regression shape: everything a tool prints arrives through the same
    /// stream, so a renderer that reads every line as prose turns a `- ` in
    /// `git diff` output into a bullet and an unpaired backtick in a shell
    /// error into a run of styled text.
    #[test]
    fn the_mechanical_trace_is_not_read_as_markdown() {
        let mut app = App::new();
        app.fold_depth = 1;
        assert!(
            app.markdown_of("- inside a fold").is_none(),
            "a fold body is the trace, not an answer"
        );
        app.fold_depth = 0;
        assert!(
            app.markdown_of("step     working \u{00b7} read src/tui.rs")
                .is_none(),
            "a tagged protocol line is already coloured by stream_tone"
        );
        assert!(
            app.markdown_of("\u{1b}[31m- painted\u{1b}[0m").is_none(),
            "a line that arrived painted keeps the paint it arrived with"
        );
        // A fence opened by the answer closes again, so the next turn starts
        // reading prose as prose.
        assert!(app.markdown_of("```rust").is_some());
        assert!(app.in_code_fence);
        assert!(app.markdown_of("```").is_some());
        assert!(!app.in_code_fence);
    }

    /// Serialises the tests that repoint the process registry.
    ///
    /// `KAOS_PROCESSES_DIR` is process-wide and cargo runs these on threads of
    /// one process, so two tests that each point it at their own scratch
    /// directory — and then REMOVE it when they are done — are two tests
    /// writing one cell. They passed alone and failed together.
    static REGISTRY: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// A background run comes back RUNNING, not paused.
    ///
    /// Reported from use: a run started in the background is found paused after
    /// Kaos is closed and reopened, with nothing having asked it to stop.
    ///
    /// The cause is that everything this scan knows is read from what the run
    /// WROTE, and a pause marker in a log is a record of a moment, not a state.
    /// A run that parked, was continued and went back to work still has that
    /// marker as the last thing it said, so replaying the log on startup
    /// settled on it — and, worse, `pause::current_run` parks a run with
    /// `kill -STOP` and waits for the host that started it, which by then does
    /// not exist. Nothing was ever going to continue it.
    #[test]
    fn a_background_run_is_picked_back_up_running_rather_than_paused() {
        let _registry_lock = REGISTRY
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let registry = std::env::temp_dir().join(format!(
            "kaos-tui-background-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&registry).expect("registry");
        std::env::set_var(kaos_core::processes::ROOT_ENV, &registry);

        let mut child = std::process::Command::new("sh")
            .args(["-c", "sleep 30 # kaos test fixture"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawns");
        let pid = child.id();
        let record = kaos_core::processes::Record {
            id: "tui-bg-going".to_string(),
            pid,
            label: "rebis main.rebis".to_string(),
            cwd: std::path::PathBuf::from("/tmp"),
            started: kaos_core::processes::now_secs(),
            argv: vec!["kaos".into(), "rebis".into(), "run".into(), "(main)".into()],
        };
        kaos_core::processes::save(&record).expect("record");
        std::fs::write(
            kaos_core::processes::log_path(&record.id),
            format!(
                "step     working\n{}the model timed out; retrying\n",
                crate::pause::PAUSED_MARKER
            ),
        )
        .expect("log");
        assert!(kaos_core::processes::pause(&record.id).is_ok());
        for _ in 0..40 {
            if kaos_core::processes::is_stopped(pid) {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(kaos_core::processes::is_stopped(pid), "fixture not stopped");

        let mut app = App::new();
        app.last_detached_scan = None;
        app.sync_detached_runs();

        let run = app
            .rebis_runs
            .iter()
            .find(|run| run.detached.as_deref() == Some("tui-bg-going"))
            .expect("the background run was adopted");
        assert!(
            !run.paused,
            "nothing is left to answer a transient pause once the Kaos that \
             started it has exited, so it must be continued: {:?}",
            run.pause_reason
        );
        assert!(
            !kaos_core::processes::is_stopped(pid),
            "and the badge must not be the only thing that moved"
        );

        let _ = kaos_core::processes::stop(&record.id);
        let _ = child.wait();
        std::env::remove_var(kaos_core::processes::ROOT_ENV);
        let _ = std::fs::remove_dir_all(&registry);
    }

    /// Open Kaos in another directory, and the run is still the same run.
    ///
    /// The reported failure, exactly: start a run, close Kaos, open Kaos
    /// somewhere else, and the run is broken. It was broken because everything
    /// that described it belonged to the window that started it — the program
    /// was a buffer, the module root was that window's directory, the journal
    /// and the input channel were `/tmp` files named after that session. A
    /// second Kaos had a pid and an argv: enough to watch the run and stop it,
    /// and not enough to resume it, answer it, or know what it was running
    /// against. So the run keeps its own directory instead, and this is what
    /// reading it back looks like from a Kaos standing somewhere else.
    #[test]
    fn a_run_opened_from_another_directory_keeps_its_program_root_and_channels() {
        let _registry_lock = REGISTRY
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let scratch = std::env::temp_dir().join(format!(
            "kaos-tui-sandbox-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let registry = scratch.join("processes");
        std::fs::create_dir_all(&registry).expect("registry");
        std::env::set_var(kaos_core::processes::ROOT_ENV, &registry);
        std::env::set_var("KAOS_SESSION_DIR", &scratch);

        // The project the run was started against. The reader is not standing
        // in it — that is the whole point.
        let project = scratch.join("project");
        std::fs::create_dir_all(&project).expect("project");

        let mut child = std::process::Command::new("sh")
            .args(["-c", "sleep 30 # kaos test fixture"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawns");
        let sandbox = kaos_core::sandbox::Sandbox::create().expect("sandbox");
        sandbox
            .write_program("(# loki/tools)\n\"the work\"")
            .expect("program");
        sandbox
            .write_manifest(&kaos_core::sandbox::Manifest {
                cwd: project.clone(),
                program_root: Some(project.clone()),
                source_path: Some(project.join("main.rebis")),
                checkpoint: Some(sandbox.checkpoint()),
                parent: None,
                label: "the work".to_string(),
                flags: Vec::new(),
                model: None,
            })
            .expect("manifest");
        let record = kaos_core::processes::Record {
            id: "tui-elsewhere".to_string(),
            pid: child.id(),
            label: "the work".to_string(),
            cwd: project.clone(),
            started: kaos_core::processes::now_secs(),
            // All the registry itself keeps. Reading the program out of this is
            // reading whatever the launcher happened to put last.
            argv: vec![
                "kaos".into(),
                "rebis".into(),
                "run".into(),
                "(opaque)".into(),
            ],
        };
        kaos_core::processes::save(&record).expect("record");
        sandbox.attach(&record.id).expect("filed");

        let mut app = App::new();
        app.last_detached_scan = None;
        app.sync_detached_runs();

        let run = app
            .rebis_runs
            .iter()
            .find(|run| run.detached.as_deref() == Some("tui-elsewhere"))
            .expect("the run got a row");
        assert_eq!(
            run.request.source, "(# loki/tools)\n\"the work\"",
            "the program is the one the run was launched with, not an argv word"
        );
        assert_eq!(
            run.request.program_root,
            Some(project.clone()),
            "and resume resolves its imports against the project it belongs to, \
             not against whatever directory Kaos was opened in"
        );
        assert_eq!(
            run.checkpoint_path,
            sandbox.checkpoint(),
            "the prompts it has already answered are found, so a resume does \
             not pay for them again"
        );
        assert_eq!(
            run.nest_path,
            sandbox.nest(),
            "and the runs it asks to open beneath itself are drained from the \
             file the process is actually writing"
        );

        // The tree survives the move too: a run this Kaos never saw start is
        // still seated under whichever run asked for it.
        let child_sandbox = kaos_core::sandbox::Sandbox::create().expect("child sandbox");
        child_sandbox
            .write_program("\"nested work\"")
            .expect("program");
        child_sandbox
            .write_manifest(&kaos_core::sandbox::Manifest {
                parent: Some("tui-elsewhere".to_string()),
                label: "#1: nested".to_string(),
                flags: Vec::new(),
                model: None,
                ..kaos_core::sandbox::Manifest::default()
            })
            .expect("manifest");
        let mut nested_process = std::process::Command::new("sh")
            .args(["-c", "sleep 30 # kaos test fixture"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawns");
        let nested = kaos_core::processes::Record {
            id: "tui-nested".to_string(),
            pid: nested_process.id(),
            label: "#1: nested".to_string(),
            ..record.clone()
        };
        kaos_core::processes::save(&nested).expect("record");
        child_sandbox.attach(&nested.id).expect("filed");

        let parent_id = run.id;
        app.last_detached_scan = None;
        app.sync_detached_runs();
        let nested_row = app
            .rebis_runs
            .iter()
            .find(|run| run.detached.as_deref() == Some("tui-nested"))
            .expect("the nested run got a row");
        assert_eq!(
            nested_row.lineage.parent,
            Some(parent_id),
            "a run opened by another run is drawn beneath it, in a Kaos that \
             never saw either of them start"
        );
        let views = app.rebis_run_views();
        let nesting = views
            .iter()
            .find(|view| view.entry.detached.as_deref() == Some("tui-nested"))
            .map(|view| view.nesting);
        assert_eq!(nesting, Some(1), "and is indented one step in the list");

        let _ = child.kill();
        let _ = child.wait();
        let _ = nested_process.kill();
        let _ = nested_process.wait();
        std::env::remove_var(kaos_core::processes::ROOT_ENV);
        std::env::remove_var("KAOS_SESSION_DIR");
        let _ = std::fs::remove_dir_all(&scratch);
    }

    /// An ORDINARY run — not a backgrounded one — is findable too.
    ///
    /// The complaint is about starting a run and closing Kaos, and most runs
    /// are not detached. They survive anyway: a rebis child leads its own
    /// process group, so a terminal closing on top of it never signals it. What
    /// it did NOT have was a way back to its work — this app never claims a
    /// registry identity for its children, so the child mints its own inside
    /// `register_self` and nothing linked that id to the run's directory. The
    /// next Kaos then adopted a pid with an argv: the original breakage, for
    /// the commonest kind of run.
    ///
    /// So the child files the link itself, and this is the sweep meeting one:
    /// the row it already has, not a second one, and an identity it can be
    /// named by.
    #[test]
    fn an_attached_run_that_filed_its_own_directory_is_recognised_not_duplicated() {
        let _registry_lock = REGISTRY
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let scratch = std::env::temp_dir().join(format!(
            "kaos-tui-attached-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let registry = scratch.join("processes");
        std::fs::create_dir_all(&registry).expect("registry");
        std::env::set_var(kaos_core::processes::ROOT_ENV, &registry);
        std::env::set_var("KAOS_SESSION_DIR", &scratch);

        let mut app = App::new();
        // An attached run, exactly as `/run` makes one: a row with its own
        // directory and no registry identity, because its child has not
        // registered yet.
        let request = RunRequest {
            source: "\"the work\"".to_string(),
            input: String::new(),
            scope: RunScope::Program,
            think: None,
            chat: false,
            sudo: false,
            program_root: None,
        };
        let id = app.register_rebis_run(&request, RebisRunState::Running);
        let sandbox = app
            .rebis_runs
            .iter()
            .find(|run| run.id == id)
            .and_then(|run| run.sandbox.clone())
            .expect("an attached run gets a directory of its own");
        assert!(
            app.rebis_runs
                .iter()
                .find(|run| run.id == id)
                .is_some_and(|run| run.registry.is_none()),
            "and no identity until its child registers"
        );

        // The child registers itself and files its directory — what
        // `kaos rebis run` now does for every run, attached or not.
        let mut child = std::process::Command::new("sh")
            .args(["-c", "sleep 30 # kaos test fixture"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawns");
        let record = kaos_core::processes::Record {
            id: "self-registered".to_string(),
            pid: child.id(),
            label: "rebis the work".to_string(),
            cwd: scratch.clone(),
            started: kaos_core::processes::now_secs(),
            argv: vec!["kaos".into(), "rebis".into(), "run".into()],
        };
        kaos_core::processes::save(&record).expect("record");
        sandbox
            .attach(&record.id)
            .expect("the child files its own link");

        app.last_detached_scan = None;
        app.sync_detached_runs();

        let rows: Vec<&RebisRunEntry> = app
            .rebis_runs
            .iter()
            .filter(|run| run.registry.as_deref() == Some("self-registered"))
            .collect();
        assert_eq!(
            rows.len(),
            1,
            "one process is one row: the run already on screen, not a second \
             one reading a registry log nothing is writing"
        );
        assert_eq!(rows[0].id, id, "and it is the row that was already there");
        assert!(
            rows[0].detached.is_none(),
            "an attached run keeps its pipe — marking it detached would hand \
             its stop button to the registry and replay its output"
        );

        let _ = child.kill();
        let _ = child.wait();
        std::env::remove_var(kaos_core::processes::ROOT_ENV);
        std::env::remove_var("KAOS_SESSION_DIR");
        let _ = std::fs::remove_dir_all(&scratch);
    }

    /// …but a run stopped on a QUESTION stays stopped, and keeps the question.
    ///
    /// A port wait has an answer coming through the inlet, so continuing it
    /// would make the program carry on WITHOUT the value it stopped to ask for.""
    #[test]
    fn a_background_run_stopped_on_a_question_keeps_waiting_in_the_terminal_too() {
        let _registry_lock = REGISTRY
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let registry = std::env::temp_dir().join(format!(
            "kaos-tui-question-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&registry).expect("registry");
        std::env::set_var(kaos_core::processes::ROOT_ENV, &registry);

        let mut child = std::process::Command::new("sh")
            .args(["-c", "sleep 30 # kaos test fixture"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawns");
        let pid = child.id();
        let record = kaos_core::processes::Record {
            id: "tui-bg-asking".to_string(),
            pid,
            label: "rebis main.rebis".to_string(),
            cwd: std::path::PathBuf::from("/tmp"),
            started: kaos_core::processes::now_secs(),
            argv: vec!["kaos".into(), "rebis".into(), "run".into(), "(main)".into()],
        };
        kaos_core::processes::save(&record).expect("record");
        let asked = crate::rebis_inlet::await_reason("mandate");
        std::fs::write(
            kaos_core::processes::log_path(&record.id),
            format!("step     working\n{}{asked}\n", crate::pause::PAUSED_MARKER),
        )
        .expect("log");
        assert!(kaos_core::processes::pause(&record.id).is_ok());
        for _ in 0..40 {
            if kaos_core::processes::is_stopped(pid) {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(kaos_core::processes::is_stopped(pid), "fixture not stopped");

        let mut app = App::new();
        app.last_detached_scan = None;
        app.sync_detached_runs();

        let run = app
            .rebis_runs
            .iter()
            .find(|run| run.detached.as_deref() == Some("tui-bg-asking"))
            .expect("adopted");
        assert!(
            run.paused,
            "a question must not be answered by continuing it"
        );
        assert_eq!(
            run.pause_reason
                .as_deref()
                .and_then(crate::rebis_inlet::awaited_port),
            Some("mandate"),
            "and the port survived, which is what makes it answerable: {:?}",
            run.pause_reason
        );
        assert!(kaos_core::processes::is_stopped(pid), "still parked");

        let _ = kaos_core::processes::stop(&record.id);
        let _ = child.wait();
        std::env::remove_var(kaos_core::processes::ROOT_ENV);
        let _ = std::fs::remove_dir_all(&registry);
    }

    #[test]
    fn the_auto_stance_toggles_and_says_which_way_it_went() {
        let mut app = App::new();
        app.auto_mode = false;
        app.dispatch("/auto");
        assert!(app.auto_mode, "a bare toggle flips it");
        app.dispatch("/auto on");
        assert!(app.auto_mode, "and an explicit `on` is idempotent");
        app.dispatch("/auto off");
        assert!(!app.auto_mode);
        // The boundary is stated where the stance is adopted, not only in the
        // docs: a person turning this on overnight has to know what it will
        // still stop for.
        app.dispatch("/auto on");
        let said = app
            .transcript
            .iter()
            .filter_map(|entry| match entry {
                Entry::Line(line) => Some(
                    line.spans
                        .iter()
                        .map(|span| span.content.as_ref())
                        .collect::<String>(),
                ),
                Entry::Fold(_) => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(said.contains("FULL AUTO"), "{said}");
        assert!(
            said.contains("port") && said.contains("gate"),
            "it names what it will not do: {said}"
        );
    }

    #[test]
    fn context_reduction_meter_keeps_the_recall_handle() {
        assert_eq!(narration_body("say Rebis · queued"), "◆ Rebis  queued");
        assert_eq!(narration_body("say Step 2 · read · Inspecting."), "▶ Step 2 · read  Inspecting.");
        let body = "Context · 80% smaller · 5000 → 1000 bytes · recall E3";
        assert_eq!(narration_body(&format!("say   {body}")), format!("████████░░ {body}"));
        assert_eq!(narration_body("say   reading files"), "reading files");
    }

    #[test]
    fn a_status_line_escapes_the_fold_it_was_written_from() {
        let mut app = App::new();
        // The greeting banner is already in the transcript; only what the
        // stream adds is under test.
        let banner = app.transcript.len();
        app.push_stream_line("\u{1e}FOLD_OPEN\u{1f}model turn 1 \u{00b7} working");
        app.push_stream_line("model    reading the task");
        app.push_stream_line("\u{1e}FOLD_SAY\u{1f}\u{25c7} read src/tui.rs \u{2014} 2,400 written");
        app.push_stream_line("model    still reading");
        app.push_stream_line("\u{1e}FOLD_CLOSE");

        // One fold holding both trace lines, and the status line standing on
        // its own beside it. `push_line` appends to the open fold's body, so
        // before this the narration was buried in a section nobody expands.
        let folds: Vec<&Fold> = app.transcript[banner..]
            .iter()
            .filter_map(|entry| match entry {
                Entry::Fold(fold) => Some(fold),
                Entry::Line(_) => None,
            })
            .collect();
        assert_eq!(folds.len(), 1);
        assert_eq!(folds[0].body.len(), 2, "the trace lines stayed in the fold");
        let loose: Vec<String> = app.transcript[banner..]
            .iter()
            .filter_map(|entry| match entry {
                Entry::Line(line) => Some(
                    line.spans
                        .iter()
                        .map(|span| span.content.as_ref())
                        .collect::<String>(),
                ),
                Entry::Fold(_) => None,
            })
            .collect();
        // Blank, the status line, blank: its own message, spaced off from
        // whatever is beside it rather than one more loose line.
        assert_eq!(
            loose.len(),
            3,
            "the status line plus its spacing: {loose:?}"
        );
        assert!(loose[0].is_empty());
        assert!(loose[1].contains("read src/tui.rs"));
        assert!(loose[2].is_empty());

        // And the section is still open afterwards, so what follows the status
        // line belongs to it rather than spilling out beside it.
        let mut app = App::new();
        let banner = app.transcript.len();
        app.push_stream_line("\u{1e}FOLD_OPEN\u{1f}working");
        app.push_stream_line("\u{1e}FOLD_SAY\u{1f}\u{25c7} said");
        app.push_stream_line("model    after");
        let Some(Entry::Fold(fold)) = app.transcript.get(banner) else {
            panic!("expected a fold first");
        };
        assert_eq!(fold.body.len(), 1, "the line after the status line folded");
    }

    #[test]
    fn a_bare_line_typed_mid_turn_reaches_the_working_conversation() {
        let mut app = App::new();
        let inbox = std::env::temp_dir().join(format!(
            "kaos-tui-inbox-test-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_file(&inbox);
        let child = Command::new("sh")
            .arg("-c")
            .arg("sleep 30")
            .spawn()
            .unwrap();
        let (_tx, rx) = mpsc::channel();
        app.job = Some(Job {
            child: Arc::new(Mutex::new(child)),
            rx,
            label: "code".to_string(),
            rebis_run_id: None,
            run_chat_id: None,
            owns_process_group: false,
            inbox: Some(inbox.clone()),
        });

        app.input = "actually check the other file".to_string();
        app.submit();

        assert_eq!(
            kaos_core::inbox::drain(&inbox),
            vec!["actually check the other file"],
            "it went to the working mind, not into the queue"
        );
        assert!(app.queue.is_empty(), "and it is not also waiting in line");
        assert!(
            app.session
                .turns
                .iter()
                .any(|turn| turn.text == "actually check the other file"),
            "and the transcript holds it, because it was said"
        );
        let _ = std::fs::remove_file(&inbox);
    }

    #[test]
    fn a_slash_command_typed_mid_turn_still_waits_its_turn() {
        let mut app = App::new();
        let inbox = std::env::temp_dir().join(format!(
            "kaos-tui-inbox-cmd-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_file(&inbox);
        let child = Command::new("sh")
            .arg("-c")
            .arg("sleep 30")
            .spawn()
            .unwrap();
        let (_tx, rx) = mpsc::channel();
        app.job = Some(Job {
            child: Arc::new(Mutex::new(child)),
            rx,
            label: "code".to_string(),
            rebis_run_id: None,
            run_chat_id: None,
            owns_process_group: false,
            inbox: Some(inbox.clone()),
        });

        // A command is app control, not conversation. Handing `/conclave` to a
        // working mind as a remark would be nonsense.
        app.input = "/conclave fix the parser".to_string();
        app.submit();

        assert!(
            kaos_core::inbox::drain(&inbox).is_empty(),
            "a command is not something you say to the mind"
        );
        assert_eq!(app.queue.len(), 1, "it waits for the working to end");
        let _ = std::fs::remove_file(&inbox);
    }

    #[test]
    fn what_a_turn_never_read_becomes_the_next_turn_instead_of_vanishing() {
        let mut app = App::new();
        let inbox = std::env::temp_dir().join(format!(
            "kaos-tui-inbox-reclaim-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_file(&inbox);
        // Said, recorded, and never taken — the subscription-CLI case, where
        // the tool loop is inside the CLI and offers no boundary.
        kaos_core::inbox::send(&inbox, "and the dead letters?").unwrap();
        app.session.push(
            crate::sessions::Role::User,
            "and the dead letters?".to_string(),
        );

        app.reclaim_unread(Some(&inbox));

        assert!(
            matches!(&app.queue[0], QueuedWork::Line(line) if line == "and the dead letters?"),
            "it is queued as its own turn"
        );
        assert!(
            !app.session
                .turns
                .iter()
                .any(|turn| turn.text == "and the dead letters?"),
            "and un-recorded, so sending it does not double it in the transcript"
        );
        let _ = std::fs::remove_file(&inbox);
    }

    fn test_job(command: &str, rebis_run_id: Option<u64>) -> (Job, mpsc::Sender<Msg>) {
        let child = Command::new("sh").arg("-c").arg(command).spawn().unwrap();
        let (tx, rx) = mpsc::channel();
        (
            Job {
                child: Arc::new(Mutex::new(child)),
                rx,
                label: "parallel test job".to_string(),
                rebis_run_id,
                run_chat_id: None,
                owns_process_group: false,
                inbox: None,
            },
            tx,
        )
    }

    #[test]
    fn slash_completions_filter_both_command_catalogs() {
        assert_eq!(
            main_completions("/re"),
            vec![
                command("rebis [FILE]", "rebis "),
                command("resume [N|id]", "resume ")
            ]
        );
        assert_eq!(
            completions("panel h", REBIS_SLASH_COMMANDS),
            vec![command("panel hide", "panel hide")]
        );
        assert_eq!(
            completions("panel t", REBIS_SLASH_COMMANDS),
            vec![command("panel toggle", "panel toggle")]
        );
        assert!(completions("does-not-exist", REBIS_SLASH_COMMANDS).is_empty());
        assert_eq!(
            completions("record ", REBIS_SLASH_COMMANDS)[0].display,
            "record [FILE]"
        );
        assert_eq!(
            completions("search ", REBIS_SLASH_COMMANDS)[0].display,
            "search [TEXT]"
        );
        let displays = REBIS_SLASH_COMMANDS
            .iter()
            .map(|command| command.display.as_ref())
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(displays.len(), REBIS_SLASH_COMMANDS.len());
        assert_eq!(
            main_completions("/config r"),
            vec![command("config restore", "config restore")]
        );
        assert_eq!(
            rebis_completions("config r"),
            vec![command("config restore", "config restore")]
        );
        assert_eq!(
            rebis_completions("run --t"),
            vec![command("run --think", "run --think")]
        );
        assert!(rebis_completions("run p").contains(&command("run parallel", "run parallel")));
        assert!(rebis_completions("run block p")
            .contains(&command("run block parallel", "run block parallel",)));
        assert_eq!(
            rebis_completions("sigil c"),
            vec![command("sigil chat", "sigil chat")]
        );
    }

    #[test]
    fn terminal_panel_toggle_opens_and_closes_the_rebis_panel() {
        let mut app = App::new();
        assert!(app.rebis.is_none());

        app.dispatch("/panel toggle");
        assert!(!app.rebis.as_ref().unwrap().panel_visible);

        app.dispatch("/panel toggle");
        assert!(app.rebis.as_ref().unwrap().panel_visible);
    }

    #[test]
    fn saved_rebis_run_codec_round_trips_multiline_context() {
        let saved = SavedRebisRun {
            source: "(-> \"α\" \"β\")\n".to_string(),
            input: "record line 1\nrecord line 2".to_string(),
            scope: RunScope::Block,
            parallel: true,
            chaos: true,
            think: Some(kaos_core::think::Think::On),
            output: vec!["first\nwrapped".to_string(), "final ✓".to_string()],
            elapsed: Duration::from_millis(12_345),
            pause_reason: "model allowance reached".to_string(),
            working_dir: Some(PathBuf::from("/project/that-started-the-run")),
            program_root: Some(PathBuf::from("/project/that-started-the-run/rebis")),
        };
        assert_eq!(
            decode_saved_rebis_run(&encode_saved_rebis_run(&saved)),
            Ok(saved)
        );
    }

    #[test]
    fn opening_run_chat_prints_the_retained_run_content() {
        let mut app = App::new();
        app.open_rebis(None);
        let request = RunRequest {
            source: "(-> \"question\" \"answer\")".to_string(),
            input: "captured record".to_string(),
            scope: RunScope::Program,
            think: None,
            chat: false,
            sudo: false,
            program_root: None,
        };
        let id = app.register_rebis_run(&request, RebisRunState::Complete);
        app.rebis_runs[0].output = vec![
            "prompt   question".to_string(),
            "result   answer".to_string(),
        ]
        .into();

        app.show_run_chat_snapshot(id);

        let transcript = app
            .rendered_lines()
            .into_iter()
            .map(|line| {
                line.spans
                    .into_iter()
                    .map(|span| span.content.into_owned())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n");
        for retained in [
            "retained run content",
            "SOURCE",
            "(-> \"question\" \"answer\")",
            "captured record",
            "prompt   question",
            "result   answer",
        ] {
            assert!(transcript.contains(retained), "missing {retained:?}");
        }
    }

    #[test]
    fn god_agent_context_contains_every_live_bot_and_no_terminal_bot() {
        let mut app = App::new();
        app.open_rebis(None);
        let first = RunRequest {
            source: "(-> \"first source\" \"first result\")".to_string(),
            input: "first record".to_string(),
            scope: RunScope::Program,
            think: None,
            chat: false,
            sudo: false,
            program_root: None,
        };
        let second = RunRequest {
            source: "\"second source\"".to_string(),
            input: "second record".to_string(),
            scope: RunScope::Block,
            think: None,
            chat: false,
            sudo: false,
            program_root: None,
        };
        let finished = RunRequest {
            source: "\"finished source\"".to_string(),
            input: "finished record".to_string(),
            scope: RunScope::Program,
            think: None,
            chat: false,
            sudo: false,
            program_root: None,
        };
        let first_id = app.register_rebis_run(&first, RebisRunState::Running);
        let second_id = app.register_rebis_run(&second, RebisRunState::Queued);
        let finished_id = app.register_rebis_run(&finished, RebisRunState::Complete);
        app.rebis_runs[0]
            .output
            .push("first bot retained trace".to_string());
        app.rebis_runs[1]
            .output
            .push("second bot queued trace".to_string());
        std::fs::write(&app.rebis_runs[0].checkpoint_path, "checkpoint one").unwrap();
        std::fs::write(&app.rebis_runs[1].directive_path, "compare with run one").unwrap();

        let context = app.sigil_chat_run_context(Some(first_id));

        assert!(context.contains("live bots: 2"), "{context}");
        assert!(context.contains(&format!("RUN #{first_id} · BOUND")));
        assert!(context.contains(&format!("RUN #{second_id} · READ-ONLY PEER")));
        assert!(!context.contains(&format!("RUN #{finished_id} ·")));
        for retained in [
            "first source",
            "second source",
            "first record",
            "second record",
            "checkpoint one",
            "compare with run one",
            "first bot retained trace",
            "second bot queued trace",
        ] {
            assert!(
                context.contains(retained),
                "missing {retained:?}: {context}"
            );
        }
        let _ = std::fs::remove_file(&app.rebis_runs[0].checkpoint_path);
        let _ = std::fs::remove_file(&app.rebis_runs[1].directive_path);
    }

    #[test]
    fn god_agent_applies_and_clears_a_directive_for_one_targeted_bot() {
        let mut app = App::new();
        app.open_rebis(None);
        let request = RunRequest {
            source: "\"work\"".to_string(),
            input: String::new(),
            scope: RunScope::Program,
            think: None,
            chat: false,
            sudo: false,
            program_root: None,
        };
        let id = app.register_rebis_run(&request, RebisRunState::Running);
        let bridge = std::env::temp_dir().join(format!("kaos-god-control-{}", gen_uuid()));
        std::fs::create_dir_all(&bridge).unwrap();
        app.write_sigil_chat_control_bridge(&bridge).unwrap();
        std::fs::write(
            bridge
                .join("runs")
                .join(id.to_string())
                .join("directive.txt"),
            "audit every claim before returning",
        )
        .unwrap();
        std::fs::write(
            bridge.join("run-control.txt"),
            format!("APPLY_DIRECTIVE {id}\n"),
        )
        .unwrap();

        app.apply_sigil_chat_run_controls(&bridge);
        assert_eq!(
            crate::rebis_supervisor::read_directive(&app.rebis_runs[0].directive_path).as_deref(),
            Some("audit every claim before returning")
        );
        assert!(app.rebis_runs[0]
            .output
            .iter()
            .any(|line| line.contains("directive")));

        std::fs::write(
            bridge.join("run-control.txt"),
            format!("CLEAR_DIRECTIVE {id}\n"),
        )
        .unwrap();
        app.apply_sigil_chat_run_controls(&bridge);
        assert!(!app.rebis_runs[0].directive_path.exists());
        let _ = std::fs::remove_dir_all(bridge);
    }

    #[test]
    fn god_agent_control_manifest_is_strict_and_has_no_kill_action() {
        assert_eq!(
            parse_sigil_run_controls("# requested actions\nPAUSE 2\nRESUME 3\n"),
            Ok(vec![SigilRunControl::Pause(2), SigilRunControl::Resume(3)])
        );
        assert!(parse_sigil_run_controls("KILL 2").is_err());
        assert!(parse_sigil_run_controls("PAUSE 2 now").is_err());
    }

    #[test]
    fn saved_sigil_restores_an_unfinished_run_in_a_new_app() {
        let root = std::env::temp_dir().join(format!(
            "kaos-saved-run-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let original_workspace = root.join("original-worktree");
        let reopened_workspace = root.join("different-worktree");
        std::fs::create_dir_all(&original_workspace).unwrap();
        std::fs::create_dir_all(&reopened_workspace).unwrap();
        let original_program_root = original_workspace.join("rebis");
        std::fs::create_dir_all(&original_program_root).unwrap();
        let source = "(-> \"first prompt\" \"unfinished prompt\")";

        let mut first = App::new();
        first.cwd = original_workspace.clone();
        first.open_rebis(None);
        {
            let workspace = first.rebis.as_mut().unwrap();
            workspace.set_sigils_root_for_test(root.clone());
            workspace.dismiss_chaos_star();
            workspace.editor.replace(source.to_string());
            workspace.refresh();
        }
        let request = RunRequest {
            source: source.to_string(),
            input: "durable record".to_string(),
            scope: RunScope::Program,
            think: None,
            chat: false,
            sudo: false,
            program_root: Some(original_program_root.clone()),
        };
        let id = first.register_rebis_run(&request, RebisRunState::Running);
        first.rebis_runs[0]
            .output
            .push("answer   first prompt complete".to_string());
        let temporary_checkpoint = first.rebis_runs[0].checkpoint_path.clone();
        let journal = b"KAOS_REBIS_PROMPTS_V1\n66697273742070726f6d7074\tS646f6e65\n";
        std::fs::write(&temporary_checkpoint, journal).unwrap();
        first.rebis_run_choice = 0;
        first.rebis.as_mut().unwrap().command = "sigil save durable/loop".to_string();
        let action = first.rebis.as_mut().unwrap().execute_kaos_command();
        first.handle_rebis_action(action);
        first.pump();

        assert_eq!(first.rebis_runs[0].id, id);
        assert_eq!(first.rebis_runs[0].sigil.as_deref(), Some("durable/loop"));
        assert!(root.join("durable/loop.run").is_file());
        assert_eq!(
            std::fs::read(root.join("durable/loop.checkpoint")).unwrap(),
            journal
        );

        let mut reopened = App::new();
        reopened.cwd = reopened_workspace;
        reopened.open_rebis(None);
        reopened
            .rebis
            .as_mut()
            .unwrap()
            .set_sigils_root_for_test(root.clone());
        reopened.rebis.as_mut().unwrap().command = "sigil open durable/loop".to_string();
        let action = reopened.rebis.as_mut().unwrap().execute_kaos_command();
        reopened.handle_rebis_action(action);
        reopened.pump();

        assert_eq!(reopened.rebis_runs.len(), 1);
        let restored = &reopened.rebis_runs[0];
        assert_eq!(restored.state, RebisRunState::Running);
        assert!(restored.paused);
        assert_eq!(restored.request.source, source);
        assert_eq!(restored.request.input, "durable record");
        assert_eq!(
            restored.checkpoint_path,
            root.join("durable/loop.checkpoint")
        );
        assert_eq!(
            restored.working_dir, original_workspace,
            "resuming after reopening elsewhere must return to the run's worktree"
        );
        assert_eq!(
            restored.request.program_root,
            Some(original_program_root),
            "the resumed program keeps its original module root too"
        );
        assert!(restored
            .output
            .iter()
            .any(|line| line.contains("saved sigil checkpoint")));
        assert!(reopened
            .rebis
            .as_ref()
            .unwrap()
            .message
            .contains("p resumes"));

        let restored_id = restored.id;
        reopened.finish_rebis_subprocess(Some(restored_id), 0, false);
        // Completion does not delete the durable pair — `finish_rebis_subprocess`
        // itself documents why: "every retained run remains reconstructible,
        // including a completed or abstained one." Only an explicit removal
        // (a fresh `/run` over an old sigil, or dropping a run with no
        // matching resident) deletes the files; process completion instead
        // calls `persist_rebis_run`, which updates them to the finished
        // snapshot in place.
        assert!(root.join("durable/loop.run").is_file());
        assert!(root.join("durable/loop.checkpoint").is_file());
        assert_eq!(
            reopened.rebis_runs[0].state,
            RebisRunState::Complete,
            "code 0 must resolve to Complete, not merely leave the files alone"
        );
        let resaved = decode_saved_rebis_run(
            &std::fs::read(root.join("durable/loop.run")).expect("run file still readable"),
        )
        .expect("still a well-formed saved run");
        assert!(
            resaved
                .output
                .iter()
                .any(|line| line.contains("first prompt complete")),
            "the persisted snapshot should reflect the completed run's own output: {:?}",
            resaved.output
        );

        let _ = std::fs::remove_file(temporary_checkpoint);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn chat_keeps_slash_and_ctrl_k_opens_its_command_palette() {
        let mut app = App::new();
        app.on_key(KeyCode::Char('/'), KeyModifiers::NONE);
        assert_eq!(app.input, "/");

        app.input = "discard this draft".to_string();
        app.cursor = app.input.chars().count();
        app.on_key(KeyCode::Char('k'), KeyModifiers::CONTROL);
        assert_eq!(app.input, "/");
        assert_eq!(app.cursor, 1);

        app.input = "and this one".to_string();
        app.cursor = app.input.chars().count();
        app.on_key(KeyCode::Char('_'), KeyModifiers::CONTROL);
        assert_eq!(app.input, "/");
        assert_eq!(app.cursor, 1);

        app.input = "replace this too".to_string();
        app.cursor = app.input.chars().count();
        app.on_key(KeyCode::Char('7'), KeyModifiers::CONTROL);
        assert_eq!(app.input, "/");
        assert_eq!(app.cursor, 1);
    }

    #[test]
    fn command_palette_shortcut_accepts_enhanced_and_legacy_terminal_events() {
        for code in [
            KeyCode::Char('k'),
            KeyCode::Char('K'),
            KeyCode::Char('/'),
            KeyCode::Char('_'),
            KeyCode::Char('7'),
        ] {
            assert!(command_palette_shortcut(code, KeyModifiers::CONTROL));
        }
        assert!(command_palette_shortcut(
            KeyCode::Char('\u{1f}'),
            KeyModifiers::NONE
        ));
        assert!(!command_palette_shortcut(
            KeyCode::Char('/'),
            KeyModifiers::NONE
        ));
    }

    /// `/auth` reports presence, never the key.
    ///
    /// A status line that echoes a secret is how a key ends up in a
    /// screen-share or a pasted bug report, and it is a one-word change to
    /// introduce by accident.
    #[test]
    fn auth_status_never_renders_a_secret() {
        let secret = "sk-or-v1-0000deadbeefcafe";
        std::env::set_var("OPENROUTER_API_KEY", secret);
        let rendered = kaos_agent::auth::status()
            .into_iter()
            .map(|(name, var, live, saved)| format!("{name} {var} {live} {saved}"))
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            !rendered.contains(secret),
            "the key leaked into what /auth renders: {rendered}"
        );
        assert!(rendered.contains("openrouter"), "{rendered}");
        std::env::remove_var("OPENROUTER_API_KEY");
    }

    /// Every provider kaos can hold a key for is offered in the palette, so a
    /// user never has to guess the spelling of one.
    #[test]
    fn the_palette_offers_auth_for_every_provider() {
        for (provider, _) in kaos_agent::auth::PROVIDERS {
            let typed = format!("/auth {provider}");
            assert!(
                !main_completions(&typed).is_empty(),
                "`{provider}` is not reachable from the command palette"
            );
        }
        assert!(!main_completions("/auth").is_empty(), "/auth must complete");
    }

    #[test]
    fn model_command_autocompletes_provider_and_model_choices() {
        // A fixed catalogue, so this is about `/model`'s matching and not about
        // what some other test left in the process-wide snapshot.
        let catalogue = vec![
            "sim".to_string(),
            "anthropic:opus".to_string(),
            "anthropic:sonnet".to_string(),
            "openai:gpt-4o".to_string(),
            "openai".to_string(),
            "openrouter:auto".to_string(),
            "openrouter".to_string(),
            "ollama:qwen3:4b".to_string(),
        ];
        let offers = |query: &str| {
            model_completions_from(query, &catalogue)
                .into_iter()
                .map(|spec| spec.insert.to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            offers("/model anthropic:o"),
            vec!["model anthropic:opus"],
            "the prefix finds its one model"
        );
        // Both hosted API providers keep their bare spelling available.
        for provider in ["openai", "openrouter"] {
            assert!(
                offers(&format!("/model {provider}")).contains(&format!("model {provider}")),
                "{provider} does not complete"
            );
        }
        assert!(offers("/model my-custom-model").is_empty());
        assert!(offers("/model ollama:qwen").contains(&"model ollama:qwen3:4b".to_string()));
    }

    #[test]
    fn model_command_suggests_live_ollama_names() {
        let models = [
            "ollama:qwen3:4b".to_string(),
            "ollama:llama3.2:3b".to_string(),
        ];
        assert_eq!(
            model_completions_from("/model ollama:qwen", &models),
            vec![command("model ollama:qwen3:4b", "model ollama:qwen3:4b")]
        );
        assert_eq!(
            rebis_completions("model ollama:llama"),
            model_completions("model ollama:llama")
        );
    }

    #[test]
    fn model_command_executes_without_leaving_rebis() {
        let mut app = App::new();
        app.open_rebis(None);
        app.rebis.as_mut().unwrap().command = "model claude:opus".to_string();
        let action = app.rebis.as_mut().unwrap().execute_kaos_command();

        app.handle_rebis_action(action);

        // `claude:opus` canonicalizes to the pinned Opus 5 id on the one
        // Anthropic route: there is one Opus, and a bound model records which
        // one it is.
        assert_eq!(
            app.model,
            format!("anthropic:{}", kaos_agent::provider::OPUS_5_MODEL)
        );
        assert!(app.rebis.is_some());
        assert!(app.rebis.as_ref().unwrap().message.contains("model bound"));
    }

    #[test]
    fn fable_selection_uses_the_anthropic_namespace() {
        let mut app = App::new();
        app.set_model("claude:fable");

        // The binding records where it runs: `claude:fable` is a short spelling
        // for the pinned id on the one Anthropic route.
        assert_eq!(
            app.model,
            format!("anthropic:{}", kaos_agent::provider::FABLE_5_MODEL)
        );
        let spec = crate::provider::Spec::parse(&app.model);
        assert_eq!(spec.kind, crate::provider::Kind::ClaudeApi);
    }

    /// The app paints its own page, so a light theme is genuinely light rather
    /// than dark ink on whatever the terminal happens to be set to.
    #[test]
    fn every_cell_is_painted_with_the_configured_ground() {
        let mut app = App::new();
        let backend = ratatui::backend::TestBackend::new(80, 20);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();

        let ground = c_ground();
        let buffer = terminal.backend().buffer();
        // Widgets may set their own background; what must never happen is a
        // cell left on the terminal's default, which is what makes a light
        // theme unreadable.
        let unpainted = buffer
            .content()
            .iter()
            .filter(|cell| cell.bg == Color::Reset)
            .count();
        assert_eq!(
            unpainted, 0,
            "{unpainted} cells left on the terminal's own background"
        );
        assert!(
            buffer.content().iter().any(|cell| cell.bg == ground),
            "nothing was painted with the configured ground"
        );
    }

    #[test]
    fn current_model_is_reserved_in_chat_and_rebis_footers() {
        fn footer(terminal: &ratatui::Terminal<ratatui::backend::TestBackend>) -> String {
            let area = terminal.backend().buffer().area;
            let start = (area.height.saturating_sub(1) * area.width) as usize;
            terminal.backend().buffer().content()[start..]
                .iter()
                .map(|cell| cell.symbol())
                .collect()
        }

        let mut rebis = App::new();
        rebis.model = "claude:opus".to_string();
        rebis.open_rebis(None);
        let backend = ratatui::backend::TestBackend::new(120, 30);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal.draw(|frame| rebis.draw(frame)).unwrap();
        assert!(footer(&terminal).contains("MODEL claude:opus"));

        let workspace = rebis.rebis.as_mut().unwrap();
        workspace.dismiss_chaos_star();
        workspace.mode = RebisMode::KaosCommand;
        workspace.command = "runs".to_string();
        terminal.draw(|frame| rebis.draw(frame)).unwrap();
        let command_footer = footer(&terminal);
        assert!(command_footer.contains("/runs"));
        assert!(command_footer.contains("MODEL claude:opus"));

        let mut chat = App::new();
        chat.model = "openai:gpt-5".to_string();
        let backend = ratatui::backend::TestBackend::new(120, 24);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal.draw(|frame| chat.draw(frame)).unwrap();
        assert!(footer(&terminal).contains("MODEL openai:gpt-5"));
    }

    #[test]
    fn chaos_mode_is_now_the_default_and_still_explicitly_toggleable() {
        // Explicit, not read off whatever this machine's `~/.config/kaos/config`
        // happens to hold — `App::new` reads `chaos::enabled()` at construction,
        // and a test asserting a default must not depend on a file it did not
        // write.
        std::env::set_var(kaos_core::chaos::ENABLE_ENV, "1");
        let mut app = App::new();
        std::env::remove_var(kaos_core::chaos::ENABLE_ENV);
        assert!(
            app.chaos_mode,
            "chaos is the default stance now, not direct"
        );
        app.open_rebis(None);

        app.rebis.as_mut().unwrap().command = "chaos off".to_string();
        let action = app.rebis.as_mut().unwrap().execute_kaos_command();
        app.handle_rebis_action(action);
        assert!(!app.chaos_mode);
        assert!(app.rebis.as_ref().unwrap().message.contains("DIRECT mode"));

        app.rebis.as_mut().unwrap().command = "chaos on".to_string();
        let action = app.rebis.as_mut().unwrap().execute_kaos_command();
        app.handle_rebis_action(action);
        assert!(app.chaos_mode);
        assert!(app.rebis.as_ref().unwrap().message.contains("CHAOS mode"));
    }

    /// The stance reaches chats as data; the shared runtime uses this marker to
    /// generate and execute a fresh program before returning the answer.
    #[test]
    fn a_chat_line_asks_for_a_program_only_in_chaos_mode() {
        let direct = kaos_core::chat::DEFAULT_CONTEXT.render_chat("", "add a --version flag");
        let chaos =
            kaos_core::chat::DEFAULT_CONTEXT.render_conversation("", "add a --version flag");
        assert!(direct.contains("MODE=direct"));
        assert!(chaos.contains("MODE=chaos"));
        assert!(!chaos.contains(kaos_core::chaos::COMPOSITION_REQUEST));
        assert!(chaos.contains("add a --version flag"));
    }

    /// Generated orchestration is execution machinery, not the assistant's
    /// answer. Even an answer containing Rebis remains conversation content;
    /// the program generated for the prompt has already run in the child.
    #[test]
    fn a_chaos_answer_is_not_mistaken_for_another_run() {
        let mut app = App::new();
        app.chaos_mode = true;
        app.session_reply =
            "Here it is.\n\n```rebis\n(? \"inspect the parser\")\n```\n\nOne call.".to_string();
        app.flush_reply();

        assert!(app.rebis_runs.is_empty());
        assert!(app.queue.is_empty());
        assert!(app
            .session
            .turns
            .last()
            .is_some_and(|turn| turn.text.contains("One call.")));
    }

    /// A DIRECT chat that quotes Rebis is answering a question about the
    /// language, not proposing work — adopting it would open a run every time
    /// someone asked what a macro does.
    #[test]
    fn a_direct_chat_quoting_rebis_does_not_open_a_run() {
        let mut app = App::new();
        app.chaos_mode = false;
        app.session_reply = "For example:\n\n```rebis\n(? \"a prompt\")\n```".to_string();
        app.flush_reply();
        assert!(app.rebis_runs.is_empty());
    }

    /// A fence full of prose is not a program.
    ///
    /// The composer sometimes half-follows the contract, and a run entry that
    /// cannot parse is worse than none: it looks launchable and fails at the
    /// gate, after the user has approved authority for it.
    #[test]
    fn an_unparseable_composition_is_reported_rather_than_queued() {
        let mut app = App::new();
        app.chaos_mode = true;
        app.session_reply = "```rebis\nthis is not (an s-expression\n```".to_string();
        app.flush_reply();
        assert!(app.rebis_runs.is_empty());
        assert!(app.queue.is_empty());
    }

    #[test]
    fn rebis_workspace_survives_switching_to_chat() {
        let mut app = App::new();
        app.open_rebis(None);
        let workspace = app.rebis.as_mut().unwrap();
        workspace.editor.insert('x');
        workspace.view_top = 7;
        workspace.graph_left = 11;
        app.handle_rebis_action(WorkspaceAction::Suspend);
        assert!(app.rebis.is_none());
        assert!(app.suspended_rebis.is_some());

        app.open_rebis(None);
        let restored = app.rebis.as_ref().unwrap();
        assert!(restored.editor.source().starts_with('x'));
        assert_eq!(restored.view_top, 7);
        assert_eq!(restored.graph_left, 11);
    }

    #[test]
    fn config_editor_saves_and_returns_to_the_previous_rebis_workspace() {
        let root = std::env::temp_dir().join(format!("kaos-tui-config-{}", gen_uuid()));
        let path = root.join("kaos/config");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "KAOS_MODEL = sim\n").unwrap();

        let mut app = App::new();
        app.open_rebis(None);
        app.rebis.as_mut().unwrap().dismiss_chaos_star();
        app.rebis
            .as_mut()
            .unwrap()
            .editor
            .replace("\"preserved workspace\"".to_string());
        app.rebis.as_mut().unwrap().begin_run(RunScope::Program);

        app.open_config_path(path.clone(), false);
        assert!(app.config_editor);
        assert_eq!(
            app.rebis.as_ref().unwrap().editor.source(),
            "KAOS_MODEL = sim\n"
        );
        assert!(!app.rebis.as_ref().unwrap().panel_visible);
        app.background_rebis_workspace()
            .unwrap()
            .push_run_output("streamed behind config");
        assert!(app
            .config_return_rebis
            .as_ref()
            .unwrap()
            .graph_lines(80, 10)
            .iter()
            .any(|line| line.contains("streamed behind config")));

        let backend = ratatui::backend::TestBackend::new(100, 20);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let screen = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();
        assert!(screen.contains("CONFIG"));
        assert!(!screen.contains("INVALID"));

        let workspace = app.rebis.as_mut().unwrap();
        workspace
            .editor
            .replace("KAOS_MODEL = claude:opus\n".to_string());
        workspace.command = "w".to_string();
        assert_eq!(workspace.execute_command(), WorkspaceAction::None);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "KAOS_MODEL = claude:opus\n"
        );

        app.rebis.as_mut().unwrap().command = "q".to_string();
        let action = app.rebis.as_mut().unwrap().execute_command();
        app.handle_rebis_action(action);
        assert!(!app.config_editor);
        assert_eq!(
            app.rebis.as_ref().unwrap().editor.source(),
            "\"preserved workspace\""
        );
        assert!(app
            .rebis
            .as_ref()
            .unwrap()
            .graph_lines(80, 10)
            .iter()
            .any(|line| line.contains("streamed behind config")));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn rebis_run_streams_and_finishes_while_chat_or_another_panel_is_open() {
        let mut app = App::new();
        app.open_rebis(None);
        app.rebis.as_mut().unwrap().dismiss_chaos_star();
        let request = RunRequest {
            source: "\"background agent\"".to_string(),
            input: String::new(),
            scope: RunScope::Program,
            think: None,
            chat: false,
            sudo: false,
            program_root: None,
        };
        let id = app.register_rebis_run(&request, RebisRunState::Running);
        app.rebis.as_mut().unwrap().begin_run(RunScope::Program);

        let child = Command::new("sh").arg("-c").arg("exit 0").spawn().unwrap();
        let (tx, rx) = mpsc::channel();
        app.job = Some(Job {
            child: Arc::new(Mutex::new(child)),
            rx,
            label: "Rebis background test".to_string(),
            rebis_run_id: Some(id),
            run_chat_id: None,
            owns_process_group: false,
            inbox: None,
        });
        app.job_start = Some(Instant::now());

        app.handle_rebis_action(WorkspaceAction::Suspend);
        assert!(app.rebis.is_none());
        assert!(app.job.is_some());
        tx.send(Msg::Line("agent   streamed in chat".to_string()))
            .unwrap();
        app.pump();
        assert!(app.job.is_some());
        assert_eq!(app.rebis_runs[0].output, vec!["agent   streamed in chat"]);
        assert!(app
            .suspended_rebis
            .as_ref()
            .unwrap()
            .graph_lines(200, 20)
            .iter()
            .any(|line| line.contains("streamed in chat")));

        // `/runs` is local in chat: it restores the workspace immediately
        // without queueing behind or interrupting the running subprocess.
        assert!(is_local_command("/runs"));
        app.dispatch("/runs");
        assert!(app.rebis.is_some());
        assert!(app.job.is_some());
        assert!(app.rebis.as_ref().unwrap().graph_focus);
        assert_eq!(app.rebis_run_choice, 0);

        app.rebis.as_mut().unwrap().command = "mandala".to_string();
        let action = app.rebis.as_mut().unwrap().execute_kaos_command();
        app.handle_rebis_action(action);
        tx.send(Msg::Line("agent   streamed behind mandala".to_string()))
            .unwrap();
        app.pump();
        assert_eq!(
            app.rebis_runs[0].output,
            vec![
                "agent   streamed in chat",
                "agent   streamed behind mandala"
            ]
        );
        assert_eq!(
            app.rebis.as_ref().unwrap().visualization,
            Visualization::Mandala
        );

        tx.send(Msg::Done(0)).unwrap();
        app.pump();
        assert!(app.job.is_none());
        assert_eq!(app.rebis_runs[0].state, RebisRunState::Complete);
    }

    #[test]
    fn p_suspends_and_resumes_the_selected_run_subprocess() {
        // The process state character, via `ps`, which exists on every unix.
        //
        // This read `/proc/<pid>/stat`, which does not exist on macOS — so the
        // one test covering pause and resume silently failed on the machine where
        // pause was being developed and only ever passed in CI. A test that
        // cannot run where the feature is used is not covering it.
        fn proc_state(pid: u32) -> Option<char> {
            let output = Command::new("ps")
                .arg("-o")
                .arg("state=")
                .arg("-p")
                .arg(pid.to_string())
                .output()
                .ok()?;
            String::from_utf8_lossy(&output.stdout)
                .trim()
                .chars()
                .next()
        }
        fn await_proc_state(pid: u32, stopped: bool) -> Option<char> {
            let deadline = Instant::now() + Duration::from_secs(1);
            loop {
                let state = proc_state(pid);
                if state.is_some() && (state == Some('T')) == stopped {
                    return state;
                }
                if Instant::now() >= deadline {
                    return state;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        }

        let mut app = App::new();
        let request = RunRequest {
            source: "\"long agent\"".to_string(),
            input: String::new(),
            scope: RunScope::Program,
            think: None,
            chat: false,
            sudo: false,
            program_root: None,
        };
        let id = app.register_rebis_run(&request, RebisRunState::Running);
        let child = Command::new("sleep").arg("30").spawn().unwrap();
        let pid = child.id();
        let (_tx, rx) = mpsc::channel();
        app.job = Some(Job {
            child: Arc::new(Mutex::new(child)),
            rx,
            label: "pause test".to_string(),
            rebis_run_id: Some(id),
            run_chat_id: None,
            owns_process_group: false,
            inbox: None,
        });
        app.rebis_run_choice = 0;

        // `p` suspends: the run is flagged paused and the process actually stops.
        assert!(app.toggle_pause_selected_rebis_run());
        assert!(app.rebis_runs[0].paused);
        assert_eq!(
            await_proc_state(pid, true),
            Some('T'),
            "the subprocess should be stopped"
        );
        assert_eq!(rebis_run_timer(&app.rebis_runs[0]), "PAUSED");

        // `p` again resumes: the flag clears and the process leaves the stopped state.
        assert!(app.toggle_pause_selected_rebis_run());
        assert!(!app.rebis_runs[0].paused);
        assert!(
            await_proc_state(pid, false).is_some_and(|state| state != 'T'),
            "the subprocess should be running"
        );

        // A run with no live subprocess cannot be paused.
        app.job = None;
        assert!(!app.toggle_pause_selected_rebis_run());

        // Clean up the sleeper.
        let _ = Command::new("kill").arg(pid.to_string()).status();
    }

    #[test]
    fn sigil_chat_rewrites_a_paused_run_without_deleting_its_checkpoint() {
        let mut app = App::new();
        app.open_rebis(None);
        let request = RunRequest {
            source: "(-> \"old\" \"report\")".to_string(),
            input: "retained record".to_string(),
            scope: RunScope::Program,
            think: None,
            chat: false,
            sudo: false,
            program_root: None,
        };
        let id = app.register_rebis_run(&request, RebisRunState::Running);
        let checkpoint = super::resume_tests::unique_checkpoint("saved");
        app.rebis_runs[0].checkpoint_path = checkpoint.clone();
        std::fs::write(&checkpoint, "checkpoint sentinel").unwrap();
        let child = Command::new("sleep").arg("30").spawn().unwrap();
        app.job = Some(Job {
            child: Arc::new(Mutex::new(child)),
            rx: mpsc::channel().1,
            label: "sigil chat rewrite test".to_string(),
            rebis_run_id: Some(id),
            run_chat_id: None,
            owns_process_group: false,
            inbox: None,
        });

        app.handle_rebis_action(WorkspaceAction::OpenSigilChat);
        assert_eq!(app.rebis.as_ref().unwrap().sigil_chat_run_id(), Some(id));
        assert!(app.pause_run_for_sigil_chat(id));
        app.rewrite_rebis_run_source(id, "(-> \"old\" \"revised report\")");
        app.retire_rebis_child_for_rewrite(id);

        assert!(app.job.is_none());
        assert_eq!(
            app.rebis_runs[0].request.source,
            "(-> \"old\" \"revised report\")"
        );
        assert_eq!(app.rebis_runs[0].request.input, "retained record");
        assert!(app.rebis_runs[0].paused);
        assert_eq!(
            std::fs::read_to_string(&checkpoint).unwrap(),
            "checkpoint sentinel"
        );
        let _ = std::fs::remove_file(checkpoint);
    }

    #[test]
    fn completed_god_turn_merges_only_valid_unchanged_base_source() {
        let mut app = App::new();
        app.open_rebis(None);
        let base = "(-> \"inspect\" \"old report\")";
        let revised = "(-> \"inspect\" \"revised report\")";
        {
            let workspace = app.rebis.as_mut().unwrap();
            workspace.dismiss_chaos_star();
            workspace.editor.replace(base.to_string());
            workspace.refresh();
        }
        let request = RunRequest {
            source: base.to_string(),
            input: "evidence stays".to_string(),
            scope: RunScope::Program,
            think: None,
            chat: false,
            sudo: false,
            program_root: None,
        };
        let id = app.register_rebis_run(&request, RebisRunState::Running);
        let bridge_dir =
            std::env::temp_dir().join(format!("kaos-sigil-chat-merge-test-{}", std::process::id()));
        std::fs::create_dir_all(&bridge_dir).unwrap();
        std::fs::write(bridge_dir.join("sigil.rebis"), revised).unwrap();
        let (job, _tx) = test_job("exit 0", None);

        app.finish_sigil_chat_turn(
            SigilChatJob {
                job,
                base_source: base.to_string(),
                bridge_dir: bridge_dir.clone(),
                run_id: Some(id),
                resume_after: false,
                step: SigilChatStep::Act {
                    instruction: "test-only: revise the source directly".to_string(),
                },
                message: "test-only turn".to_string(),
            },
            0,
        );

        assert_eq!(app.rebis.as_ref().unwrap().editor.source(), revised);
        assert_eq!(app.rebis_runs[0].request.source, revised);
        assert_eq!(app.rebis_runs[0].request.input, "evidence stays");
        assert!(app
            .rebis
            .as_ref()
            .unwrap()
            .sigil_chat_lines()
            .iter()
            .any(|line| line.contains("valid source revision applied")));
        let _ = std::fs::remove_dir_all(bridge_dir);
    }

    #[test]
    fn parse_sigil_chat_plan_reads_both_decisions_and_rejects_the_rest() {
        assert_eq!(
            parse_sigil_chat_plan("NO_CHANGE: the record already answers that").unwrap(),
            SigilChatPlanDecision::NoChange("the record already answers that".to_string())
        );
        assert_eq!(
            parse_sigil_chat_plan("CHANGE: add a triage stage before the summary").unwrap(),
            SigilChatPlanDecision::Change("add a triage stage before the summary".to_string())
        );
        // Blank lines before the real content are skipped, not treated as
        // the decision itself.
        assert_eq!(
            parse_sigil_chat_plan("\n\nNO_CHANGE: fine as written").unwrap(),
            SigilChatPlanDecision::NoChange("fine as written".to_string())
        );
        assert!(parse_sigil_chat_plan("").is_err());
        assert!(parse_sigil_chat_plan("CHANGE:").is_err());
        assert!(parse_sigil_chat_plan("MAYBE: not a real decision").is_err());
    }

    #[test]
    fn the_act_task_carries_the_instruction_verbatim_and_nothing_about_planning() {
        let task = sigil_chat_act_task("rename the classify macro to triage");
        assert!(task.contains("rename the classify macro to triage"));
        // Plan's own vocabulary — deciding, plan.txt — has no place in a task
        // that only ever executes an already-made decision.
        assert!(!task.contains("PLANNER"));
        assert!(!task.contains("plan.txt"));
    }

    #[test]
    fn the_plan_task_never_carries_action_vocabulary_only_a_prohibition() {
        let task = sigil_chat_plan_task("USER: is the parser still slow?");
        // A call that only ever decides has no business being told HOW to
        // act — the smallness of the call depends on it not carrying
        // instructions it has no use for. It may still say "don't touch
        // this file yourself" (Plan does, deliberately), but the actual
        // action vocabulary (the control verbs Act's own task teaches)
        // belongs to the step that might use it.
        assert!(!task.contains("PAUSE ID"));
        assert!(!task.contains("RESUME ID"));
        assert!(!task.contains("APPLY_DIRECTIVE ID"));
    }

    /// A `NO_CHANGE` decision answers directly: no Act subagent is ever
    /// launched, `sigil.rebis` is never touched, and the turn ends there —
    /// the cheapest possible path, and the common one.
    #[test]
    fn a_no_change_decision_answers_directly_and_launches_no_act_step() {
        let mut app = App::new();
        app.open_rebis(None);
        let base = "(-> \"inspect\" \"report\")".to_string();
        {
            let workspace = app.rebis.as_mut().unwrap();
            workspace.dismiss_chaos_star();
            workspace.editor.replace(base.clone());
            workspace.refresh();
        }
        let bridge_dir = std::env::temp_dir().join(format!(
            "kaos-sigil-chat-plan-no-change-test-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&bridge_dir).unwrap();
        std::fs::write(
            bridge_dir.join(SIGIL_CHAT_PLAN_FILE),
            "NO_CHANGE: the source already does that",
        )
        .unwrap();
        let (job, _tx) = test_job("exit 0", None);

        app.finish_sigil_chat_plan(
            SigilChatJob {
                job,
                base_source: base.clone(),
                bridge_dir: bridge_dir.clone(),
                run_id: None,
                resume_after: false,
                step: SigilChatStep::Plan,
                message: "does this already do that?".to_string(),
            },
            0,
        );

        assert!(
            app.sigil_chat_job.is_none(),
            "no Act step should follow a NO_CHANGE decision"
        );
        assert_eq!(app.rebis.as_ref().unwrap().editor.source(), base);
        assert!(app
            .rebis
            .as_ref()
            .unwrap()
            .sigil_chat_lines()
            .iter()
            .any(|line| line.contains("the source already does that")));
        let _ = std::fs::remove_dir_all(bridge_dir);
    }

    /// A `CHANGE` decision launches exactly one Act subagent, carrying the
    /// instruction forward — not the whole plan brief, and not a repeat of
    /// what Plan itself already read.
    #[test]
    fn a_change_decision_launches_one_act_step_carrying_the_instruction() {
        let mut app = App::new();
        app.open_rebis(None);
        let base = "(-> \"inspect\" \"report\")".to_string();
        {
            let workspace = app.rebis.as_mut().unwrap();
            workspace.dismiss_chaos_star();
            workspace.editor.replace(base.clone());
            workspace.refresh();
        }
        let bridge_dir = std::env::temp_dir().join(format!(
            "kaos-sigil-chat-plan-change-test-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&bridge_dir).unwrap();
        std::fs::write(bridge_dir.join("sigil.rebis"), &base).unwrap();
        std::fs::write(
            bridge_dir.join(SIGIL_CHAT_PLAN_FILE),
            "CHANGE: add a severity stage before the report",
        )
        .unwrap();
        let (job, _tx) = test_job("exit 0", None);

        app.finish_sigil_chat_plan(
            SigilChatJob {
                job,
                base_source: base.clone(),
                bridge_dir: bridge_dir.clone(),
                run_id: None,
                resume_after: false,
                step: SigilChatStep::Plan,
                message: "add a severity check".to_string(),
            },
            0,
        );

        match app.sigil_chat_job.as_ref().map(|turn| &turn.step) {
            Some(SigilChatStep::Act { instruction }) => {
                assert_eq!(instruction, "add a severity stage before the report");
            }
            other => panic!("expected an Act step to follow the CHANGE decision, got {other:?}"),
        }
        assert!(app
            .rebis
            .as_ref()
            .unwrap()
            .sigil_chat_lines()
            .iter()
            .any(|line| line.contains("add a severity stage before the report")));
        // The Act subagent this test launched is a real spawned process (a
        // stand-in, since this test binary is not the real `kaos` CLI) —
        // drop it explicitly so nothing outlives the test.
        app.sigil_chat_job = None;
        let _ = std::fs::remove_dir_all(bridge_dir);
    }

    #[test]
    fn child_pause_marker_keeps_the_rebis_job_live_and_resumable() {
        let mut app = App::new();
        app.open_rebis(None);
        app.rebis.as_mut().unwrap().dismiss_chaos_star();
        let request = RunRequest {
            source: "\"slow model\"".to_string(),
            input: String::new(),
            scope: RunScope::Program,
            think: None,
            chat: false,
            sudo: false,
            program_root: None,
        };
        let id = app.register_rebis_run(&request, RebisRunState::Running);
        let child = Command::new("sleep").arg("30").spawn().unwrap();
        let pid = child.id();
        let (tx, rx) = mpsc::channel();
        app.job = Some(Job {
            child: Arc::new(Mutex::new(child)),
            rx,
            label: "automatic pause test".to_string(),
            rebis_run_id: Some(id),
            run_chat_id: None,
            owns_process_group: false,
            inbox: None,
        });
        app.job_start = Some(Instant::now());

        tx.send(Msg::Line(format!(
            "{}model turn timed out after 30s",
            crate::pause::PAUSED_MARKER
        )))
        .unwrap();
        app.pump();

        let run = &app.rebis_runs[0];
        assert!(app.job.is_some(), "a pause must retain the live child");
        assert!(run.paused);
        assert_eq!(run.state, RebisRunState::Running);
        assert_eq!(
            run.pause_reason.as_deref(),
            Some("model turn timed out after 30s")
        );
        assert!(run.output.iter().any(|line| line.contains("p resumes")));
        assert!(run
            .output
            .iter()
            .all(|line| !line.contains(crate::pause::PAUSED_MARKER)));

        assert!(app.toggle_pause_selected_rebis_run());
        assert!(!app.rebis_runs[0].paused);
        assert!(app.job.is_some());
        let _ = Command::new("kill").arg(pid.to_string()).status();
    }

    #[test]
    fn p_relaunches_a_vanished_child_from_its_prompt_checkpoint() {
        let mut app = App::new();
        app.open_rebis(None);
        app.rebis.as_mut().unwrap().dismiss_chaos_star();
        let request = RunRequest {
            source: "\"first\" \"failed prompt\"".to_string(),
            input: "original record".to_string(),
            scope: RunScope::Program,
            think: None,
            chat: false,
            sudo: false,
            program_root: None,
        };
        let id = app.register_rebis_run(&request, RebisRunState::Running);

        // The subprocess is already gone. A non-success status must preserve a
        // resumable run instead of creating a terminal failure state.
        app.finish_rebis_subprocess(Some(id), 9, false);
        assert!(app.rebis_runs[0].paused);
        assert_eq!(app.rebis_runs[0].state, RebisRunState::Running);
        assert!(
            app.has_active_jobs(),
            "the paused serial run keeps its lane"
        );
        assert!(app.job.is_none());

        // Under test current_exe is the test harness, but the production launch
        // path and retained argv/stdin/checkpoint wiring are the same. The job
        // remains owned until pump observes its status.
        assert!(app.toggle_pause_selected_rebis_run());
        assert!(!app.rebis_runs[0].paused);
        assert_eq!(app.rebis_runs[0].request, request);
        assert!(app.job.is_some(), "p must launch the replacement child");
        assert!(app.rebis_runs[0]
            .output
            .iter()
            .any(|line| line.contains("completed prompts replay locally")));

        app.cancel_all_work("test cleanup");
    }

    #[test]
    fn parallel_rebis_jobs_finish_or_pause_independently() {
        let mut app = App::new();
        app.open_rebis(None);
        app.rebis.as_mut().unwrap().dismiss_chaos_star();
        let left = RunRequest {
            source: "\"inspect parser\"".to_string(),
            input: String::new(),
            scope: RunScope::Program,
            think: None,
            chat: false,
            sudo: false,
            program_root: None,
        };
        let right = RunRequest {
            source: "\"inspect runtime\"".to_string(),
            input: String::new(),
            scope: RunScope::Block,
            think: None,
            chat: false,
            sudo: false,
            program_root: None,
        };
        let left_id = app.register_rebis_run_with_mode(&left, RebisRunState::Running, true);
        let right_id = app.register_rebis_run_with_mode(&right, RebisRunState::Running, true);
        let (left_job, left_tx) = test_job("exit 0", Some(left_id));
        let (right_job, right_tx) = test_job("exit 0", Some(right_id));
        app.parallel_jobs.extend([left_job, right_job]);

        left_tx
            .send(Msg::Line(
                "\u{1e}FOLD_OPEN\u{1f}Rebis agent 1 · parser".to_string(),
            ))
            .unwrap();
        right_tx
            .send(Msg::Line(
                "\u{1e}FOLD_OPEN\u{1f}Rebis agent 1 · runtime".to_string(),
            ))
            .unwrap();
        left_tx
            .send(Msg::Line("model    parser result".to_string()))
            .unwrap();
        right_tx
            .send(Msg::Line("model    runtime result".to_string()))
            .unwrap();
        left_tx.send(Msg::Done(0)).unwrap();
        right_tx.send(Msg::Done(7)).unwrap();

        app.pump();

        assert!(app.parallel_jobs.is_empty());
        let left = app.rebis_runs.iter().find(|run| run.id == left_id).unwrap();
        let right = app
            .rebis_runs
            .iter()
            .find(|run| run.id == right_id)
            .unwrap();
        assert_eq!(left.state, RebisRunState::Complete);
        assert_eq!(right.state, RebisRunState::Running);
        assert!(right.paused);
        assert!(right
            .pause_reason
            .as_deref()
            .is_some_and(|reason| reason.contains("unexpectedly (7)")));
        assert!(left.parallel && right.parallel);
        assert!(left
            .output
            .iter()
            .any(|line| line.contains("parser result")));
        assert!(!left
            .output
            .iter()
            .any(|line| line.contains("runtime result")));
        assert!(right
            .output
            .iter()
            .any(|line| line.contains("runtime result")));
        assert!(!right
            .output
            .iter()
            .any(|line| line.contains("parser result")));

        let rows = rebis_run_tree_rows(&app.rebis_run_views());
        assert!(rows.iter().any(|row| matches!(
            row,
            RebisRunTreeRow::Section { run, title, .. }
                if *run == 0 && title.contains("parser")
        )));
        assert!(rows.iter().any(|row| matches!(
            row,
            RebisRunTreeRow::Section { run, title, .. }
                if *run == 1 && title.contains("runtime")
        )));
    }

    /// Typing `/think` has to reveal the ladder, not two of its six rungs.
    ///
    /// `Think::from_command` accepted `low|medium|high|max` long before the
    /// completion table mentioned them, so the levels worked and nobody could
    /// find them — and the middle of that ladder is the useful part, because
    /// reasoning and the answer share one budget.
    /// A chat run has to LEAVE the workspace.
    ///
    /// The turns land in the main transcript and the workspace covers it, so a
    /// run started as a chat from inside the editor put its questions somewhere
    /// the person had not been sent — which reads exactly like the chat never
    /// opened. Suspended, not discarded: the buffer is one keystroke back.
    #[test]
    fn a_chat_run_steps_out_of_the_workspace() {
        let mut app = App::new();
        app.open_rebis(None);
        app.rebis.as_mut().unwrap().dismiss_chaos_star();
        assert!(app.rebis.is_some(), "the workspace is open to begin with");

        app.submit_rebis_run(
            RunRequest {
                source: "\"work\"".to_string(),
                input: String::new(),
                scope: RunScope::Program,
                think: None,
                chat: true,
                sudo: false,
                program_root: None,
            },
            false,
        );
        assert!(app.rebis.is_none(), "a chat run leaves the workspace");
        assert!(
            app.suspended_rebis.is_some(),
            "and suspends it rather than throwing the buffer away"
        );
    }

    /// `genesis` is a starting point, not a hidden feature.
    ///
    /// It seeds the buffer with ORDINARY REBIS — one call into std — so a
    /// reader can see what it is, edit it before running, and keep what it
    /// produced. And it runs as a chat, because every step of it is a question:
    /// what to build, what is wrong with the draft, whether to run it.
    #[test]
    fn genesis_seeds_the_buffer_and_runs_as_a_chat() {
        assert!(
            App::GENESIS_SOURCE.contains("std/genesis")
                && App::GENESIS_SOURCE.contains("std-genesis"),
            "the seed is one call into std: {}",
            App::GENESIS_SOURCE
        );
        assert!(
            rebis_lang::parse(App::GENESIS_SOURCE).is_ok(),
            "and it is a program, not a template"
        );
        // Offered in both command tables, so it is reachable from chat and from
        // the workspace rather than only from whichever one was remembered.
        for table in [main_completions("/genesis"), rebis_completions("/genesis")] {
            assert!(
                table.iter().any(|spec| spec.display == "genesis"),
                "genesis is not offered: {table:?}"
            );
        }
    }

    #[test]
    fn think_completions_offer_every_level() {
        let offered: Vec<String> = main_completions("/think")
            .into_iter()
            .map(|spec| spec.display.to_string())
            .collect();
        for level in ["off", "on", "low", "medium", "high", "max"] {
            assert!(
                offered.iter().any(|shown| shown.contains(level)),
                "/think never offers {level}: {offered:?}"
            );
        }
        // And each one is a level the handler actually accepts.
        for level in ["off", "on", "low", "medium", "high", "max"] {
            assert!(
                kaos_core::think::Think::from_command(level, kaos_core::think::Think::Off)
                    .is_some(),
                "{level} is offered but not accepted"
            );
        }
    }

    /// A paused or cancelled run is what `p` is FOR, whatever its state says.
    ///
    /// The guard read `state != Running` and stopped there, so two runs could
    /// never be woken: a checkpoint restored from disk, which arrives paused
    /// and not running while the panel says "/runs then p resumes", and a run
    /// that failed while stopped — which is precisely the one someone reaches
    /// for the button to rescue. `kaos-visual` already carried this exemption;
    /// only the terminal was missing it.
    #[test]
    fn p_resumes_a_cancelled_run_from_its_existing_checkpoint() {
        let mut app = App::new();
        app.open_rebis(None);
        app.rebis.as_mut().unwrap().dismiss_chaos_star();
        let request = RunRequest {
            source: "\"work\"".to_string(),
            input: String::new(),
            scope: RunScope::Program,
            think: None,
            chat: false,
            sudo: false,
            program_root: None,
        };
        let id = app.register_rebis_run_with_mode(&request, RebisRunState::Running, false);
        let checkpoint = std::env::temp_dir().join(format!(
            "kaos-resume-cancelled-{}-{id}.checkpoint",
            std::process::id()
        ));
        if let Some(run) = app.rebis_runs.iter_mut().find(|run| run.id == id) {
            run.checkpoint_path = checkpoint.clone();
            run.paused = false;
            run.state = RebisRunState::Cancelled;
        }
        std::fs::write(&checkpoint, "KAOS_REBIS_PROMPTS_V1\n").unwrap();
        app.rebis_run_choice = 0;
        assert!(app.toggle_pause_selected_rebis_run());
        let message = app
            .rebis
            .as_ref()
            .map(|w| w.message.clone())
            .unwrap_or_default();
        assert_ne!(
            message, "only a running run can be paused",
            "the guard refused the one run the button exists to rescue"
        );
        assert_eq!(app.rebis_runs[0].state, RebisRunState::Running);
        assert!(
            app.job_for_run(id).is_some(),
            "resume did not relaunch the run"
        );
        app.cancel_all_work("test cleanup");
        let _ = std::fs::remove_file(checkpoint);
    }

    #[test]
    fn serial_rebis_run_still_queues_behind_parallel_work() {
        let mut app = App::new();
        app.open_rebis(None);
        app.rebis.as_mut().unwrap().dismiss_chaos_star();
        let active = RunRequest {
            source: "\"active parallel\"".to_string(),
            input: String::new(),
            scope: RunScope::Program,
            think: None,
            chat: false,
            sudo: false,
            program_root: None,
        };
        let active_id = app.register_rebis_run_with_mode(&active, RebisRunState::Running, true);
        let (job, _tx) = test_job("sleep 30", Some(active_id));
        app.parallel_jobs.push(job);

        app.handle_rebis_action(WorkspaceAction::Run(RunRequest {
            source: "\"serial follower\"".to_string(),
            input: String::new(),
            scope: RunScope::Block,
            think: None,
            chat: false,
            sudo: false,
            program_root: None,
        }));

        assert_eq!(app.parallel_jobs.len(), 1);
        assert_eq!(app.queue.len(), 1);
        assert_eq!(app.rebis_runs.len(), 2);
        assert_eq!(app.rebis_runs[1].state, RebisRunState::Queued);
        app.quit_from_ctrl_c();
        assert!(app.parallel_jobs.is_empty());
        assert!(app.queue.is_empty());
        assert_eq!(app.rebis_runs[0].state, RebisRunState::Cancelled);
    }

    #[test]
    fn parallel_chaos_runs_queue_only_their_authority_prompts() {
        let mut app = App::new();
        app.chaos_mode = true;
        app.open_rebis(None);
        app.rebis.as_mut().unwrap().dismiss_chaos_star();
        for prompt in ["first", "second"] {
            app.handle_rebis_action(WorkspaceAction::RunParallel(RunRequest {
                source: format!("\"{prompt}\""),
                input: String::new(),
                scope: RunScope::Program,
                chat: false,
                sudo: false,
                think: None,
                program_root: None,
            }));
        }

        assert!(app.parallel_jobs.is_empty());
        assert_eq!(app.rebis_runs[0].state, RebisRunState::AwaitingPermission);
        assert_eq!(app.rebis_runs[1].state, RebisRunState::Queued);
        assert_eq!(app.parallel_gate_queue.len(), 1);
        assert!(app.rebis_runs.iter().all(|run| run.parallel));

        app.deny_rebis_authority();
        assert_eq!(app.rebis_runs[0].state, RebisRunState::Cancelled);
        assert_eq!(app.rebis_runs[1].state, RebisRunState::AwaitingPermission);
        assert!(app.parallel_gate_queue.is_empty());
        app.deny_rebis_authority();
        assert!(app.pending_rebis.is_none());
        assert!(app
            .rebis_runs
            .iter()
            .all(|run| run.state == RebisRunState::Cancelled));
    }

    /// A cell the terminal's mark inked: braille with at least one dot.
    #[test]
    fn entry_renders_only_the_mark_then_reveals_an_empty_editor() {
        let mut workspace = RebisWorkspace::open(PathBuf::from("."), None).unwrap();
        let backend = ratatui::backend::TestBackend::new(120, 30);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();

        terminal
            .draw(|frame| {
                render_rebis_source(&mut workspace, frame, frame.area());
            })
            .unwrap();

        let screen = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();
        assert!(!screen.contains("std/reflexion"));
        // The pane shows the wordmark before the first interaction.
        assert!(screen.contains("Kaos"), "the mark is drawn: {screen:?}");

        workspace.dismiss_chaos_star();
        terminal
            .draw(|frame| {
                render_rebis_source(&mut workspace, frame, frame.area());
            })
            .unwrap();
        let revealed = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();
        assert!(!revealed.contains("Kaos"), "the mark is gone: {revealed:?}");
        assert!(!revealed.contains("std/reflexion"));
        assert_eq!(workspace.editor.source(), "");
    }

    #[test]
    fn initial_rebis_frame_keeps_the_mark_in_the_left_editor_pane() {
        let mut app = App::new();
        app.open_rebis(None);
        let backend = ratatui::backend::TestBackend::new(120, 30);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();

        terminal.draw(|frame| app.draw(frame)).unwrap();

        let screen = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();
        assert!(screen.contains("REBIS"));
        assert!(screen.contains("SOURCE"));
        assert!(screen.contains("SIGILS"));
        assert!(!screen.contains("std/reflexion"));

        // The wordmark is drawn in the left source pane, left of the side panel.
        let panel_x = app.rebis.as_ref().unwrap().panel_inner.unwrap().0;
        let width = 120u16;
        let cells = terminal.backend().buffer().content();
        let symbols: Vec<&str> = cells.iter().map(ratatui::buffer::Cell::symbol).collect();
        let mark_at = symbols
            .windows(4)
            .position(|w| w == ["K", "a", "o", "s"])
            .expect("the wordmark is drawn");
        let mark_x = mark_at as u16 % width;
        assert!(mark_x < panel_x, "the mark escaped the left editor pane");
    }

    #[test]
    fn rebis_top_bar_lists_every_symbol_and_operators_share_one_color() {
        let mut app = App::new();
        app.open_rebis(None);
        app.rebis.as_mut().unwrap().dismiss_chaos_star();
        // Leave room for the working-directory control beside the legend.
        let backend = ratatui::backend::TestBackend::new(240, 24);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let screen = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();
        let expected_legend = kaos_workspace::rebis_workspace::REBIS_SYMBOLS.join(" ");
        assert!(screen.contains(&expected_legend), "{screen}");

        let operator_style = rebis_operator_style();
        for highlight in [
            Highlight::Forward,
            Highlight::Mediate,
            Highlight::Import,
            Highlight::Invert,
            Highlight::Model,
            Highlight::Backflow,
            Highlight::Parenthesis,
        ] {
            assert_eq!(rebis_highlight_style(highlight), operator_style);
        }
    }

    #[test]
    fn code_is_ink_with_bold_operators_and_invalid_source_uses_red() {
        // The same scheme the visual editor pins: the two frontends must not
        // colour the same program differently.
        assert_eq!(rebis_highlight_style(Highlight::Atom).fg, Some(C_SYMBOL()));
        assert_eq!(rebis_operator_style().fg, Some(C_SECONDARY()));
        assert_eq!(rebis_highlight_style(Highlight::Prompt).fg, Some(C_BONE()));
        assert_eq!(
            rebis_highlight_style(Highlight::Invalid).fg,
            Some(C_DANGER())
        );
        assert!(rebis_operator_style().add_modifier.contains(Modifier::BOLD));
    }

    #[test]
    fn retained_streams_use_green_ink_and_red_by_meaning() {
        assert_eq!(stream_tone("complete    ✓ done"), Some(C_DONE()));
        assert_eq!(
            stream_tone("event       prompt started"),
            Some(C_SECONDARY())
        );
        assert_eq!(
            stream_tone("failed      provider unavailable"),
            Some(C_DANGER())
        );
        assert_eq!(
            stream_tone("model       failed · provider unavailable"),
            Some(C_DANGER())
        );
        assert_eq!(stream_tone("ordinary model prose"), None);
    }

    #[test]
    fn rebis_programs_and_blocks_queue_as_immutable_snapshots() {
        let mut app = App::new();
        app.open_rebis(None);
        let workspace = app.rebis.as_mut().unwrap();
        workspace.dismiss_chaos_star();
        workspace.begin_run(RunScope::Program);
        workspace.push_run_output("active trace stays visible");
        // A held authority decision stands in for any active/pending working;
        // both prevent another subprocess from starting immediately.
        app.pending = Some(vec!["code".to_string()]);

        app.handle_rebis_action(WorkspaceAction::Run(RunRequest {
            source: "\"captured program\"".to_string(),
            input: "program record".to_string(),
            scope: rebis_workspace::RunScope::Program,
            think: None,
            chat: false,
            sudo: false,
            program_root: None,
        }));
        app.queue
            .push(QueuedWork::Line("queued chat remains".to_string()));
        app.handle_rebis_action(WorkspaceAction::Run(RunRequest {
            source: "\"captured block\"".to_string(),
            input: "block record".to_string(),
            scope: rebis_workspace::RunScope::Block,
            think: None,
            chat: false,
            sudo: false,
            program_root: None,
        }));

        assert_eq!(app.queue.len(), 3);
        let QueuedWork::Rebis {
            request: program, ..
        } = &app.queue[0]
        else {
            panic!("program should be queued as Rebis work")
        };
        let QueuedWork::Rebis { request: block, .. } = &app.queue[2] else {
            panic!("block should be queued as Rebis work")
        };
        assert_eq!(program.source, "\"captured program\"");
        assert_eq!(program.input, "program record");
        assert_eq!(block.source, "\"captured block\"");
        assert_eq!(block.input, "block record");
        assert_eq!(
            app.rebis.as_ref().unwrap().graph_lines(80, 5),
            vec!["active trace stays visible"]
        );
        assert!(app.rebis.as_ref().unwrap().message.contains("3 in line"));

        // The newest queued run is selected. Queue browsing mirrors the file
        // tree, and deleting it leaves interleaved chat work untouched.
        app.rebis.as_mut().unwrap().graph_focus = true;
        app.on_rebis_key(KeyCode::Char('k'), KeyModifiers::NONE);
        assert_eq!(app.rebis_run_choice, 0);
        app.on_rebis_key(KeyCode::Char('j'), KeyModifiers::NONE);
        assert_eq!(app.rebis_run_choice, 1);
        app.on_rebis_key(KeyCode::Delete, KeyModifiers::NONE);
        confirm_action(&mut app);
        assert_eq!(app.queue.len(), 2);
        assert!(
            matches!(&app.queue[0], QueuedWork::Rebis { request, .. } if request.scope == RunScope::Program)
        );
        assert!(matches!(&app.queue[1], QueuedWork::Line(line) if line == "queued chat remains"));
        assert!(app
            .rebis
            .as_ref()
            .unwrap()
            .message
            .contains("block removed"));

        app.on_rebis_key(KeyCode::Char('u'), KeyModifiers::NONE);
        confirm_action(&mut app);
        assert_eq!(app.queue.len(), 1);
        assert!(matches!(&app.queue[0], QueuedWork::Line(_)));
        assert!(app
            .rebis
            .as_ref()
            .unwrap()
            .message
            .contains("program removed"));
    }

    /// A run that is still going can be chatted about, and the chat sees what
    /// the run has produced so far.
    ///
    /// Both halves matter and they fail differently. A state gate would make
    /// the feature useless exactly when it is wanted — you ask about a run
    /// *because* it is still going. And a snapshot taken from anything but the
    /// live output would answer about the run's past, confidently, while the
    /// run had already moved on.
    #[test]
    fn a_running_run_can_be_chatted_about_and_the_chat_sees_its_live_output() {
        let mut app = App::new();
        let request = RunRequest {
            source: "\"the program\"".to_string(),
            input: String::new(),
            scope: RunScope::Program,
            think: None,
            chat: false,
            sudo: false,
            program_root: None,
        };
        let id = app.register_rebis_run_with_mode(&request, RebisRunState::Running, false);

        // What the run has streamed so far, as the poll loop would have.
        if let Some(run) = app.rebis_runs.iter_mut().find(|run| run.id == id) {
            run.output.push("model    generating turn 1".to_string());
            run.output.push("STREAMED-EVIDENCE-MARKER".to_string());
        }

        let task = app
            .run_chat_context(id, "what is it doing?")
            .expect("a running run is still chattable");
        assert!(
            task.contains("STREAMED-EVIDENCE-MARKER"),
            "the chat was not given the run's live output"
        );
        assert!(task.contains("what is it doing?"));
        // And it is told the run has not finished, so it does not answer in the
        // past tense about work still in flight.
        assert!(task.contains("RUNNING"), "the chat was not told the state");

        // More output arrives; a second question sees it. A cached snapshot
        // would still be showing the first.
        if let Some(run) = app.rebis_runs.iter_mut().find(|run| run.id == id) {
            run.output.push("LATER-EVIDENCE-MARKER".to_string());
        }
        let again = app
            .run_chat_context(id, "and now?")
            .expect("still chattable");
        assert!(
            again.contains("LATER-EVIDENCE-MARKER"),
            "the chat is reading a stale copy rather than the live run"
        );
    }

    #[test]
    fn rebis_agents_wait_for_authority_and_denial_launches_nothing() {
        let mut app = App::new();
        // This test is about the authority gate in DIRECT mode specifically,
        // not about which stance is the editor's default (chaos is, now) —
        // set explicitly rather than assumed.
        app.chaos_mode = false;
        app.open_rebis(None);
        app.rebis.as_mut().unwrap().dismiss_chaos_star();

        app.handle_rebis_action(WorkspaceAction::Run(RunRequest {
            source: "\"inspect the workspace\"".to_string(),
            input: String::new(),
            scope: RunScope::Program,
            think: None,
            chat: false,
            sudo: false,
            program_root: None,
        }));

        assert!(app.job.is_none());
        assert!(app.pending_rebis.is_some());
        assert_eq!(app.rebis_runs[0].state, RebisRunState::AwaitingPermission);
        assert!(app.rebis_runs[0].expanded);
        assert!(app.rebis_runs[0]
            .output
            .iter()
            .any(|line| line.contains("agree to these changes")));
        assert!(app.rebis.as_ref().unwrap().message.contains("y once"));

        app.on_key(KeyCode::Char('n'), KeyModifiers::NONE);
        assert!(app.job.is_none());
        assert!(app.pending_rebis.is_none());
        assert_eq!(app.rebis_runs[0].state, RebisRunState::Cancelled);
        assert!(app.rebis_runs[0]
            .output
            .iter()
            .any(|line| line.contains("permission  denied")));
        assert!(app
            .rebis
            .as_ref()
            .unwrap()
            .message
            .contains("no agent or tool was launched"));
    }

    #[test]
    fn remembered_rebis_authority_ends_with_the_current_sigil() {
        let mut app = App::new();
        let previous = app.session_id.clone();
        app.rebis_authority = true;

        app.dispatch("/new");

        assert_ne!(app.session_id, previous);
        assert!(!app.rebis_authority);
    }

    #[test]
    fn queued_runs_are_visible_in_the_right_panel_browser() {
        let mut app = App::new();
        app.open_rebis(None);
        app.rebis.as_mut().unwrap().dismiss_chaos_star();
        app.pending = Some(vec!["code".to_string()]);
        app.handle_rebis_action(WorkspaceAction::Run(RunRequest {
            source: "\"design the experiment\"".to_string(),
            input: String::new(),
            scope: RunScope::Program,
            think: None,
            chat: false,
            sudo: false,
            program_root: None,
        }));
        app.handle_rebis_action(WorkspaceAction::Run(RunRequest {
            source: "\"critique the controls\"".to_string(),
            input: String::new(),
            scope: RunScope::Block,
            think: None,
            chat: false,
            sudo: false,
            program_root: None,
        }));
        // The wait timer reads off the wall clock, so pin it: a queued row
        // shows the wait it was given, not whatever the test setup happened
        // to cost before the draw. Pin in the minutes range, where the label
        // ignores sub-second drift, and accept the neighbouring second: under
        // a loaded test runner even a full second can burn between the pin
        // and the draw, and a tenths pin only holds still for 100 ms.
        for run in &mut app.rebis_runs {
            run.queued_at = Instant::now() - Duration::from_secs(125);
        }
        // Wide enough that the minute-granular timer label leaves the run
        // preview intact after the row's width truncation.
        let backend = ratatui::backend::TestBackend::new(140, 30);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();

        terminal.draw(|frame| app.draw(frame)).unwrap();

        let screen = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();
        assert!(screen.contains("RUNS"));
        assert!(screen.contains("QUEUED"));
        assert!(screen.contains("2m 05s") || screen.contains("2m 06s"));
        assert!(screen.contains("PROGRAM"));
        assert!(screen.contains("design the experiment"));
        assert!(screen.contains("BLOCK"));

        // Rows are mouse-selectable just like entries in the sigil tree.
        let (x, y, width, height) = app.rebis.as_ref().unwrap().panel_inner.unwrap();
        let views = app.rebis_run_views();
        let rows = rebis_run_tree_rows(&views);
        let (area, start, _) = rebis_run_browser_layout(
            Rect::new(x, y, width, height),
            rows.len(),
            app.rebis_run_top,
        )
        .unwrap();
        app.on_rebis_click(area.x + 2, area.y + 1, (120, 30));
        let expected = match rows[start] {
            RebisRunTreeRow::Header(run)
            | RebisRunTreeRow::Section { run, .. }
            | RebisRunTreeRow::Output { run, .. } => run,
        };
        assert_eq!(app.rebis_run_choice, expected);
    }

    #[test]
    fn run_timer_tracks_waiting_and_freezes_the_execution_duration() {
        let mut app = App::new();
        let request = RunRequest {
            source: "\"timed run\"".to_string(),
            input: String::new(),
            scope: RunScope::Program,
            think: None,
            chat: false,
            sudo: false,
            program_root: None,
        };
        let id = app.register_rebis_run(&request, RebisRunState::Queued);
        let run = app.rebis_runs.iter_mut().find(|run| run.id == id).unwrap();
        // Asserted immediately, before the clock can tick past the tenths
        // window: the exact format is what this unit test pins, the browser
        // test's looser check is what survives scheduling.
        run.queued_at = Instant::now() - Duration::from_millis(2_500);
        assert!(rebis_run_timer(run).starts_with("WAIT 2.5s"));

        run.state = RebisRunState::Running;
        run.started_at = Some(Instant::now() - Duration::from_secs(65));
        assert_eq!(rebis_run_timer(run), "TIME 1m 05s");

        run.paused_total = Duration::from_secs(5);
        assert_eq!(rebis_run_timer(run), "TIME 1m 00s");

        finish_rebis_run_clock(run);
        run.state = RebisRunState::Complete;
        let frozen = rebis_run_timer(run);
        assert_eq!(frozen, "TIME 1m 00s");
        assert!(run.elapsed.is_some());
    }

    #[test]
    fn completed_runs_remain_expandable_until_removed() {
        let mut app = App::new();
        app.open_rebis(None);
        let workspace = app.rebis.as_mut().unwrap();
        workspace.dismiss_chaos_star();
        workspace.runs_visible = true;
        workspace.graph_focus = true;
        let request = RunRequest {
            source: "(std/reflexion reflect \"kept\")".to_string(),
            input: String::new(),
            scope: RunScope::Program,
            think: None,
            chat: false,
            sudo: false,
            program_root: None,
        };
        let id = app.register_rebis_run(&request, RebisRunState::Running);
        let run = app.rebis_runs.iter_mut().find(|run| run.id == id).unwrap();
        run.state = RebisRunState::Complete;
        run.expanded = false;
        run.output = vec!["first streamed line".to_string(), "final value".to_string()].into();

        app.on_rebis_key(KeyCode::Tab, KeyModifiers::NONE);
        assert!(app.rebis_runs[0].expanded);
        assert!(rebis_run_tree_rows(&app.rebis_run_views())
            .iter()
            .any(|row| matches!(row, RebisRunTreeRow::Output { text, .. } if text == "first streamed line")));

        app.on_rebis_key(KeyCode::Delete, KeyModifiers::NONE);
        confirm_action(&mut app);
        assert!(app.rebis_runs.is_empty());
        assert!(app
            .rebis
            .as_ref()
            .unwrap()
            .message
            .contains("removed from run history"));
    }

    #[test]
    fn expanded_runs_group_chat_equivalent_activity_by_agent_and_step() {
        let request = RunRequest {
            source: "(\"inspect\" \"repair\")".to_string(),
            input: String::new(),
            scope: RunScope::Program,
            think: None,
            chat: false,
            sudo: false,
            program_root: None,
        };
        let mut app = App::new();
        app.open_rebis(None);
        {
            let workspace = app.rebis.as_mut().unwrap();
            workspace.dismiss_chaos_star();
            workspace.begin_run(RunScope::Program);
        }
        let id = app.register_rebis_run(&request, RebisRunState::Complete);
        let run = app.rebis_runs.iter_mut().find(|run| run.id == id).unwrap();
        run.expanded = true;
        run.output = vec![
            "event    module std/reflexion loaded · 3 definition(s)".to_string(),
            "\u{1e}FOLD_OPEN\u{1f}Rebis agent 1 · inspect".to_string(),
            "model    generating turn 1".to_string(),
            "\u{1e}FOLD_OPEN\u{1f}model turn 1 · complete response".to_string(),
            "model    I will inspect the parser first.".to_string(),
            "\u{1e}FOLD_CLOSE".to_string(),
            "   1 ± edit src/parser.rs".to_string(),
            "     ☽ I will inspect the parser first.".to_string(),
            "\u{1e}FOLD_OPEN\u{1f}⋯ step 1 in full — edit src/parser.rs".to_string(),
            "  the exact change:".to_string(),
            "    - old".to_string(),
            "    + new".to_string(),
            "\u{1e}FOLD_CLOSE".to_string(),
            "   2 $ cargo test".to_string(),
            "     ☽ runs that command in the project and reads what it prints".to_string(),
            "model    parser repaired and verified".to_string(),
            "\u{1e}FOLD_CLOSE".to_string(),
        ]
        .into();

        let rows = rebis_run_tree_rows(&app.rebis_run_views());
        assert!(rows.iter().any(|row| matches!(
            row,
            RebisRunTreeRow::Section { depth: 0, title, .. }
                if title == "Rebis agent 1 · inspect"
        )));
        assert!(rows.iter().any(|row| matches!(
            row,
            RebisRunTreeRow::Section { depth: 1, title, .. }
                if title.contains("step 1 in full")
        )));
        let event = rows.iter().position(
            |row| matches!(row, RebisRunTreeRow::Output { text, .. } if text.contains("module std/reflexion")),
        ).unwrap();
        let agent = rows
            .iter()
            .position(|row| matches!(row, RebisRunTreeRow::Section { depth: 0, .. }))
            .unwrap();
        let model = rows.iter().position(
            |row| matches!(row, RebisRunTreeRow::Section { title, .. } if title.starts_with("model turn 1")),
        ).unwrap();
        let step = rows.iter().position(
            |row| matches!(row, RebisRunTreeRow::Section { title, .. } if title.contains("step 1 in full")),
        ).unwrap();
        assert!(event < agent && agent < model && model < step);
        for expected in [
            "I will inspect",
            "edit src/parser.rs",
            "cargo test",
            "parser repaired and verified",
        ] {
            assert!(rows.iter().any(
                |row| matches!(row, RebisRunTreeRow::Output { text, .. } if text.contains(expected))
            ));
        }

        let backend = ratatui::backend::TestBackend::new(120, 30);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let screen = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();
        assert!(screen.contains("◆ AGENT"));
        assert!(screen.contains("◇ MODEL"));
        assert!(screen.contains("◇ STEP"));
        assert!(!screen.contains("FOLD_OPEN"));
    }

    #[test]
    fn runs_command_returns_from_mandala_to_the_active_agent() {
        let mut app = App::new();
        app.open_rebis(None);
        app.rebis.as_mut().unwrap().dismiss_chaos_star();
        let completed = RunRequest {
            source: "\"finished\"".to_string(),
            input: String::new(),
            scope: RunScope::Program,
            think: None,
            chat: false,
            sudo: false,
            program_root: None,
        };
        let active = RunRequest {
            source: "\"active agent\"".to_string(),
            input: String::new(),
            scope: RunScope::Block,
            think: None,
            chat: false,
            sudo: false,
            program_root: None,
        };
        app.register_rebis_run(&completed, RebisRunState::Complete);
        app.register_rebis_run(&active, RebisRunState::Running);
        {
            let workspace = app.rebis.as_mut().unwrap();
            workspace.visualization = Visualization::Mandala;
            workspace.panel_visible = false;
            workspace.graph_focus = false;
            workspace.command = "runs".to_string();
        }

        let action = app.rebis.as_mut().unwrap().execute_kaos_command();
        app.handle_rebis_action(action);

        assert_eq!(app.rebis_run_choice, 1);
        assert!(app.rebis.as_ref().unwrap().panel_visible);
        assert!(app.rebis.as_ref().unwrap().runs_visible);
        assert!(app.rebis.as_ref().unwrap().graph_focus);
        assert!(app.rebis.as_ref().unwrap().message.contains("running"));
    }

    #[test]
    fn expanded_run_output_wraps_without_losing_the_right_hand_side() {
        let mut app = App::new();
        app.open_rebis(None);
        app.rebis.as_mut().unwrap().dismiss_chaos_star();
        app.rebis.as_mut().unwrap().runs_visible = true;
        app.rebis.as_mut().unwrap().graph_focus = true;
        let request = RunRequest {
            source: "\"wide output\"".to_string(),
            input: String::new(),
            scope: RunScope::Program,
            think: None,
            chat: false,
            sudo: false,
            program_root: None,
        };
        let id = app.register_rebis_run(&request, RebisRunState::Complete);
        let output = format!("BEGIN-{}-END-UNTRUNCATED", "x".repeat(160));
        let run = app.rebis_runs.iter_mut().find(|run| run.id == id).unwrap();
        run.expanded = true;
        run.output = vec![output.clone()].into();
        let backend = ratatui::backend::TestBackend::new(100, 30);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();

        terminal.draw(|frame| app.draw(frame)).unwrap();
        let first_view = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();
        assert!(first_view.contains("BEGIN-"));
        assert!(first_view.contains("-END"));
        assert!(first_view.contains("-UNTRUNCATED"));

        let wrapped = rebis_run_display_rows(&app.rebis_run_views(), 44);
        let reconstructed = wrapped
            .iter()
            .filter_map(|row| match row {
                RebisRunTreeRow::Output { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect::<String>();
        assert_eq!(reconstructed, output);
    }

    #[test]
    fn long_agent_heading_wraps_without_losing_prompt_text() {
        let mut app = App::new();
        app.open_rebis(None);
        app.rebis.as_mut().unwrap().dismiss_chaos_star();
        let request = RunRequest {
            source: "\"long agent prompt\"".to_string(),
            input: String::new(),
            scope: RunScope::Program,
            think: None,
            chat: false,
            sudo: false,
            program_root: None,
        };
        let id = app.register_rebis_run(&request, RebisRunState::Complete);
        let title = "Rebis agent 1 · Design a falsifiable ritual whose complete instruction must remain visible";
        let run = app.rebis_runs.iter_mut().find(|run| run.id == id).unwrap();
        run.expanded = true;
        run.output = vec![format!("\u{1e}FOLD_OPEN\u{1f}{title}")].into();

        let rows = rebis_run_display_rows(&app.rebis_run_views(), 34);
        let chunks = rows
            .iter()
            .filter_map(|row| match row {
                RebisRunTreeRow::Section { title, .. } => Some(title.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert!(chunks.len() > 1);
        assert_eq!(chunks.concat(), title);
    }

    #[test]
    fn wrapped_model_heading_remains_a_model_tree_node() {
        let mut app = App::new();
        app.open_rebis(None);
        app.rebis.as_mut().unwrap().dismiss_chaos_star();
        let request = RunRequest {
            source: "\"model reply\"".to_string(),
            input: String::new(),
            scope: RunScope::Program,
            think: None,
            chat: false,
            sudo: false,
            program_root: None,
        };
        let id = app.register_rebis_run(&request, RebisRunState::Complete);
        let title = "model turn 123 · complete response that wraps across several narrow rows";
        let run = app.rebis_runs.iter_mut().find(|run| run.id == id).unwrap();
        run.expanded = true;
        run.output = vec![format!("\u{1e}FOLD_OPEN\u{1f}{title}")].into();

        let rows = rebis_run_display_rows(&app.rebis_run_views(), 32);
        let model_chunks = rows
            .iter()
            .filter(|row| {
                matches!(
                    row,
                    RebisRunTreeRow::Section {
                        kind: RebisRunSectionKind::Model,
                        ..
                    }
                )
            })
            .count();
        assert!(model_chunks > 1);
    }

    #[test]
    fn shifted_arrows_jump_to_log_ends_while_plain_arrows_scroll_run_output() {
        let mut app = App::new();
        app.open_rebis(None);
        {
            let workspace = app.rebis.as_mut().unwrap();
            workspace.dismiss_chaos_star();
            workspace.runs_visible = true;
            workspace.graph_focus = true;
        }
        let request = RunRequest {
            source: "\"long output\"".to_string(),
            input: String::new(),
            scope: RunScope::Program,
            think: None,
            chat: false,
            sudo: false,
            program_root: None,
        };
        let id = app.register_rebis_run(&request, RebisRunState::Complete);
        let run = app.rebis_runs.iter_mut().find(|run| run.id == id).unwrap();
        run.expanded = true;
        run.output = (0..60)
            .map(|index| format!("retained output line {index:02}"))
            .collect();
        let backend = ratatui::backend::TestBackend::new(100, 20);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let max_top = app.rebis_run_max_top();
        assert!(max_top > 10);
        assert!(app.rebis.as_ref().unwrap().graph_focus);

        app.on_rebis_key(KeyCode::Down, KeyModifiers::NONE);
        assert_eq!(app.rebis_run_top, 1);
        app.on_rebis_key(KeyCode::Down, KeyModifiers::SHIFT);
        assert_eq!(app.rebis_run_top, max_top);
        assert_eq!(app.rebis_run_choice, 0);
        app.on_rebis_key(KeyCode::Up, KeyModifiers::NONE);
        assert_eq!(app.rebis_run_top, max_top - 1);
        app.on_rebis_key(KeyCode::Up, KeyModifiers::SHIFT);
        assert_eq!(app.rebis_run_top, 0);
        assert_eq!(app.rebis_run_choice, 0);
        app.on_rebis_key(KeyCode::Down, KeyModifiers::SHIFT);
        assert_eq!(app.rebis_run_top, max_top);
        app.on_rebis_key(KeyCode::Home, KeyModifiers::NONE);
        assert_eq!(app.rebis_run_top, 0);
        app.on_rebis_key(KeyCode::PageDown, KeyModifiers::NONE);
        assert_eq!(app.rebis_run_top, 10);
        app.on_rebis_key(KeyCode::End, KeyModifiers::NONE);
        assert_eq!(app.rebis_run_top, max_top);

        terminal.draw(|frame| app.draw(frame)).unwrap();
        let final_view = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();
        assert!(final_view.contains("retained output line 59"));

        app.on_rebis_key(KeyCode::Home, KeyModifiers::NONE);
        assert_eq!(app.rebis_run_top, 0);
    }

    #[test]
    fn active_run_must_be_cancelled_before_it_can_be_removed() {
        let mut app = App::new();
        app.open_rebis(None);
        app.rebis.as_mut().unwrap().dismiss_chaos_star();
        app.rebis.as_mut().unwrap().runs_visible = true;
        app.rebis.as_mut().unwrap().graph_focus = true;
        let request = RunRequest {
            source: "\"still working\"".to_string(),
            input: String::new(),
            scope: RunScope::Program,
            think: None,
            chat: false,
            sudo: false,
            program_root: None,
        };
        app.register_rebis_run(&request, RebisRunState::Running);

        app.on_rebis_key(KeyCode::Delete, KeyModifiers::NONE);

        assert_eq!(app.rebis_runs.len(), 1);
        assert_eq!(app.rebis_runs[0].state, RebisRunState::Running);
        assert!(app
            .rebis
            .as_ref()
            .unwrap()
            .message
            .contains("active run cannot be removed"));
    }

    /// A focused run browser holding one long, expanded run.
    fn app_browsing_a_long_run() -> (App, u64, RunRequest) {
        let mut app = App::new();
        app.open_rebis(None);
        {
            let workspace = app.rebis.as_mut().unwrap();
            workspace.dismiss_chaos_star();
            workspace.vim_enabled = true;
            workspace.mode = RebisMode::Normal;
            workspace.begin_run(RunScope::Program);
        }
        let request = RunRequest {
            source: "\"working\"".to_string(),
            input: String::new(),
            scope: RunScope::Program,
            think: None,
            chat: false,
            sudo: false,
            program_root: None,
        };
        let id = app.register_rebis_run(&request, RebisRunState::Running);
        let run = app.rebis_runs.iter_mut().find(|run| run.id == id).unwrap();
        run.expanded = true;
        run.output = (0..40).map(|index| format!("line {index}")).collect();
        assert!(app.rebis_run_max_top() > 1, "the run must be scrollable");
        (app, id, request)
    }

    #[test]
    fn a_runs_announced_graph_opens_over_the_app_and_q_returns() {
        let dir = std::env::temp_dir().join(format!(
            "kaos-tui-graph-{}-{}",
            std::process::id(),
            kaos_core::run_graph::now_ms()
        ));
        let path = dir.join("run.graph");
        let writer = kaos_core::run_graph::Writer::create(&path).unwrap();
        writer.emit(&kaos_core::run_graph::Event::Run {
            pid: 0,
            program: "graph-fixture.rebis".into(),
            config: String::new(),
            parallel: true,
            limit: 4,
            model: "sim".into(),
        });
        writer.emit(&kaos_core::run_graph::Event::Call {
            scope: "root".into(),
            call: 0,
            seq: 1,
            replay: false,
            prompt: "Scout the market".into(),
        });
        let (mut app, id, _) = app_browsing_a_long_run();
        app.retain_rebis_stream(Some(id), &format!("graph {}", path.display()), true);
        let run = app.rebis_runs.iter().find(|run| run.id == id).unwrap();
        assert_eq!(run.graph.as_deref(), Some(path.as_path()));

        app.on_key(KeyCode::Char('G'), KeyModifiers::SHIFT);
        assert!(
            app.run_graph_view.is_some(),
            "G opens the selected run's graph"
        );
        let backend = ratatui::backend::TestBackend::new(100, 30);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let screen: String = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect();
        assert!(screen.contains("RUN GRAPH"), "{screen}");
        assert!(screen.contains("graph-fixture.rebis"), "{screen}");
        assert!(screen.contains("root · Scout"), "{screen}");
        assert!(screen.contains("FIRING"), "{screen}");
        // Keys belong to the view while it is open; q hands them back.
        app.on_key(KeyCode::Char('j'), KeyModifiers::NONE);
        assert!(app.run_graph_view.is_some());
        app.on_key(KeyCode::Char('q'), KeyModifiers::NONE);
        assert!(app.run_graph_view.is_none());

        // `/watch PATH` opens any graph, and is local.
        assert!(is_local_command("/watch"));
        app.dispatch(&format!("/watch {}", path.display()));
        assert!(app.run_graph_view.is_some());
        app.on_key(KeyCode::Esc, KeyModifiers::NONE);
        assert!(app.run_graph_view.is_none());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn arrows_scroll_the_run_browser_while_a_run_is_working() {
        let (mut app, _, _) = app_browsing_a_long_run();
        app.on_key(KeyCode::Down, KeyModifiers::NONE);
        assert_eq!(app.rebis_run_top, 1, "Down scrolls the run browser");
        app.on_key(KeyCode::Up, KeyModifiers::NONE);
        assert_eq!(app.rebis_run_top, 0, "Up scrolls back");
    }

    #[test]
    fn arrows_still_scroll_the_run_browser_while_authority_is_pending() {
        // The authority question is asked inside the run browser, over the very
        // text being authorised. Swallowing every key but y/a/n left the reader
        // unable to scroll to what they were being asked to approve.
        let (mut app, id, request) = app_browsing_a_long_run();
        app.pending_rebis = Some(PendingRebisRun {
            id,
            request,
            parallel: false,
        });

        app.on_key(KeyCode::Down, KeyModifiers::NONE);
        assert_eq!(
            app.rebis_run_top, 1,
            "Down scrolls while the question stands"
        );
        app.on_key(KeyCode::End, KeyModifiers::NONE);
        assert_eq!(
            app.rebis_run_top,
            app.rebis_run_max_top(),
            "End reaches the tail"
        );
        app.on_key(KeyCode::Home, KeyModifiers::NONE);
        assert_eq!(app.rebis_run_top, 0, "Home returns to the head");

        // Scrolling is not an answer: the question must still be standing.
        assert!(app.pending_rebis.is_some(), "scrolling must not answer");

        app.on_key(KeyCode::Char('n'), KeyModifiers::NONE);
        assert!(app.pending_rebis.is_none(), "n still denies");
    }

    #[test]
    fn ctrl_w_moves_between_source_and_mandala_windows() {
        let mut app = App::new();
        app.open_rebis(None);
        app.rebis.as_mut().unwrap().vim_enabled = true;
        app.rebis.as_mut().unwrap().mode = RebisMode::Normal;
        app.rebis.as_mut().unwrap().dismiss_chaos_star();
        app.on_rebis_key(KeyCode::Char('w'), KeyModifiers::CONTROL);
        app.on_rebis_key(KeyCode::Char('l'), KeyModifiers::NONE);
        assert!(app.rebis.as_ref().unwrap().graph_focus);
        app.on_rebis_key(KeyCode::Char('w'), KeyModifiers::CONTROL);
        app.on_rebis_key(KeyCode::Char('h'), KeyModifiers::NONE);
        assert!(!app.rebis.as_ref().unwrap().graph_focus);
    }

    #[test]
    fn direct_editing_is_default_and_vim_can_be_enabled_by_command() {
        let mut app = App::new();
        app.open_rebis(None);
        assert!(app.rebis.as_ref().unwrap().chaos_star_visible());
        {
            let workspace = app.rebis.as_mut().unwrap();
            workspace.vim_enabled = false;
            workspace.mode = RebisMode::Insert;
        }
        app.on_rebis_key(KeyCode::Char('x'), KeyModifiers::NONE);
        assert!(!app.rebis.as_ref().unwrap().chaos_star_visible());
        assert!(!app.rebis.as_ref().unwrap().editor.source().starts_with('x'));
        // The dismissing interaction is consumed; the next one edits normally.
        app.on_rebis_key(KeyCode::Char('x'), KeyModifiers::NONE);
        assert!(app.rebis.as_ref().unwrap().editor.source().starts_with('x'));
        app.rebis.as_mut().unwrap().command = "vim on".to_string();
        app.rebis.as_mut().unwrap().execute_kaos_command();
        assert!(app.rebis.as_ref().unwrap().vim_enabled);
        assert_eq!(app.rebis.as_ref().unwrap().mode, RebisMode::Normal);
        app.rebis.as_mut().unwrap().command = "vim toggle".to_string();
        app.rebis.as_mut().unwrap().execute_kaos_command();
        assert!(!app.rebis.as_ref().unwrap().vim_enabled);
        assert_eq!(app.rebis.as_ref().unwrap().mode, RebisMode::Insert);
    }

    #[test]
    fn vim_cw_changes_a_word_and_undo_restores_the_whole_change() {
        let mut app = App::new();
        app.open_rebis(None);
        let workspace = app.rebis.as_mut().unwrap();
        workspace.dismiss_chaos_star();
        workspace.vim_enabled = true;
        workspace.mode = RebisMode::Normal;
        workspace.editor = rebis_workspace::Editor::new("alpha beta");

        app.on_rebis_key(KeyCode::Char('c'), KeyModifiers::NONE);
        app.on_rebis_key(KeyCode::Char('w'), KeyModifiers::NONE);
        assert_eq!(app.rebis.as_ref().unwrap().mode, RebisMode::Insert);
        for character in "omega".chars() {
            app.on_rebis_key(KeyCode::Char(character), KeyModifiers::NONE);
        }
        app.on_rebis_key(KeyCode::Esc, KeyModifiers::NONE);
        assert_eq!(app.rebis.as_ref().unwrap().editor.source(), "omega beta");
        assert_eq!(app.rebis.as_ref().unwrap().editor.cursor(), 4);

        app.on_rebis_key(KeyCode::Char('u'), KeyModifiers::NONE);
        assert_eq!(app.rebis.as_ref().unwrap().editor.source(), "alpha beta");
    }

    #[test]
    fn vim_insert_entry_and_escape_follow_normal_mode_boundaries() {
        let mut app = App::new();
        app.open_rebis(None);
        {
            let workspace = app.rebis.as_mut().unwrap();
            workspace.dismiss_chaos_star();
            workspace.vim_enabled = true;
            workspace.mode = RebisMode::Normal;
            workspace.editor = rebis_workspace::Editor::new("  alpha\n\nbeta");
        }

        app.on_rebis_key(KeyCode::Char('I'), KeyModifiers::SHIFT);
        assert_eq!(app.rebis.as_ref().unwrap().editor.row_col(), (0, 2));
        app.on_rebis_key(KeyCode::Char('X'), KeyModifiers::SHIFT);
        app.on_rebis_key(KeyCode::Esc, KeyModifiers::NONE);
        assert_eq!(app.rebis.as_ref().unwrap().mode, RebisMode::Normal);
        assert!(!app.quit);
        assert_eq!(
            app.rebis.as_ref().unwrap().editor.source(),
            "  Xalpha\n\nbeta"
        );

        // `a` on an empty line inserts before its newline instead of crossing
        // into the following line.
        {
            let workspace = app.rebis.as_mut().unwrap();
            workspace.editor = rebis_workspace::Editor::new("\nbeta");
            workspace.mode = RebisMode::Normal;
        }
        app.on_rebis_key(KeyCode::Char('a'), KeyModifiers::NONE);
        app.on_rebis_key(KeyCode::Char('X'), KeyModifiers::SHIFT);
        app.on_rebis_key(KeyCode::Esc, KeyModifiers::NONE);
        assert_eq!(app.rebis.as_ref().unwrap().editor.source(), "X\nbeta");
    }

    #[test]
    fn first_command_shortcut_only_dismisses_the_editor_star() {
        let mut app = App::new();
        app.open_rebis(None);
        app.rebis.as_mut().unwrap().vim_enabled = false;
        app.rebis.as_mut().unwrap().mode = RebisMode::Insert;

        app.on_rebis_key(KeyCode::Char('/'), KeyModifiers::CONTROL);

        // The entry veil consumes commands too: the first shortcut only
        // dismisses the star and leaves both source and mode untouched.
        assert!(!app.rebis.as_ref().unwrap().chaos_star_visible());
        assert_eq!(app.rebis.as_ref().unwrap().mode, RebisMode::Insert);
        // Legacy terminals send the Ctrl-/ unit-separator byte, which
        // Crossterm normalizes to Ctrl-7.
        app.on_rebis_key(KeyCode::Char('7'), KeyModifiers::CONTROL);
        assert_eq!(app.rebis.as_ref().unwrap().mode, RebisMode::KaosCommand);
        assert_eq!(app.rebis.as_ref().unwrap().editor.source(), "");
    }

    #[test]
    fn bare_slash_is_source_text_in_the_rebis_editor() {
        let mut app = App::new();
        app.open_rebis(None);
        app.rebis.as_mut().unwrap().vim_enabled = false;
        app.rebis.as_mut().unwrap().mode = RebisMode::Insert;
        app.rebis.as_mut().unwrap().dismiss_chaos_star();

        app.on_rebis_key(KeyCode::Char('/'), KeyModifiers::NONE);

        assert_eq!(app.rebis.as_ref().unwrap().mode, RebisMode::Insert);
        assert!(app.rebis.as_ref().unwrap().editor.source().starts_with('/'));
    }

    #[test]
    fn paste_and_vim_interaction_dismiss_the_editor_star() {
        let mut pasted = App::new();
        pasted.open_rebis(None);
        pasted.rebis.as_mut().unwrap().vim_enabled = false;
        pasted.rebis.as_mut().unwrap().mode = RebisMode::Insert;
        pasted.on_paste("\"consumed\"");
        // The first paste only lifts the star; none of its text is inserted.
        assert!(!pasted.rebis.as_ref().unwrap().chaos_star_visible());
        assert!(!pasted
            .rebis
            .as_ref()
            .unwrap()
            .editor
            .source()
            .contains("consumed"));
        pasted.on_paste("\"pasted\"");
        let source = pasted.rebis.as_ref().unwrap().editor.source();
        assert_eq!(source, "\"pasted\"");

        let mut vim = App::new();
        vim.open_rebis(None);
        vim.rebis.as_mut().unwrap().vim_enabled = true;
        vim.rebis.as_mut().unwrap().mode = RebisMode::Normal;
        vim.on_rebis_key(KeyCode::Char('i'), KeyModifiers::NONE);
        // The first i lifts the star without also entering Insert.
        assert!(!vim.rebis.as_ref().unwrap().chaos_star_visible());
        assert_eq!(vim.rebis.as_ref().unwrap().mode, RebisMode::Normal);
        vim.on_rebis_key(KeyCode::Char('i'), KeyModifiers::NONE);
        assert_eq!(vim.rebis.as_ref().unwrap().mode, RebisMode::Insert);
        assert_eq!(vim.rebis.as_ref().unwrap().editor.source(), "");
    }

    #[test]
    fn ctrl_v_inserts_command_characters_literally() {
        let mut app = App::new();
        app.open_rebis(None);
        app.rebis.as_mut().unwrap().vim_enabled = false;
        app.rebis.as_mut().unwrap().mode = RebisMode::Insert;
        app.rebis.as_mut().unwrap().dismiss_chaos_star();

        app.on_rebis_key(KeyCode::Char('v'), KeyModifiers::CONTROL);
        app.on_rebis_key(KeyCode::Char('/'), KeyModifiers::NONE);

        assert!(app.rebis.as_ref().unwrap().editor.source().starts_with('/'));
        assert_eq!(app.rebis.as_ref().unwrap().mode, RebisMode::Insert);
    }

    #[test]
    fn ctrl_v_enters_and_toggles_visual_block_mode() {
        let mut app = App::new();
        app.open_rebis(None);
        {
            let workspace = app.rebis.as_mut().unwrap();
            workspace.vim_enabled = true;
            workspace.mode = RebisMode::Normal;
            workspace.dismiss_chaos_star();
        }

        // Ctrl-V from Normal opens a rectangular block selection, distinct from
        // `v` (character-wise) and `V` (line-wise).
        app.on_rebis_key(KeyCode::Char('v'), KeyModifiers::CONTROL);
        assert_eq!(app.rebis.as_ref().unwrap().mode, RebisMode::VisualBlock);

        // A second Ctrl-V toggles the block selection back off.
        app.on_rebis_key(KeyCode::Char('v'), KeyModifiers::CONTROL);
        assert_eq!(app.rebis.as_ref().unwrap().mode, RebisMode::Normal);
    }

    fn confirm_action(app: &mut App) {
        assert!(app.confirmation.is_some(), "action must first open a modal");
        app.on_key(KeyCode::Char('y'), KeyModifiers::NONE);
    }

    #[test]
    fn ctrl_c_asks_before_quitting_when_idle() {
        for workspace in [false, true] {
            let mut app = App::new();
            if workspace {
                app.open_rebis(None);
            }
            app.on_key(KeyCode::Char('c'), KeyModifiers::CONTROL);
            assert!(!app.quit);
            assert!(app.confirm_quit);
            confirm_action(&mut app);
            assert!(app.quit);
        }

        let mut app = App::new();
        app.pending = Some(vec!["code".to_string()]);
        app.on_key(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert!(app.pending.is_some());
        confirm_action(&mut app);
        assert!(app.pending.is_none());
        assert!(!app.quit);
    }

    #[test]
    fn workspace_ctrl_c_stops_a_run_only_after_confirmation() {
        let mut app = App::new();
        app.open_rebis(None);
        app.rebis.as_mut().unwrap().dismiss_chaos_star();
        let child = Command::new("sleep").arg("30").spawn().unwrap();
        let child = Arc::new(Mutex::new(child));
        let (_tx, rx) = mpsc::channel();
        app.job = Some(Job {
            child: Arc::clone(&child),
            rx,
            label: "rebis run".to_string(),
            rebis_run_id: None,
            run_chat_id: None,
            owns_process_group: false,
            inbox: None,
        });
        app.job_start = Some(Instant::now());
        app.on_key(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert!(child.lock().unwrap().try_wait().unwrap().is_none());
        app.on_key(KeyCode::Esc, KeyModifiers::NONE);
        assert!(app.job.is_some(), "cancel must preserve the process");
        assert!(child.lock().unwrap().try_wait().unwrap().is_none());
        app.on_key(KeyCode::Char('c'), KeyModifiers::CONTROL);
        confirm_action(&mut app);
        assert!(app.job.is_none());
        assert!(!app.quit);
        assert!(!app.confirm_quit);
        child.lock().unwrap().wait().unwrap();
    }

    #[test]
    fn ctrl_c_quits_even_when_a_run_is_stranded_without_a_subprocess() {
        let mut app = App::new();
        app.open_rebis(None);
        app.rebis.as_mut().unwrap().dismiss_chaos_star();
        let request = RunRequest {
            source: "\"stranded\"".to_string(),
            input: String::new(),
            scope: RunScope::Program,
            think: None,
            chat: false,
            sudo: false,
            program_root: None,
        };
        let id = app.register_rebis_run(&request, RebisRunState::Running);
        pause_rebis_run_clock(
            app.rebis_runs.iter_mut().find(|run| run.id == id).unwrap(),
            "child launch failed",
        );
        app.on_key(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert_eq!(app.rebis_runs[0].state, RebisRunState::Running);
        confirm_action(&mut app);
        assert_eq!(app.rebis_runs[0].state, RebisRunState::Cancelled);
        assert!(!app.has_active_jobs());
        app.on_key(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert!(!app.quit);
        confirm_action(&mut app);
        assert!(app.quit);
    }

    #[test]
    fn repeated_ctrl_c_cancels_the_confirmation_without_stopping_work() {
        let mut app = App::new();
        app.queue.push(QueuedWork::Line("waiting".to_string()));
        app.on_key(KeyCode::Char('c'), KeyModifiers::CONTROL);
        app.on_key(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert!(app.confirmation.is_none());
        assert_eq!(app.queue.len(), 1);
        assert!(!app.quit);
    }

    #[test]
    fn chat_ctrl_c_preserves_a_draft_until_confirmed() {
        let mut app = App::new();
        app.input = "half-typed intent".to_string();
        app.cursor = app.input.chars().count();
        app.on_key(KeyCode::Char('c'), KeyModifiers::CONTROL);
        app.on_key(KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(
            app.input, "half-typed intent",
            "Cancel is selected by default"
        );
        app.on_key(KeyCode::Char('c'), KeyModifiers::CONTROL);
        confirm_action(&mut app);
        assert!(app.input.is_empty());
        assert_eq!(app.cursor, 0);
        assert!(!app.quit);
    }

    #[test]
    fn confirmation_captures_input_and_renders_above_the_workspace() {
        let mut app = App::new();
        app.open_rebis(None);
        app.rebis.as_mut().unwrap().dismiss_chaos_star();
        app.rebis
            .as_mut()
            .unwrap()
            .editor
            .replace("retained source".to_string());
        app.handle_rebis_action(WorkspaceAction::Discard);
        let cursor = app.rebis.as_ref().unwrap().editor.cursor();
        app.on_key(KeyCode::Char('x'), KeyModifiers::NONE);
        app.on_paste("unexpected paste");
        app.handle_event(Event::Mouse(crossterm::event::MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 0,
            row: 0,
            modifiers: KeyModifiers::NONE,
        }));
        assert_eq!(
            app.rebis.as_ref().unwrap().editor.source(),
            "retained source"
        );
        assert_eq!(app.rebis.as_ref().unwrap().editor.cursor(), cursor);
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
        terminal.draw(|f| app.draw(f)).unwrap();
        let rendered: String = terminal
            .backend()
            .buffer()
            .content
            .iter()
            .map(|cell| cell.symbol())
            .collect();
        assert!(rendered.contains("Discard workspace?"));
        assert!(rendered.contains("[ Cancel ]"));
        app.on_key(KeyCode::Esc, KeyModifiers::NONE);
        assert!(app.rebis.is_some());
        app.handle_rebis_action(WorkspaceAction::Discard);
        app.on_key(KeyCode::Tab, KeyModifiers::NONE);
        app.on_key(KeyCode::Enter, KeyModifiers::NONE);
        assert!(app.rebis.is_none());
    }

    #[test]
    fn chat_ctrl_c_cancels_work_without_discarding_the_draft() {
        let mut app = App::new();
        app.queue.push(QueuedWork::Line("queued work".to_string()));
        app.input = "next draft".to_string();
        app.cursor = app.input.chars().count();
        app.on_key(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert_eq!(app.queue.len(), 1);
        confirm_action(&mut app);
        assert!(app.queue.is_empty());
        assert_eq!(app.input, "next draft");
        assert!(!app.quit);
        assert!(!app.confirm_quit);
    }

    #[test]
    fn all_terminal_exit_shortcuts_require_confirmation() {
        for key in [
            (KeyCode::Esc, KeyModifiers::NONE),
            (KeyCode::Char('d'), KeyModifiers::CONTROL),
        ] {
            let mut app = App::new();
            app.on_key(key.0, key.1);
            assert!(!app.quit);
            confirm_action(&mut app);
            assert!(app.quit);
        }
        for command in ["/quit", "/q", "/exit"] {
            let mut app = App::new();
            app.dispatch(command);
            assert!(!app.quit);
            confirm_action(&mut app);
            assert!(app.quit);
        }
    }

    #[test]
    fn stopping_a_chat_turn_keeps_what_the_model_had_done() {
        // Interrupting steers the model; it does not undo it. The stopped turn
        // keeps its work and says it was stopped, so the conversation never
        // holds a question with nothing under it.
        let mut app = App::new();
        app.session
            .push(crate::sessions::Role::User, "explain this");
        let child = Command::new("sh").arg("-c").arg("exit 0").spawn().unwrap();
        let (_tx, rx) = mpsc::channel();
        app.job = Some(Job {
            child: Arc::new(Mutex::new(child)),
            rx,
            label: "chat turn".to_string(),
            rebis_run_id: None,
            run_chat_id: None,
            owns_process_group: false,
            inbox: None,
        });
        app.session_reply = "\u{1e}FOLD_OPEN\u{1f}model turn 1\nmodel    reading the file\n\u{1e}FOLD_CLOSE\nchat    final answer\nIt parses the header first.".to_string();

        app.cancel_all_work("^C");

        let last = app.session.turns.last().expect("the turn is recorded");
        assert_eq!(last.role, crate::sessions::Role::Model);
        assert!(
            last.text.contains("It parses the header first."),
            "what it said survives: {:?}",
            last.text
        );
        assert!(last.text.contains("stopped by ^C"), "and says it stopped");
        assert!(
            last.trace.contains("reading the file"),
            "its work trace survives too"
        );
    }

    #[test]
    fn stopping_work_that_is_not_a_chat_turn_writes_no_message() {
        // ^C also stops Rebis runs and tears the app down on quit. Neither is
        // an unanswered question, so neither may leave a message behind.
        let mut app = App::new();
        let child = Command::new("sh").arg("-c").arg("exit 0").spawn().unwrap();
        let (_tx, rx) = mpsc::channel();
        app.job = Some(Job {
            child: Arc::new(Mutex::new(child)),
            rx,
            label: "a rebis run".to_string(),
            rebis_run_id: None,
            run_chat_id: None,
            owns_process_group: false,
            inbox: None,
        });
        app.cancel_all_work("^C");
        assert!(
            app.session.turns.is_empty(),
            "no conversation was waiting on an answer"
        );
    }

    #[test]
    fn mouse_wheel_target_tracks_the_rebis_pane_under_pointer() {
        let mut workspace = RebisWorkspace::open(PathBuf::from("."), None).unwrap();
        assert!(!mouse_over_rebis_graph(&workspace, 20, 10, (100, 30)));
        assert!(mouse_over_rebis_graph(&workspace, 80, 10, (100, 30)));
        assert!(!mouse_over_rebis_graph(&workspace, 20, 5, (70, 30)));
        assert!(mouse_over_rebis_graph(&workspace, 20, 24, (70, 30)));

        // Once drawn, exact pane geometry wins over percentage estimates and
        // includes the panel border without stealing the adjacent source row.
        workspace.panel_inner = Some((1, 18, 68, 9));
        assert!(!mouse_over_rebis_graph(&workspace, 20, 16, (70, 30)));
        assert!(mouse_over_rebis_graph(&workspace, 20, 17, (70, 30)));
    }

    #[test]
    fn mouse_wheel_scroll_persists_away_from_the_source_cursor_and_is_bounded() {
        let mut app = App::new();
        app.open_rebis(None);
        {
            let workspace = app.rebis.as_mut().unwrap();
            workspace.dismiss_chaos_star();
            workspace.editor = rebis_workspace::Editor::new(
                (0..80)
                    .map(|line| format!("line {line:02}"))
                    .collect::<Vec<_>>()
                    .join("\n"),
            );
            workspace.refresh();
        }
        let backend = ratatui::backend::TestBackend::new(120, 24);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let source = app
            .text_panes
            .iter()
            .find(|pane| pane.kind == TextPaneKind::RebisSource)
            .unwrap()
            .clone();
        let column = source.area.x + 1;
        let row = source.area.y + 1;

        app.on_mouse_scroll(1, column, row, KeyModifiers::NONE, (120, 24));
        assert_eq!(app.rebis.as_ref().unwrap().view_top, 3);
        terminal.draw(|frame| app.draw(frame)).unwrap();
        assert_eq!(
            app.rebis.as_ref().unwrap().view_top,
            3,
            "drawing must not snap a manually scrolled viewport back to the cursor"
        );

        app.on_mouse_scroll(100, column, row, KeyModifiers::NONE, (120, 24));
        let top = app.rebis.as_ref().unwrap().view_top;
        app.on_mouse_scroll(1, column, row, KeyModifiers::NONE, (120, 24));
        assert_eq!(app.rebis.as_ref().unwrap().view_top, top);
        app.on_mouse_scroll(-1, column, row, KeyModifiers::NONE, (120, 24));
        assert_eq!(app.rebis.as_ref().unwrap().view_top, top - 3);
    }

    #[test]
    fn mouse_wheel_scrolls_the_drawn_run_pane_in_both_directions() {
        let mut app = App::new();
        app.open_rebis(None);
        app.rebis.as_mut().unwrap().dismiss_chaos_star();
        let request = RunRequest {
            source: "\"wheel output\"".to_string(),
            input: String::new(),
            scope: RunScope::Program,
            think: None,
            chat: false,
            sudo: false,
            program_root: None,
        };
        let id = app.register_rebis_run(&request, RebisRunState::Complete);
        let run = app.rebis_runs.iter_mut().find(|run| run.id == id).unwrap();
        run.expanded = true;
        run.output = (0..60).map(|line| format!("log {line:02}")).collect();
        {
            let workspace = app.rebis.as_mut().unwrap();
            workspace.runs_visible = true;
            workspace.graph_focus = true;
        }
        let backend = ratatui::backend::TestBackend::new(120, 24);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let panel = app
            .text_panes
            .iter()
            .find(|pane| pane.kind == TextPaneKind::RebisPanel)
            .unwrap()
            .clone();
        let column = panel.area.x + 1;
        let row = panel.area.y + 1;

        app.on_mouse_scroll(1, column, row, KeyModifiers::NONE, (120, 24));
        assert_eq!(app.rebis_run_top, 3);
        app.on_mouse_scroll(-1, column, row, KeyModifiers::NONE, (120, 24));
        assert_eq!(app.rebis_run_top, 0);
    }

    #[test]
    fn mouse_command_toggles_capture_from_chat_and_rebis() {
        let mut app = App::new();
        assert!(app.mouse_captured, "pane-local selection is the default");
        app.dispatch("/mouse");
        assert!(!app.mouse_captured);
        app.dispatch("/mouse on");
        assert!(app.mouse_captured);
        // From the Rebis workspace the command routes through the Kaos seam
        // and the status line reports the new state.
        app.open_rebis(None);
        app.rebis.as_mut().unwrap().command = "mouse on".to_string();
        let action = app.rebis.as_mut().unwrap().execute_kaos_command();
        app.handle_rebis_action(action);
        assert!(app.mouse_captured);
        assert!(app
            .rebis
            .as_ref()
            .unwrap()
            .message
            .contains("within one pane"));
    }

    #[test]
    fn mouse_selection_is_clipped_to_the_pane_where_the_drag_began() {
        let mut app = App::new();
        app.text_panes = vec![
            TextPane {
                kind: TextPaneKind::RebisSource,
                area: Rect::new(0, 0, 5, 2),
                content_left: 0,
                rows: ["left1", "left2"]
                    .into_iter()
                    .map(|line| line.chars().map(|ch| ch.to_string()).collect())
                    .collect(),
            },
            TextPane {
                kind: TextPaneKind::RebisPanel,
                area: Rect::new(5, 0, 5, 2),
                content_left: 5,
                rows: ["right", "panel"]
                    .into_iter()
                    .map(|line| line.chars().map(|ch| ch.to_string()).collect())
                    .collect(),
            },
        ];

        assert!(app.begin_pane_selection(1, 0));
        assert!(app.drag_pane_selection(99, 99));
        let (dragged, pane, text) = app.finish_pane_selection(99, 99).unwrap();

        assert!(dragged);
        assert_eq!(pane, TextPaneKind::RebisSource);
        assert_eq!(text, "eft1\nleft2");
        assert!(!text.contains("right"));
        assert_eq!(
            app.text_selection.as_ref().unwrap().head,
            Position::new(4, 1)
        );

        app.on_key(
            KeyCode::Char('c'),
            KeyModifiers::CONTROL | KeyModifiers::SHIFT,
        );
        assert!(!app.quit);
        assert!(app.activity.contains("copied 10 character(s) from source"));
        assert!(app.text_selection.is_some());
    }

    #[test]
    fn dragging_a_chat_selection_stops_following_the_live_tail() {
        let mut app = App::new();
        app.text_panes = vec![TextPane {
            kind: TextPaneKind::Chat,
            area: Rect::new(0, 0, 5, 2),
            content_left: 0,
            rows: ["alpha", "bravo"]
                .into_iter()
                .map(|line| line.chars().map(|ch| ch.to_string()).collect())
                .collect(),
        }];

        // A bare click (down then up on the same cell) must not disturb the
        // live tail — output should keep auto-scrolling.
        assert!(app.follow);
        assert!(app.begin_pane_selection(1, 0));
        app.finish_pane_selection(1, 0);
        assert!(app.follow, "a bare click must not stop following");

        // A genuine drag-selection freezes the tail so the transcript does not
        // scroll out from under the highlighted range while output streams in.
        assert!(app.begin_pane_selection(1, 0));
        assert!(app.drag_pane_selection(4, 1));
        assert!(
            !app.follow,
            "a chat drag-selection must stop following the live tail"
        );
    }

    #[test]
    fn a_long_source_line_wraps_under_itself_with_a_blank_gutter() {
        // Overflow goes UNDER rather than off the right edge, and the gutter says
        // it is still the same line: the row that starts a line is numbered, the
        // rows continuing it are blank.
        let mut app = App::new();
        app.open_rebis(None);
        let workspace = app.rebis.as_mut().unwrap();
        workspace.dismiss_chaos_star();
        workspace.editor = kaos_workspace::rebis_workspace::Editor::new(
            "(\"a prompt long enough to need more than one screen row to be read\")\nx",
        );

        let backend = ratatui::backend::TestBackend::new(46, 14);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let buffer = terminal.backend().buffer().clone();
        let row_text = |y: u16| {
            (0..46)
                .map(|x| buffer.cell((x, y)).unwrap().symbol().to_string())
                .collect::<String>()
        };
        let screen: Vec<String> = (0..14).map(row_text).collect();

        // Find the row carrying line 1, then read the rows under it.
        let first = screen
            .iter()
            .position(|line| line.contains(" 1 │("))
            .unwrap_or_else(|| panic!("no numbered first line:\n{}", screen.join("\n")));
        let under = &screen[first + 1];
        // The pane's own frame is drawn with `│` too, so the gutter is the segment
        // BETWEEN the frame and the gutter rule, and the text is what follows it.
        let gutter = |line: &str| line.split('│').nth(1).unwrap_or("").to_string();
        let body = |line: &str| line.split('│').nth(2).unwrap_or("").trim_end().to_string();
        assert!(
            under.matches('│').count() >= 2,
            "the wrapped row kept no gutter: {under:?}"
        );
        assert!(
            gutter(under).trim().is_empty(),
            "a continuation row must not be numbered: {:?}",
            gutter(under)
        );
        assert_eq!(
            gutter(&screen[first]).trim(),
            "1",
            "the row that starts the line carries its number"
        );
        assert_eq!(
            gutter(under).chars().count(),
            gutter(&screen[first]).chars().count(),
            "the blank gutter must be exactly as wide as a numbered one"
        );
        assert!(
            !body(under).trim().is_empty(),
            "nothing wrapped onto the next row: {under:?}"
        );
        let joined = format!("{}{}", body(&screen[first]), body(under));
        assert!(
            joined.contains("screen") || joined.contains("more than one"),
            "the line did not continue under itself: {joined:?}"
        );
        // And the next SOURCE line is numbered 2, however many rows line 1 took.
        assert!(
            screen.iter().any(|line| line.contains(" 2 │x")),
            "line 2 lost its number:\n{}",
            screen.join("\n")
        );
    }

    #[test]
    fn source_selection_excludes_the_line_number_gutter() {
        let mut app = App::new();
        app.text_panes = vec![TextPane {
            kind: TextPaneKind::RebisSource,
            area: Rect::new(0, 0, 9, 2),
            content_left: 4,
            rows: [" 1 │alpha", " 2 │beta "]
                .into_iter()
                .map(|line| {
                    line.chars()
                        .map(|character| character.to_string())
                        .collect()
                })
                .collect(),
        }];

        // Starting the drag on a line number is allowed, but its anchor snaps
        // to the first document column and copied text contains no gutter.
        assert!(app.begin_pane_selection(0, 0));
        assert_eq!(
            app.text_selection.as_ref().unwrap().anchor,
            Position::new(4, 0)
        );
        assert!(app.drag_pane_selection(8, 1));
        let (_, pane, text) = app.finish_pane_selection(8, 1).unwrap();

        assert_eq!(pane, TextPaneKind::RebisSource);
        assert_eq!(text, "alpha\nbeta");
        assert!(!text.contains('1'));
        assert!(!text.contains('2'));
        assert!(!text.contains('│'));
    }

    #[test]
    fn ctrl_shift_c_copies_a_rebis_selection_before_ctrl_c_can_cancel() {
        let mut app = App::new();
        app.open_rebis(None);
        app.rebis.as_mut().unwrap().dismiss_chaos_star();
        app.text_panes = vec![TextPane {
            kind: TextPaneKind::RebisSource,
            area: Rect::new(0, 0, 6, 1),
            content_left: 0,
            rows: vec!["source"
                .chars()
                .map(|character| character.to_string())
                .collect()],
        }];
        assert!(app.begin_pane_selection(0, 0));
        assert!(app.drag_pane_selection(5, 0));
        assert!(app.finish_pane_selection(5, 0).unwrap().0);

        app.on_key(
            KeyCode::Char('c'),
            KeyModifiers::CONTROL | KeyModifiers::SHIFT,
        );

        assert!(!app.quit);
        assert!(app
            .rebis
            .as_ref()
            .unwrap()
            .message
            .contains("copied 6 character(s) from source"));
        assert!(app.text_selection.is_some());
        assert!(selection_copy_shortcut(
            KeyCode::Char('c'),
            KeyModifiers::CONTROL | KeyModifiers::SHIFT
        ));
        assert!(!selection_copy_shortcut(
            KeyCode::Char('c'),
            KeyModifiers::CONTROL
        ));
    }

    #[test]
    fn plain_ctrl_c_quits_even_with_a_right_panel_selection() {
        let mut app = App::new();
        app.open_rebis(None);
        app.rebis.as_mut().unwrap().dismiss_chaos_star();
        app.text_panes = vec![TextPane {
            kind: TextPaneKind::RebisPanel,
            area: Rect::new(0, 0, 12, 1),
            content_left: 0,
            rows: vec!["run output 7"
                .chars()
                .map(|character| character.to_string())
                .collect()],
        }];
        assert!(app.begin_pane_selection(0, 0));
        assert!(app.drag_pane_selection(11, 0));
        assert!(app.finish_pane_selection(11, 0).unwrap().0);

        // ^C is not swallowed by an active pane selection: it drives the exit
        // (ask, then confirm) rather than being treated as a copy.
        app.on_key(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert!(!app.quit, "the first ^C asks before quitting");
        assert!(app.confirm_quit);
        confirm_action(&mut app);
        assert!(app.quit);
        assert!(!app.rebis.as_ref().unwrap().message.contains("copied"));
        assert!(app.text_selection.is_some());
    }

    #[test]
    fn click_focuses_the_rebis_pane_under_the_pointer() {
        let mut app = App::new();
        app.open_rebis(None);
        assert!(!app.rebis.as_ref().unwrap().graph_focus);
        app.on_rebis_click(80, 10, (100, 30));
        assert!(!app.rebis.as_ref().unwrap().graph_focus);
        app.on_rebis_click(80, 10, (100, 30));
        assert!(app.rebis.as_ref().unwrap().graph_focus);
        app.on_rebis_click(20, 10, (100, 30));
        assert!(!app.rebis.as_ref().unwrap().graph_focus);
        // With the panel hidden the whole surface is source — a click on the
        // right half must not focus a pane that is not on screen.
        app.rebis.as_mut().unwrap().panel_visible = false;
        app.on_rebis_click(80, 10, (100, 30));
        assert!(!app.rebis.as_ref().unwrap().graph_focus);
    }

    #[test]
    fn wrap_line_wraps_and_preserves_content() {
        let long = "the quick brown fox jumps over the lazy dog again and again";
        let line = Line::from(long);
        let rows = wrap_line(&line, 20);
        assert!(rows.len() > 1, "should wrap into multiple rows");
        for r in &rows {
            let w: usize = r.spans.iter().map(|s| s.content.chars().count()).sum();
            assert!(w <= 20, "row too wide: {w}");
        }
        // No characters lost (spaces at break points may shift but content survives).
        let joined: String = rows
            .iter()
            .flat_map(|r| r.spans.iter().map(|s| s.content.to_string()))
            .collect::<Vec<_>>()
            .join("");
        assert_eq!(joined.replace(' ', ""), long.replace(' ', ""));
    }

    #[test]
    fn wrap_line_short_is_untouched() {
        let line = Line::from("short");
        assert_eq!(wrap_line(&line, 40).len(), 1);
        assert_eq!(wrap_line(&line, 0).len(), 1); // unknown width → one row
    }

    #[test]
    fn multiline_chat_prompt_wraps_losslessly_and_keeps_its_tail_visible() {
        let prompt = (0..14)
            .map(|index| format!("specialist line {index:02}\n"))
            .collect::<String>()
            + "VISIBLE-TAIL";
        let mut app = App::new();
        app.on_paste(&prompt);
        assert_eq!(app.input, prompt);

        let mut cells = "❯ "
            .chars()
            .map(|character| (character, primary_bold()))
            .collect::<Vec<_>>();
        cells.extend(prompt.chars().map(|character| (character, Style::new())));
        let rows = hard_wrap(&cells, 32);
        let displayed = rows
            .iter()
            .flat_map(|line| line.spans.iter().map(|span| span.content.as_ref()))
            .collect::<String>();
        assert_eq!(
            displayed,
            format!("❯ {}", prompt.replace('\n', "")),
            "wrapping must not discard prompt characters"
        );
        assert_eq!(wrapped_cursor(&cells, cells.len(), 32), (14, 12));

        let backend = ratatui::backend::TestBackend::new(32, 10);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let screen = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();
        assert!(screen.contains("VISIBLE-TAIL"));

        app.echo_prompt(&prompt);
        let echoed = app.rendered_lines().pop().unwrap();
        let echoed_rows = wrap_line(&echoed, 32);
        let echoed_text = echoed_rows
            .iter()
            .flat_map(|line| line.spans.iter().map(|span| span.content.as_ref()))
            .collect::<String>();
        assert_eq!(echoed_text, format!("❯ {}", prompt.replace('\n', "")));
    }

    #[test]
    fn long_raw_chat_task_crosses_the_child_boundary_on_stdin() {
        // Linux commonly caps one argv element near 128 KiB. Exercise well
        // beyond that and include text `/code` would otherwise reinterpret.
        let prompt = format!(
            "BEGIN-SENTINEL\nx3 src -- cargo test --all\n{}\nEND-SENTINEL",
            "0123456789abcdef".repeat(20_000)
        );
        let args = vec![
            "code".to_string(),
            RAW_CHAT_TASK_ARG.to_string(),
            prompt.clone(),
        ];
        let transport = prepare_child_transport(args, None);

        assert_eq!(transport.args, ["code"]);
        assert!(transport.raw_chat_task);
        assert_eq!(transport.stdin.as_deref(), Some(prompt.as_str()));
        assert!(transport
            .stdin
            .as_deref()
            .unwrap()
            .ends_with("END-SENTINEL"));
        assert!(!transport.label.contains(RAW_CHAT_TASK_ARG));
    }

    #[test]
    fn durable_chat_history_round_trips_multiline_prompts() {
        let prompt = "fn main() {\n    println!(\"full prompt\");\n}";
        let encoded = serde_json::to_string(prompt).unwrap();
        let history = decode_history(&format!("{encoded}\nlegacy one-line entry\n"));

        assert_eq!(history, [prompt, "legacy one-line entry"]);
    }

    /// The model's own text previews its NEWEST lines.
    ///
    /// Everywhere else the opening lines say what a step was — right for
    /// something finished. Text still arriving is interesting at the other end,
    /// and previewing its first three lines would pin the view to what it said
    /// a minute ago and never move again, which is the complaint this answers.
    #[test]
    fn the_text_stream_shows_its_newest_lines_not_its_oldest() {
        let mut app = App::new();
        app.push_stream_line(&format!(
            "\u{1e}FOLD_OPEN\u{1f}claude \u{00b7} {}",
            kaos_core::fold::STREAM_SUFFIX
        ));
        for n in 0..10 {
            app.push_stream_line(&format!("chat    said {n}"));
        }
        app.push_stream_line("\u{1e}FOLD_CLOSE");

        let text = |line: &Line<'static>| {
            line.spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect::<String>()
        };
        let shown = app.rendered_lines();
        assert!(
            shown.iter().any(|line| text(line).contains("said 9")),
            "the newest line is what a person is waiting to see"
        );
        assert!(
            !shown.iter().any(|line| text(line).contains("said 0")),
            "and the oldest is not"
        );
        assert!(
            shown.iter().any(|line| text(line).contains("earlier")),
            "what is hidden is named as being behind, not ahead"
        );
    }

    #[test]
    fn progress_reads_the_stream_and_skips_a_quiet_interval() {
        let now = Instant::now();
        let mut progress = Progress {
            due: Some(now),
            ..Progress::default()
        };
        // The opening paragraph is asked for before anything has streamed.
        progress.poll_due(now, "sim", "fix the build");
        assert!(progress.pending.take().is_some());
        // After that, an interval with nothing streamed passes without a call.
        progress.due = Some(now);
        progress.poll_due(now, "sim", "fix the build");
        assert!(progress.pending.is_none());
        assert!(progress_prompt("fix the build", "", "").contains("only starting"));
        progress.record("\u{1b}[31mcargo build\u{1b}[0m");
        progress.record("\u{1e}FOLD_CLOSE");
        assert_eq!(progress.trail, "cargo build\n");
        let prompt = progress_prompt("fix the build", "Started reading.", &progress.trail);
        assert!(prompt.contains("THE REQUEST\nfix the build"));
        assert!(prompt.contains("YOUR PREVIOUS UPDATE\nStarted reading."));
        assert!(prompt.ends_with("cargo build\n"));
    }

    #[test]
    fn progress_keeps_a_truthful_paragraph_when_the_summary_model_is_silent() {
        let (tx, rx) = mpsc::channel();
        tx.send(Ok("```bash\ncargo test\n```".to_string())).unwrap();
        let mut progress = Progress {
            pending: Some(rx),
            fallback: Some(
                "I’m still checking the latest tool result before reporting completion.".into(),
            ),
            ..Progress::default()
        };
        assert_eq!(
            progress.take_ready().as_deref(),
            Some("I’m still checking the latest tool result before reporting completion.")
        );
    }

    #[test]
    fn rebis_source_fold() {
        let tool = kaos_agent::conductor::Tool::RebisEval {
            source: "(+ 1\n  2)\n\u{1e}FOLD_CLOSE".into(),
        };
        let wire = kaos_agent::progress::rebis_source_line(&tool).unwrap();
        assert_eq!(wire.lines().count(), 1);
        let mut app = App::new();
        app.push_stream_line(&wire);
        let Some(Entry::Fold(f)) = app.transcript.last() else { panic!() };
        assert!(f.collapsed);
        assert_eq!(f.body.len(), 3);
        app.toggle_selected_fold();
        assert!(matches!(app.transcript.last(), Some(Entry::Fold(f)) if !f.collapsed));
    }

    #[test]
    fn stream_lines_build_a_collapsible_fold() {
        let mut app = App::new();
        let base = app.transcript.len();
        // A child streams: open a fold, several body lines, close it. More than
        // the preview shows, or there would be nothing for expanding to reveal
        // — a section shorter than the preview is simply all there.
        app.push_stream_line("\u{1e}FOLD_OPEN\u{1f}adept 1 — working");
        for step in 0..kaos_core::fold::PREVIEW_LINES + 3 {
            app.push_stream_line(&format!("  read sol{step}.py"));
        }
        app.push_stream_line("\u{1e}FOLD_CLOSE");
        // Exactly one new Fold entry, collapsed, holding both body lines.
        let new: Vec<&Entry> = app.transcript[base..].iter().collect();
        assert_eq!(
            new.len(),
            1,
            "the body lines must live inside the fold, not at top level"
        );
        let Entry::Fold(f) = new[0] else {
            panic!("expected a fold entry")
        };
        assert!(f.collapsed, "folds arrive collapsed");
        assert_eq!(f.body.len(), kaos_core::fold::PREVIEW_LINES + 3);
        assert!(app.open_fold.is_none(), "close balances open");

        // Collapsed → the opening lines stand in view and the rest is counted;
        // expanding reveals the whole of it. A closed section says what it was.
        let collapsed_rows = app.rendered_lines().len();
        let shown = app.rendered_lines();
        let text = |line: &Line<'static>| {
            line.spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect::<String>()
        };
        assert!(
            shown.iter().any(|line| text(line).contains("read sol0.py")),
            "a closed section shows its opening lines"
        );
        assert!(
            shown.iter().any(|line| text(line).contains("more")),
            "and says how much it is not showing"
        );
        assert!(
            !shown.iter().any(|line| text(line).contains("read sol5.py")),
            "but not all of it, or collapsing bought nothing"
        );
        app.move_fold_selection(1);
        app.toggle_selected_fold();
        let expanded_rows = app.rendered_lines().len();
        assert!(
            expanded_rows > collapsed_rows,
            "expanding a fold shows its body"
        );
    }

    #[test]
    fn local_commands_bypass_the_queue() {
        // These act on app state and must run even while a job streams…
        for l in [
            "/model ollama:qwen2.5:3b",
            "/cd ..",
            "/clear",
            "/new",
            "/runs",
            "/quit",
            "/processes pause example",
            "/processes resume example",
            "/processes input example input answer",
            "/ps",
        ] {
            assert!(is_local_command(l), "{l} should be local");
        }
        // …while intents and job commands queue.
        for l in [
            "fix the failing test",
            "/code . fix it",
            "/bench 100",
            "/cast x",
        ] {
            assert!(!is_local_command(l), "{l} should queue");
        }
    }

    #[test]
    fn shell_split_handles_quotes() {
        assert_eq!(
            shell_split("code . \"fix the bug\""),
            vec!["code", ".", "fix the bug"]
        );
        assert_eq!(shell_split("roster"), vec!["roster"]);
        assert_eq!(shell_split("  a   b  "), vec!["a", "b"]);
        assert_eq!(shell_split("say ''"), vec!["say", ""]);
    }
}

#[cfg(test)]
mod resume_tests {
    /// A checkpoint path no other test can collide with.
    ///
    /// `pub(super)` so the tests in the sibling module use the same one rather than
    /// each growing their own.
    ///
    /// A run's journal is named `kaos-rebis-{session}-{id}.checkpoint`, and two
    /// tests that each build an `App` and register one run get the same session and
    /// the same id — so in parallel they share a file, and whichever tears down
    /// first deletes the other's journal. That is what made
    /// `cancelling_a_run_keeps_what_it_already_answered` fail about one run in
    /// eight while passing every time it was run alone.
    pub(super) fn unique_checkpoint(what: &str) -> PathBuf {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "kaos-resume-{what}-{n}-{}.checkpoint",
            std::process::id()
        ))
    }

    use super::*;

    /// Cancelling frees a BACKGROUND run's process, not just its row.
    ///
    /// The bug: `cancel_all_work` killed the resident jobs, then swept every
    /// row still marked `Running` into `Cancelled` under the comment "every
    /// child is dead by now" and the note "no subprocess". A detached run has
    /// no resident job, so it fell into that sweep — the row was retired and
    /// the process was never signalled. ^C, and quitting Kaos, therefore left
    /// a `kaos rebis run` alive holding its model, with the row that knew its
    /// pid gone.
    ///
    /// A real process, because the claim is about the operating system's
    /// process table and not about this app's bookkeeping. The registry id is
    /// deliberately unresolvable, so what is under test is the fallback to the
    /// pid the row kept.
    #[cfg(unix)]
    #[test]
    fn cancelling_frees_a_detached_runs_process_and_not_only_its_row() {
        let mut app = App::new();
        let request = RunRequest {
            source: "\"a program\"".to_string(),
            input: String::new(),
            scope: RunScope::Program,
            think: None,
            chat: false,
            sudo: false,
            program_root: None,
        };
        let id = app.register_rebis_run(&request, RebisRunState::Running);

        let mut child = Command::new("sh")
            .arg("-c")
            .arg("sleep 300 # kaos-detached-cancel-test")
            .spawn()
            .unwrap();
        let pid = child.id();
        assert!(
            kaos_core::processes::looks_like_kaos(pid),
            "the stand-in has to pass the recycled-pid guard the fallback applies"
        );

        let run = app
            .rebis_runs
            .iter_mut()
            .find(|run| run.id == id)
            .expect("run");
        run.detached = Some(format!("gone-{pid}"));
        run.detached_pid = Some(pid);
        assert!(app.job.is_none(), "a detached run holds no resident job");

        app.cancel_all_work("^C");

        assert_eq!(app.rebis_runs[0].state, RebisRunState::Cancelled);
        assert!(
            !kaos_core::processes::pid_alive(pid),
            "cancelling has to free the run, not just stop displaying it"
        );
        assert!(
            app.rebis_runs[0]
                .output
                .to_vec()
                .iter()
                .any(|line| line.contains("background run stopped")),
            "a detached run must not be reported as having had no subprocess"
        );
        let _ = child.wait();
    }

    /// A cancelled run keeps its prompt journal.
    ///
    /// It did not: the cancel path deleted the checkpoint unless the run was a
    /// saved sigil, so an ordinary cancelled run lost every completed prompt and
    /// starting it again paid for all of them a second time. A cancelled run is
    /// precisely the case a resume journal exists for.
    #[test]
    fn cancelling_a_run_keeps_what_it_already_answered() {
        let mut app = App::new();
        let request = RunRequest {
            source: "\"a program\"".to_string(),
            input: String::new(),
            scope: RunScope::Program,
            think: None,
            chat: false,
            sudo: false,
            program_root: None,
        };
        let id = app.register_rebis_run(&request, RebisRunState::Running);
        let checkpoint = unique_checkpoint("cancelled");
        app.rebis_runs[0].checkpoint_path = checkpoint.clone();
        std::fs::write(&checkpoint, "KAOS_REBIS_PROMPTS_V1\n").unwrap();

        // A run with a live child, cancelled the way ^C cancels it.
        let child = Command::new("sleep").arg("30").spawn().unwrap();
        let (_tx, rx) = mpsc::channel();
        app.job = Some(Job {
            child: Arc::new(Mutex::new(child)),
            rx,
            label: "resume test".to_string(),
            rebis_run_id: Some(id),
            run_chat_id: None,
            owns_process_group: false,
            inbox: None,
        });
        app.cancel_all_work("test");

        assert_eq!(app.rebis_runs[0].state, RebisRunState::Cancelled);
        assert!(
            checkpoint.exists(),
            "the journal was deleted, so the run cannot resume from the cut"
        );
        assert_eq!(
            std::fs::read_to_string(&checkpoint).unwrap(),
            "KAOS_REBIS_PROMPTS_V1\n",
            "the journal must survive intact, not be truncated"
        );
        assert!(
            app.rebis_runs[0]
                .output
                .to_vec()
                .iter()
                .any(|line| line.contains("resumable")),
            "a reader has to be told the work was kept: {:?}",
            app.rebis_runs[0].output.to_vec()
        );
        let _ = std::fs::remove_file(&checkpoint);
    }

    /// Removing a run from the list DOES discard its journal — that is the one
    /// gesture which means "this run is over", and leaving the file behind would
    /// accumulate one per run in the temp directory forever.
    #[test]
    fn removing_a_run_discards_its_journal() {
        let mut app = App::new();
        let request = RunRequest {
            source: "\"a program\"".to_string(),
            input: String::new(),
            scope: RunScope::Program,
            think: None,
            chat: false,
            sudo: false,
            program_root: None,
        };
        app.register_rebis_run(&request, RebisRunState::Complete);
        let checkpoint = unique_checkpoint("paused");
        app.rebis_runs[0].checkpoint_path = checkpoint.clone();
        std::fs::write(&checkpoint, "KAOS_REBIS_PROMPTS_V1\n").unwrap();
        app.rebis_run_choice = 0;
        assert!(app.remove_selected_rebis_run());
        assert!(
            !checkpoint.exists(),
            "a removed run's journal should not outlive it"
        );
    }
}
