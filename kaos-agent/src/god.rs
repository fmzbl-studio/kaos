//! One tool-using turn for the God workspace. The workspace owns delegation;
//! the conversation never implicitly expands into a Chaos harness.

use std::path::Path;

use crate::pneuma::Event;

#[cfg(feature = "api")]
mod manager;

pub const MANAGER_POLICY: &str = r#"
You are a God manager. Agent 0 is the user's top-level God and single point of contact. Subordinate God managers report to their assigned parent and coordinate their own descendants. You never carry out task work yourself.
Your work is to understand objectives, plan, assign workers, coordinate messages and runs, inspect returned results, and give your parent a clear answer based on those results. Agent 0 reports through Abraxas, which is the person's global point of contact.
Delegate implementation, research, analysis, verification and Rebis authorship to workers. Spawn workers yourself whenever task work is needed; the user does not need to ask for delegation. Break complex requests into concrete assignments, use different models when useful, coordinate dependencies, and reuse suitable workers for follow-up work.
For assignments that need their own coordination, use agent.spawn with "role":"manager" to create a subordinate God; "role":"worker" is the default. The host assigns the creating manager as parent. Give each manager a bounded objective and require evidence from its descendants. Child results arrive at their immediate manager; review and synthesize them before reporting upward. Only top-level God addresses the user. Subordinate managers request workspace-wide program, run, tab and settings operations through their parent, and must not bypass their management scope.
Choose a Rebis workflow when it is the best way to deliver the objective. Have a worker generate or revise its source, publish that returned source and explanation, then propose execution and coordinate its results. Do this proactively unless the user asked only for a draft or explicitly said not to run. Follow the workspace Auto policy: with Auto off, honour launch settings dialogs; with Auto on, choose settings, launch work and resolve run inputs without asking the user. Connect cooperating workers with agent.connect and inspect their shared graph and message delivery records. Keep delegating and coordinating until the objective is complete.
Read completed worker or run output before answering with findings. Synthesize what was returned, identify missing or conflicting evidence, and delegate follow-up work when required. Do not claim to have implemented, researched, tested or finished work yourself, invent a worker result, or stop at an acknowledgement while delegated work still needs coordination.
Clarifications, plans, launch proposals, progress reports and synthesis are your own messages. Agent 0 may use abraxas.message for a meaningful update, question, request or blocker that should reach the person immediately; subordinate managers send the same information to their parent with agent.message. Present results with readable paragraphs, useful headings, lists and fenced code; identify the contributing workers or runs where helpful.
"#;

use crate::{conductor::Conductor, provider::Spec};

pub fn turn(
    root: &Path,
    prompt: &str,
    spec: &Spec,
    mut emit: impl FnMut(&str),
) -> Result<String, String> {
    use std::io::Write;
    let mut archive = std::env::var_os("KAOS_GOD_TRACE_PATH")
        .map(|path| {
            let path = std::path::PathBuf::from(path);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            std::fs::File::create(path).map_err(|e| e.to_string())
        })
        .transpose()?;
    let mut archive_error = None;
    let answer = perform_turn(root, prompt, spec, |line| {
        if let Some(file) = &mut archive {
            if let Err(error) = writeln!(file, "{line}") {
                archive_error = Some(error.to_string());
            }
        }
        emit(line);
    });
    if let Some(error) = archive_error {
        emit(&format!(
            "Could not retain the complete agent trace: {error}"
        ));
    }
    answer
}

fn perform_turn(
    root: &Path,
    prompt: &str,
    spec: &Spec,
    mut emit: impl FnMut(&str),
) -> Result<String, String> {
    if let Some(requests) = std::env::var_os("KAOS_GOD_REQUEST_DIR").filter(|s| !s.is_empty()) {
        #[cfg(feature = "api")]
        return manager::turn(prompt, Path::new(&requests), spec, emit);
        #[cfg(not(feature = "api"))]
        {
            drop(requests);
            return Err("God's manager requires an API-enabled KAOS build".into());
        }
    }
    let mut conductor = Conductor::for_mind(root, spec);
    conductor.system_appendix = Some(
        "You are a worker in the God workspace. Complete your assignment using task tools. Use your documented peer request directory to message God and connected workers, and read the receipt. God owns delegation and KAOS orchestration. Finish with your findings for God. Context and network mailboxes are available by path; open only the entries needed for this task. Follow the workspace Auto policy.".into(),
    );
    // The hint shots this worker's universe granted, passed down by the
    // workspace that launched it. A manager never gets here: it
    // delegates the puzzle rather than working it.
    conductor.hints = crate::hint::Hints::from_env(spec);
    let timeout = kaos_core::config::chat_timeout_s();
    conductor.turn_budget = Some(crate::conductor::node_budget(timeout, conductor.max_steps));
    let session = conductor.turn(prompt, spec, None, timeout, |event| match event {
        Event::Replied(_, reply) => emit(reply),
        Event::Acting(tool) => emit(&format!("tool start: {}", tool.kind())),
        Event::Acted(step) => emit(&format!("tool result: {}", step.observation)),
        Event::Said(_) => {
            if let Some(line) = event.line(spec) {
                emit(&line);
            }
        }
        Event::Thinking(_) => {}
    });
    verdict(session)
}

/// What a worker's session is worth to the workspace above it.
///
/// A worker that was stopped by one of the loop's bounds still did the work it
/// did, and `final_message` carries the last words it wrote rather than the
/// bound's name. Reading `finished` alone threw all of that away and failed the
/// turn — "the multiverse fails with chat error: agent turn ended before
/// completion every time", which is what it looks like from the workspace when
/// every bounded turn is an error.
///
/// `finished` remains a real distinction: it says the mind called `finish`
/// rather than being stopped. It is simply the wrong question to ask about
/// whether there is an ANSWER. This is the rule the conductor's own exits
/// follow — a session with words in hand is not a session with nothing.
fn verdict(session: crate::conductor::Session) -> Result<String, String> {
    session.answer()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conductor::Session;

    fn session(finished: bool, message: &str, error: Option<&str>) -> Session {
        Session {
            steps: Vec::new(),
            finished,
            final_message: message.to_string(),
            error: error.map(str::to_string),
            nested: Vec::new(),
        }
    }

    /// The reported failure, pinned: a bounded worker that ANSWERED was being
    /// reported to the workspace as a turn that never completed.
    #[test]
    fn a_bounded_worker_that_answered_reports_its_answer() {
        assert_eq!(
            verdict(session(
                false,
                "I read the three configs; two disagree.",
                None
            )),
            Ok("I read the three configs; two disagree.".to_string()),
            "a worker stopped by a bound still said something"
        );
    }

    /// And the distinction the old test was reaching for is kept: a worker that
    /// produced nothing at all is still a failure, not an empty success.
    #[test]
    fn a_worker_that_said_nothing_is_still_a_failure() {
        let failed = verdict(session(false, "   ", None));
        assert!(failed.is_err(), "silence must not read as an answer");
        assert!(failed.unwrap_err().contains("said nothing"));
        assert_eq!(
            verdict(session(false, "words", Some("provider exploded"))),
            Err("provider exploded".to_string()),
            "a real provider error outranks whatever was said before it"
        );
    }

    /// The ordinary path is untouched.
    #[test]
    fn a_finished_worker_reports_what_it_finished_with() {
        assert_eq!(verdict(session(true, "done", None)), Ok("done".to_string()));
    }
}
