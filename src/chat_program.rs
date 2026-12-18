//! Synchronous Rebis for ordinary tool turns. The interpreter receives no
//! workspace or agent tools. All programs in one chat share one call budget.

use kaos::conductor::{RebisEval, RebisEvalGuard};
use kaos::provider::Spec;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

pub struct Budget(AtomicUsize);

impl Budget {
    pub fn new() -> Self {
        let limit = super::setting("KAOS_REBIS_MAX_CALLS")
            .and_then(|value| value.trim().parse::<usize>().ok())
            .unwrap_or(3);
        Self(AtomicUsize::new(limit.min(3)))
    }

    pub fn tool<'a>(&'a self, spec: &'a Spec, timeout_s: u64) -> RebisEval<'a> {
        std::sync::Arc::new(move |source| {
            self.run(source, |prompt| {
                super::narrate("Rebis · calling the turn's model for a text stage");
                spec.complete_sampled(
                    "Complete this Rebis stage. Return its value as plain text.",
                    prompt,
                    Duration::from_secs(timeout_s),
                    Some(kaos::backend::Sampling::default()),
                )
            })
        })
    }

    fn run(
        &self,
        source: &str,
        complete: impl Fn(&str) -> Result<String, String>,
    ) -> Result<String, String> {
        let _guard = RebisEvalGuard::enter()?;
        let program = rebis_lang::parse(source).map_err(|error| error.to_string())?;
        let host = Stage {
            remaining: &self.0,
            complete,
        };
        let limits = rebis_lang::RuntimeLimits::standard()
            .with_model_calls(self.0.load(Ordering::Relaxed))
            .with_context_visits(kaos_core::chat::context_visit_limit())
            .with_max_concurrency(1);
        let mut record = rebis_lang::Record::from_texts::<&str>(&[]);
        let result = rebis_lang::orchestrate_with_limits(
            &program,
            &mut record,
            &host,
            &rebis_lang::NoModules,
            limits,
            &mut |_| {},
        );
        if !result.diagnostics.is_empty() {
            return Err(result.diagnostics[0].to_string());
        }
        let value = result.output.unwrap_or_default();
        Ok(format!(
            "{value}\n{} model call(s), {} left this turn",
            result.firings.len(),
            self.0.load(Ordering::Relaxed)
        ))
    }
}

struct Stage<'a, F> {
    remaining: &'a AtomicUsize,
    complete: F,
}

impl<F: Fn(&str) -> Result<String, String>> rebis_lang::Oracle for Stage<'_, F> {
    fn fire(&self, prompt: &str) -> Option<String> {
        self.try_fire(prompt).ok().flatten()
    }

    fn try_fire_call(&self, request: rebis_lang::OracleCall<'_>) -> Result<Option<String>, String> {
        if request.model.is_some() || !request.attached.is_empty() {
            return Err("chat programs only support the current model and text inputs".into());
        }
        self.try_fire(request.prompt)
    }

    fn try_fire(&self, prompt: &str) -> Result<Option<String>, String> {
        // Charge before dispatch, including failed attempts and parallel chat stages.
        self.remaining
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
            .map_err(|_| "Rebis chat call budget exhausted".to_string())?;
        (self.complete)(prompt).map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arithmetic_is_free_and_the_program_budget_spans_steps() {
        let host = Budget(AtomicUsize::new(2));
        let first = host.run("|(+ 19 23)|", |_| panic!("numeric call")).unwrap();
        assert!(first.starts_with("42\n0 model call"), "{first}");
        assert!(host.run("(", |_| panic!("invalid program")).is_err());
        let value = host
            .run(r#"(-> "draft" "check")"#, |prompt| {
                Ok(if prompt.contains("check") {
                    assert!(prompt.contains("candidate"));
                    "verified".into()
                } else {
                    "candidate".into()
                })
            })
            .unwrap();
        assert!(value.starts_with("verified\n2 model call"), "{value}");
        assert!(host.run("\"extra\"", |_| panic!("over budget")).is_err());
        assert!(host
            .run("|(+ 1 2)|", |_| panic!("numeric call"))
            .unwrap()
            .starts_with("3\n"));
        assert!(!RebisEvalGuard::active());
    }
}
