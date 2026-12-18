//! Authoring operations for the app transport. Decisions and delivery remain
//! outside this surface. Only the human review UI can dispatch a proposal.
use kaos_plugin::{registry::Registry, Manifest, Plugin};
use rebis_lang::Record;
use serde_json::{json, Value};

fn describe(m: Manifest) -> Value {
    let hooks = m
        .hooks
        .into_iter()
        .map(|(key, h)| (key, h.params))
        .collect::<std::collections::BTreeMap<_, _>>();
    json!({"name":m.name,"hooks":hooks,"capabilities":m.capabilities,
        "pages":m.pages,"tools":m.tools,"schedules":m.schedules,"defaults":m.settings})
}

pub(super) fn call(reg: &Registry, value: &Value) -> Result<Value, String> {
    let global;
    let reg = match value.get("scope") {
        None => reg,
        Some(Value::String(s)) if s == "project" => reg,
        Some(Value::String(s)) if s == "global" => {
            global = reg.global_view()?;
            &global
        }
        _ => return Err("expected scope project or global".into()),
    };
    let field = |key: &str| {
        value[key]
            .as_str()
            .ok_or_else(|| format!("expected text for {key}"))
    };
    let op = field("op")?;
    match op {
        "plugin.list" => {
            let mut items = Vec::new();
            for (id, enabled, m) in reg.entries()? {
                let mut row = m
                    .map(describe)
                    .unwrap_or_else(|error| json!({"error":error}));
                row["id"] = json!(id);
                row["enabled"] = json!(enabled);
                row["bundled"] = json!(reg.is_bundled(&id));
                row["scope"] = json!(reg.scope(&id));
                row["warning"] = json!(reg.collision_warning(&id));
                items.push(row);
            }
            Ok(json!({"plugins":items}))
        }
        "plugin.source" => Ok(json!({"source":reg.source(field("name")?)?})),
        "plugin.settings" => Ok(json!(reg.settings(field("name")?)?)),
        "plugin.configure" => {
            let name = field("name")?;
            reg.configure(
                name,
                serde_json::from_value(value["values"].clone())
                    .map_err(|_| "values must be a string map")?,
            )?;
            Ok(json!(reg.settings(name)?))
        }
        "plugin.enable" | "plugin.disable" => {
            let enabled = op == "plugin.enable";
            reg.set_enabled(field("name")?, enabled)?;
            Ok(json!({"enabled":enabled}))
        }
        "plugin.check" | "plugin.install" | "plugin.update" => {
            let source = field("source")?;
            let manifest = kaos_plugin::check(source)?;
            match op {
                "plugin.install" => reg.install(source)?,
                "plugin.update" => reg.update(source)?,
                _ => {}
            }
            let name = manifest.name.clone();
            let mut receipt = describe(manifest);
            if op != "plugin.check" {
                receipt["scope"] = json!(reg.scope(&name));
                receipt["warning"] = json!(reg.collision_warning(&name));
            }
            Ok(receipt)
        }
        "plugin.run" | "plugin.try" => {
            let plugin = if op == "plugin.try" {
                Plugin::install(field("source")?, Record::from_texts::<&str>(&[]))?
            } else {
                reg.load(field("name")?)?
            };
            let args: Vec<String> = match value.get("args") {
                None => Vec::new(),
                Some(v) => {
                    serde_json::from_value(v.clone()).map_err(|_| "args must be a string array")?
                }
            };
            Ok(json!({"output":plugin.invoke_text(field("hook")?,&args,false)?}))
        }
        _ => Err("unsupported plugin operation".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn global_and_project_scopes_report_conflicts_and_pin_mutations() {
        let root = std::env::temp_dir().join(format!("kaos-app-scope-{}", std::process::id()));
        let registry = Registry::layered(root.join("project"), root.join("global"));
        let send = |v| call(&registry, &v);
        let src = r#"(plugin "labels" (hook tag () "shared"))"#;
        assert!(send(json!({"op":"plugin.install","scope":"other","source":src})).is_err());
        let receipt = send(json!({"op":"plugin.install","scope":"global","source":src})).unwrap();
        assert_eq!(receipt["scope"], "global");
        assert!(send(json!({"op":"plugin.disable","name":"labels"})).is_err());
        let run = json!({"op":"plugin.run","name":"labels","hook":"tag","args":[]});
        assert_eq!(send(run.clone()).unwrap()["output"], "shared");
        let local =
            send(json!({"op":"plugin.install","source":src.replace("shared","project")})).unwrap();
        assert_eq!(local["scope"], "project");
        assert!(local["warning"].as_str().unwrap().contains("both"));
        assert_eq!(send(run.clone()).unwrap()["output"], "project");
        send(json!({"op":"plugin.disable","name":"labels"})).unwrap();
        assert!(send(run).is_err());
        let global = send(json!({"op":"plugin.list","scope":"global"})).unwrap();
        assert!(global["plugins"][0]["warning"]
            .as_str()
            .unwrap()
            .contains("disabled"));
        assert_eq!(global["plugins"][0]["enabled"], true);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn author_check_install_configure_run_and_disable() {
        let root = std::env::temp_dir().join(format!("kaos-app-author-{}", std::process::id()));
        let registry = Registry::new(&root);
        let source = r#"(plugin "greet" (setting prefix "Hello") (hook run (who) (string-append (kaos/setting "prefix") who)))"#;
        let send = |v| call(&registry, &v);
        assert_eq!(
            send(json!({"op":"plugin.check","source":source})).unwrap()["name"],
            "greet"
        );
        assert_eq!(
            send(json!({"op":"plugin.try","source":source,"hook":"run","args":["!"]})).unwrap()
                ["output"],
            "Hello!"
        );
        assert!(!root.exists());
        send(json!({"op":"plugin.install","source":source})).unwrap();
        send(json!({"op":"plugin.configure","name":"greet","values":{"prefix":"Hola"}})).unwrap();
        let run = json!({"op":"plugin.run","name":"greet","hook":"run","args":["!"]});
        assert_eq!(send(run.clone()).unwrap()["output"], "Hola!");
        send(json!({"op":"plugin.disable","name":"greet"})).unwrap();
        assert!(send(run).is_err());
        for op in ["plugin.approve", "plugin.deliver", "plugin.remove"] {
            assert!(send(json!({"op":op,"name":"greet"})).is_err());
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
