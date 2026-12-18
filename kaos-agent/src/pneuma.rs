//! Pneuma runs agent turns for chat, Abraxas and Multiverse workers.
//!
//! [`Conductor::bind`] derives memory and token limits from the selected
//! model. [`Conductor::turn`] applies host policies, attachments and prompt
//! caching. [`Event::line`] formats progress for each interface.
use crate::backend::Sampling;
use crate::conductor::{Conductor, Narration, Session, Step, Tool};
use crate::provider::Spec;

pub mod turn_contract;
pub mod allowance;

/// Something that happened in a turn, in the order it happened.
pub enum Event<'a> {
    /// The mind is being asked for its next move; the number is the call's.
    Thinking(usize),
    /// The mind's whole reply, as evidence for a trace.
    Replied(usize, &'a str),
    /// An action is about to run.
    Acting(&'a Tool),
    /// An action has run.
    Acted(&'a Step),
    /// A step or a decision, said to the person.
    Said(&'a Narration),
}

impl Event<'_> {
    /// The line a stream carries for this event, in the grammar every surface
    /// already reads (`kaos_agent::progress::narration` and `activity`).
    ///
    /// `None` for an event that is evidence rather than narration.
    #[must_use]
    pub fn line(&self, spec: &Spec) -> Option<String> {
        match self {
            Event::Thinking(call) => Some(format!(
                "model    generating turn {call} · {}",
                spec.canonical()
            )),
            Event::Acting(tool) => Some(format!("doing    {}", crate::progress::doing(tool))),
            Event::Said(say) => Some(format!("{} {}", Narration::TAG, say.activity_line())),
            Event::Replied(..) | Event::Acted(_) => None,
        }
    }
}

impl Conductor<'_> {
    /// A conductor for `spec` in `root`, with the budgets the mind implies.
    #[must_use]
    pub fn for_mind(root: impl Into<std::path::PathBuf>, spec: &Spec) -> Conductor<'static> {
        let mut conductor = Conductor::new(root);
        conductor.bind(spec);
        conductor
    }

    /// Set what follows from which mind is answering.
    ///
    /// Working memory is sized from the model's window. The token ceiling is a
    /// cost bound, so it is set only for a mind that bills: on local inference
    /// there is no bill to cap and a ceiling only stops working turns.
    pub fn bind(&mut self, spec: &Spec) {
        #[cfg(feature = "api")]
        {
            self.context_bytes = Some(spec.agent_context_bytes());
        }
        self.turn_tokens = spec
            .kind
            .bills_tokens()
            .then(crate::conductor::node_token_budget)
            .flatten();
    }

    /// Run one turn for `spec`, reporting everything to `on_event`.
    ///
    /// Stateless about the surface: whatever a caller set on this conductor is
    /// the difference, and the loop underneath is the same for all of them.
    pub fn turn(
        &self,
        task: &str,
        spec: &Spec,
        sampling: Option<Sampling>,
        timeout_s: u64,
        on_event: impl FnMut(Event<'_>),
    ) -> Session {
        let on_event = std::cell::RefCell::new(on_event);
        let emit = |event: Event<'_>| (on_event.borrow_mut())(event);
        self.run_agent_with_progress(
            task,
            spec,
            sampling,
            timeout_s,
            |call| emit(Event::Thinking(call)),
            |call, reply| emit(Event::Replied(call, reply)),
            |tool| emit(Event::Acting(tool)),
            |step| emit(Event::Acted(step)),
            |say| emit(Event::Said(say)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The lines must stay in the grammar the surfaces read, or a step would
    /// reach the stream and be drawn by none of them.
    #[test]
    fn every_line_is_read_by_the_shared_progress_grammar() {
        let spec = Spec::parse("openrouter:test/model");
        let say = Narration::decision("Winding up: the budget is spent.".into());
        let said = Event::Said(&say).line(&spec).unwrap();
        assert!(Narration::is_one(&said));
        assert_eq!(
            crate::progress::narration(&said).as_deref(),
            Some("Winding up: the budget is spent.")
        );
        let tool = Tool::ReadFile {
            path: "src/lib.rs".into(),
        };
        let doing = Event::Acting(&tool).line(&spec).unwrap();
        assert_eq!(
            crate::progress::activity(&doing).as_deref(),
            Some("Reading `src/lib.rs`.")
        );
        let thinking = Event::Thinking(1).line(&spec).unwrap();
        assert!(crate::progress::activity(&thinking).is_some());
    }

    #[test]
    fn a_stopped_turn_with_words_is_an_answer_and_one_without_is_not() {
        let session = |finished, words: &str, error: Option<&str>| Session {
            steps: Vec::new(),
            finished,
            final_message: words.into(),
            error: error.map(str::to_string),
            nested: Vec::new(),
        };
        assert_eq!(
            session(false, "Done: A. Not done: B.", None)
                .answer()
                .unwrap(),
            "Done: A. Not done: B."
        );
        assert!(session(false, "  ", None).answer().is_err());
        assert!(session(true, "words", Some("wire")).answer().is_err());
    }

    /// One door, both ceilings: the cost bound exists only where tokens cost.
    #[test]
    fn the_token_ceiling_follows_the_mind() {
        let root = std::env::temp_dir();
        assert!(
            Conductor::for_mind(&root, &Spec::parse("ollama:llama3.2:3b"))
                .turn_tokens
                .is_none()
        );
        assert!(
            Conductor::for_mind(&root, &Spec::parse("openrouter:test/model"))
                .turn_tokens
                .is_some()
        );
    }
}
