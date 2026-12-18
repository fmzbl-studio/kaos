//! A run's program, read beside its stream: which form is executing, on which
//! line, what it expanded into.
//!
//! The evaluator does not report source positions — `ExecutionEvent` speaks in
//! prompts, names and answers — so the position is recovered here, from the
//! same `kaos rebis run` stream every frontend already reads. Each event names
//! something the source spells out (a prompt's words, a macro's name, a `(= x`
//! binding, a `><`, a `</>`), and the language's own tokenizer finds where. A
//! cursor per program keeps repeated forms in execution order, and a `><`
//! expansion becomes a program of its own, located the same way, so what a
//! run writes for itself is highlighted as it runs exactly like what was
//! written for it.

mod board;

use eframe::egui;
use egui::{Color32, FontId, Rect, Sense, Stroke, Vec2};
use rebis_lang::TokenKind;
use std::ops::Range;
use std::sync::{Arc, Mutex};

use crate::theme::Ink;
use kaos_workspace::rebis_workspace::{highlights, Highlight};

/// What one step of the run was doing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Doing {
    Prompt,
    /// A `><` firing: the model is writing Rebis.
    Writing,
    /// A `><` answer parsed and is now running as a program.
    Expanded,
    Macro,
    Bind,
    Module,
    Input,
    Close,
    Rescue,
    Route,
    Mediate,
    Invert,
    Supersede,
    Invariant,
    Diagnostic,
}

impl Doing {
    fn verb(self) -> &'static str {
        match self {
            Doing::Prompt => "firing prompt",
            Doing::Writing => "writing Rebis (><)",
            Doing::Expanded => "running what >< wrote",
            Doing::Macro => "expanding macro",
            Doing::Bind => "binding",
            Doing::Module => "loading module",
            Doing::Input => "receiving input",
            Doing::Close => "closing (</>)",
            Doing::Rescue => "rescuing (%?)",
            Doing::Route => "routing",
            Doing::Mediate => "mediating [ ]",
            Doing::Invert => "inverting (^)",
            Doing::Supersede => "superseding (*)",
            Doing::Invariant => "invariant refused (@)",
            Doing::Diagnostic => "diagnostic",
        }
    }
}

/// One located step. Ranges are byte ranges into the program named by `code`:
/// `0` is the run's own source, `n` the n-th `><` expansion.
#[derive(Clone, Debug)]
pub(crate) struct Step {
    pub(crate) doing: Doing,
    pub(crate) code: usize,
    pub(crate) token: Option<Range<usize>>,
    pub(crate) form: Option<Range<usize>>,
    /// A second place the step touches — the definition of the macro it
    /// expanded — painted more quietly than the call.
    pub(crate) also: Option<Range<usize>>,
    pub(crate) detail: String,
    pub(crate) answer: Option<String>,
}

/// One program the run executes: its text, tokens and balanced forms.
#[derive(Clone, Debug)]
pub(crate) struct Code {
    pub(crate) label: String,
    pub(crate) text: String,
    tokens: Vec<rebis_lang::Token>,
    line_starts: Vec<usize>,
    syntax: Vec<Highlight>,
    /// `(token index, decoded text)` for every prompt.
    prompts: Vec<(usize, String)>,
    /// Byte range of every balanced group, innermost last among equals.
    forms: Vec<Range<usize>>,
    cursor: Option<usize>,
    /// For an expansion: the program and `><` form that wrote it.
    origin: Option<(usize, Range<usize>)>,
}

impl Code {
    pub(crate) fn new(label: impl Into<String>, text: impl Into<String>) -> Self {
        let text = text.into();
        let tokens: Vec<_> = rebis_lang::tokens(&text)
            .into_iter()
            .filter(|token| !matches!(token.kind, TokenKind::Whitespace | TokenKind::Comment))
            .collect();
        let mut prompts = Vec::new();
        let mut forms = Vec::new();
        let mut open: Vec<(char, usize)> = Vec::new();
        for (index, token) in tokens.iter().enumerate() {
            let piece = &text[token.start..token.end];
            match token.kind {
                TokenKind::Prompt => prompts.push((index, decode(piece))),
                TokenKind::Paren | TokenKind::Bracket | TokenKind::Brace => match piece {
                    "(" | "[" | "{" => {
                        open.push((piece.chars().next().unwrap_or('('), token.start))
                    }
                    _ => {
                        let want = match piece {
                            ")" => '(',
                            "]" => '[',
                            _ => '{',
                        };
                        if let Some(at) = open.iter().rposition(|(kind, _)| *kind == want) {
                            let (_, start) = open.remove(at);
                            open.truncate(at);
                            forms.push(start..token.end);
                        }
                    }
                },
                _ => {}
            }
        }
        let line_starts = std::iter::once(0)
            .chain(text.match_indices('\n').map(|(at, _)| at + 1))
            .collect();
        let syntax = highlights(&text);
        Code {
            line_starts,
            syntax,
            label: label.into(),
            text,
            tokens,
            prompts,
            forms,
            cursor: None,
            origin: None,
        }
    }

    fn piece(&self, index: usize) -> &str {
        let token = self.tokens[index];
        &self.text[token.start..token.end]
    }

    fn range(&self, index: usize) -> Range<usize> {
        let token = self.tokens[index];
        token.start..token.end
    }

    /// The smallest group around `range`, if any.
    fn form_around(&self, range: &Range<usize>) -> Option<Range<usize>> {
        self.forms
            .iter()
            .filter(|form| form.start <= range.start && form.end >= range.end && *form != range)
            .min_by_key(|form| form.end - form.start)
            .cloned()
    }

    /// Of `candidates` (token indices, in source order), the first after the
    /// cursor, else the first — a loop or a macro re-entering goes back up.
    fn next_of(&self, candidates: impl Iterator<Item = usize>) -> Option<usize> {
        let candidates: Vec<usize> = candidates.collect();
        let after = self.cursor;
        candidates
            .iter()
            .copied()
            .find(|index| after.is_none_or(|cursor| *index > cursor))
            .or_else(|| candidates.first().copied())
    }

    fn of_kind(&self, kind: TokenKind, text: Option<&str>) -> Option<usize> {
        self.next_of(
            (0..self.tokens.len())
                .filter(|index| self.tokens[*index].kind == kind)
                .filter(|index| text.is_none_or(|text| self.piece(*index) == text)),
        )
    }

    /// The symbol `name` written directly after an operator token of `kind`
    /// (`(= name`, `(& port`, `(~ name`), or after the symbol `#` for imports.
    fn after_operator(&self, operator: &dyn Fn(usize) -> bool, name: &str) -> Option<usize> {
        self.next_of((1..self.tokens.len()).filter(|index| {
            self.tokens[*index].kind == TokenKind::Symbol
                && self.piece(*index) == name
                && operator(index - 1)
        }))
    }

    /// Where a macro is called: `(name …` first, any bare mention otherwise —
    /// never its own definition.
    fn call_of(&self, name: &str) -> Option<usize> {
        let defines = |index: usize| index > 0 && self.tokens[index - 1].kind == TokenKind::Tilde;
        let named = |index: &usize| {
            self.tokens[*index].kind == TokenKind::Symbol
                && self.piece(*index) == name
                && !defines(*index)
        };
        self.next_of(
            (1..self.tokens.len())
                .filter(named)
                .filter(|index| self.piece(index - 1) == "("),
        )
        .or_else(|| self.next_of((0..self.tokens.len()).filter(named)))
    }

    fn definition_of(&self, name: &str) -> Option<Range<usize>> {
        let index = (1..self.tokens.len()).find(|index| {
            self.tokens[*index].kind == TokenKind::Symbol
                && self.piece(*index) == name
                && self.tokens[index - 1].kind == TokenKind::Tilde
        })?;
        let range = self.range(index);
        self.form_around(&range).or(Some(range))
    }

    /// The prompt literal this routed prompt was built from, with how much of
    /// it matched. A prompt reaches the model with its input and context
    /// around it, and with macro parameters substituted inside it, so the
    /// longest literal fragment found in the routed text decides.
    fn prompt_for(&self, routed: &str) -> Option<(usize, usize)> {
        // (token, length, position in the routed text, after the cursor)
        let mut best: Option<(usize, usize, usize, bool)> = None;
        for (index, literal) in &self.prompts {
            let Some((length, at)) = fragment_match(literal, routed) else {
                continue;
            };
            if length < 6 {
                continue;
            }
            let ahead = self.cursor.is_none_or(|cursor| *index > cursor);
            let better = match best {
                None => true,
                Some((_, held, held_at, held_ahead)) => {
                    (length, std::cmp::Reverse(at), ahead)
                        > (held, std::cmp::Reverse(held_at), held_ahead)
                }
            };
            if better {
                best = Some((*index, length, at, ahead));
            }
        }
        best.map(|(index, length, _, _)| (index, length))
    }

    fn line_of(&self, byte: usize) -> usize {
        self.line_starts.partition_point(|start| *start <= byte)
    }
}

fn decode(piece: &str) -> String {
    let inner = piece.strip_prefix('"').unwrap_or(piece);
    let inner = inner.strip_suffix('"').unwrap_or(inner);
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(ch);
        }
    }
    out
}

/// Length of the longest piece of `literal` — itself, or one of its lines or
/// the text between its `,hole`s — that appears verbatim in `routed`.
fn fragment_score(literal: &str, routed: &str) -> usize {
    fragment_match(literal, routed).map_or(0, |(length, _)| length)
}

/// The longest matching piece's length and where in `routed` it begins. The
/// firing prompt leads its routed text — input and context follow it — so of
/// two equally long matches the earlier one is the prompt that fired, and
/// the later one an argument substituted into it.
fn fragment_match(literal: &str, routed: &str) -> Option<(usize, usize)> {
    let literal = literal.trim();
    if literal.is_empty() {
        return None;
    }
    if let Some(at) = routed.find(literal) {
        return Some((literal.len() + 1, at));
    }
    literal
        .split(['\n', ',', '$'])
        .map(str::trim)
        .filter(|fragment| fragment.len() >= 6)
        .filter_map(|fragment| routed.find(fragment).map(|at| (fragment.len(), at)))
        .max_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)))
}

/// A prompt event whose continuation lines may still be arriving.
#[derive(Clone, Debug)]
struct Pending {
    step: usize,
    text: String,
}

/// The located execution of one run, fed incrementally from its stream.
#[derive(Clone, Debug)]
pub(crate) struct Trace {
    pub(crate) codes: Vec<Code>,
    pub(crate) steps: Vec<Step>,
    consumed: usize,
    last_line: Option<String>,
    pending: Option<Pending>,
    /// The code the last step ran in, where position-free events land.
    here: usize,
    /// `Some(step)` while the reader scrubs back; `None` follows the run.
    pub(crate) viewing: Option<usize>,
    /// The step the code view last scrolled to, so it scrolls once per step.
    scrolled: Option<(usize, usize)>,
    /// Past the sigil that opens the run's closing summary. The summary
    /// repeats every answer and diagnostic, which are not new steps.
    summary: bool,
}

const META_MARK: &str = "\n\nREQUEST:\n";

impl Trace {
    pub(crate) fn new(source: &str) -> Self {
        Trace {
            codes: vec![Code::new("program", source)],
            steps: Vec::new(),
            consumed: 0,
            last_line: None,
            pending: None,
            here: 0,
            viewing: None,
            scrolled: None,
            summary: false,
        }
    }

    /// Read whatever the stream gained since the last call. A bounded log that
    /// dropped its head no longer lines up, so the trace starts over from what
    /// is still retained.
    pub(crate) fn feed(&mut self, lines: &[String]) {
        let aligned = self.consumed <= lines.len()
            && (self.consumed == 0 || lines.get(self.consumed - 1) == self.last_line.as_ref());
        if !aligned {
            let source = self.codes[0].text.clone();
            let viewing = self.viewing;
            *self = Trace::new(&source);
            self.viewing = viewing;
        }
        let started = std::time::Instant::now();
        let end = lines.len().min(self.consumed + 128);
        while self.consumed < end {
            self.line(&lines[self.consumed]);
            self.consumed += 1;
            if started.elapsed() >= std::time::Duration::from_millis(4) {
                break;
            }
        }
        self.last_line = self.consumed.checked_sub(1).map(|at| lines[at].clone());
        if let Some(view) = self.viewing {
            if view >= self.steps.len() {
                self.viewing = None;
            }
        }
    }

    /// The step on screen: the scrubbed one, or the newest.
    pub(crate) fn current(&self) -> Option<usize> {
        self.viewing.or_else(|| self.steps.len().checked_sub(1))
    }

    fn line(&mut self, raw: &str) {
        let line = raw.trim_end();
        if line.trim() == rebis_lang::REBIS_SIGIL {
            self.settle();
            self.summary = true;
            return;
        }
        if self.summary {
            // A resumed or restarted run streams again after its summary.
            if line.starts_with("checkpoint ") || line.trim_start().starts_with("resumed") {
                self.summary = false;
            }
            return;
        }
        // An empty continuation line arrives as a bare `prompt`.
        let continuation = line
            .strip_prefix("prompt   ")
            .or((line == "prompt").then_some(""));
        if let Some(rest) = continuation {
            if let Some(pending) = &mut self.pending {
                pending.text.push('\n');
                pending.text.push_str(rest);
                return;
            }
        }
        self.settle();
        let content = line.trim_start();
        if let Some(rest) = content.strip_prefix("answer") {
            let text = rest.strip_prefix("   ").unwrap_or(rest.trim_start());
            if let Some(step) = self
                .steps
                .iter_mut()
                .rev()
                .find(|step| matches!(step.doing, Doing::Prompt | Doing::Writing))
            {
                let answer = step.answer.get_or_insert_with(String::new);
                if !answer.is_empty() {
                    answer.push('\n');
                }
                answer.push_str(text);
            }
            return;
        }
        if let Some(rest) = content.strip_prefix("diagnostic") {
            self.push_here(Doing::Diagnostic, rest.trim());
            return;
        }
        let Some(event) = content.strip_prefix("event") else {
            return;
        };
        let event = event.trim_start();
        let (head, tail) = event.split_once(" · ").unwrap_or((event, ""));
        if let Some(rest) = event.strip_prefix("prompt started") {
            // `· abstraction N · first line`
            let first = rest.splitn(3, " · ").nth(2).unwrap_or_default().to_string();
            let step = self.steps.len();
            self.steps.push(Step {
                doing: Doing::Prompt,
                code: self.here,
                token: None,
                form: None,
                also: None,
                detail: first.clone(),
                answer: None,
            });
            self.pending = Some(Pending { step, text: first });
            // Locate on the first line at once, so a long prompt is shown
            // firing before its last line arrives; settling refines it.
            self.locate_prompt(
                step,
                &self
                    .pending
                    .as_ref()
                    .map(|p| p.text.clone())
                    .unwrap_or_default(),
            );
        } else if let Some(name) = head
            .strip_prefix("macro ")
            .and_then(|h| h.strip_suffix(" expanded"))
        {
            if name == "><" {
                self.expand_meta();
            } else {
                self.locate_macro(name);
            }
        } else if let Some(module) = head
            .strip_prefix("module ")
            .and_then(|h| h.strip_suffix(" loaded"))
        {
            let found =
                self.find(|code| code.after_operator(&|index| code.piece(index) == "#", module));
            self.push_found(Doing::Module, found, &format!("{module} · {tail}"));
        } else if let Some(port) = head.strip_prefix("input received on ") {
            let found = self.find(|code| {
                code.after_operator(&|index| code.tokens[index].kind == TokenKind::Amp, port)
            });
            self.push_found(Doing::Input, found, &format!("{port} · {tail}"));
        } else if head.starts_with("</> closed") {
            let found = self.find(|code| code.of_kind(TokenKind::Close, None));
            self.push_found(Doing::Close, found, event.trim_start_matches("</> "));
        } else if head.starts_with("%? rescued") {
            let found = self.find(|code| code.of_kind(TokenKind::Rescue, None));
            self.push_found(Doing::Rescue, found, head.trim_start_matches("%? "));
        } else if head == "forward value routed" {
            let found = self.find_here(|code| code.of_kind(TokenKind::Forward, None));
            self.push_found(Doing::Route, found, "→ value forward");
        } else if head == "backflow value routed" {
            let found = self.find_here(|code| code.of_kind(TokenKind::Backflow, None));
            self.push_found(Doing::Route, found, "← value back");
        } else if head.starts_with("mediator started") {
            let found = self.find_here(|code| code.of_kind(TokenKind::Bracket, Some("[")));
            self.push_found(Doing::Mediate, found, event.trim_start_matches("mediator "));
        } else if head.starts_with("mediator ") || head.starts_with("binary gate") {
            // The verdict lands where the square started.
            let last = self
                .steps
                .iter()
                .rev()
                .find(|step| step.doing == Doing::Mediate)
                .map(|step| (step.code, step.token.clone(), step.form.clone()));
            let detail = event.trim_start_matches("mediator ").to_string();
            match last {
                Some((code, token, form)) => self.steps.push(Step {
                    doing: Doing::Mediate,
                    code,
                    token,
                    form,
                    also: None,
                    detail,
                    answer: None,
                }),
                None => self.push_here(Doing::Mediate, &detail),
            }
        } else if head == "syntax orientation inverted" {
            let found = self.find_here(|code| code.of_kind(TokenKind::Invert, None));
            self.push_found(Doing::Invert, found, "orientation inverted");
        } else if head.starts_with("superseded ") {
            let found = self.find_here(|code| code.of_kind(TokenKind::Star, None));
            self.push_found(
                Doing::Supersede,
                found,
                event.trim_start_matches("superseded "),
            );
        } else if head.starts_with("invariant refused") {
            let found = self.find_here(|code| code.of_kind(TokenKind::At, None));
            self.push_found(Doing::Invariant, found, "an arrow broke its invariant");
        } else if head.starts_with("routed `") {
            self.push_here(Doing::Route, head.trim_start_matches("routed "));
        } else if let Some(name) = head.strip_suffix(" bound") {
            let found = self.find(|code| {
                code.after_operator(&|index| code.tokens[index].kind == TokenKind::Equals, name)
            });
            self.push_found(Doing::Bind, found, &format!("{name} = {tail}"));
        }
    }

    /// A prompt's continuation lines are complete once anything else arrives.
    fn settle(&mut self) {
        if let Some(Pending { step, text }) = self.pending.take() {
            self.locate_prompt(step, &text);
        }
    }

    fn locate_prompt(&mut self, step: usize, routed: &str) {
        if let Some((_, request)) = routed.split_once(META_MARK) {
            // A `><` asks with an authoring preamble; what it asks for is
            // after the mark, and the `><` it came from holds those words.
            let found = self.find(|code| {
                let metas = (0..code.tokens.len())
                    .filter(|index| code.tokens[*index].kind == TokenKind::Meta);
                let scored: Vec<(usize, usize)> = metas
                    .map(|index| {
                        let range = code.range(index);
                        let form = code.form_around(&range).unwrap_or(range);
                        let score = code
                            .prompts
                            .iter()
                            .filter(|(at, _)| form.contains(&code.tokens[*at].start))
                            .map(|(_, literal)| fragment_score(literal, request))
                            .max()
                            .unwrap_or(0);
                        (index, score)
                    })
                    .collect();
                let top = scored.iter().map(|(_, score)| *score).max()?;
                code.next_of(scored.iter().filter(|(_, s)| *s == top).map(|(i, _)| *i))
            });
            let detail = request.lines().next().unwrap_or_default().to_string();
            self.place(step, Doing::Writing, found, detail);
            return;
        }
        // Newest program first: a prompt the expansion wrote is found there
        // before a look-alike in the source.
        let mut best: Option<(usize, usize, usize)> = None;
        for (code, program) in self.codes.iter().enumerate().rev() {
            if let Some((index, score)) = program.prompt_for(routed) {
                if best.is_none_or(|(_, _, held)| score > held) {
                    best = Some((code, index, score));
                }
            }
        }
        let detail = self.steps[step].detail.clone();
        self.place(
            step,
            Doing::Prompt,
            best.map(|(code, index, _)| (code, index)),
            detail,
        );
    }

    fn place(&mut self, step: usize, doing: Doing, found: Option<(usize, usize)>, detail: String) {
        let at = &mut self.steps[step];
        at.doing = doing;
        at.detail = detail;
        if let Some((code, index)) = found {
            let program = &mut self.codes[code];
            program.cursor = Some(index);
            let range = program.range(index);
            at.code = code;
            at.form = program.form_around(&range);
            at.token = Some(range);
            self.here = code;
        }
    }

    fn expand_meta(&mut self) {
        let Some(writer) = self
            .steps
            .iter()
            .rposition(|step| step.doing == Doing::Writing)
        else {
            self.push_here(Doing::Expanded, "a >< expansion");
            return;
        };
        let written = self.steps[writer].answer.clone().unwrap_or_default();
        let origin = self.steps[writer].code;
        let line = self.steps[writer]
            .token
            .as_ref()
            .map(|range| self.codes[origin].line_of(range.start));
        let label = match line {
            Some(line) => format!("written by >< on line {line}"),
            None => "written by ><".to_string(),
        };
        let mut expansion = Code::new(label, strip_fence(&written));
        expansion.origin = self.steps[writer]
            .form
            .clone()
            .or_else(|| self.steps[writer].token.clone())
            .map(|range| (origin, range));
        self.codes.push(expansion);
        let code = self.codes.len() - 1;
        let lines = self.codes[code].text.lines().count();
        self.here = code;
        self.steps.push(Step {
            doing: Doing::Expanded,
            code,
            token: None,
            form: Some(0..self.codes[code].text.len()),
            also: None,
            detail: format!("{lines} line(s) of Rebis"),
            answer: None,
        });
    }

    fn locate_macro(&mut self, name: &str) {
        let found = self.find(|code| code.call_of(name));
        let definition = self
            .codes
            .iter()
            .enumerate()
            .find_map(|(code, program)| program.definition_of(name).map(|range| (code, range)));
        let step = self.steps.len();
        self.steps.push(Step {
            doing: Doing::Macro,
            code: self.here,
            token: None,
            form: None,
            also: None,
            detail: String::new(),
            answer: None,
        });
        self.place(step, Doing::Macro, found, name.to_string());
        if let Some((code, range)) = definition {
            if code == self.steps[step].code {
                self.steps[step].also = Some(range);
            }
        }
    }

    /// Search every program, newest first.
    fn find(&self, search: impl Fn(&Code) -> Option<usize>) -> Option<(usize, usize)> {
        self.codes
            .iter()
            .enumerate()
            .rev()
            .find_map(|(code, program)| search(program).map(|index| (code, index)))
    }

    /// Search the program the run is in now, then the rest.
    fn find_here(&self, search: impl Fn(&Code) -> Option<usize>) -> Option<(usize, usize)> {
        search(&self.codes[self.here])
            .map(|index| (self.here, index))
            .or_else(|| self.find(search))
    }

    fn push_found(&mut self, doing: Doing, found: Option<(usize, usize)>, detail: &str) {
        let step = self.steps.len();
        self.steps.push(Step {
            doing,
            code: self.here,
            token: None,
            form: None,
            also: None,
            detail: String::new(),
            answer: None,
        });
        self.place(step, doing, found, detail.to_string());
    }

    /// A step with no place of its own lands where the run last was.
    fn push_here(&mut self, doing: Doing, detail: &str) {
        let last = self
            .steps
            .iter()
            .rev()
            .find(|step| step.token.is_some())
            .map(|step| (step.code, step.token.clone(), step.form.clone()));
        let (code, token, form) = last.unwrap_or((self.here, None, None));
        self.steps.push(Step {
            doing,
            code,
            token,
            form,
            also: None,
            detail: detail.to_string(),
            answer: None,
        });
    }
}

/// A model asked for Rebis sometimes fences it; the fence is not the program.
fn strip_fence(text: &str) -> String {
    let trimmed = text.trim();
    let Some(body) = trimmed.strip_prefix("```") else {
        return trimmed.to_string();
    };
    let body = body.split_once('\n').map_or("", |(_, rest)| rest);
    body.strip_suffix("```")
        .unwrap_or(body)
        .trim_end()
        .to_string()
}

// ---------------------------------------------------------------------------
// Drawing

/// The trace for `run`, kept across frames and fed what the stream gained.
fn trace_for(ui: &egui::Ui, run: u64, source: &str, lines: &[String]) -> Arc<Mutex<Trace>> {
    let id = egui::Id::new(("rebis-live-trace", run));
    let trace = ui.data_mut(|data| {
        data.get_temp_mut_or_insert_with(id, || Arc::new(Mutex::new(Trace::new(source))))
            .clone()
    });
    if let Ok(mut held) = trace.lock() {
        if held.codes[0].text != source {
            *held = Trace::new(source);
        }
        held.feed(lines);
        if held.consumed < lines.len() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(16));
        }
    }
    trace
}

/// The side panel of a focused run: its program, with the executing form lit.
pub(crate) fn panel(ui: &mut egui::Ui, k: Ink, run: &crate::runs::Run) {
    let live = !run.state.terminal();
    let lines = run.output.as_slice();
    let trace = trace_for(ui, run.id, &run.source, lines);
    let Ok(mut trace) = trace.lock() else {
        return;
    };
    if live {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(60));
    }

    ui.add_space(crate::kit::space::XL);
    ui.horizontal(|ui| {
        ui.label(crate::kit::signpost("REBIS", k));
        if live {
            crate::kit::badge(ui, k, crate::theme::State::Accent, "live");
        } else {
            crate::kit::badge(
                ui,
                k,
                crate::theme::State::Info,
                run.state.label(run.paused),
            );
        }
    });
    ui.add_space(crate::kit::space::S);

    if trace.steps.len() > 1 {
        board::show(ui, k, &mut trace, run.id);
    }
    let current = trace.current();
    // What it is doing, in a sentence: the verb, the line, the detail.
    match current.map(|index| trace.steps[index].clone()) {
        Some(step) => {
            let program = &trace.codes[step.code];
            let line = step
                .token
                .as_ref()
                .map(|range| program.line_of(range.start));
            let tone = if step.doing == Doing::Diagnostic {
                k.danger
            } else {
                k.accent
            };
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(
                    tone,
                    egui::RichText::new(format!("\u{25B6} {}", step.doing.verb())).strong(),
                );
                if let Some(line) = line {
                    let place = if step.code == 0 {
                        format!("line {line}")
                    } else {
                        format!("expansion {} · line {line}", step.code)
                    };
                    ui.colored_label(k.mid, place);
                }
                if !step.detail.is_empty() {
                    ui.colored_label(k.faint, clip(&step.detail, 90));
                }
            });
        }
        None => {
            ui.colored_label(
                k.faint,
                if live {
                    "waiting for the first step\u{2026}"
                } else {
                    "no Rebis steps in this run's stream"
                },
            );
        }
    }

    ui.add_space(crate::kit::space::S);

    let height = ui.available_height();
    let expansions = trace.codes.len() > 1;
    let code_height = if expansions {
        height * 0.55
    } else {
        height * 0.72
    };
    let shown = current.map(|index| trace.steps[index].code).unwrap_or(0);
    // Stable text formatting lets egui reuse its layout between updates.
    // Animating every character's background defeats the font cache.
    let pulse = 0.36;

    code_view(ui, k, &mut trace, 0, current, pulse, code_height);
    if expansions {
        ui.add_space(crate::kit::space::S);
        // The newest expansion, or the one the scrubbed step ran in.
        let which = if shown > 0 {
            shown
        } else {
            trace.codes.len() - 1
        };
        ui.horizontal(|ui| {
            ui.label(crate::kit::signpost("EXPANSION", k));
            ui.colored_label(k.faint, trace.codes[which].label.clone());
        });
        let rest = (ui.available_height() - 150.0).max(120.0);
        code_view(ui, k, &mut trace, which, current, pulse, rest);
    }

    ui.add_space(crate::kit::space::S);
    ui.label(crate::kit::signpost("STEPS", k));
    let mut pick = None;
    ui.spacing_mut().item_spacing.y = 0.0;
    ui.spacing_mut().interact_size.y = 18.0;
    ui.spacing_mut().button_padding.y = 1.0;
    egui::ScrollArea::vertical()
        .id_salt(("rebis-trace-steps", run.id))
        .stick_to_bottom(trace.viewing.is_none())
        .auto_shrink([false, false])
        .max_height(ui.available_height())
        .show_rows(ui, 18.0, trace.steps.len(), |ui, rows| {
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
            for index in rows {
                let step = &trace.steps[index];
                let line = step
                    .token
                    .as_ref()
                    .map(|range| trace.codes[step.code].line_of(range.start));
                let place = match (step.code, line) {
                    (0, Some(line)) => format!("L{line}"),
                    (code, Some(line)) => format!("E{code}:{line}"),
                    (0, None) => "\u{2014}".to_string(),
                    (code, None) => format!("E{code}"),
                };
                let chosen = Some(index) == current;
                let text = egui::RichText::new(format!(
                    "{:>4}  {:<7} {}  {}",
                    index + 1,
                    place,
                    step.doing.verb(),
                    clip(&step.detail, 60)
                ))
                .monospace()
                .size(11.5)
                .color(if step.doing == Doing::Diagnostic {
                    k.danger
                } else if chosen {
                    k.ink
                } else {
                    k.faint
                });
                if ui.add(egui::SelectableLabel::new(chosen, text)).clicked() {
                    pick = Some(index);
                }
            }
        });
    if let Some(index) = pick {
        trace.viewing = (index + 1 < trace.steps.len()).then_some(index);
    }
}

fn clip(text: &str, max: usize) -> String {
    let line = text.lines().next().unwrap_or_default();
    if line.chars().count() <= max {
        line.to_string()
    } else {
        format!("{}\u{2026}", line.chars().take(max).collect::<String>())
    }
}

/// One program, syntax-coloured, with the current step's form and token lit,
/// earlier steps' tokens tinted, and a gutter marking the executing line.
fn code_view(
    ui: &mut egui::Ui,
    k: Ink,
    trace: &mut Trace,
    code: usize,
    current: Option<usize>,
    pulse: f32,
    height: f32,
) {
    let font = 12.5;
    let program = &trace.codes[code];
    let text = program.text.as_str();
    let step = current
        .map(|index| &trace.steps[index])
        .filter(|step| step.code == code);
    // Tokens earlier steps ran, so the path the run took stays visible.
    let upto = current.map_or(0, |index| index + 1);
    let mut visited: Vec<Range<usize>> = trace.steps[..upto]
        .iter()
        .filter(|step| step.code == code)
        .filter_map(|step| step.token.clone())
        .collect();
    visited.sort_unstable_by_key(|range| (range.start, range.end));
    let mut merged: Vec<Range<usize>> = Vec::new();
    for range in visited {
        if let Some(last) = merged.last_mut().filter(|last| range.start <= last.end) {
            last.end = last.end.max(range.end);
        } else {
            merged.push(range);
        }
    }
    let visited = merged;
    // While an expansion runs, the `><` that wrote it stays lit here.
    let writer = current
        .map(|index| trace.steps[index].code)
        .filter(|shown| *shown != code)
        .and_then(|shown| trace.codes[shown].origin.clone())
        .filter(|(origin, _)| *origin == code)
        .map(|(_, range)| range);
    let lit_line = step
        .and_then(|step| step.token.as_ref())
        .map(|range| program.line_of(range.start));
    let visited_lines: std::collections::BTreeSet<usize> = visited
        .iter()
        .map(|range| program.line_of(range.start))
        .collect();

    let syntax = &program.syntax;
    let mut visited_at = 0;
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    for (index, (byte, character)) in text.char_indices().enumerate() {
        while visited
            .get(visited_at)
            .is_some_and(|range| range.end <= byte)
        {
            visited_at += 1;
        }
        let tone = match syntax.get(index).copied().unwrap_or(Highlight::Atom) {
            Highlight::Forward
            | Highlight::Backflow
            | Highlight::Mediate
            | Highlight::Import
            | Highlight::Invert
            | Highlight::Model
            | Highlight::Parenthesis => k.secondary,
            Highlight::Whitespace | Highlight::Comment => k.faint,
            Highlight::Atom => k.accent,
            Highlight::Invalid => k.danger,
            Highlight::Prompt => k.ink,
        };
        let inside =
            |range: &Option<Range<usize>>| range.as_ref().is_some_and(|r| r.contains(&byte));
        let (background, underline) = match step {
            Some(step) if inside(&step.token) => {
                let lit = if step.doing == Doing::Diagnostic {
                    k.danger
                } else {
                    k.accent
                };
                (lit.gamma_multiply(pulse), Stroke::new(1.5, lit))
            }
            Some(step) if inside(&step.form) => (k.accent.gamma_multiply(0.10), Stroke::NONE),
            Some(step) if inside(&step.also) => (k.secondary.gamma_multiply(0.12), Stroke::NONE),
            _ if inside(&writer) => (k.accent.gamma_multiply(0.14), Stroke::NONE),
            _ if visited
                .get(visited_at)
                .is_some_and(|range| range.contains(&byte)) =>
            {
                (k.secondary.gamma_multiply(0.10), Stroke::NONE)
            }
            _ => (Color32::TRANSPARENT, Stroke::NONE),
        };
        let format = egui::TextFormat {
            font_id: FontId::monospace(font),
            color: tone,
            background,
            underline,
            ..egui::TextFormat::default()
        };
        if let Some(last) = job
            .sections
            .last_mut()
            .filter(|section| section.format == format)
        {
            job.text.push(character);
            last.byte_range.end = job.text.len();
        } else {
            job.append(character.encode_utf8(&mut [0; 4]), 0.0, format);
        }
    }
    if text.is_empty() {
        job.append(
            "(no source)",
            0.0,
            egui::TextFormat {
                font_id: FontId::monospace(font),
                color: k.faint,
                ..egui::TextFormat::default()
            },
        );
    }
    let galley = ui.fonts(|fonts| fonts.layout_job(job));
    let gutter = 44.0;
    let scroll_target = current.map(|index| (code, index));
    let wants_scroll = lit_line.is_some() && trace.scrolled != scroll_target;

    egui::Frame::none()
        .stroke(Stroke::new(1.0, k.rule))
        .inner_margin(egui::Margin::same(6.0))
        .show(ui, |ui| {
            egui::ScrollArea::both()
                .id_salt(("rebis-trace-code", code, text.len()))
                .max_height(height)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    let size = galley.size() + Vec2::new(gutter, 0.0);
                    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                    let painter = ui.painter_at(rect.expand(2.0));
                    let origin = rect.min + Vec2::new(gutter, 0.0);
                    // Rows are lines: code never soft-wraps.
                    for (row_index, row) in galley.rows.iter().enumerate() {
                        let line = row_index + 1;
                        let y = origin.y + row.rect.center().y;
                        let row_rect = Rect::from_min_max(
                            egui::pos2(rect.min.x, origin.y + row.rect.min.y),
                            egui::pos2(rect.max.x, origin.y + row.rect.max.y),
                        );
                        let is_lit = Some(line) == lit_line;
                        if is_lit {
                            painter.rect_filled(row_rect, 2.0, k.accent.gamma_multiply(0.07));
                            painter.text(
                                egui::pos2(rect.min.x + 4.0, y),
                                egui::Align2::LEFT_CENTER,
                                "\u{25B6}",
                                FontId::monospace(font - 2.0),
                                k.accent,
                            );
                            if wants_scroll {
                                ui.scroll_to_rect(row_rect.expand2(Vec2::new(0.0, 40.0)), None);
                            }
                        } else if visited_lines.contains(&line) {
                            painter.circle_filled(
                                egui::pos2(rect.min.x + 8.0, y),
                                2.0,
                                k.secondary.gamma_multiply(0.7),
                            );
                        }
                        painter.text(
                            egui::pos2(rect.min.x + gutter - 8.0, y),
                            egui::Align2::RIGHT_CENTER,
                            line.to_string(),
                            FontId::monospace(font - 2.0),
                            if is_lit { k.ink } else { k.faint },
                        );
                    }
                    painter.galley(origin, galley.clone(), k.ink);
                });
        });
    if wants_scroll {
        trace.scrolled = scroll_target;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(lines: &[&str]) -> Vec<String> {
        lines.iter().map(|line| (*line).to_string()).collect()
    }

    fn line(trace: &Trace, step: usize) -> Option<usize> {
        let step = &trace.steps[step];
        step.token
            .as_ref()
            .map(|range| trace.codes[step.code].line_of(range.start))
    }

    #[test]
    fn a_long_trace_catches_up_in_bounded_batches_without_replaying_steps() {
        let lines: Vec<String> = (0..2000)
            .map(|n| format!("event    name{n} bound"))
            .collect();
        let mut trace = Trace::new("(= name0 1)");
        trace.feed(&lines);
        assert!(trace.consumed > 0 && trace.consumed <= 128);
        while trace.consumed < lines.len() {
            trace.feed(&lines);
        }
        let count = trace.steps.len();
        trace.feed(&lines);
        assert_eq!(trace.steps.len(), count);
        assert_eq!(trace.consumed, lines.len());
    }

    #[test]
    fn prompts_are_found_in_the_order_they_fire() {
        let source = "(= topic \"Name one river.\"\n  (\"Describe it in a word.\" -> \"Translate to French.\"))\n";
        let mut trace = Trace::new(source);
        trace.feed(&stream(&[
            "event    prompt started · abstraction 1 · Name one river.",
            "answer   Nile",
            "event    topic bound · Nile",
            "event    prompt started · abstraction 2 · Describe it in a word.",
            "answer   long",
            "event    forward value routed",
            "event    prompt started · abstraction 2 · Translate to French.",
            "prompt   long",
            "answer   long",
        ]));
        let doing: Vec<Doing> = trace.steps.iter().map(|step| step.doing).collect();
        assert_eq!(
            doing,
            [
                Doing::Prompt,
                Doing::Bind,
                Doing::Prompt,
                Doing::Route,
                Doing::Prompt
            ]
        );
        assert_eq!(line(&trace, 0), Some(1));
        assert_eq!(line(&trace, 1), Some(1));
        assert_eq!(line(&trace, 2), Some(2));
        assert_eq!(line(&trace, 4), Some(2));
        let route = trace.steps[3].token.clone().unwrap();
        assert_eq!(&source[route], "->");
        assert_eq!(trace.steps[0].answer.as_deref(), Some("Nile"));
        let token = trace.steps[4].token.clone().unwrap();
        assert_eq!(&source[token], "\"Translate to French.\"");
    }

    #[test]
    fn a_macro_lights_its_call_and_its_definition() {
        let source = "(~ shout (x) ($ \"Say loudly: \" x))\n(shout \"hello there\")\n";
        let mut trace = Trace::new(source);
        trace.feed(&stream(&[
            "event    macro shout expanded · 99 remaining",
            "event    prompt started · abstraction 1 · Say loudly: hello there",
        ]));
        let call = trace.steps[0].token.clone().unwrap();
        assert_eq!(&source[call.clone()], "shout");
        assert_eq!(line(&trace, 0), Some(2));
        let definition = trace.steps[0].also.clone().unwrap();
        assert!(source[definition].starts_with("(~ shout"));
        // The prompt the macro built is found inside its body.
        assert_eq!(line(&trace, 1), Some(1));
    }

    #[test]
    fn what_meta_writes_becomes_a_program_that_is_traced_too() {
        let source = "(>< \"Write a program that asks for a haiku.\")\n";
        let mut trace = Trace::new(source);
        trace.feed(&stream(&[
            "event    prompt started · abstraction 1 · You write Rebis.",
            "prompt   ",
            "prompt   REQUEST:",
            "prompt   Write a program that asks for a haiku.",
            "answer   (\"Write a haiku about rain.\"",
            "answer    -> \"Give it a title.\")",
            "event    macro >< expanded · 98 remaining",
            "event    prompt started · abstraction 1 · Write a haiku about rain.",
            "answer   drops",
            "event    forward value routed",
        ]));
        assert_eq!(trace.steps[0].doing, Doing::Writing);
        let meta = trace.steps[0].token.clone().unwrap();
        assert_eq!(&source[meta], "><");
        assert_eq!(trace.codes.len(), 2);
        assert_eq!(trace.steps[1].doing, Doing::Expanded);
        assert_eq!(
            trace.steps[2].code, 1,
            "the written prompt is found in the expansion"
        );
        assert_eq!(line(&trace, 2), Some(1));
        assert_eq!(trace.steps[3].code, 1);
        assert_eq!(line(&trace, 3), Some(2));
    }

    #[test]
    fn the_closing_summary_adds_no_steps() {
        // Verbatim from `kaos rebis run --dry` on this program.
        let source = "(~ shout (x) ($ \"Say loudly: \" x))\n(= topic \"Name one river.\"\n  (\"Describe it in a word.\" topic -> (shout \"hello there\")))\n";
        let mut trace = Trace::new(source);
        trace.feed(&stream(&[
            "checkpoint /home/u/.kaos/runs/checkpoints/t.checkpoint",
            "note     stdin is open and silent — starting with an empty record",
            "event    prompt started · abstraction 1 · Name one river.",
            "answer   nothing",
            "diagnostic `topic` stands for nothing: its value declined",
            "event    prompt started · abstraction 2 · Describe it in a word.",
            "answer   nothing",
            "event    macro shout expanded · 199999 remaining",
            "event    prompt started · abstraction 2 · Say loudly: hello there",
            "answer   nothing",
            "Rebis",
            "RESULT",
            "result   nothing",
            "TRACE",
            "firing   1 · ○ prompt Name one river. · abstraction 1",
            "answer   nothing",
            "diagnostic `topic` stands for nothing: its value declined",
        ]));
        let doing: Vec<Doing> = trace.steps.iter().map(|step| step.doing).collect();
        assert_eq!(
            doing,
            [
                Doing::Prompt,
                Doing::Diagnostic,
                Doing::Prompt,
                Doing::Macro,
                Doing::Prompt
            ]
        );
        let lines: Vec<Option<usize>> = (0..5).map(|step| line(&trace, step)).collect();
        assert_eq!(lines, [Some(2), Some(2), Some(3), Some(3), Some(1)]);
        assert_eq!(trace.steps[4].answer.as_deref(), Some("nothing"));
    }

    #[test]
    fn a_dropped_head_restarts_the_trace_from_what_remains() {
        let source = "\"one prompt here\"";
        let mut trace = Trace::new(source);
        trace.feed(&stream(&[
            "event    prompt started · abstraction 1 · one prompt here",
        ]));
        assert_eq!(trace.steps.len(), 1);
        trace.feed(&stream(&[
            "note     earlier lines omitted",
            "event    prompt started · abstraction 1 · one prompt here",
            "answer   ok",
        ]));
        assert_eq!(trace.steps.len(), 1);
        assert_eq!(trace.steps[0].answer.as_deref(), Some("ok"));
    }

    #[test]
    fn closes_and_rescues_land_on_their_glyphs() {
        let source = "(%? (\"try the thing\" (</> \"done\")) \"fallback plan\")";
        let mut trace = Trace::new(source);
        trace.feed(&stream(&[
            "event    prompt started · abstraction 2 · try the thing",
            "answer   no",
            "diagnostic model refused",
            "event    %? rescued 1 failure(s)",
            "event    </> closed · done",
        ]));
        let rescue = trace.steps[2].token.clone().unwrap();
        assert_eq!(&source[rescue], "%?");
        let close = trace.steps[3].token.clone().unwrap();
        assert_eq!(&source[close], "</>");
        assert_eq!(trace.steps[1].doing, Doing::Diagnostic);
    }

    /// The focused run tab, drawn by the real frame, when KAOS_SKY_SHOTS
    /// names a directory: the program beside the stream, mid-run.
    #[test]
    fn focused_run_shots() {
        use crate::{install_fonts, install_theme, Editor, Pane};
        use egui::{Pos2, Rect};
        let Some(dir) = std::env::var_os("KAOS_SKY_SHOTS") else {
            return;
        };
        let dir = std::path::PathBuf::from(dir).join("run-trace");
        std::fs::create_dir_all(&dir).unwrap();
        let source = "(~ shout (x) ($ \"Say loudly: \" x))\n\n(= topic \"Name one river.\"\n  (\"Describe it in a word.\" topic\n    -> (shout \"hello there\")))\n\n(>< \"Write a program that asks for a haiku.\")\n";
        let lines = stream(&[
            "event    prompt started · abstraction 1 · Name one river.",
            "answer   Nile",
            "event    topic bound · Nile",
            "event    prompt started · abstraction 2 · Describe it in a word.",
            "prompt   Nile",
            "answer   long",
            "event    forward value routed",
            "event    macro shout expanded · 199999 remaining",
            "event    prompt started · abstraction 2 · Say loudly: hello there",
            "answer   HELLO THERE",
            "event    prompt started · abstraction 1 · You write Rebis.",
            "prompt   ",
            "prompt   REQUEST:",
            "prompt   Write a program that asks for a haiku.",
            "answer   (\"Write a haiku about rain.\"",
            "answer     -> \"Give it a title.\")",
            "event    macro >< expanded · 199998 remaining",
            "event    prompt started · abstraction 1 · Write a haiku about rain.",
            "answer   drops on the tin roof",
            "event    forward value routed",
        ]);
        for light in [false, true] {
            let ink = Ink::in_mode(light);
            let ctx = crate::test_context();
            install_theme(&ctx, ink);
            install_fonts(&ctx);
            let mut editor = Editor::new(kaos_core::visual::Mandala::new());
            editor.ink = ink;
            let mut run = crate::runs::Run::from_parts(7, source, "", lines.clone());
            run.state = crate::runs::State::Running;
            editor.runs.runs.push(run);
            let id = editor.tabs.open("run #7", Pane::Run(7));
            editor.tabs.select(id);
            let mut atlas = crate::multiverse::shot::Atlas::default();
            for n in 0..8 {
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            Pos2::ZERO,
                            egui::vec2(1440.0, 900.0),
                        )),
                        time: Some(1.0 + n as f64 * 0.1),
                        ..Default::default()
                    },
                    |ctx| editor.frame(ctx),
                );
                atlas.absorb(&output);
                if n == 7 {
                    crate::multiverse::shot::rasterise(&ctx, output, ink, &atlas)
                        .save_png(dir.join(if light { "light.png" } else { "dark.png" }))
                        .unwrap();
                }
            }
        }
    }
}
