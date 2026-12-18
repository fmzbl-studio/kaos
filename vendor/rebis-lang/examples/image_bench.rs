//! Plain, cold-image and warm-image costs for short host programs.
//!
//! Run `cargo run --release --example image_bench` for embedded `src/std`
//! modules, or append `-- <framework-dir> [runs] [stages|image-stages]`.
//! Use `-` as the directory to select std with an explicit run count.
//! Any directory of definition-only `name.rebis` files is served as
//! `pleroma/name`; `(# pleroma)` imports the set. A Kaos framework directory
//! selects its everyday modules and rite workloads. Other directories use
//! generic prompts. Files are assumed unchanged during the measurement.

#![allow(clippy::cast_precision_loss)]

use rebis_lang::{Image, ModuleName, ModuleResolver, Oracle, Orchestration, Record, RuntimeLimits};
use std::path::PathBuf;
use std::time::Instant;

const EVERYDAY: [&str; 9] = [
    "core",
    "fate",
    "gnosis",
    "aeons",
    "hierarchies",
    "providence",
    "emanation",
    "software",
    "theurgy",
];
const KAOS_PROGRAMS: [&str; 4] = [
    r#"(emanate "Hermes" "Review API changes")"#,
    r#"(in-archon (enthrone "" "Coordinate software delivery") (emanate "Warden" "Keep the build green."))"#,
    r#"(choir "Triage." "Ana" "Bo" "Cy")"#,
    r#"(set-watch (emanate "Warden" "Keep the build green.") "600" "Check CI; answer nothing when it is green.")"#,
];
const STD_PROGRAMS: [&str; 4] = [
    r#"(std-apply (~ (x) ($ "Review " x)) "API changes")"#,
    r#"(std-twice "Review the build")"#,
    r#"(std-fan "Choose" "Check tests" "Check types")"#,
    r#"(std-fan-three "Triage" "Ana" "Bo" "Cy")"#,
];
const GENERIC_PROGRAMS: [&str; 4] = [
    r#""Review API changes""#,
    r#"(-> "Draft" "Review")"#,
    r#"(["Triage"] "Ana" "Bo" "Cy")"#,
    r#"($ "Check " "CI")"#,
];

struct Framework {
    directory: Option<PathBuf>,
    modules: Vec<String>,
    programs: &'static [&'static str; 4],
}

impl Framework {
    fn new(directory: Option<PathBuf>) -> Result<Self, Box<dyn std::error::Error>> {
        let (modules, programs) = if let Some(directory) = &directory {
            if EVERYDAY
                .iter()
                .all(|name| directory.join(format!("{name}.rebis")).is_file())
            {
                (
                    EVERYDAY
                        .iter()
                        .map(|name| format!("pleroma/{name}"))
                        .collect(),
                    &KAOS_PROGRAMS,
                )
            } else {
                let mut modules = Vec::new();
                for entry in std::fs::read_dir(directory)? {
                    let path = entry?.path();
                    if path.is_file() && path.extension().is_some_and(|ext| ext == "rebis") {
                        let name = path
                            .file_stem()
                            .and_then(|name| name.to_str())
                            .ok_or("non-UTF8 module name")?;
                        let name = format!("pleroma/{name}");
                        ModuleName::try_from(name.as_str())?;
                        modules.push(name);
                    }
                }
                if modules.is_empty() {
                    return Err("framework directory has no .rebis files".into());
                }
                modules.sort();
                (modules, &GENERIC_PROGRAMS)
            }
        } else {
            (
                vec![
                    "std/flow".into(),
                    "std/assurance".into(),
                    "std/parallel".into(),
                ],
                &STD_PROGRAMS,
            )
        };
        Ok(Self {
            directory,
            modules,
            programs,
        })
    }

    fn source(program: &str) -> String {
        format!("((# pleroma) {program})")
    }

    fn module_sources(&self) -> Vec<String> {
        self.modules
            .iter()
            .map(|name| {
                if let Some((_, source)) = rebis_lang::std_modules()
                    .iter()
                    .find(|(module, _)| module == name)
                {
                    (*source).to_string()
                } else {
                    self.resolve(&ModuleName::try_from(name.as_str()).unwrap())
                        .unwrap()
                        .unwrap()
                }
            })
            .collect()
    }
}

impl ModuleResolver for Framework {
    fn resolve(&self, module: &ModuleName) -> Result<Option<String>, String> {
        if module.as_str() == "pleroma" {
            return Ok(Some(
                self.modules
                    .iter()
                    .map(|name| format!("(# {name})"))
                    .collect::<Vec<_>>()
                    .join("\n"),
            ));
        }
        let Some((directory, name)) = self
            .directory
            .as_ref()
            .zip(module.as_str().strip_prefix("pleroma/"))
        else {
            return Ok(None);
        };
        let path = directory.join(format!("{name}.rebis"));
        match std::fs::read_to_string(&path) {
            Ok(source) => Ok(Some(source)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(format!("{}: {error}", path.display())),
        }
    }
}

struct Recorder;
impl Oracle for Recorder {
    fn fire(&self, prompt: &str) -> Option<String> {
        Some(format!(
            "ok:{}",
            prompt
                .lines()
                .nth(1)
                .unwrap_or(prompt)
                .trim_start_matches("::")
        ))
    }
}
struct NoInput;
impl rebis_lang::Inlet for NoInput {
    fn ask(&self, _: Option<&str>) -> Option<rebis_lang::Received> {
        None
    }
}

fn limits() -> RuntimeLimits {
    RuntimeLimits::standard()
        .with_model_calls(2048)
        .with_macro_expansions(16384)
        .with_module_imports(128)
}

fn run(source: &str, framework: &Framework, image: Option<&Image>) -> Orchestration {
    let expr = rebis_lang::parse(source).expect("program parses");
    let mut record = Record::from_texts::<&str>(&[]);
    let result = if let Some(image) = image {
        image.run_with_inlet(
            &expr,
            &mut record,
            &Recorder,
            framework,
            &NoInput,
            limits(),
            &mut |_| {},
        )
    } else {
        rebis_lang::orchestrate_with_limits(
            &expr,
            &mut record,
            &Recorder,
            framework,
            limits(),
            &mut |_| {},
        )
    };
    assert!(
        result.diagnostics.is_empty(),
        "{source}: {:?}",
        result.diagnostics
    );
    result
}

fn time(runs: usize, mut operation: impl FnMut()) -> f64 {
    let started = Instant::now();
    for _ in 0..runs {
        operation();
    }
    started.elapsed().as_secs_f64() * 1e6 / runs as f64
}

fn compare(plain: &Orchestration, imaged: &Orchestration) -> bool {
    plain.output == imaged.output
        && plain.diagnostics == imaged.diagnostics
        && plain.firings.len() == imaged.firings.len()
        && plain
            .firings
            .iter()
            .zip(&imaged.firings)
            .all(|(a, b)| a.prompt == b.prompt && a.answer == b.answer)
}

fn stages(framework: &Framework, runs: usize) {
    let source = Framework::source(framework.programs[1]);
    let expr = rebis_lang::parse(&source).unwrap();
    let sources = framework.module_sources();
    let merged = rebis_lang::resolve_modules(&expr, framework);
    let text = rebis_lang::format(&merged);
    let report = |label: &str, operation: &mut dyn FnMut()| {
        println!("{label:<28} {:>8.0} us", time(runs, operation));
    };
    report("parse framework modules", &mut || {
        for source in &sources {
            std::hint::black_box(rebis_lang::parse(source).unwrap());
        }
    });
    report("parse program", &mut || {
        std::hint::black_box(rebis_lang::parse(&source).unwrap());
    });
    report("resolve imports", &mut || {
        std::hint::black_box(rebis_lang::resolve_modules(&expr, framework));
    });
    report("typecheck merged program", &mut || {
        std::hint::black_box(rebis_lang::typecheck(&merged));
    });
    report("signatures", &mut || {
        std::hint::black_box(rebis_lang::signatures(&merged));
    });
    report("format merged", &mut || {
        std::hint::black_box(rebis_lang::format(&merged));
    });
    report("archive source in record", &mut || {
        let mut all = vec![text.as_str()];
        all.extend(sources.iter().map(String::as_str));
        std::hint::black_box(Record::from_texts(&all));
    });
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let directory = args.first().filter(|arg| *arg != "-").map(PathBuf::from);
    let runs = args.get(1).map_or(Ok(200), |n| n.parse::<usize>())?;
    if runs == 0 {
        return Err("runs must be positive".into());
    }
    let framework = Framework::new(directory)?;
    match args.get(2).map(String::as_str) {
        Some("stages") => stages(&framework, runs),
        Some("image-stages" | "variants") => {
            let sources: Vec<String> = if args[2] == "variants" {
                std::fs::read_to_string(args.get(3).ok_or("variants requires a source file")?)?
                    .lines()
                    .map(str::to_string)
                    .collect()
            } else {
                vec![
                    "(.)".into(),
                    "\"hello\"".into(),
                    "($ \"invoke \" \"Hermes\")".into(),
                    "(# pleroma)".into(),
                    Framework::source(framework.programs[0]),
                ]
            };
            let image = Image::new();
            for source in sources {
                run(&source, &framework, Some(&image));
                let warm = time(runs, || {
                    std::hint::black_box(run(&source, &framework, Some(&image)));
                });
                println!("{warm:>8.0} us warm  {source}");
            }
        }
        None => {
            for (label, program) in framework.programs.iter().enumerate() {
                let source = Framework::source(program);
                let plain = time(runs, || {
                    std::hint::black_box(run(&source, &framework, None));
                });
                let image = Image::new();
                let cold = time(1, || {
                    std::hint::black_box(run(&source, &framework, Some(&image)));
                });
                let warm = time(runs, || {
                    std::hint::black_box(run(&source, &framework, Some(&image)));
                });
                let same = compare(
                    &run(&source, &framework, None),
                    &run(&source, &framework, Some(&image)),
                );
                println!("program {label}: {plain:.0} us/run plain, {cold:.0} us cold, {warm:.0} us/run warm ({:.1}x faster, same answers: {same}) {:?}", plain / warm, image.stats());
                assert!(same, "image changed program {label}");
            }
        }
        Some(mode) => return Err(format!("unknown benchmark mode: {mode}").into()),
    }
    Ok(())
}
