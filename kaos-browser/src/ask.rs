//! The question a frontend puts before a run that will browse.
//!
//! Both frontends ask it, so both get it from here: the wording, the keys, the
//! default, and what each answer means. A toggle that read one way in the
//! terminal and another in the visual editor would be two features wearing one
//! name.
//!
//! # When it is asked
//!
//! Once, before a run that may browse actually starts — not per page. A person
//! deciding "I want to see this one work" is deciding about the run, and being
//! asked again at every navigation would train them to dismiss it, which is the
//! failure mode every confirmation dialogue eventually reaches.
//!
//! # When it is not asked
//!
//! When there is nobody to answer. A parallel fan-out, a scheduled run, a
//! `kaos code` one-shot in a pipe — these inherit the configured default and
//! record that they were never asked. Blocking a headless pipeline on a
//! question no one will see is how a background job hangs until it is killed.

use crate::visibility::{Choice, Visibility};

/// What a frontend needs to draw the question.
///
/// Deliberately not a widget: the terminal draws it as a key prompt and the
/// visual editor as buttons, and the only things they must agree on are the
/// words and the answers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Question {
    /// The stance the prompt opens on, from configuration.
    pub default: Visibility,
}

impl Default for Question {
    fn default() -> Self {
        Self::new()
    }
}

impl Question {
    /// The question, starting on whatever is configured.
    #[must_use]
    pub fn new() -> Self {
        Self {
            default: Visibility::configured(),
        }
    }

    /// The sentence to show.
    #[must_use]
    pub const fn text() -> &'static str {
        Visibility::PROMPT
    }

    /// The two answers, each with the key that gives it and a label.
    ///
    /// Ordered with the default first, so a frontend that renders them in order
    /// puts the safe answer under the hand.
    #[must_use]
    pub fn answers(self) -> [Answer; 2] {
        let first = Answer::of(self.default);
        [first, Answer::of(self.default.flipped())]
    }

    /// Resolve a keypress into a decision, or `None` when the key means
    /// something else.
    ///
    /// `Enter` takes the default, which is what makes this safe to hold down
    /// through: a person who is not reading gets the configured stance rather
    /// than a window they did not want or a headless run they meant to watch.
    #[must_use]
    pub fn answer(self, key: char) -> Option<Choice> {
        match key.to_ascii_lowercase() {
            'w' | 'y' => Some(Choice::answered(Visibility::Visible)),
            'h' | 'n' => Some(Choice::answered(Visibility::Headless)),
            '\r' | '\n' => Some(Choice::answered(self.default)),
            _ => None,
        }
    }

    /// What a run gets when there is nobody to ask.
    #[must_use]
    pub fn unattended() -> Choice {
        Choice::inherited()
    }
}

/// One selectable answer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Answer {
    /// The stance this answer selects.
    pub visibility: Visibility,
    /// The key that gives it.
    pub key: char,
    /// What to show beside the key.
    pub label: &'static str,
}

impl Answer {
    /// The answer that selects one stance.
    #[must_use]
    pub const fn of(visibility: Visibility) -> Self {
        match visibility {
            Visibility::Visible => Self {
                visibility,
                key: 'w',
                label: "watch it work — a window opens",
            },
            Visibility::Headless => Self {
                visibility,
                key: 'h',
                label: "headless — same pages, no window",
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Enter must never surprise anyone. Someone holding it down through a
    /// prompt they did not read gets what they configured.
    #[test]
    fn enter_takes_the_configured_default() {
        for default in [Visibility::Headless, Visibility::Visible] {
            let question = Question { default };
            let choice = question.answer('\r').expect("enter answers");
            assert_eq!(choice.visibility, default);
            assert!(choice.asked);
        }
    }

    /// Both stances are reachable by key regardless of which is the default,
    /// or a configured default would become a decision nobody could reverse.
    #[test]
    fn either_stance_can_be_chosen_from_either_default() {
        for default in [Visibility::Headless, Visibility::Visible] {
            let question = Question { default };
            assert_eq!(
                question.answer('w').map(|c| c.visibility),
                Some(Visibility::Visible)
            );
            assert_eq!(
                question.answer('h').map(|c| c.visibility),
                Some(Visibility::Headless)
            );
        }
    }

    /// An unrelated key is not an answer. A prompt that treated every keypress
    /// as consent would launch a window on a stray arrow key.
    #[test]
    fn an_unrelated_key_decides_nothing() {
        let question = Question::default();
        for key in ['q', 'x', '1', ' ', '\t'] {
            assert_eq!(question.answer(key), None, "{key:?} should not decide");
        }
    }

    /// The default is offered first, so the safe answer is under the hand.
    #[test]
    fn the_default_answer_is_offered_first() {
        let watching = Question {
            default: Visibility::Visible,
        };
        assert_eq!(watching.answers()[0].visibility, Visibility::Visible);
        assert_eq!(watching.answers()[1].visibility, Visibility::Headless);

        let quiet = Question {
            default: Visibility::Headless,
        };
        assert_eq!(quiet.answers()[0].visibility, Visibility::Headless);
    }

    /// A run nobody could answer for is recorded as never asked, so a log can
    /// tell an unattended default from a person's decision.
    #[test]
    fn an_unattended_run_is_recorded_as_never_asked() {
        let choice = Question::unattended();
        assert!(!choice.asked);
        assert!(choice.note().ends_with("default"));
    }

    /// Escape is not a cancel here. The run is happening either way; the only
    /// question is whether you watch, so there is no third answer to give —
    /// which is why a frontend maps escape onto the default rather than
    /// inventing one.
    #[test]
    fn there_is_no_way_to_decline_the_question_only_to_answer_it() {
        let question = Question::default();
        assert!(question.answer('w').is_some());
        assert!(question.answer('h').is_some());
        assert!(question.answer('\r').is_some());
        assert_eq!(question.answers().len(), 2);
    }

    /// Each answer says what it does, not just which mode it is.
    #[test]
    fn every_answer_explains_itself() {
        for stance in [Visibility::Headless, Visibility::Visible] {
            let answer = Answer::of(stance);
            assert!(!answer.label.is_empty());
            assert_eq!(answer.visibility, stance);
        }
        assert!(Answer::of(Visibility::Visible).label.contains("window"));
        assert!(Answer::of(Visibility::Headless).label.contains("no window"));
    }
}
