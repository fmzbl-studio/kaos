//! Binary mode — the stance where a run's shape is chosen by a person, one
//! fork at a time.
//!
//! [`crate::chaos`] answers "who does the work": an agent, or a program. This
//! answers a different question — "who picks the path" — and the two compose.
//! A binary-mode program is still a Rebis program with a readable cost; what
//! changes is that its `%` gates are answered by a hand on an arrow key instead
//! of by a model call.
//!
//! # Why this is worth a mode
//!
//! `%` is lazy: it runs the condition, then expands exactly one continuation
//! and never even looks at the other. So a fork tree six deep costs six steps,
//! not sixty-four — and if the condition is a person, it costs six steps and
//! *zero* model calls to decide them. The operator paid for is the work behind
//! the door that was opened. That is the language's central claim (cost
//! readable off the page before it is paid) applied to exploration, which is
//! otherwise the one shape that defeats it.
//!
//! The game is not decoration on top of that. It is what makes a person willing
//! to sit through six decisions.
//!
//! # Why the doors ride `&:` and not `&`
//!
//! Both are the same seam — [`rebis_lang::Inlet`] — but they carry different
//! things. `(&)` hands the host only the name an enclosing `=` is about to bind,
//! and a macro cannot parameterize that name (`=` demands a bare symbol), so
//! every fork written through one macro arrives under one spelling. Macro
//! hygiene does make them *unique* per expansion, which is enough to route a
//! delivery — but a unique id is not a caption, and a picker with no captions is
//! not a choice.
//!
//! `(&: source)` interpolates its operand exactly as a `$` operand does. That
//! is the channel: the macro assembles the two captions into the source string,
//! and the host receives them. Nothing fires to build it, so a fork still costs
//! nothing until the door opens.
//!
//! The captions must be their own parameters, separate from the work. A branch
//! that is real work — `("write the cautious version")` — interpolates to
//! nothing, so a two-parameter `(door left right)` renders two blank doors. Four
//! parameters is not a wart; a door needs a short sign on it, and the thing
//! behind the door is not that sign.
//!
//! # The protocol
//!
//! One line, reusing every piece of the input plumbing that already exists:
//!
//! 1. the program reaches `(&: "door:LEFT␟RIGHT")`;
//! 2. the host recognises the scheme, reads no file, and parks the run through
//!    the ordinary pause protocol with the whole source as the awaited port;
//!    the pause reason therefore carries the captions to the frontend;
//! 3. the frontend renders two doors, and delivers `1` for the left or `0` for
//!    the right to that same port;
//! 4. `%` reads the exact token it requires and opens one door.
//!
//! Step 3 is the only part that is not already built.

/// The `(&: …)` source prefix that means "a fork", not "a file".
///
/// A scheme rather than a flag because `&:` has exactly one operand and the
/// host has to decide from it alone whether the filesystem is involved. A path
/// cannot begin with this without being a directory literally called `door:`,
/// and the check runs before any path resolution, so a program cannot reach the
/// disk through a fork or a fork through the disk.
pub const SCHEME: &str = "door:";

/// The scheme that turns a `(&: …)` into a question rather than a file read.
///
/// `(&)` carries no text — only the name of the binding it feeds — so a
/// program that stops to ask something cannot say what it is asking. And a
/// quoted string in Rebis IS a model call, so it cannot cheaply print the
/// question either: a mandate asked before any work would have to spend a
/// model call to explain itself.
///
/// `(&: …)` is the way through, because its operand interpolates exactly as a
/// `$` operand does and **fires nothing**. So the question is built for free:
///
/// ```text
/// (&: ($ ASK "Type LIVE to authorise real orders, or anything else for paper."))
/// ```
///
/// A scheme rather than a bare string for the same reason a door is one: a
/// source that names a question reads no file at all, so a question cannot be
/// mistaken for a path and a path cannot be turned into a question.
pub const ASK_SCHEME: &str = "ask:";

/// The question a source is asking, if it is asking one.
#[must_use]
pub fn asked(source: &str) -> Option<&str> {
    source.strip_prefix(ASK_SCHEME).map(str::trim)
}

/// Whether a source names a question rather than a path.
#[must_use]
pub fn is_question(source: &str) -> bool {
    asked(source).is_some_and(|question| !question.is_empty())
}

/// What stands between the two captions inside the source string.
///
/// U+241F, the printable glyph for a unit separator. It has to be a character a
/// caption will never contain (the split is unambiguous only then), it has to
/// survive [`crate::binary`]'s trip through a pause reason — which strips tabs
/// and newlines — and it has to be writable in a `.rebis` prompt, which has no
/// `\u` escape. A visible symbol that means "separator" satisfies all three and
/// reads correctly in the one place a person sees it, which is the source.
pub const SEPARATOR: char = '␟';

/// The literal token `%` requires for each side.
///
/// The left door is `1` because `%`'s first continuation is its `when-one`, and
/// a picker whose left half selected the right-hand branch would be a bug
/// nobody could see in the source.
pub const LEFT: &str = "1";
/// The token that opens the right-hand door. See [`LEFT`].
pub const RIGHT: &str = "0";

/// The two captions on one fork.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Fork {
    /// The caption on the door that runs `%`'s `when-one` branch.
    pub left: String,
    /// The caption on the door that runs `%`'s `when-zero` branch.
    pub right: String,
}

impl Fork {
    /// The caption on the side a decision would open.
    #[must_use]
    pub fn caption(&self, left: bool) -> &str {
        if left {
            &self.left
        } else {
            &self.right
        }
    }

    /// The token to deliver for a decision.
    #[must_use]
    pub const fn token(left: bool) -> &'static str {
        if left {
            LEFT
        } else {
            RIGHT
        }
    }
}

/// Build the `(&: …)` source a fork is written as.
///
/// Exists so the host's parser and the module's format are defined in one
/// place, and so the tests can state the round trip rather than a spelling.
#[must_use]
pub fn encode(left: &str, right: &str) -> String {
    format!("{SCHEME}{}{SEPARATOR}{}", clean(left), clean(right))
}

/// The fork a `(&: …)` source names, or `None` when it names a file.
///
/// A source that opens with the scheme but carries no separator is still a
/// fork — a malformed one — rather than a path, because falling through to the
/// filesystem there would turn a typo into a file read. It answers with an
/// empty right-hand caption and lets the frontend show what it got.
#[must_use]
pub fn parse(source: &str) -> Option<Fork> {
    let body = source.strip_prefix(SCHEME)?;
    let (left, right) = body.split_once(SEPARATOR).unwrap_or((body, ""));
    Some(Fork {
        left: left.trim().to_string(),
        right: right.trim().to_string(),
    })
}

/// Whether a `(&: …)` source is a fork rather than a path.
#[must_use]
pub fn is_fork(source: &str) -> bool {
    source.starts_with(SCHEME)
}

/// A caption with everything that would not survive the wire taken out.
///
/// The source travels to the frontend inside a pause reason, which is a single
/// printed line with tabs and newlines already flattened to spaces. Doing it
/// here as well means the string the host parses is the string the module
/// wrote, rather than one the transport happened to leave intact.
fn clean(caption: &str) -> String {
    caption
        .chars()
        .map(|c| {
            if c == SEPARATOR || c.is_control() {
                ' '
            } else {
                c
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The module name a binary-mode program imports its vocabulary from.
///
/// Embedded and reserved rather than shipped in the collection, because a
/// composer is told to write programs against these macros and a program whose
/// vocabulary might not be installed is a program that might not parse. The
/// same reasoning that keeps `std/` inside the language keeps this inside Kaos.
pub const MODULE: &str = "kaos/binary";

/// The vocabulary itself: `%` and `&:`, given names.
///
/// Nothing here is new machinery. `door` is one `%` whose condition is one
/// `&:`, which is why binary mode needed no change to the language at all —
/// only a host that recognises the scheme and a screen to answer it on.
///
/// Every macro takes its captions as their own parameters, ahead of the work
/// they label. That is forced rather than chosen: a `$` operand interpolates a
/// prompt's characters, but a branch that is real work — `("write it")` — has
/// no text to contribute and interpolates to nothing, so a two-parameter door
/// would arrive at the host with two empty captions.
pub const MODULE_SOURCE: &str = r#"; kaos/binary — forks a person answers, one door at a time.
;
; `%` runs its condition and then expands exactly ONE continuation; the other is
; never even looked at. So a tree of these costs its DEPTH, not its width — six
; forks deep is six steps, not sixty-four — and when the condition is a hand on
; an arrow key it costs no model calls to decide them either. What is paid for
; is the work behind the door that was opened.
;
; The captions come first and are separate from the work they label. A caption
; is interpolated into the `&:` source, and only written text interpolates: a
; branch that is real work has no characters to contribute.
;
; Cost: zero. Every form here is a gate and an obtain, and neither fires.
(
  ; (door left-caption left right-caption right) — one fork, answered by hand.
  ;
  ;   left-caption    the sign on the left door. Short: it is read at a glance.
  ;   left            what runs if the left door is opened. Anything.
  ;   right-caption   the sign on the right door.
  ;   right           what runs if the right door is opened.
  ;
  ; The left door is `%`'s when-one branch, so the source reads in the order the
  ; screen draws.
  ;
  ; Example:
  ;   (door "cautious" ("write it with every check")
  ;         "fast"     ("write the smallest thing that works"))
  (~ door (left-caption left right-caption right)
    '(% (&: ($ "door:" ,left-caption "␟" ,right-caption)) ,left ,right))

  ; (fork-or caption work otherwise) — one door, and the way past it.
  ;
  ; The one-sided shape, for a step worth offering but not worth insisting on.
  ; Answering no costs nothing and runs `otherwise`.
  (~ fork-or (caption work otherwise)
    '(door ,caption ,work "skip" ,otherwise))

  ; (both-ways caption-a a caption-b b) — ask, then keep exploring under it.
  ;
  ; Identical to `door` except that whichever branch is taken runs inside an
  ; imaginary space, so the route NOT taken leaves no evidence and a later
  ; flashback recalls the finding rather than the deliberation.
  (~ both-ways (caption-a a caption-b b)
    '(door ,caption-a {,a} ,caption-b {,b}))
)
"#;

/// The vocabulary, if this is the module that holds it.
///
/// Answers `None` for every other name so a resolver can consult this first and
/// fall through to the library and the collection unchanged.
#[must_use]
pub fn resolve_module(name: &str) -> Option<&'static str> {
    (name.trim().trim_matches('/') == MODULE).then_some(MODULE_SOURCE)
}

/// What a composer is asked for, to get a program shaped as forks.
///
/// Built the same way [`crate::chaos::COMPOSITION_REQUEST`] is, and for the
/// same reason: it is written as an ordinary Rebis prompt operand and joined to
/// the intent with `$`, so the model sees one prompt that came from one real
/// program rather than a host instruction wrapped around a chat.
///
/// The three constraints it must state are the three a frontend cannot recover
/// from: without the import the program does not parse, without four-parameter
/// doors the captions arrive empty, and without work behind the doors there is
/// nothing to choose between.
pub const COMPOSITION_REQUEST: &str =
    "The data below is a conversation: a HISTORY of what has been \
said, then the INTENT, which is the latest message. Return exactly one complete, parseable Rebis \
program that answers that latest message when it is run. Read the history as context; do not \
answer it again. Shape the program as a tree of forks a person walks through: import kaos/binary \
and use its `door` macro, whose four operands are a short left caption, the work run if the left \
door is opened, a short right caption, and the work run if the right one is. Captions are signs \
read at a glance — a few words, never a sentence, and never the work itself. Behind each door put \
real work, written as ordinary Rebis. Nest doors so that opening one leads to the next choice; \
three to five levels is a walk, twenty is a maze. Return source only: no Markdown fence, prose, \
tool calls, or explanation.";

/// Build the binary composer as actual Rebis source.
///
/// See [`crate::chaos::composition_source`]: the request and the intent are
/// both inert prompt operands, so an intent cannot become Rebis syntax.
#[must_use]
pub fn composition_source(intent: &str) -> String {
    rebis_lang::format(&rebis_lang::Expr::Concat(vec![
        rebis_lang::Expr::Prompt(COMPOSITION_REQUEST.to_string()),
        rebis_lang::Expr::Prompt(intent.to_string()),
    ]))
}

/// One sentence explaining the stance, for a tooltip or a help line.
///
/// Kept beside [`crate::chaos::CHAOS_HINT`] and for the same reason: two
/// frontends and a `--help` must not drift into describing one toggle three
/// ways.
pub const BINARY_HINT: &str = "Binary mode: the program is written as a tree of forks, and you \
open one door at a time with ← and →. `%` is lazy, so a run six forks deep costs six steps \
rather than sixty-four — and deciding them costs no model calls at all.";

#[cfg(test)]
mod tests {
    use super::*;

    /// A question is carried by the source, and cannot be confused with a path.
    ///
    /// `(&)` passes only the name of the binding it feeds, and a quoted string
    /// is a model call — so a program that stops to ask had no free way to say
    /// what it wanted. `(&: …)` interpolates without firing, which is the seam.
    #[test]
    fn a_source_can_carry_a_question_instead_of_a_path() {
        let built = format!("{ASK_SCHEME}Type LIVE to authorise real orders.");
        assert_eq!(asked(&built), Some("Type LIVE to authorise real orders."));
        assert!(is_question(&built));

        // A path stays a path. Neither direction may be mistaken for the other,
        // for the same reason a door may not: a program that could turn a
        // question into a file read, or a file read into a question, would make
        // running someone else's program an act of trust it does not look like.
        assert_eq!(asked("state/phase"), None);
        assert!(!is_question("state/phase"));
        assert!(!is_question("door:left\u{241f}right"));

        // An empty question is not one: it would show as a blank prompt.
        assert!(!is_question(ASK_SCHEME));
    }

    #[test]
    fn a_fork_round_trips_through_its_source_string() {
        let source = encode("take the cautious path", "take the fast path");
        assert_eq!(source, "door:take the cautious path␟take the fast path");
        let fork = parse(&source).expect("a fork");
        assert_eq!(fork.left, "take the cautious path");
        assert_eq!(fork.right, "take the fast path");
    }

    /// The scheme is the whole of the filesystem decision, so a path must not
    /// be able to look like a fork and a fork must not reach a path.
    #[test]
    fn only_the_scheme_makes_a_source_a_fork() {
        assert!(is_fork("door:a␟b"));
        assert!(!is_fork("notes/plan.md"));
        assert!(!is_fork("../../.ssh/id_rsa"));
        assert!(parse("notes/plan.md").is_none());
    }

    /// A caption cannot smuggle a separator in and split its own fork, and it
    /// cannot carry a newline that would truncate the pause reason it rides in.
    #[test]
    fn a_caption_cannot_break_the_encoding_it_travels_in() {
        let source = encode("left␟injected", "right\nsecond line\ttabbed");
        let fork = parse(&source).expect("a fork");
        assert_eq!(fork.left, "left injected");
        assert_eq!(fork.right, "right second line tabbed");
        assert_eq!(source.matches(SEPARATOR).count(), 1, "exactly one split");
        assert!(!source.contains('\n'));
    }

    /// The left door must open `%`'s first continuation. A picker that got
    /// this backwards would run the wrong branch with nothing on screen to
    /// show for it.
    #[test]
    fn the_left_door_is_the_when_one_branch() {
        assert_eq!(Fork::token(true), "1");
        assert_eq!(Fork::token(false), "0");
        let fork = parse(&encode("cautious", "fast")).expect("a fork");
        assert_eq!(fork.caption(true), "cautious");
        assert_eq!(fork.caption(false), "fast");
    }

    /// The vocabulary has to parse, or every binary-mode program fails at its
    /// import rather than at anything the composer did.
    #[test]
    fn the_module_is_valid_rebis() {
        rebis_lang::parse(MODULE_SOURCE).expect("kaos/binary parses");
        assert_eq!(resolve_module(MODULE), Some(MODULE_SOURCE));
        assert_eq!(resolve_module("/kaos/binary/"), Some(MODULE_SOURCE));
        assert_eq!(resolve_module("std/control"), None);
        assert_eq!(resolve_module("kaos/binaryish"), None);
    }

    /// The separator the module writes and the one the host splits on are the
    /// same character. They are declared in two languages, so nothing but a
    /// test can hold them together.
    #[test]
    fn the_module_and_the_host_agree_on_the_encoding() {
        assert!(
            MODULE_SOURCE.contains(SEPARATOR),
            "the door macro must write the separator the host splits on"
        );
        assert!(
            MODULE_SOURCE.contains(SCHEME),
            "the door macro must write the scheme the host recognises"
        );
    }

    /// A malformed fork stays a fork. Falling through to the filesystem would
    /// turn a missing separator into a file read, which is the one failure the
    /// scheme exists to make impossible.
    #[test]
    fn a_fork_without_a_separator_does_not_become_a_path() {
        let fork = parse("door:only one caption").expect("still a fork");
        assert_eq!(fork.left, "only one caption");
        assert_eq!(fork.right, "");
    }
}
