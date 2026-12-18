//! Local plugin lifecycle and model-free Scheme automation.
use kaos_plugin::{check, registry::Registry, Plugin};
use rebis_lang::Record;
use std::{
    fs,
    io::{self, BufRead, Write},
};

const HELP: &str = "kaos plugin [--global] COMMAND
  --global                    manage the shared registry across projects
                              project copies take precedence, even when disabled
  new NAME                    create NAME.scm with a run hook
  check FILE                  validate the manifest
  try FILE HOOK [ARG ...]     run before installing
  install FILE                install without overwriting
  update FILE                 replace same-name source and retain data
  list                        show status and hooks
  settings NAME               show effective settings
  set NAME KEY VALUE          change one declared setting
  reset NAME                  restore default settings
  tick                        run due schedules once
  actions NAME                list requests and decisions as JSON lines
  approve|reject NAME ID      record a review decision
  deliver NAME ID CONNECTOR   POST an approved request to a configured HTTPS endpoint
  restore-defaults            restore and enable bundled plugins
  enable|disable|remove NAME  manage an installation
  run NAME HOOK [ARG ...]     pass text arguments (gate-charge takes cents)
  emit HOOK [ARG ...]         call matching enabled plugins in name order
  pipe NAME HOOK              pass each input line as a string and skip #f results";

fn read(file: &str) -> Result<String, String> {
    fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))
}

fn instance(source: &str) -> Result<Plugin, String> {
    Plugin::install(source, Record::from_texts::<&str>(&[]))
}

fn invoke(plugin: &Plugin, hook: &str, args: &[String], filter: bool) -> Result<(), String> {
    let Some(output) = plugin
        .invoke_text(hook, args, filter)
        .map_err(|e| format!("{} {hook}: {e}", plugin.manifest.name))?
    else {
        return Ok(());
    };
    writeln!(io::stdout().lock(), "{output}").map_err(|e| e.to_string())
}

pub fn run(args: &[String]) -> Result<(), String> {
    let project = Registry::for_project(kaos_universe::universe_dir().join("plugins"));
    let (global, args) = match args {
        [flag, rest @ ..] if flag == "--global" => (true, rest),
        _ => (false, args),
    };
    let Some((command, rest)) = args.split_first() else {
        println!("{HELP}");
        return Ok(());
    };
    let (global, rest) = match rest {
        [flag, more @ ..] if flag == "--global" && command != "emit" => (true, more),
        _ => (global, rest),
    };
    let registry = if global {
        project.global_view()?
    } else {
        project
    };
    let warn = |name: &str| {
        if let Some(message) = registry.collision_warning(name) {
            eprintln!("Warning: {message}");
        }
    };
    if matches!(
        command.as_str(),
        "run" | "pipe" | "settings" | "actions" | "remove" | "configure" | "set" | "reset"
    ) {
        if let Some(name) = rest.first() {
            warn(name);
        }
    }
    match (command.as_str(), rest) {
        ("help" | "-h" | "--help", []) => println!("{HELP}"),
        ("new", [name]) => {
            Registry::validate_name(name)?;
            let file = format!("{name}.scm");
            let template = format!("(plugin \"{name}\"\n  (hook run (line) line))\n");
            check(&template)?;
            fs::File::create_new(&file)
                .and_then(|mut f| f.write_all(template.as_bytes()))
                .map_err(|e| format!("{file}: {e}"))?;
            println!("{file}");
        }
        ("check", [file]) => {
            let manifest = check(&read(file)?)?;
            println!("{} ok", manifest.name);
        }
        ("try", [file, hook, args @ ..]) => {
            let source = read(file)?;
            invoke(&instance(&source)?, hook, args, false)?;
        }
        ("install" | "update", [file]) => {
            let source = read(file)?;
            if command == "install" {
                registry.install(&source)?;
            } else {
                registry.update(&source)?;
            }
            warn(&kaos_plugin::Manifest::parse(&source)?.name);
        }
        ("restore-defaults", []) if !global => registry.restore_defaults()?,
        ("list", []) => {
            for (name, enabled, result) in registry.entries()? {
                warn(&name);
                let scope = registry.scope(&name);
                let state = if enabled { "enabled" } else { "disabled" };
                let manifest = match result {
                    Ok(m) => m,
                    Err(e) => {
                        println!("{name}\t{state}\t{e}\t{scope}");
                        continue;
                    }
                };
                let hooks = manifest
                    .hooks
                    .keys()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ");
                println!("{name}\t{state}\t{hooks}\t{scope}");
            }
        }
        ("enable" | "disable", [name]) => {
            registry.set_enabled(name, command == "enable")?;
            warn(name);
        }
        ("remove", [name]) => registry.remove(name)?,
        ("run", [name, hook, args @ ..]) => invoke(&registry.load(name)?, hook, args, false)?,
        ("emit", [hook, args @ ..]) => {
            for (id, enabled, manifest) in registry.entries()? {
                if enabled && manifest?.hooks.contains_key(hook) {
                    warn(&id);
                    invoke(&registry.load(&id)?, hook, args, false)?;
                }
            }
        }
        ("settings", [name]) => {
            for (key, value) in registry.settings(name)? {
                println!("{key}={value:?}");
            }
        }
        ("set", [name, key, value]) => registry.set_setting(name, key, value)?,
        ("reset", [name]) => registry.configure(name, Default::default())?,
        ("tick", []) => {
            for result in registry.tick()? {
                println!("{result}");
            }
        }
        ("actions", [name]) => {
            for action in registry.actions(name)? {
                println!("{}", action.json()?);
            }
        }
        ("approve" | "reject", [name, id]) => {
            println!("{}", registry.decide(name, id, command == "approve")?)
        }
        ("deliver", [name, id, connector]) => deliver(&registry, name, id, connector)?,
        ("pipe", [name, hook]) => {
            let plugin = registry.load(name)?;
            match plugin.manifest.hooks.get(hook) {
                None => return Err(format!("{name}: unknown hook {hook}")),
                Some(h) if h.params.len() != 1 => {
                    return Err(format!("{name}: pipe requires a one-argument hook"))
                }
                _ => {}
            }
            for (i, line) in io::stdin().lock().lines().enumerate() {
                invoke(&plugin, hook, &[line.map_err(|e| e.to_string())?], true)
                    .map_err(|e| format!("input line {}: {e}", i + 1))?;
            }
        }
        _ => return Err(format!("invalid plugin arguments\n{HELP}")),
    }
    Ok(())
}

#[cfg(not(feature = "api"))]
fn deliver(_: &Registry, _: &str, _: &str, _: &str) -> Result<(), String> {
    Err("HTTPS delivery requires a build with the api feature".into())
}

#[cfg(feature = "api")]
fn deliver(registry: &Registry, name: &str, id: &str, connector: &str) -> Result<(), String> {
    kaos_universe::plugins::deliver(registry, name, id, connector)?;
    println!("delivered {id}");
    Ok(())
}
