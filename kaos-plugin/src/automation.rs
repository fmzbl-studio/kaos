//! Per-installation transactions. A hook edits an in-memory snapshot. Its
//! state, pending requests and schedule cursor publish in one atomic rename.
use super::{as_str, registry::Registry, Datum, EvalResult, Hook, Plugin, RecordHost};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    rc::Rc,
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Action {
    pub id: String,
    pub connector: String,
    pub payload: String,
    pub status: String,
    pub created: u64,
    pub decided: Option<u64>,
    pub hook: String,
}

impl Action {
    pub fn json(&self) -> Result<String, String> {
        serde_json::to_string(self).map_err(|e| e.to_string())
    }
}

#[derive(Default, Serialize, Deserialize)]
pub(crate) struct State {
    #[serde(default)]
    settings: BTreeMap<String, String>,
    values: BTreeMap<String, String>,
    actions: Vec<Action>,
    last: BTreeMap<String, u64>,
    #[serde(skip)]
    hook: String,
    #[serde(skip)]
    dirty: bool,
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn text(s: String) -> Datum {
    Datum::Str(Rc::new(s))
}

impl RecordHost {
    pub(super) fn operation(&self, name: &str, args: &[Datum]) -> EvalResult {
        if name == "kaos/setting" {
            let key = as_str(name, &args[0])?;
            let default = self
                .defaults
                .get(&key)
                .ok_or_else(|| format!("unknown setting {key}"))?;
            let state = self.state.lock().map_err(|_| "plugin state unavailable")?;
            return Ok(text(state.settings.get(&key).unwrap_or(default).clone()));
        }
        if name == "kaos/json" {
            return serde_json::to_string(&as_str(name, &args[0])?)
                .map(text)
                .map_err(|e| e.to_string());
        }
        let cap = match name {
            "kaos/app" => "app",
            "kaos/rebis" => "rebis",
            "kaos/propose" => "propose",
            _ => "state",
        };
        self.grant(cap, name)?;
        let (key, value) = match (name, args) {
            ("kaos/app", [raw]) => {
                let operation: serde_json::Value =
                    serde_json::from_str(&as_str(name, raw)?).map_err(|e| e.to_string())?;
                let op = operation["op"]
                    .as_str()
                    .ok_or("expected an app operation with op")?;
                if op.starts_with("plugin.") {
                    return Err("plugin administration cannot be delegated to a plugin".into());
                }
                ("kaos-app".to_string(), operation.to_string())
            }
            (_, [a, b]) => {
                let key = as_str(name, a)?;
                if name == "kaos/propose" && key == "kaos-app" {
                    return Err("use kaos/app with the app capability".into());
                }
                (key, as_str(name, b)?)
            }
            _ => return Err(format!("wrong argument count for {name}")),
        };
        if name == "kaos/rebis" {
            return super::workflow::run(&key, &value).map(text);
        }
        if key.is_empty() || key.len() > 256 || value.len() > 65536 {
            return Err("expected a key of 1–256 bytes and at most 64 KiB of text".into());
        }
        let mut state = self.state.lock().map_err(|_| "plugin state unavailable")?;
        match name {
            "kaos/get" => Ok(text(state.values.get(&key).cloned().unwrap_or(value))),
            "kaos/put" => {
                state.dirty = true;
                state.values.insert(key, value.clone());
                Ok(text(value))
            }
            "kaos/app" | "kaos/propose" => {
                Registry::validate_name(&key)?;
                let id = format!(
                    "{}-{}",
                    SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_nanos(),
                    state.actions.len() + 1
                );
                let hook = state.hook.clone();
                state.dirty = true;
                state.actions.push(Action {
                    id: id.clone(),
                    connector: key,
                    payload: value,
                    status: "pending".into(),
                    created: now(),
                    decided: None,
                    hook,
                });
                Ok(text(id))
            }
            _ => Err("unknown operation".into()),
        }
    }
}

pub(crate) struct Store(pub(crate) PathBuf);

fn err(e: std::io::Error) -> String {
    format!("plugin state: {e}")
}
fn plain(path: &Path) -> Result<(), String> {
    match path.symlink_metadata() {
        Ok(m) if !m.is_file() => Err(format!("expected regular file {}", path.display())),
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(err(e)),
        _ => Ok(()),
    }
}
impl Store {
    // Keep the lock outside the replaceable directory. An old instance
    // and its replacement must serialize on the same file.
    pub(super) fn lock(&self) -> Result<File, String> {
        let path = self.0.with_file_name(format!(
            ".{}.lock",
            self.0.file_name().unwrap().to_string_lossy()
        ));
        plain(&path)?;
        let lock = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path)
            .map_err(err)?;
        lock.lock().map_err(err)?;
        Ok(lock)
    }
    fn read(&self) -> Result<State, String> {
        let path = self.0.join("state.json");
        plain(&path)?;
        match fs::read(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(State::default()),
            Err(e) => Err(err(e)),
            Ok(bytes) => {
                serde_json::from_slice(&bytes).map_err(|e| format!("invalid plugin state: {e}"))
            }
        }
    }
    fn save(&self, state: &State) -> Result<(), String> {
        let bytes = serde_json::to_vec(state).map_err(|e| e.to_string())?;
        if bytes.len() > 16 * 1024 * 1024 {
            return Err("plugin state exceeds 16 MiB".into());
        }
        let temp = self.0.join(".state.tmp");
        if temp.try_exists().map_err(err)? {
            plain(&temp)?;
            fs::remove_file(&temp).map_err(err)?;
        }
        let mut options = File::options();
        options.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut f = options.open(&temp).map_err(err)?;
        f.write_all(&bytes)
            .and_then(|_| f.sync_all())
            .map_err(err)?;
        drop(f);
        fs::rename(temp, self.0.join("state.json")).map_err(err)
    }
    pub(super) fn invoke(
        &self,
        plugin: &Plugin,
        hook: &Hook,
        args: &[Datum],
        due: Option<(u64, u64)>,
    ) -> Result<Option<Datum>, String> {
        let _lock = self.lock()?;
        if self.0.join(".disabled").try_exists().map_err(err)?
            || !self.0.join("manifest.rebis").is_file()
        {
            return Err("plugin is no longer enabled".into());
        }
        if fs::read_to_string(self.0.join("manifest.rebis")).map_err(err)? != plugin.source {
            return Err("plugin changed since load, reopen it before running".into());
        }
        let mut state = self.read()?;
        if let Some((time, interval)) = due {
            if state
                .last
                .get(&hook.name)
                .is_some_and(|last| time.saturating_sub(*last) < interval)
            {
                return Ok(None);
            }
            state.last.insert(hook.name.clone(), time);
        }
        state.hook.clone_from(&hook.name);
        *plugin
            .host
            .state
            .lock()
            .map_err(|_| "plugin state unavailable")? = state;
        let result = plugin.runtime.call(hook.slot, args)?;
        let state = plugin
            .host
            .state
            .lock()
            .map_err(|_| "plugin state unavailable")?;
        if state.dirty || due.is_some() {
            self.save(&state)?;
        }
        Ok(Some(result))
    }
    pub(super) fn archive(&self) -> Result<(), String> {
        let state = self.0.join("state.json");

        if state.try_exists().map_err(err)? {
            plain(&state)?;
            let name = self.0.file_name().unwrap().to_string_lossy();
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            fs::rename(
                state,
                self.0.with_file_name(format!(".{name}-{stamp}.json")),
            )
            .map_err(err)?;
        }
        Ok(())
    }
}

impl Registry {
    fn store(&self, name: &str) -> Result<Store, String> {
        Self::validate_name(name)?;
        self.source(name)?;
        Ok(Store(self.resolved_path(name)))
    }
    pub fn settings(&self, name: &str) -> Result<BTreeMap<String, String>, String> {
        let mut settings = super::Manifest::parse(&self.source(name)?)?.settings;
        if !settings.is_empty() {
            for (k, v) in self.store(name)?.read()?.settings {
                if let Some(value) = settings.get_mut(&k) {
                    *value = v;
                }
            }
        }
        Ok(settings)
    }

    /// Replace all overrides. Omitted keys revert to their declared defaults.
    pub fn configure(&self, name: &str, values: BTreeMap<String, String>) -> Result<(), String> {
        self.edit_settings(name, |settings| *settings = values)
    }

    /// Read, edit and publish under one lock so concurrent CLI edits to
    /// different keys cannot overwrite one another.
    pub fn set_setting(&self, name: &str, key: &str, value: &str) -> Result<(), String> {
        self.edit_settings(name, |settings| {
            settings.insert(key.into(), value.into());
        })
    }

    fn edit_settings(
        &self,
        name: &str,
        edit: impl FnOnce(&mut BTreeMap<String, String>),
    ) -> Result<(), String> {
        let store = Store(self.managed_directory(name)?);
        let _lock = store.lock()?;
        let defaults = super::Manifest::parse(&self.source(name)?)?.settings;
        if defaults.is_empty() {
            return Err(format!("{name} has no settings"));
        }
        let mut state = store.read()?;
        let mut values = std::mem::take(&mut state.settings);
        values.retain(|key, _| defaults.contains_key(key));
        edit(&mut values);
        for (key, value) in &values {
            if !defaults.contains_key(key) || value.len() > 4096 {
                return Err(format!("unknown or oversized setting {key}"));
            }
        }
        state.settings = values
            .into_iter()
            .filter(|(k, v)| defaults[k] != *v)
            .collect();
        store.save(&state)
    }

    pub fn actions(&self, name: &str) -> Result<Vec<Action>, String> {
        Ok(self.store(name)?.read()?.actions)
    }
    pub fn decide(&self, name: &str, id: &str, approve: bool) -> Result<String, String> {
        let store = Store(self.managed_directory(name)?);
        let _lock = store.lock()?;
        if approve && !self.is_enabled(name)? {
            return Err("cannot approve for disabled plugin".into());
        }
        let mut state = store.read()?;
        let action = state
            .actions
            .iter_mut()
            .find(|a| a.id == id)
            .ok_or("unknown action")?;
        if action.status != "pending" {
            return Err("action already decided".into());
        }
        let status = if approve { "approved" } else { "rejected" };
        action.status = status.into();
        action.decided = Some(now());
        store.save(&state)?;
        Ok(status.into())
    }

    /// The operator supplies the transport. A crash or uncertain result leaves
    /// a claimed request out of automatic retries to prevent duplicate effects.
    pub fn deliver(
        &self,
        name: &str,
        id: &str,
        connector: &str,
        send: impl FnOnce(&Action) -> Result<(), String>,
    ) -> Result<(), String> {
        let store = Store(self.managed_directory(name)?);
        let action = {
            let _lock = store.lock()?;
            if !self.is_enabled(name)? {
                return Err("disabled plugin".into());
            }
            let mut state = store.read()?;
            let a = state
                .actions
                .iter_mut()
                .find(|a| a.id == id)
                .ok_or("unknown action")?;
            if a.status != "approved" || a.connector != connector {
                return Err("expected an approved action for this connector".into());
            }
            a.status = "sending".into();
            let claimed = a.clone();
            store.save(&state)?;
            claimed
        };
        let result = send(&action);
        let _lock = store.lock()?;
        let mut state = store.read()?;
        let a = state
            .actions
            .iter_mut()
            .find(|a| a.id == id)
            .ok_or("missing delivery claim")?;
        a.status = if result.is_ok() {
            "delivered"
        } else {
            "uncertain"
        }
        .into();
        store.save(&state)?;
        result
    }

    pub fn tick(&self) -> Result<Vec<String>, String> {
        self.tick_at(now())
    }
    fn tick_at(&self, time: u64) -> Result<Vec<String>, String> {
        let mut results = Vec::new();
        let mut failures = Vec::new();
        for (name, enabled, m) in self.entries()? {
            if !enabled {
                continue;
            }
            let manifest = match m {
                Ok(m) => m,
                Err(e) => {
                    failures.push(e);
                    continue;
                }
            };
            if manifest.schedules.is_empty() {
                continue;
            }
            // Most sweeps have nothing due. Recheck under lock on invocation.
            let snapshot = match Store(self.resolved_path(&name)).read() {
                Ok(state) => state,
                Err(e) => {
                    failures.push(format!("{name}: {e}"));
                    continue;
                }
            };
            if manifest.schedules.iter().all(|(h, interval)| {
                snapshot
                    .last
                    .get(h)
                    .is_some_and(|last| time.saturating_sub(*last) < *interval)
            }) {
                continue;
            }
            let p = match self.load(&name) {
                Ok(p) => p,
                Err(e) => {
                    failures.push(e);
                    continue;
                }
            };
            let store = p
                .store
                .as_ref()
                .ok_or("schedule requires installed storage")?;
            for (hook, interval) in &p.manifest.schedules {
                match store.invoke(&p, &p.manifest.hooks[hook], &[], Some((time, *interval))) {
                    Ok(Some(v)) => {
                        results.push(format!("{name} {hook} {}", kaos_scheme::write(&v)))
                    }
                    Ok(None) => {}
                    Err(e) => failures.push(format!("{name} {hook}: {e}")),
                }
            }
        }
        if failures.is_empty() {
            Ok(results)
        } else {
            results.extend(failures);
            Err(results.join("\n"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const INVOICE: &str = include_str!("../../examples/plugins/invoice-review.scm");

    fn sandbox(label: &str) -> Registry {
        let root = std::env::temp_dir().join(format!(
            "kaos-client-{label}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        Registry::standard(root)
    }

    #[test]
    fn invoice_requires_approval_and_is_claimed_once() {
        let r = sandbox("invoice");
        r.install(INVOICE).unwrap();
        let name = "invoice-review";
        let submit = |cents: &str| {
            r.load(name)
                .unwrap()
                .invoke_text("submit", &["INV-4".into(), cents.into()], false)
                .unwrap()
                .unwrap()
        };
        assert_eq!(submit("invalid"), "Invalid amount");
        let id = submit("1734");
        assert_eq!(id, submit("1734"));
        let requests = r.actions(name).unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].payload, "Invoice INV-4 for 1734 cents");
        assert_eq!(requests[0].hook, "submit");
        assert!(r.deliver(name, &id, "accounting", |_| panic!()).is_err());
        r.decide(name, &id, true).unwrap();
        assert!(r.decide(name, &id, false).is_err());
        assert!(r.deliver(name, &id, "wrong", |_| panic!()).is_err());
        r.deliver(name, &id, "accounting", |action| {
            assert_eq!(action.payload, requests[0].payload);
            assert!(r.deliver(name, &id, "accounting", |_| panic!()).is_err());
            Ok(())
        })
        .unwrap();
        assert_eq!(r.actions(name).unwrap()[0].status, "delivered");
        assert!(r.deliver(name, &id, "accounting", |_| panic!()).is_err());
        r.remove(name).unwrap();
        r.install(INVOICE).unwrap();
        assert!(r.actions(name).unwrap().is_empty());
        fs::remove_dir_all(&r.root).unwrap();
    }

    #[test]
    fn schedules_commit_together_and_failed_hooks_roll_back() {
        let r = sandbox("cron");
        r.install(r#"(plugin "cron" (capability state) (capability propose)
          (every 60 increment)
          (hook increment () (kaos/put "count" (number->string (+ 1 (string->number (kaos/get "count" "0"))))))
          (hook fail (x) (kaos/put "count" "999") (kaos/propose "email" x) (kaos/lines)))"#).unwrap();
        assert_eq!(r.tick_at(100).unwrap(), [r#"cron increment "1""#]);
        assert!(r.tick_at(159).unwrap().is_empty());
        assert!(r
            .load("cron")
            .unwrap()
            .invoke_text("fail", &["hi".into()], false)
            .is_err());
        assert!(r.actions("cron").unwrap().is_empty());
        assert_eq!(r.tick_at(160).unwrap(), [r#"cron increment "2""#]);
        r.set_enabled("cron", false).unwrap();
        assert!(r.tick_at(500).unwrap().is_empty());
        fs::remove_dir_all(&r.root).unwrap();
    }

    #[test]
    fn only_valid_hook_references_and_intervals() {
        for clause in [
            "(every 0 run)",
            "(every 10 run)",
            "(tool missing \"bad\")",
            "(page \"Bad\" missing)",
        ] {
            assert!(crate::Manifest::parse(&format!(
                "(plugin \"demo\" {clause} (hook run (x) x))"
            ))
            .is_err());
        }
    }

    #[test]
    fn concurrent_workers_schedule_once_and_uncertain_delivery_stays_claimed() {
        let r = sandbox("parallel");
        let src = r#"(plugin "daily" (capability propose) (every 300 notify)
          (hook notify () (kaos/propose "email" "due")))"#;
        r.install(src).unwrap();
        std::thread::scope(|scope| {
            let calls: Vec<_> = (0..4)
                .map(|_| scope.spawn(|| r.tick_at(100).unwrap().len()))
                .collect();
            assert_eq!(
                calls.into_iter().map(|t| t.join().unwrap()).sum::<usize>(),
                1
            );
        });
        let id = r.actions("daily").unwrap().pop().unwrap().id;
        r.decide("daily", &id, true).unwrap();
        assert!(r
            .deliver("daily", &id, "email", |_| Err("connection lost".into()))
            .is_err());
        assert_eq!(r.actions("daily").unwrap()[0].status, "uncertain");
        assert!(r.deliver("daily", &id, "email", |_| panic!()).is_err());
        let old = r.load("daily").unwrap();
        r.update(&src.replace("due", "updated")).unwrap();
        assert!(old.fire("notify", &[]).is_err());
        assert!(r.update("(plugin \"daily\" (hook broken ()))").is_err());
        assert!(r.source("daily").unwrap().contains("updated"));
        assert!(r.tick_at(101).unwrap().is_empty());
        fs::remove_dir_all(&r.root).unwrap();
    }

    #[test]
    fn watchdog_interrupts_a_tail_loop() {
        let p = Plugin::install(
            "(plugin \"timer\" (hook spin () (let loop () (loop))))",
            rebis_lang::Record::from_texts::<&str>(&[]),
        )
        .unwrap();
        assert!(p.fire("spin", &[]).unwrap_err().contains("deadline"));
    }
}
