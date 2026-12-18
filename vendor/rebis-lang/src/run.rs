//! Execute local Rebis forms without network access or provider credentials.
use std::process::ExitCode;

use rebis_lang::{orchestrate, parse, Oracle, OracleCall, Record};

struct LocalHost;

impl Oracle for LocalHost {
    fn fire(&self, _prompt: &str) -> Option<String> {
        None
    }

    fn try_fire_call(&self, _request: OracleCall<'_>) -> Result<Option<String>, String> {
        Err("rebis run evaluates local forms only. Use a model host such as kaos rebis run for prompts.".into())
    }
}

pub fn run_cmd(path: &str) -> ExitCode {
    let source = match std::fs::read_to_string(path) {
        Ok(source) => source,
        Err(error) => {
            eprintln!("rebis: could not read {path}: {error}");
            return ExitCode::FAILURE;
        }
    };
    let expr = match parse(&source) {
        Ok(expr) => expr,
        Err(error) => {
            eprintln!("rebis: {error}");
            return ExitCode::FAILURE;
        }
    };
    let host = LocalHost;
    let run = orchestrate(&expr, &mut Record::from_texts::<&str>(&[]), &host);
    for diagnostic in &run.diagnostics {
        eprintln!("rebis: {diagnostic:?}");
    }
    match &run.output {
        Some(output) => {
            println!("{output}");
            if run.diagnostics.is_empty() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        None => ExitCode::FAILURE,
    }
}
