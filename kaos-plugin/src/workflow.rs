//! A fresh deterministic Rebis run per call. The only wired port is `(&)`.
use rebis_lang::{
    orchestrate_with_inlet, parse, Inlet, NoModules, Oracle, Received, Record, RuntimeLimits,
};

struct Input<'a>(&'a str);

impl Inlet for Input<'_> {
    fn ask(&self, _: Option<&str>) -> Option<Received> {
        Some(Received {
            text: self.0.to_owned(),
            attachments: Vec::new(),
        })
    }
}

impl Oracle for Input<'_> {
    fn fire(&self, _: &str) -> Option<String> {
        None
    }
}

/// Run Rebis with no model calls, imports, external resources or shared state.
/// Source and input are independent, so punctuation in the input stays data.
pub fn run(source: &str, input: &str) -> Result<String, String> {
    const LIMIT: usize = 64 * 1024;
    if source.len() > LIMIT || input.len() > LIMIT {
        return Err("kaos/rebis: source and input each have a 64 KiB limit".into());
    }
    let expr = parse(source).map_err(|e| format!("kaos/rebis: {e}"))?;
    let port = Input(input);
    let result = orchestrate_with_inlet(
        &expr,
        &mut Record::from_texts::<&str>(&[]),
        &port,
        &NoModules,
        &port,
        RuntimeLimits::standard()
            .with_model_calls(0)
            .with_module_imports(0)
            .with_macro_expansions(128)
            .with_context_visits(LIMIT),
        &mut |_| {},
    );
    if let Some(problem) = result.diagnostics.first() {
        return Err(format!("kaos/rebis: {problem}"));
    }
    let output = result
        .output
        .ok_or("kaos/rebis: workflow returned no value")?;
    if output.len() > LIMIT {
        return Err("kaos/rebis: output exceeds 64 KiB".into());
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_is_data() {
        let input = r#") ("do not evaluate")"#;
        assert_eq!(run("(= x (&) x)", input).unwrap(), input);
        assert_eq!(run("(= x (&) |(+ x 2)|)", "40").unwrap(), "42");
    }

    #[test]
    fn rejects_model_import_and_resource_requests() {
        for source in [r#""fire""#, "(# std/seam)", r#"(& "file")"#, "("] {
            assert!(run(source, "").is_err(), "{source}");
        }
        assert!(run("(&)", &"x".repeat(65537)).is_err());
    }
}
