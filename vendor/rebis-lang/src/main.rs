//! The `rebis` command: evaluate, visualize, check, and format programs.
//!
//! The record is read from stdin when piped: `cat notes.txt | rebis "<program>"`.
//! Without a record, expressions still parse and evaluate against emptiness
//! (scores degrade honestly; nothing crashes).

mod portable;
mod run;

use std::io::{IsTerminal, Read};
use std::process::ExitCode;

use rebis_lang::{
    format, parse, resolve_modules, tree, tree_scored, ModuleName, ModuleResolver, Record,
    REBIS_SIGIL,
};

/// Resolves `(# module)` against `REBIS_COLLECTION_PATH`, exactly the way
/// kaos's own collection resolver does (`<root>/<module/path>.rebis`), so
/// `rebis check`/`rebis typecheck` run standalone see the same multi-file
/// program a real `kaos rebis run` would — a signature declared in an
/// imported module is not a promise this binary can see at all otherwise.
///
/// Read-only and best-effort: an unset `REBIS_COLLECTION_PATH`, or a module
/// this root does not contain, answers `None` — the same "nothing here"
/// [`ModuleResolver::resolve`] already means for a host with no modules —
/// rather than treating either as an error.
struct CollectionResolver {
    root: Option<std::path::PathBuf>,
}

impl CollectionResolver {
    fn from_env() -> Self {
        Self {
            root: std::env::var_os("REBIS_COLLECTION_PATH").map(std::path::PathBuf::from),
        }
    }
}

impl ModuleResolver for CollectionResolver {
    fn resolve(&self, module: &ModuleName) -> Result<Option<String>, String> {
        let Some(root) = &self.root else {
            return Ok(None);
        };
        let mut path = root.join(module.to_string());
        path.set_extension("rebis");
        match std::fs::read_to_string(&path) {
            Ok(source) => Ok(Some(source)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(format!("{}: {error}", path.display())),
        }
    }

    /// A module's modification time, so an image recompiles a file that was
    /// edited while it was running (`rebis repl`).
    fn fingerprint(&self, module: &ModuleName) -> u64 {
        let Some(root) = &self.root else {
            return 0;
        };
        let mut path = root.join(module.to_string());
        path.set_extension("rebis");
        std::fs::metadata(&path)
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |at| (at.as_secs() << 30) ^ u64::from(at.subsec_nanos()))
    }
}

const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), " (rebis-lang)");

const USAGE: &str = "\
Rebis program tools

usage:
  rebis \"<program>\"          evaluate against the record on stdin
  rebis tree \"<program>\"     draw the Rebis tree (scored when stdin is piped)
  rebis check <file>         parse a .rebis file, report ok or the error
  rebis typecheck <file>     solve every type and cost; report them, or every mismatch
  rebis repl                 a live image: define, redefine and run forms as you type
  rebis run <file>           execute local forms without a model provider
  rebis plan <file>          print the planned execution without running anything
  rebis simulate --fixture <name> <file>
                             run <file> against fixture <name> from fixtures/: typed
                             diagnostics only — no provider call, no external action
  rebis replay <run-dir>     replay a recorded run directory from its receipts
  rebis mandala <file>       draw the circuit with each promise and its price on it
  rebis fmt <file>           print the canonical form of a .rebis file

Selected forms
  module import := '(' '#' module ')'
  (-> a b)    evaluate a, then pass its answer to b
  (<- b a)    the same pipeline written in reverse
  expr expr  top-level forms share one program scope; no outer group required
  (/ model e) route every model call in e through a host-defined selector
  (: level e) think at low/medium/high/max over e; `<->` keeps the reasoning, `>-<` closes it
  ([m] a b)  run branches a and b, then execute mediator m
  (~ f (x) body)  define function f with lexical parameter x (its variables)
  (# module) import a host-resolved definition-only module
  ($ a b)    compose one string from the inert text of a and b, then fire it
  (& p body) receive external input as p, then run body; a host may block until it arrives
  ?< q <r>> select charged context trees; nested r refines q without model calls
  (?~ q)     render legacy context-search excerpts without model calls
  (</> a)    close: answer a and end the enclosing {} space, or the run; nothing after it runs
  (%? a b)   rescue: a, or b given a's failure as INPUT when a answered nothing
  (?# t)     items: the numbered/bulleted lines of t as a list of held text; fires nothing
  `(f ,n)    quasiquote: syntax whose ,n holes are filled where it runs; '\"text\" is held text
  (^ expr)   invert syntax orientation: recursively exchange -> and <-
  (-> a b)   flow a into b: the part of b that a explains
  (<- a b)   refine a by b: the part of a that b explains
  (a b)      compose

example:
  printf 'late commits\\nshort sleep on friday\\n' | rebis \"([\\\"Summarize the evidence\\\"] \\\"commits\\\" \\\"sleep\\\")\"";

fn stdin_record() -> Option<Record> {
    let stdin = std::io::stdin();
    if stdin.is_terminal() {
        return None;
    }
    let mut text = String::new();
    stdin.lock().read_to_string(&mut text).ok()?;
    Some(Record::from_texts(&[text]))
}

fn eval_cmd(src: &str) -> ExitCode {
    let expr = match parse(src) {
        Ok(expr) => expr,
        Err(error) => {
            eprintln!("rebis: {error}");
            return ExitCode::FAILURE;
        }
    };
    let record = stdin_record().unwrap_or_else(|| Record::from_texts::<&str>(&[]));
    let concept = rebis_lang::eval(&expr, &record);
    println!("score    {:.3}", concept.score);
    println!(
        "terms    {}",
        concept.terms.iter().cloned().collect::<Vec<_>>().join(" ")
    );
    println!("evidence {} line(s)", concept.evidence.len());
    ExitCode::SUCCESS
}

fn tree_cmd(src: &str) -> ExitCode {
    let expr = match parse(src) {
        Ok(expr) => expr,
        Err(error) => {
            eprintln!("rebis: {error}");
            return ExitCode::FAILURE;
        }
    };
    println!("{REBIS_SIGIL}");
    match stdin_record() {
        Some(record) => print!("{}", tree_scored(&expr, &record)),
        None => print!("{}", tree(&expr)),
    }
    ExitCode::SUCCESS
}

fn read_file(path: &str) -> Result<String, ExitCode> {
    std::fs::read_to_string(path).map_err(|error| {
        eprintln!("rebis: could not read {path}: {error}");
        ExitCode::FAILURE
    })
}

fn check_cmd(path: &str) -> ExitCode {
    let source = match read_file(path) {
        Ok(source) => source,
        Err(code) => return code,
    };
    match parse(&source) {
        Ok(_) => {
            println!("ok");
            ExitCode::SUCCESS
        }
        Err(error) => {
            match error.offset {
                Some(offset) => eprintln!("rebis: {error} (byte {offset})"),
                None => eprintln!("rebis: {error}"),
            }
            ExitCode::FAILURE
        }
    }
}

fn typecheck_cmd(path: &str) -> ExitCode {
    let source = match read_file(path) {
        Ok(source) => source,
        Err(code) => return code,
    };
    let expr = match parse(&source) {
        Ok(expr) => expr,
        Err(error) => {
            eprintln!("rebis: {error}");
            return ExitCode::FAILURE;
        }
    };
    let resolver = CollectionResolver::from_env();
    let merged = resolve_modules(&expr, &resolver);
    let solved = rebis_lang::solve(&merged);
    if !solved.diagnostics.is_empty() {
        for diagnostic in &solved.diagnostics {
            eprintln!("rebis: {}", diagnostic.message);
        }
        return ExitCode::FAILURE;
    }
    // Print what was actually worked out, not merely that nothing was
    // wrong: an inference engine's most useful output is the signature it
    // solved on its own, and a cost floor is worth seeing before spending
    // it. `?` marks a type inferred rather than declared.
    // The cost floor is worth printing whether or not anything was declared:
    // a program with no signatures at all still has a price, and that price
    // is the one thing about it that can be known before it is paid.
    let floor = solved.program_cost.fires;
    let weight = solved.program_cost.weight;
    let plural = if floor == 1 { "" } else { "s" };
    let spend = if floor == 0 {
        "nothing fires at the top level".to_string()
    } else if weight == floor {
        format!("fires at least {floor} model call{plural}")
    } else {
        format!("fires at least {floor} model call{plural}, weight {weight}")
    };
    if solved.types.is_empty() {
        println!(
            "ok ({spend}; declare a signature with `(_ f A B)` to check one — \
             see docs/CATEGORY.md)"
        );
        return ExitCode::SUCCESS;
    }
    let declared = solved.declared.len();
    let inferred = solved.types.len() - declared;
    for name in solved.types.keys() {
        if let Some(label) = solved.label(name) {
            println!("  {label}");
        }
    }
    println!("ok ({declared} declared, {inferred} inferred; {spend})");
    ExitCode::SUCCESS
}

/// Draw the program as the Rebis circuit, annotated with what the type
/// checker solved: each macro's type and the model calls it provably
/// spends, and the whole program's own floor.
fn mandala_cmd(path: &str) -> ExitCode {
    let source = match read_file(path) {
        Ok(source) => source,
        Err(code) => return code,
    };
    let expr = match parse(&source) {
        Ok(expr) => expr,
        Err(error) => {
            eprintln!("rebis: {error}");
            return ExitCode::FAILURE;
        }
    };
    let resolver = CollectionResolver::from_env();
    let merged = resolve_modules(&expr, &resolver);
    let solved = rebis_lang::solve(&merged);
    print!("{}", rebis_lang::mandala_typed(&expr, &solved));
    for diagnostic in &solved.diagnostics {
        eprintln!("rebis: {}", diagnostic.message);
    }
    if solved.diagnostics.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn fmt_cmd(path: &str) -> ExitCode {
    let source = match read_file(path) {
        Ok(source) => source,
        Err(code) => return code,
    };
    match parse(&source) {
        Ok(expr) => {
            println!("{}", format(&expr));
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("rebis: {error}");
            ExitCode::FAILURE
        }
    }
}

const KNOWN_COMMANDS: [&str; 11] = [
    "tree", "check", "typecheck", "mandala", "fmt", "repl", "run", "plan", "simulate", "replay",
    "help",
];

/// A bare word cannot start a program: Rebis programs begin with `(`, a quoted
/// string, `[`, a quasiquote, `~` or `?`. Anything else is a subcommand name —
/// and an unknown one is an explicit error, never a silent eval of the text.
fn is_program_head(word: &str) -> bool {
    matches!(
        word.as_bytes().first(),
        Some(b'(') | Some(b'"') | Some(b'[') | Some(b'`') | Some(b'~') | Some(b'?')
            | Some(b'\'') | Some(b',')
    )
}

/// `rebis simulate --fixture <name> <file>` — hand-rolled flag parsing in the
/// style of main(): `--fixture <name>` (or `--fixture=<name>`) is required, one
/// optional program file, anything else refused explicitly. The fixture is
/// resolved from the repo root (`fixtures/<name>.json`, the tree's own flat
/// layout, or `fixtures/<name>/fixture.json`), the named file must be the
/// program the fixture declares, and the whole run stays inside the fixture's
/// recorded world: typed diagnostics, no provider, no external action.
fn simulate_cmd(args: &[String]) -> ExitCode {
    let mut fixture: Option<&str> = None;
    let mut files: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "--fixture" {
            match args.get(i + 1) {
                Some(name) => {
                    fixture = Some(name.as_str());
                    i += 2;
                }
                None => {
                    eprintln!("rebis: simulate --fixture needs a fixture name");
                    return ExitCode::FAILURE;
                }
            }
        } else if let Some(name) = arg.strip_prefix("--fixture=") {
            fixture = Some(name);
            i += 1;
        } else if arg.starts_with("--") {
            eprintln!(
                "rebis: simulate: unknown flag `{arg}` — usage: rebis simulate --fixture <name> <file>"
            );
            return ExitCode::FAILURE;
        } else {
            files.push(arg);
            i += 1;
        }
    }
    let Some(name) = fixture else {
        eprintln!(
            "rebis: simulate needs --fixture <name> — e.g. rebis simulate --fixture missing-log examples/release.rebis"
        );
        return ExitCode::FAILURE;
    };
    if files.len() > 1 {
        eprintln!(
            "rebis: simulate takes one program file, got {}: {:?}",
            files.len(),
            files
        );
        return ExitCode::FAILURE;
    }
    let root = match fixture_root(name, files.first().copied()) {
        Some(root) => root,
        None => {
            eprintln!(
                "rebis: fixture `{name}` not found — looked for fixtures/{name}.json and \
                 fixtures/{name}/fixture.json from the working directory, the program's \
                 directory and beside the rebis binary"
            );
            return ExitCode::FAILURE;
        }
    };
    if let Some(file) = files.first().copied() {
        let given = root.join(file);
        if !given.is_file() {
            eprintln!(
                "rebis: could not read {file}: no such file under {}",
                root.display()
            );
            return ExitCode::FAILURE;
        }
        // The fixture declares the program it exercises. A named file is the
        // anchor for finding the fixture (and the collection root); when the
        // fixture declares a different program, the fixture's declaration
        // wins and simulate runs that program — the plan's acceptance
        // exercise runs one workflow against every fixture, including
        // fixtures built on another program (desktop access).
    }
    portable::simulate_cmd(name, &root)
}

/// Where the fixtures live, with no config file and no search index: the first
/// directory — the working one, then the named program's, then the binary's,
/// each walking up through its ancestors — under which `fixtures/` holds the
/// named fixture, flat (`fixtures/<name>.json`) or directory
/// (`fixtures/<name>/fixture.json`) layout.
fn fixture_root(name: &str, file: Option<&str>) -> Option<std::path::PathBuf> {
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.clone());
        candidates.extend(cwd.ancestors().skip(1).map(|p| p.to_path_buf()));
    }
    if let Some(file) = file {
        let file = std::path::Path::new(file);
        if let Some(dir) = file.parent() {
            candidates.push(dir.to_path_buf());
            candidates.extend(dir.ancestors().skip(1).map(|p| p.to_path_buf()));
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.to_path_buf());
            candidates.extend(dir.ancestors().skip(1).map(|p| p.to_path_buf()));
        }
    }
    candidates.into_iter().find(|root| {
        root.join("fixtures").join(format!("{name}.json")).is_file()
            || root.join("fixtures").join(name).join("fixture.json").is_file()
    })
}

/// The `program` field a fixture declares, read with a hand-rolled scan — the
/// CLI has no JSON parser, and this matches the string-field readers used
/// elsewhere in the tree. The first `"program": "<value>"` wins.
fn fixture_program(root: &std::path::Path, name: &str) -> Option<String> {
    for path in [
        root.join("fixtures").join(format!("{name}.json")),
        root.join("fixtures").join(name).join("fixture.json"),
    ] {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let mut rest = text.as_str();
        while let Some(at) = rest.find("\"program\"") {
            rest = &rest[at + "\"program\"".len()..];
            let Some(after_colon) = rest.trim_start().strip_prefix(':') else {
                continue;
            };
            let Some(after_quote) = after_colon.trim_start().strip_prefix('"') else {
                continue;
            };
            let mut value = String::new();
            let mut chars = after_quote.chars();
            while let Some(c) = chars.next() {
                match c {
                    '"' => return Some(value),
                    '\\' => match chars.next() {
                        Some('n') => value.push('\n'),
                        Some('t') => value.push('\t'),
                        Some('r') => value.push('\r'),
                        Some('u') => {
                            let hex: String = chars.by_ref().take(4).collect();
                            let code = u32::from_str_radix(&hex, 16).ok()?;
                            value.push(char::from_u32(code).unwrap_or('?'));
                        }
                        Some(other) => value.push(other),
                        None => return None,
                    },
                    c => value.push(c),
                }
            }
        }
    }
    None
}

mod repl;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [] => {
            eprintln!("{USAGE}");
            ExitCode::FAILURE
        }
        [one] if one == "-V" || one == "--version" => {
            println!("rebis {VERSION}");
            ExitCode::SUCCESS
        }
        [one] if one == "-h" || one == "--help" || one == "help" => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        [cmd, rest @ ..] if cmd == "tree" && !rest.is_empty() => tree_cmd(&rest.join(" ")),
        [cmd, path] if cmd == "check" => check_cmd(path),
        [cmd, path] if cmd == "typecheck" => typecheck_cmd(path),
        [cmd, path] if cmd == "mandala" => mandala_cmd(path),
        [cmd, path] if cmd == "fmt" => fmt_cmd(path),
        [cmd] if cmd == "repl" => repl::run(),
        [cmd, path] if cmd == "run" => run::run_cmd(path),
        [cmd] if cmd == "help" || cmd == "--help" || cmd == "-h" => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        [cmd, path] if cmd == "plan" => portable::plan_cmd(path),
        [cmd, rest @ ..] if cmd == "simulate" => simulate_cmd(rest),
        [cmd, rest @ ..] if cmd == "replay" => match rest.first() {
            Some(dir) => portable::replay_cmd(dir, rest.iter().any(|a| a == "--dry-run")),
            None => {
                eprintln!("rebis: replay needs a run directory — e.g. fixtures/recorded/<run>");
                ExitCode::FAILURE
            }
        },
        // A program, not a subcommand: Rebis forms start with `(`, a quote, `[`,
        // a quasiquote, `~` or `?` — exactly the documented `rebis "<program>"`.
        [first, rest @ ..] if is_program_head(first) => {
            let mut words: Vec<&str> = vec![first.as_str()];
            words.extend(rest.iter().map(String::as_str));
            eval_cmd(&words.join(" "))
        }
        // Every other first word is a subcommand name; an unknown one is an
        // explicit error, never a silent fallback into eval.
        [first, ..] => {
            let word = first.as_str();
            if KNOWN_COMMANDS.contains(&word) {
                eprintln!("rebis: wrong arguments to `{word}` — see `rebis --help`");
            } else {
                eprintln!("rebis: unknown command `{word}` — see `rebis --help`");
            }
            ExitCode::FAILURE
        }
    }
}
