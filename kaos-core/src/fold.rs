//! The shared wire format for collapsible model-work sections.
//!
//! The terminal and visual front ends render the same child-process stream. A
//! record-separator marker starts a section and a matching close marker ends
//! it; ordinary model/tool text remains ordinary text. Keeping classification
//! here prevents either front end from drifting away from the protocol.

/// How many lines of a closed section stand in view.
///
/// A collapsed section used to show only its summary — "model turn 3 · 40
/// lines" — which says that a step happened and nothing about what it was. So
/// following a working turn meant expanding every section in case it was the
/// one that mattered, and collapsing it again. A few lines is usually the whole
/// answer to "what is it doing", and the ones that need more are then the ones
/// worth opening.
///
/// Three, because it is the shortest run that reliably carries a gesture and its
/// subject — a command and the head of its output, a file and the first line of
/// its diff. Two truncates most of them mid-thought; six is the section again,
/// at which point collapsing it bought nothing.
///
/// Here rather than in either front end because both draw the same sections from
/// the same markers, and a preview that was three lines on one screen and six on
/// the other would make them disagree about what a step looked like.
pub const PREVIEW_LINES: usize = 3;

/// How a section carrying the model's own text names itself.
///
/// Recognised rather than merely displayed, because this one section previews
/// its END. Everywhere else the opening lines say what a step WAS, which is
/// what you want of something finished; a stream that is still arriving is
/// interesting at the other end, and previewing its first three lines would
/// pin the view to whatever it said a minute ago and never move again.
pub const STREAM_SUFFIX: &str = "model text, as it arrives";

/// Is this section the model's own text, still arriving?
#[must_use]
pub fn is_stream_section(title: &str) -> bool {
    title.trim_end().ends_with(STREAM_SUFFIX)
}

/// One preview line, cut to a width that cannot push a panel wider.
///
/// Cut rather than wrapped: a preview that wraps to four rows is not a preview,
/// and one enormous observation — a `find` across a build directory — would
/// otherwise make the closed section taller than the open one. The cut is
/// visible, because a line that silently ends is one a reader will trust as
/// complete.
#[must_use]
pub fn preview_line(line: &str) -> String {
    const KEEP: usize = 96;
    let line = line.trim();
    if line.chars().count() <= KEEP {
        return line.to_string();
    }
    format!("{}\u{2026}", line.chars().take(KEEP).collect::<String>())
}

const RS: char = '\u{1e}';
const US: char = '\u{1f}';
const OPEN_TAG: &str = "FOLD_OPEN";
const CLOSE_TAG: &str = "FOLD_CLOSE";
/// A line that must stay OUT of whatever section is open.
///
/// Test-only, like `OPEN_TAG`: both carry a payload, so `classify` strips the
/// tag and its separator together as one literal rather than composing them.
#[cfg(test)]
const SAY_TAG: &str = "FOLD_SAY";

/// One line from a child stream.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Marker<'a> {
    /// Begin a section with this visible summary.
    Open(&'a str),
    /// End the innermost section.
    Close,
    /// A line that belongs at the TOP level, whatever is open around it.
    ///
    /// The narration an agent writes about its own progress is the case this
    /// exists for. It is emitted from inside the step trace, which is where the
    /// information is, but it is not FOR the person reading the trace — it is
    /// for the person who is not reading it, watching a long turn and wanting
    /// to know what is happening. A status line inside a collapsed section is a
    /// status line nobody sees.
    Loud(&'a str),
    /// Ordinary output, including ANSI-bearing output.
    Line(&'a str),
}

/// The line that opens a folded section titled `title`.
#[must_use]
pub fn open(title: &str) -> String {
    format!("{RS}{OPEN_TAG}{US}{title}")
}

/// The line that closes the innermost open section.
#[must_use]
pub fn close() -> String {
    format!("{RS}{CLOSE_TAG}")
}

/// Classify one raw stream line. Only an exact control-led marker is special;
/// a model mentioning the marker words in normal prose remains content.
#[must_use]
pub fn classify(line: &str) -> Marker<'_> {
    if let Some(rest) = line.strip_prefix(RS) {
        if let Some(summary) = rest.strip_prefix("FOLD_OPEN\u{1f}") {
            return Marker::Open(summary);
        }
        if rest == CLOSE_TAG {
            return Marker::Close;
        }
        if let Some(said) = rest.strip_prefix("FOLD_SAY\u{1f}") {
            return Marker::Loud(said);
        }
    }
    Marker::Line(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_the_wire_markers() {
        assert_eq!(
            classify(&format!("{RS}{OPEN_TAG}{US}model turn 1")),
            Marker::Open("model turn 1")
        );
        assert_eq!(classify(&format!("{RS}{CLOSE_TAG}")), Marker::Close);
    }

    #[test]
    fn a_loud_line_is_its_own_marker_and_carries_its_text() {
        assert_eq!(
            classify(&format!("{RS}{SAY_TAG}{US}\u{25c7} read src/tui.rs")),
            Marker::Loud("\u{25c7} read src/tui.rs")
        );
        // Without the control lead-in it is content, like every other tag.
        assert!(matches!(classify("FOLD_SAY x"), Marker::Line(_)));
    }

    #[test]
    fn leaves_plain_text_alone() {
        assert_eq!(
            classify("FOLD_OPEN not a marker"),
            Marker::Line("FOLD_OPEN not a marker")
        );
    }
}

#[cfg(test)]
mod preview_tests {
    use super::{preview_line, PREVIEW_LINES};

    #[test]
    fn a_preview_is_cut_rather_than_wrapped() {
        assert_eq!(preview_line("  a short line  "), "a short line");
        let long = preview_line(&"x".repeat(400));
        assert!(long.chars().count() < 120, "{}", long.chars().count());
        assert!(long.ends_with('\u{2026}'), "the cut is visible: {long}");
    }

    /// Both front ends read this one number, so a step looks the same on either
    /// screen.
    #[test]
    fn the_preview_is_short_enough_to_still_be_a_preview() {
        const { assert!(PREVIEW_LINES >= 2 && PREVIEW_LINES <= 5) };
    }

    /// The text stream is recognised by both front ends, so both preview its
    /// newest lines rather than its oldest.
    #[test]
    fn the_text_stream_names_itself() {
        use super::{is_stream_section, STREAM_SUFFIX};
        assert!(is_stream_section(&format!("claude · {STREAM_SUFFIX}")));
        assert!(is_stream_section(&format!("claude · {STREAM_SUFFIX}  ")));
        assert!(!is_stream_section("claude · visible model/tool work"));
        assert!(!is_stream_section("model turn 1"));
    }
}
