//! `rebis repl`: a live image you type into.
//!
//! A `~` form defines (or redefines) a macro in the image, and every later
//! form, including ones already running, sees the new definition at its next
//! call. Any other form runs in the image. With no model attached, YOU are the
//! model: each prompt is shown after `?` and the line you type is its answer.
//! `:echo` answers every prompt with its own text instead, for dry runs.
//!
//! Modules under `REBIS_COLLECTION_PATH` are fingerprinted by modification
//! time, so a module edited in another window is recompiled on its next
//! reference: edit, then run again, with no restart.
//!
//! Everything here is ASCII: forms in, answers out, `:command`s for the image.

use std::cell::Cell;
use std::io::{BufRead, Write};
use std::process::ExitCode;

use rebis_lang::{parse, Image, Oracle, Record, RuntimeLimits};

const HELP: &str = "\
forms:   (~ name (args) body) defines or redefines; anything else runs
:defs              list the image's definitions
:show <name>       print a definition's source
:undef <name>      remove a definition
:load <file>       define every ~ in a file, then run its other forms
:echo [on|off]     answer prompts with their own text (dry run)
:stats             what the image has compiled and reused
:quit              leave";

/// The person at the terminal, standing in for a model.
struct Person {
    echo: Cell<bool>,
}

impl Oracle for Person {
    fn fire(&self, prompt: &str) -> Option<String> {
        if self.echo.get() {
            println!("? {prompt}");
            return Some(prompt.to_string());
        }
        println!("? {prompt}");
        print!("> ");
        let _ = std::io::stdout().flush();
        let mut line = String::new();
        std::io::stdin().lock().read_line(&mut line).ok()?;
        let answer = line.trim_end_matches(['\r', '\n']).to_string();
        (!answer.is_empty()).then_some(answer)
    }
}

/// Whether `text` is a complete set of forms: brackets balanced outside
/// strings. A form spans as many lines as it needs.
fn complete(text: &str) -> bool {
    let (mut depth, mut quoted, mut escaped) = (0_i64, false, false);
    let (mut comment, mut numeric) = (false, false);
    for c in text.chars() {
        if comment {
            comment = c != '\n';
            continue;
        }
        if quoted {
            match (escaped, c) {
                (true, _) => escaped = false,
                (false, '\\') => escaped = true,
                (false, '"') => quoted = false,
                _ => {}
            }
            continue;
        }
        match c {
            ';' => comment = true,
            '|' => numeric = !numeric,
            '"' => quoted = true,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            _ => {}
        }
    }
    depth <= 0 && !quoted && !numeric
}

fn is_definition(expr: &rebis_lang::Expr) -> bool {
    match expr {
        rebis_lang::Expr::Function { name, .. } => !name.is_empty(),
        rebis_lang::Expr::Model { body, .. } => is_definition(body),
        rebis_lang::Expr::Program(items) | rebis_lang::Expr::Compose(items) => {
            !items.is_empty() && items.iter().all(is_definition)
        }
        _ => false,
    }
}

fn only_definitions(source: &str) -> bool {
    parse(source).is_ok_and(|expr| is_definition(&expr))
}

fn evaluate(image: &Image, person: &Person, modules: &super::CollectionResolver, source: &str) {
    if only_definitions(source) {
        match image.define(source) {
            Ok(defined) => {
                for d in defined {
                    println!(
                        "{} {}",
                        if d.replaced { "redefined" } else { "defined" },
                        d.name
                    );
                }
            }
            Err(error) => println!("error: {error}"),
        }
        return;
    }
    let expr = match parse(source) {
        Ok(expr) => expr,
        Err(error) => {
            println!("error: {error}");
            return;
        }
    };
    let mut record = Record::from_texts::<&str>(&[]);
    let result = image.run_with_inlet(
        &expr,
        &mut record,
        person,
        modules,
        &NoInput,
        RuntimeLimits::standard(),
        &mut |_| {},
    );
    for diagnostic in &result.diagnostics {
        println!("! {diagnostic}");
    }
    match &result.output {
        Some(output) => println!("= {output}"),
        None => println!("= (nothing)"),
    }
}

struct NoInput;
impl rebis_lang::Inlet for NoInput {
    fn ask(&self, _label: Option<&str>) -> Option<rebis_lang::Received> {
        None
    }
}

pub(crate) fn run() -> ExitCode {
    let image = Image::new();
    let person = Person {
        echo: Cell::new(false),
    };
    let modules = super::CollectionResolver::from_env();
    println!("Rebis live image · :help for commands");
    let stdin = std::io::stdin();
    let mut pending = String::new();
    loop {
        print!(
            "{}",
            if pending.is_empty() {
                "rebis> "
            } else {
                "  ...> "
            }
        );
        let _ = std::io::stdout().flush();
        let mut line = String::new();
        match stdin.lock().read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let trimmed = line.trim();
        if pending.is_empty() && trimmed.starts_with(':') {
            let mut words = trimmed.splitn(2, char::is_whitespace);
            let command = words.next().unwrap_or_default();
            let argument = words.next().unwrap_or_default().trim();
            match command {
                ":quit" | ":q" => break,
                ":help" | ":h" => println!("{HELP}"),
                ":defs" => {
                    for name in image.definitions() {
                        println!("{name}");
                    }
                }
                ":show" => match image.source_of(argument) {
                    Some(source) => println!("{source}"),
                    None => println!("no definition named {argument:?}"),
                },
                ":undef" => println!(
                    "{}",
                    if image.undefine(argument) {
                        "removed"
                    } else {
                        "no such definition"
                    }
                ),
                ":echo" => {
                    person.echo.set(argument != "off");
                    println!("echo {}", if person.echo.get() { "on" } else { "off" });
                }
                ":stats" => println!("{:?} generation {}", image.stats(), image.generation()),
                ":load" => match std::fs::read_to_string(argument) {
                    Ok(source) => load(&image, &person, &modules, &source),
                    Err(error) => println!("error: {error}"),
                },
                other => println!("unknown command {other}; :help lists them"),
            }
            continue;
        }
        if trimmed.is_empty() && pending.is_empty() {
            continue;
        }
        pending.push_str(&line);
        if complete(&pending) {
            let source = std::mem::take(&mut pending);
            evaluate(&image, &person, &modules, source.trim());
        }
    }
    ExitCode::SUCCESS
}

/// Define every `~` in a file, then run the rest in order.
fn load(image: &Image, person: &Person, modules: &super::CollectionResolver, source: &str) {
    let items = match parse(source) {
        Ok(rebis_lang::Expr::Program(items) | rebis_lang::Expr::Compose(items)) => items,
        Ok(other) => vec![other],
        Err(error) => {
            println!("error: {error}");
            return;
        }
    };
    let (definitions, rest): (Vec<_>, Vec<_>) = items.into_iter().partition(is_definition);
    if !definitions.is_empty() {
        let text = definitions
            .iter()
            .map(rebis_lang::format)
            .collect::<Vec<_>>()
            .join("\n");
        evaluate(image, person, modules, &format!("({text})"));
    }
    if !rest.is_empty() {
        evaluate(
            image,
            person,
            modules,
            &rebis_lang::format(&rebis_lang::Expr::Program(rest)),
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_form_is_complete_when_its_brackets_close_outside_strings() {
        assert!(super::complete("(~ f (x) x)"));
        assert!(super::complete("(~ f (x) x) ; (ignored"));
        assert!(!super::complete("|($ 1 2)"));
        assert!(super::complete("|($ 1 2)|"));
        assert!(!super::complete("(~ f (x)"));
        assert!(super::complete(r#"("a ) b")"#));
        assert!(!super::complete(r#"("unterminated"#));
        assert!(super::complete("([m] \"a\" \"b\")"));
    }
}
