//! Hook references are resolved after parsing, so declaration order is free.
use super::{as_str, as_sym, Datum, Hook};
use std::collections::BTreeMap;

#[derive(Default)]
pub(crate) struct Extensions {
    pub settings: BTreeMap<String, String>,
    pub pages: BTreeMap<String, String>,
    pub tools: BTreeMap<String, String>,
    pub schedules: BTreeMap<String, u64>,
}

impl Extensions {
    pub fn add(&mut self, clause: &[Datum]) -> Result<(), String> {
        let [kind, a, b] = clause else {
            return Err(
                "expected (page title hook), (tool hook description) or (every seconds hook)"
                    .into(),
            );
        };
        let hook = |d: &Datum| as_sym(d).map(str::to_owned).ok_or("expected a hook symbol");
        let text = |d: &Datum| {
            as_str("declaration", d).and_then(|s| {
                if s.trim().is_empty() || s.chars().any(char::is_control) {
                    Err("expected nonempty single-line text".into())
                } else {
                    Ok(s)
                }
            })
        };
        let duplicate = match as_sym(kind) {
            Some("setting") => {
                let key = as_sym(a)
                    .map(str::to_owned)
                    .or_else(|| as_str("setting", a).ok())
                    .ok_or("expected a setting name")?;
                super::registry::Registry::validate_name(&key)?;
                let value = as_str("setting", b)?;
                if value.len() > 4096 {
                    return Err("setting exceeds 4096 bytes".into());
                }
                self.settings.insert(key, value).is_some()
            }
            Some("page") => self.pages.insert(text(a)?, hook(b)?).is_some(),
            Some("tool") => self.tools.insert(hook(a)?, text(b)?).is_some(),
            Some("every") => {
                let Datum::Int(seconds) = a else {
                    return Err("every takes integer seconds".into());
                };
                if *seconds < 1 {
                    return Err("schedule interval must be positive".into());
                }
                self.schedules.insert(hook(b)?, *seconds as u64).is_some()
            }
            _ => return Err("unknown declaration".into()),
        };
        if duplicate {
            return Err("duplicate plugin declaration".into());
        }
        Ok(())
    }
    pub fn validate(&self, hooks: &BTreeMap<String, Hook>) -> Result<(), String> {
        for name in self
            .pages
            .values()
            .chain(self.tools.keys())
            .chain(self.schedules.keys())
        {
            let hook = hooks
                .get(name)
                .ok_or_else(|| format!("undeclared hook {name}"))?;
            if self.schedules.contains_key(name) && !hook.params.is_empty() {
                return Err(format!("scheduled hook {name} must take no arguments"));
            }
        }
        Ok(())
    }
}
