// SPDX-License-Identifier: AGPL-3.0-only
//! Versioned plugin manifests, compiled hooks and capability-checked record access.
pub mod automation;
mod declarations;
pub mod registry;
pub mod ui;
mod workflow;
#[cfg(test)]
mod contract_tests;

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use kaos_scheme::{
    read_all,
    runtime::{EvalResult, HostDispatch, Runtime},
    write, Value as Datum,
};
use rebis_lang::{Record, Value as Rebis};

/// One hook declaration: a name, its parameter names, and at least one body
/// form, the last of which the engine evaluates in tail position.
#[derive(Debug)]
pub struct Hook {
    slot: usize,
    /// The hook's name, e.g. `gate-charge`.
    pub name: String,
    /// Parameter names, in order.
    pub params: Vec<String>,
    /// Body forms; the last is in tail position.
    pub body: Vec<Datum>,
}

/// A parsed manifest: the plugin's name, its hooks and its capabilities.
#[derive(Debug)]
pub struct Manifest {
    /// The plugin's declared name.
    pub name: String,
    /// Hooks by name.
    pub hooks: BTreeMap<String, Hook>,
    /// Capabilities the plugin asks for, e.g. `record-read`.
    pub capabilities: BTreeSet<String>,
    pub settings: BTreeMap<String, String>,
    pub pages: BTreeMap<String, String>,
    pub tools: BTreeMap<String, String>,
    pub schedules: BTreeMap<String, u64>,
}

impl Manifest {
    /// Parse one `(plugin …)` form.
    pub fn parse(source: &str) -> Result<Manifest, String> {
        if source.len() > 256 * 1024 {
            return Err("manifest exceeds 256 KiB".into());
        }
        let forms = read_all(source)?;
        if forms.len() != 1 {
            return Err(format!(
                "a manifest is one (plugin …) form, got {} forms",
                forms.len()
            ));
        }
        Self::from_datum(&forms[0])
    }

    fn from_datum(form: &Datum) -> Result<Manifest, String> {
        let items = list_of(form, "a manifest must be a (plugin …) list")?;
        if items.is_empty() || as_sym(&items[0]) != Some("plugin") {
            return Err("a manifest must start with the symbol `plugin`".into());
        }
        let name = match items.get(1) {
            Some(Datum::Str(s)) => s.to_string(),
            _ => return Err("the plugin's name must be a string".into()),
        };
        let mut extensions = declarations::Extensions::default();
        let mut api = None;
        let mut hooks = BTreeMap::new();
        let mut capabilities = BTreeSet::new();
        for clause in &items[2..] {
            let parts = list_of(clause, "each manifest clause must be a list")?;
            let head = parts
                .first()
                .and_then(as_sym)
                .ok_or("each manifest clause must start with a symbol")?;
            match head {
                "setting" | "page" | "tool" | "every" => extensions.add(&parts)?,
                "api" => {
                    if api.replace(1).is_some() || !matches!(parts.as_slice(), [_, Datum::Int(1)]) {
                        return Err("expected one (api 1) declaration".into());
                    }
                }
                "hook" => {
                    if parts.len() < 4 {
                        return Err("a hook needs a name, a parameter list and a body".into());
                    }
                    let hook_name = as_sym(&parts[1])
                        .ok_or("the hook's name must be a symbol")?
                        .to_string();
                    let params = list_of(&parts[2], "the hook's parameters must be a list")?
                        .iter()
                        .map(|p| {
                            as_sym(p)
                                .map(|s| s.to_string())
                                .ok_or("every hook parameter must be a symbol")
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    if params.iter().collect::<BTreeSet<_>>().len() != params.len() {
                        return Err(format!("duplicate parameter in {hook_name}"));
                    }
                    match hook_name.as_str() {
                        "gate-dispatch" if params.len() != 1 => {
                            return Err("gate-dispatch takes (charge)".into())
                        }
                        "gate-charge" if params.len() != 2 => {
                            return Err("gate-charge takes (charge remaining)".into())
                        }
                        _ => {}
                    }
                    let body = parts[3..].to_vec();
                    let slot = hooks.len();
                    let duplicate = hooks.insert(
                        hook_name.clone(),
                        Hook {
                            slot,
                            name: hook_name.clone(),
                            params,
                            body,
                        },
                    );
                    if duplicate.is_some() {
                        return Err(format!("hook `{hook_name}` declared twice"));
                    }
                }
                "capability" => {
                    if parts.len() != 2 {
                        return Err("a capability clause is (capability name)".into());
                    }
                    let cap = as_sym(&parts[1])
                        .ok_or("the capability must be a symbol")?
                        .to_string();
                    if !matches!(
                        cap.as_str(),
                        "record-read" | "record-write" | "state" | "propose" | "app" | "rebis"
                    ) || !capabilities.insert(cap.clone())
                    {
                        return Err(format!("unknown or duplicate capability {cap}"));
                    }
                }
                other => return Err(format!("unknown manifest clause `{other}`")),
            }
        }
        extensions.validate(&hooks)?;
        Ok(Manifest {
            settings: extensions.settings,
            pages: extensions.pages,
            tools: extensions.tools,
            schedules: extensions.schedules,
            name,
            hooks,
            capabilities,
        })
    }

    /// Whether the manifest declares this capability.
    #[must_use]
    pub fn has(&self, capability: &str) -> bool {
        self.capabilities.contains(capability)
    }
}

/// Compile all hooks without invoking them.
pub fn check(source: &str) -> Result<Manifest, String> {
    let manifest = Plugin::install(source, Record::from_texts::<&str>(&[]))?.manifest;
    registry::Registry::validate_name(&manifest.name)?;
    if manifest.hooks.is_empty() {
        return Err("expected at least one hook".into());
    }
    Ok(manifest)
}

pub struct Plugin {
    pub manifest: Manifest,
    runtime: Runtime,
    host: Arc<RecordHost>,
    store: Option<automation::Store>,
    source: String,
}

struct RecordHost {
    defaults: BTreeMap<String, String>,
    capabilities: BTreeSet<String>,
    name: String,
    record: Mutex<Record>,
    audit: Mutex<Vec<String>>,
    state: Mutex<automation::State>,
}

impl Plugin {
    /// Parse the manifest, build the sandbox environment and install the
    /// plugin over `record`.
    pub fn install(manifest_source: &str, record: Record) -> Result<Plugin, String> {
        let manifest = Manifest::parse(manifest_source)?;
        let host = Arc::new(RecordHost {
            defaults: manifest.settings.clone(),
            capabilities: manifest.capabilities.clone(),
            name: manifest.name.clone(),
            record: Mutex::new(record),
            audit: Mutex::new(Vec::new()),
            state: Mutex::default(),
        });
        let runtime = Runtime::new(
            host.clone(),
            &[
                ("kaos/app", 1),
                ("kaos/setting", 1),
                ("kaos/json", 1),
                ("kaos/get", 2),
                ("kaos/put", 2),
                ("kaos/propose", 2),
                ("kaos/rebis", 2),
                ("kaos/lines", 0),
                ("kaos/line", 1),
                ("kaos/recall", 3),
                ("kaos/append", 1),
                ("kaos/say", 1),
            ],
        )?;
        for hook in manifest.hooks.values() {
            runtime
                .define(hook.slot, &hook.params, &hook.body)
                .map_err(|e| format!("{} {}: {e}", manifest.name, hook.name))?;
        }
        Ok(Self {
            manifest,
            runtime,
            store: None,
            source: manifest_source.into(),
            host,
        })
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    /// Fire a hook with rebis-style arguments, returning the last body
    /// value converted back to a rebis value. This is the door a host
    /// (e.g. the Credit Budget Fate hooks) uses.
    pub fn fire_rebis(&self, hook: &str, args: &[Rebis]) -> Result<Rebis, String> {
        let datums: Vec<Datum> = args.iter().map(bridge::rebis_to_datum).collect();
        self.fire(hook, &datums)
            .map(|out| bridge::datum_to_rebis(&out))
            .map_err(|e| format!("plugin `{}` hook `{hook}`: {e}", self.manifest.name))
    }

    /// Text front ends share argument coercion and stream filtering.
    /// Input is always data, even if it looks like Scheme source.
    pub fn invoke_text(
        &self,
        hook: &str,
        inputs: &[String],
        filter: bool,
    ) -> Result<Option<String>, String> {
        let mut args: Vec<_> = inputs
            .iter()
            .map(|s| Datum::Str(Rc::new(s.clone())))
            .collect();
        if hook == "gate-charge" && args.len() == 2 {
            let cents = inputs[1]
                .parse::<i64>()
                .ok()
                .filter(|n| *n >= 0)
                .ok_or("gate-charge expects nonnegative integer cents")?;
            args[1] = Datum::Int(cents);
        }
        Ok(match self.fire(hook, &args)? {
            Datum::Bool(false) if filter => None,
            Datum::Str(s) => Some(s.to_string()),
            other => Some(write(&other)),
        })
    }

    /// Fire a hook with engine datums.
    pub fn fire(&self, hook: &str, args: &[Datum]) -> EvalResult {
        let hook_def = self
            .manifest
            .hooks
            .get(hook)
            .ok_or_else(|| format!("plugin `{}` has no hook `{hook}`", self.manifest.name))?;
        if hook_def.params.len() != args.len() {
            return Err(format!(
                "hook `{hook}` takes {} argument(s), got {}",
                hook_def.params.len(),
                args.len()
            ));
        }
        if let Some(store) = &self.store {
            return store
                .invoke(self, hook_def, args, None)
                .and_then(|v| v.ok_or("hook skipped".into()));
        }
        self.runtime.call(hook_def.slot, args)
    }

    /// The audit log: every capability denial and every append, in order.
    #[must_use]
    pub fn audit(&self) -> Vec<String> {
        self.host.audit.lock().unwrap().clone()
    }
}

impl RecordHost {
    fn grant(&self, capability: &str, name: &str) -> Result<(), String> {
        if self.capabilities.contains(capability) {
            Ok(())
        } else {
            self.audit.lock().unwrap().push(format!(
                "deny {name}: capability `{capability}` not granted"
            ));
            Err(format!(
                "{name}: capability `{capability}` not granted to plugin `{}`",
                self.name
            ))
        }
    }

    fn note(&self, line: String) {
        self.audit.lock().unwrap().push(line);
    }
}

impl HostDispatch for RecordHost {
    fn apply(&self, name: &str, args: &[Datum]) -> Option<EvalResult> {
        let result = match name {
            "kaos/setting"|"kaos/app"|"kaos/json"|"kaos/get"|"kaos/put"|"kaos/rebis"|"kaos/propose"=>self.operation(name,args),
            "kaos/lines" => self
                .grant("record-read", name)
                .and_then(|_| arity(name, args, 0))
                .map(|_| Datum::Int(self.record.lock().unwrap().len() as i64)),
            "kaos/line" => self
                .grant("record-read", name)
                .and_then(|_| arity(name, args, 1))
                .and_then(|_| as_int(name, &args[0]))
                .and_then(|id| {
                    if id < 0 {
                        return Err(format!("{name}: line ids start at 0, got {id}"));
                    }
                    self.record
                        .lock().unwrap()
                        .raw(id as usize)
                        .map(|text| Datum::Str(Rc::new(text.to_string())))
                        .ok_or_else(|| format!("{name}: no line {id}"))
                }),
            "kaos/recall" => self
                .grant("record-read", name)
                .and_then(|_| arity(name, args, 3))
                .and_then(|_| as_str(name, &args[0]))
                .and_then(|topic| {
                    let limit = as_int(name, &args[1])?;
                    let budget = as_int(name, &args[2])?;
                    if limit < 0 || budget <= 0 {
                        return Err(format!(
                            "{name}: limit must be non-negative and budget positive, got {limit}/{budget}"
                        ));
                    }
                    let record = self.record.lock().unwrap();
                    let hits = record.recall(&topic, limit as usize, budget as usize);
                    Ok(Datum::Str(Rc::new(hits.text(&record))))
                }),
            "kaos/append" => self
                .grant("record-write", name)
                .and_then(|_| arity(name, args, 1))
                .and_then(|_| as_str(name, &args[0]))
                .map(|text| {
                    let mut record = self.record.lock().unwrap();
                    let first = record.len() as i64;
                    record.append_text(&text);
                    let added = record.len() as i64 - first;
                    drop(record);
                    self.note(format!("{name}: +{added} line(s)"));
                    Datum::Int(first)
                }),
            "kaos/say" => arity(name, args, 1)
                .map(|_| Datum::Str(Rc::new(write(&args[0])))),
            _ => return None,
        };
        Some(result)
    }
}

/// The Record-datum crossing (§8, "the Record-datum bridge").
pub mod bridge {
    use super::{Datum, Rebis};
    use kaos_scheme::write;
    use rebis_lang::Record;
    use std::rc::Rc;

    /// A datum crosses as the text it renders to: a record holds text
    /// evidence, so a list arrives as `(a b)` and a number as `7`.
    #[must_use]
    pub fn datum_to_rebis(datum: &Datum) -> Rebis {
        Rebis::text(write(datum))
    }

    /// A rebis value crosses as its rendered text.
    #[must_use]
    pub fn rebis_to_datum(value: &Rebis) -> Datum {
        Datum::Str(Rc::new(value.render()))
    }

    /// A record crosses as an `((id "raw line") …)` list, ids in order.
    /// Every line is listed, live and buried alike: the record keeps buried
    /// lines readable on purpose, and its id space is stable, so a plugin
    /// that quotes line 3 today quotes the same line tomorrow.
    #[must_use]
    pub fn record_to_datum(record: &Record) -> Datum {
        let mut out = Datum::Nil;
        for id in (0..record.len()).rev() {
            let text = record.raw(id).unwrap_or("").to_string();
            let cell = Datum::Pair(
                Rc::new(Datum::Int(id as i64)),
                Rc::new(Datum::Str(Rc::new(text))),
            );
            out = Datum::Pair(Rc::new(cell), Rc::new(out));
        }
        out
    }
}

fn list_of(value: &Datum, why: &str) -> Result<Vec<Datum>, String> {
    let mut items = Vec::new();
    let mut cursor = value;
    loop {
        match cursor {
            Datum::Nil => return Ok(items),
            Datum::Pair(head, tail) => {
                items.push((**head).clone());
                cursor = tail;
            }
            _ => return Err(why.to_string()),
        }
    }
}

fn as_sym(value: &Datum) -> Option<&str> {
    match value {
        Datum::Sym(s) => Some(s.as_str()),
        _ => None,
    }
}

fn arity(name: &str, args: &[Datum], n: usize) -> Result<(), String> {
    if args.len() == n {
        Ok(())
    } else {
        Err(format!("{name}: takes {n} argument(s), got {}", args.len()))
    }
}

fn as_int(name: &str, value: &Datum) -> Result<i64, String> {
    match value {
        Datum::Int(n) => Ok(*n),
        other => Err(format!("{name}: expected a number, got {}", write(other))),
    }
}

fn as_str(name: &str, value: &Datum) -> Result<String, String> {
    match value {
        Datum::Str(s) => Ok(s.to_string()),
        other => Err(format!("{name}: expected a string, got {}", write(other))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = r#"(plugin "credit-budget"
  (capability record-read)
  (capability record-write)
  (hook gate-charge (charge cost)
    (if (< (kaos/lines) 3) "allow" "deny"))
  (hook remember (what)
    (kaos/append what)
    (kaos/say (kaos/line 0))))"#;

    #[test]
    fn manifest_parses_and_checks() {
        let m = Manifest::parse(MANIFEST).expect("valid manifest");
        assert_eq!(m.name, "credit-budget");
        assert!(m.has("record-read") && m.has("record-write") && !m.has("record-free"));
        assert_eq!(m.hooks["gate-charge"].params, vec!["charge", "cost"]);
        assert!(Manifest::parse("(not-a-plugin 1)").is_err());
        assert!(Manifest::parse("").is_err());
        assert!(Manifest::parse("(plugin \"x\" (hook h (p)))").is_err());
    }

    #[test]
    fn rejects_invalid_contracts() {
        for clause in [
            "(api 2)",
            "(api 1) (api 1)",
            "(capability file-write)",
            "(hook gate-dispatch () 1)",
            "(hook gate-charge (x) x)",
            "(hook twice (x x) x)",
        ] {
            assert!(
                Manifest::parse(&format!(r#"(plugin "invalid" {clause})"#)).is_err(),
                "{clause}"
            );
        }
    }

    #[test]
    fn portable_forms_and_host_denials() {
        let source = r#"(plugin "portable" (api 1)
          (hook transform (n)
            (map (lambda (x) (+ x n)) (vector->list (vector 2 4))))
          (hook denied () (kaos/append "text")))"#;
        let plugin = Plugin::install(source, Record::from_texts::<&str>(&[])).unwrap();
        assert_eq!(
            write(&plugin.fire("transform", &[Datum::Int(1)]).unwrap()),
            "(3 5)"
        );
        assert!(plugin
            .fire("denied", &[])
            .unwrap_err()
            .contains("record-write"));
        assert_eq!(plugin.audit().len(), 1);
    }

    #[test]
    fn bridge_crosses_both_ways() {
        let r = bridge::datum_to_rebis(&Datum::Pair(
            Rc::new(Datum::Int(7)),
            Rc::new(Datum::Str(Rc::new("hi".into()))),
        ));
        // A pair whose tail is not a list is a dotted pair; `write` says so.
        assert_eq!(r, Rebis::text("(7 . \"hi\")"));
        let d = bridge::rebis_to_datum(&Rebis::text("hello"));
        assert!(matches!(&d, Datum::Str(s) if s.as_str() == "hello"));
    }

    #[test]
    fn record_crosses_with_stable_ids() {
        let record = Record::from_texts(&["alpha line", "beta line"]);
        let datum = bridge::record_to_datum(&record);
        match &datum {
            Datum::Pair(cell, rest) => {
                assert!(matches!(&**cell,
                    Datum::Pair(id, text)
                        if matches!(&**id, Datum::Int(0)) && matches!(&**text, Datum::Str(s) if s.as_str() == "alpha line")));
                assert!(matches!(&**rest, Datum::Pair(..)));
            }
            _ => panic!("expected a list, got {datum:?}"),
        }
    }

    #[test]
    fn hook_gate_reads_then_denies() {
        let plugin =
            Plugin::install(MANIFEST, Record::from_texts(&["one", "two"])).expect("install");
        let allowed = plugin
            .fire(
                "gate-charge",
                &[Datum::Str(Rc::new("charge-1".into())), Datum::Int(1)],
            )
            .expect("fires");
        assert_eq!(write(&allowed), "\"allow\"");
        let said = plugin
            .fire("remember", &[Datum::Str(Rc::new("third".into()))])
            .expect("remember takes 1 param and got 1 arg");
        assert!(
            matches!(&said, Datum::Str(s) if s.as_str() == "\"one\""),
            "kaos/say returns the written text of line 0, got {}",
            write(&said)
        );
        let denied = plugin
            .fire(
                "gate-charge",
                &[Datum::Str(Rc::new("charge-2".into())), Datum::Int(1)],
            )
            .expect("fires");
        assert_eq!(write(&denied), "\"deny\"");
        assert!(plugin.fire("no-such-hook", &[]).is_err());
        assert!(plugin
            .fire("gate-charge", &[Datum::Str(Rc::new("x".into()))])
            .is_err());
    }

    #[test]
    fn capabilities_guard_the_record() {
        let source = "(plugin \"reader\" (capability record-read) (hook peek () (kaos/lines)))";
        let plugin = Plugin::install(source, Record::from_texts(&["only"])).expect("install");
        assert_eq!(write(&plugin.fire("peek", &[]).expect("read ok")), "1");
        let denied = plugin
            .host
            .apply("kaos/append", &[Datum::Str(Rc::new("no".into()))])
            .expect("known name")
            .expect_err("record-write not granted");
        assert!(denied.contains("capability `record-write` not granted"));
        assert_eq!(plugin.audit().len(), 1, "the denial is audited");
    }
}

#[cfg(test)]
mod examples {
    use super::*;
    #[test]
    fn shipped_hooks() {
        for (source, input, want) in [
            (
                include_str!("../../examples/plugins/log-alerts.scm"),
                "ERROR disk",
                "\"Investigate: disk\"",
            ),
            (
                include_str!("../../examples/plugins/task-list.scm"),
                "* [ ] test",
                "\"test\"",
            ),
            (
                include_str!("../../examples/plugins/number-lines.scm"),
                "alpha",
                "\"1 alpha\"",
            ),
        ] {
            let p = Plugin::install(source, Record::from_texts::<&str>(&[])).unwrap();
            assert_eq!(
                write(&p.fire("run", &[Datum::Str(Rc::new(input.into()))]).unwrap()),
                want
            );
        }
        let p = Plugin::install(
            include_str!("../../examples/plugins/credit-budget.scm"),
            Record::from_texts::<&str>(&[]),
        )
        .unwrap();
        for (amount, expected) in [(199, "deny"), (200, "plan"), (1500, "allow")] {
            assert_eq!(
                write(
                    &p.fire("gate-charge", &[Datum::Nil, Datum::Int(amount)])
                        .unwrap()
                ),
                format!("{expected:?}")
            );
        }
    }
}
