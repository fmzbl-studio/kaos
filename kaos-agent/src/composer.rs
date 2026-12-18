//! Rebis-native intent composition.
//!
//! Chaos mode is a Rebis program, not a host instruction appended to a chat.
//! The composer constructs one `($ prompt intent)` expression, runs it through
//! the ordinary Rebis oracle, and adopts only a response that parses as Rebis.
//! This keeps model output on the data side of the execution boundary: prose is
//! never executable, and a generated program is still only source until the
//! caller explicitly runs it.

use std::cell::RefCell;
use std::time::Duration;

use crate::backend::Sampling;
use crate::provider::Spec;

/// How many times a composition is asked for before the caller is told it
/// failed.
///
/// Three, because the failure this exists for is a FORMAT slip — a bare fence,
/// an empty block, an apology — and a model shown its own malformed reply
/// alongside the rule it broke usually gets it right on the next draw. Three
/// rather than more: past that the model is not slipping, it cannot do the
/// task, and the honest answer is the error rather than another minute of
/// spending. A retry is not free, and neither is a chat turn that hangs.
const COMPOSITION_ATTEMPTS: usize = 3;

/// Compose one user intent into validated Rebis source.
pub fn compose_program(
    spec: &Spec,
    intent: &str,
    timeout: Duration,
    sampling: Sampling,
) -> Result<String, String> {
    compose_retrying(
        spec,
        intent,
        kaos_core::chaos::composition_source,
        timeout,
        sampling,
    )
}

/// Ask for a program, and ask again with the correction when what came back was
/// not one.
///
/// The retry is here rather than in each caller because every caller wants it
/// and none of them can express it: the reason a reply was refused is known
/// only at the validation boundary, and the correction has to reach the model
/// through the composer source, which only this module builds. Before this, a
/// model that answered with an untagged fence failed the whole turn — a chat
/// message lost to a formatting slip, with the composer never told what it did
/// wrong.
///
/// `build` turns an intent into composer source; the feedback is appended to
/// the INTENT rather than to the built source, so it arrives as another data
/// field inside the same `($ …)` program instead of as a host instruction
/// spliced into syntax.
fn compose_retrying(
    spec: &Spec,
    intent: &str,
    build: impl Fn(&str) -> String,
    timeout: Duration,
    sampling: Sampling,
) -> Result<String, String> {
    compose_retrying_with(intent, build, sampling, |source, sampling| {
        draw(spec, source, timeout, sampling)
    })
}

/// The retry policy, with the model call passed in.
///
/// Separated from [`compose_retrying`] so the policy can be tested against
/// scripted replies: what it does with a malformed reply, how many times it
/// asks, which error it reports, and whether the retry differs from the attempt
/// that failed are all decisions worth pinning, and none of them are reachable
/// through a real provider in a test.
fn compose_retrying_with(
    intent: &str,
    build: impl Fn(&str) -> String,
    sampling: Sampling,
    mut draw: impl FnMut(&str, Sampling) -> Result<String, String>,
) -> Result<String, String> {
    let mut intent = intent.to_string();
    // The caller's draw is the FIRST attempt, unchanged. Chaos seeds it per
    // generation so a regenerated program genuinely differs from the one that
    // was rejected; replacing it here would undo that.
    let mut sampling = sampling;
    let mut first_error: Option<String> = None;
    for attempt in 0..COMPOSITION_ATTEMPTS {
        // A provider failure is not a format slip, so `?` rather than another
        // attempt: the model never spoke, there is nothing to correct, and
        // another draw would only ask the same broken transport again. Retrying
        // transient provider errors is `provider`'s own job, on its own ladder.
        let reply = draw(&build(&intent), sampling)?;
        match kaos_core::chaos::valid_program(&reply) {
            Ok(program) => return Ok(program),
            Err(error) => {
                // The FIRST failure is the one reported if every attempt
                // fails. The last is the least informative: by then the intent
                // carries two rounds of correction, and the reply is a model
                // confused by its own feedback rather than one making the
                // original mistake.
                if first_error.is_none() {
                    first_error = Some(error.clone());
                }
                if attempt + 1 == COMPOSITION_ATTEMPTS {
                    break;
                }
                intent.push_str(&kaos_core::chaos::malformed_feedback(&error, &reply));
                // A new draw as well as new words. A seeded, low-temperature
                // model handed almost the same prompt will repeat almost the
                // same reply, so a retry on the same seed is a retry that
                // cannot succeed.
                sampling.seed = Some(
                    sampling
                        .seed
                        .unwrap_or_default()
                        .wrapping_add(attempt as u64 + 1),
                );
            }
        }
    }
    Err(first_error.unwrap_or_else(|| "Rebis composer returned no source".to_string()))
}

/// Compose one user intent into a program shaped as forks a person walks.
///
/// The same composition, asked for differently. Everything downstream is
/// identical — the composer source is a real `($ …)` program, the reply must
/// parse before a host may adopt it — because binary mode changes what the
/// program is shaped like, not what a generated program is allowed to be.
pub fn compose_binary_program(
    spec: &Spec,
    intent: &str,
    timeout: Duration,
    sampling: Sampling,
) -> Result<String, String> {
    compose_retrying(
        spec,
        intent,
        kaos_core::binary::composition_source,
        timeout,
        sampling,
    )
}

/// One composition draw: run the composer program and answer the model's raw
/// reply, unvalidated.
///
/// Validation is the caller's, so a refused reply can be shown back to the
/// model. This was `compose_with`, which validated and returned — leaving no
/// seam at which a correction could be made.
fn draw(
    spec: &Spec,
    source: &str,
    timeout: Duration,
    sampling: Sampling,
) -> Result<String, String> {
    let source = source.to_string();
    let expression = rebis_lang::parse(&source)
        .map_err(|error| format!("internal composer source is invalid: {error}"))?;
    let oracle = CompletionOracle {
        spec,
        timeout,
        sampling,
        system: composer_system(),
        error: RefCell::new(None),
    };
    let mut record = rebis_lang::Record::from_texts::<&str>(&[]);
    let result = rebis_lang::orchestrate_with_limits(
        &expression,
        &mut record,
        &oracle,
        &rebis_lang::NoModules,
        rebis_lang::RuntimeLimits::standard()
            .with_context_visits(kaos_core::chat::context_visit_limit()),
        &mut |_| {},
    );
    if let Some(error) = oracle.error.into_inner() {
        return Err(error);
    }
    if let Some(diagnostic) = result.diagnostics.first() {
        return Err(format!("Rebis composer failed: {diagnostic}"));
    }
    let reply = result
        .output
        .or_else(|| {
            result
                .firings
                .into_iter()
                .rev()
                .find_map(|firing| firing.answer)
        })
        .filter(|reply| !reply.trim().is_empty())
        .ok_or_else(|| "Rebis composer returned no source".to_string())?;
    Ok(reply)
}

/// The one provider call in a chat turn that writes Rebis source.
///
/// The generated program's nodes execute the work it describes; they are not
/// asked to author Rebis, and attaching the full reference to each of them
/// would multiply its cost by every node in the run. The composer is different:
/// it must know the language to produce parseable source. Keep the reference
/// at this boundary, once per composition, and only when the conversation's
/// `KAOS_REBIS_KNOWLEDGE` setting explicitly enables it.
fn composer_system() -> String {
    kaos_core::chat::DEFAULT_CONTEXT.augment_system_with_library("")
}

struct CompletionOracle<'a> {
    spec: &'a Spec,
    timeout: Duration,
    sampling: Sampling,
    system: String,
    error: RefCell<Option<String>>,
}

impl rebis_lang::Oracle for CompletionOracle<'_> {
    fn try_fire_call(&self, request: rebis_lang::OracleCall<'_>) -> Result<Option<String>, String> {
        let projected = self.spec.project_rebis_input(request.prompt, request.input);
        self.try_fire_effort(
            &projected,
            request.attached,
            request.model,
            request.thinking,
            request.effort,
            request.scope,
            request.call,
        )
    }

    fn fire(&self, prompt: &str) -> Option<String> {
        self.try_fire(prompt).ok().flatten()
    }

    fn try_fire(&self, prompt: &str) -> Result<Option<String>, String> {
        match self
            .spec
            .complete_sampled(&self.system, prompt, self.timeout, Some(self.sampling))
        {
            Ok(reply) => Ok(Some(reply)),
            Err(error) => {
                *self.error.borrow_mut() = Some(error.clone());
                Err(error)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The composer source built for a bare intent, as the real path builds it.
    fn build(intent: &str) -> String {
        kaos_core::chaos::composition_source(intent)
    }

    #[test]
    fn a_bare_fence_is_refused_and_asked_again() {
        // Exactly the failure this exists for: three backticks with no
        // language tag and nothing inside. Before the retry, this lost the
        // whole chat turn.
        let mut seen = Vec::new();
        let program = compose_retrying_with(
            "summarise the file",
            build,
            Sampling::seeded(7),
            |source, _sampling| {
                seen.push(source.to_string());
                if seen.len() == 1 {
                    Ok("```\n```".to_string())
                } else {
                    Ok("```rebis\n\"do the thing\"\n```".to_string())
                }
            },
        )
        .expect("the second attempt is a program");
        assert_eq!(program, "\"do the thing\"");
        assert_eq!(seen.len(), 2, "asked again exactly once");
        assert!(
            seen[1].contains("MALFORMED_GENERATION_FEEDBACK"),
            "and the retry carries the correction"
        );
        assert!(
            !seen[0].contains("MALFORMED_GENERATION_FEEDBACK"),
            "which the first attempt cannot have had"
        );
    }

    #[test]
    fn the_retry_is_a_different_draw_from_the_one_that_failed() {
        // A seeded model handed nearly the same prompt repeats nearly the same
        // reply, so a retry on the same seed is a retry that cannot succeed.
        let mut seeds = Vec::new();
        let _ = compose_retrying_with(
            "summarise the file",
            build,
            Sampling::seeded(7),
            |_source, sampling| {
                seeds.push(sampling.seed);
                Ok("not a program".to_string())
            },
        );
        assert_eq!(
            seeds.first(),
            Some(&Some(7)),
            "the caller's draw goes first"
        );
        assert!(
            seeds
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                == seeds.len(),
            "and every attempt after it is a fresh draw: {seeds:?}"
        );
    }

    #[test]
    fn it_gives_up_and_reports_the_first_failure_rather_than_the_last() {
        let mut calls = 0usize;
        let error = compose_retrying_with(
            "summarise the file",
            build,
            Sampling::seeded(1),
            |_source, _sampling| {
                calls += 1;
                Ok(match calls {
                    1 => "I am sorry, I cannot help with that.",
                    _ => "```\n(still wrong)\n```",
                }
                .to_string())
            },
        )
        .expect_err("nothing valid ever came back");
        assert_eq!(calls, COMPOSITION_ATTEMPTS, "bounded, not forever");
        // The first reply is the informative one. By the last attempt the
        // intent carries two rounds of correction, and what comes back says
        // more about the feedback than about the request.
        assert!(
            error.contains("I am sorry"),
            "the reported error is the first failure: {error}"
        );
    }

    #[test]
    fn a_provider_failure_is_not_retried_as_if_it_were_a_format_slip() {
        // The model never spoke, so there is nothing to correct and another
        // draw would only ask the same broken transport again. Transient
        // retries belong to `provider`, on its own ladder.
        let mut calls = 0usize;
        let error = compose_retrying_with(
            "summarise the file",
            build,
            Sampling::seeded(1),
            |_source, _sampling| {
                calls += 1;
                Err("connection refused".to_string())
            },
        )
        .expect_err("a transport failure is a failure");
        assert_eq!(calls, 1);
        assert_eq!(error, "connection refused");
    }

    #[test]
    fn a_good_first_reply_costs_nothing_extra() {
        let mut calls = 0usize;
        let program = compose_retrying_with(
            "summarise the file",
            build,
            Sampling::seeded(1),
            |_source, _sampling| {
                calls += 1;
                Ok("```rebis\n\"read it\"\n```".to_string())
            },
        )
        .expect("valid");
        assert_eq!(calls, 1, "no speculative second draw");
        assert_eq!(program, "\"read it\"");
    }

    #[test]
    fn the_correction_shows_the_model_what_it_actually_sent() {
        let feedback = kaos_core::chaos::malformed_feedback(
            "composer returned no valid Rebis source",
            "```\n```",
        );
        assert!(
            feedback.contains("language tag is exactly `rebis`"),
            "the rule"
        );
        assert!(
            feedback.contains("composer returned no valid"),
            "the reason"
        );
        assert!(feedback.contains("WHAT_YOU_SENT"), "and the reply itself");
    }

    #[test]
    fn the_composer_is_a_real_rebis_program_before_a_model_is_called() {
        let source = kaos_core::chaos::composition_source("inspect the parser");
        let expression = rebis_lang::parse(&source).expect("composer source should parse");
        assert!(matches!(expression, rebis_lang::Expr::Concat(_)));
        assert!(source.contains("($"));
        assert!(source.contains("inspect the parser"));
    }

    #[test]
    fn rebis_knowledge_reaches_the_composer_that_writes_source() {
        let previous = std::env::var_os("KAOS_REBIS_KNOWLEDGE");
        std::env::set_var("KAOS_REBIS_KNOWLEDGE", "1");
        let system = composer_system();
        match previous {
            Some(value) => std::env::set_var("KAOS_REBIS_KNOWLEDGE", value),
            None => std::env::remove_var("KAOS_REBIS_KNOWLEDGE"),
        }

        assert!(system.contains("REBIS_KNOWLEDGE_BYTES="));
        assert!(
            system.contains("## file: docs/SPEC.md"),
            "the source writer gets the real parser-matched reference"
        );
    }
}
