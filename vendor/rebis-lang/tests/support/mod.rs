#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};

use rebis_lang::{ModuleName, ModuleResolver, Oracle, Record};

pub struct ScriptedOracle {
    replies: RefCell<VecDeque<Result<Option<String>, String>>>,
    prompts: RefCell<Vec<String>>,
}

impl Default for ScriptedOracle {
    fn default() -> Self {
        Self::answers(&[])
    }
}

impl ScriptedOracle {
    pub fn answers(answers: &[Option<&str>]) -> Self {
        Self::results(
            answers
                .iter()
                .map(|answer| Ok(answer.map(str::to_string)))
                .collect(),
        )
    }

    pub fn results(replies: Vec<Result<Option<String>, String>>) -> Self {
        Self {
            replies: RefCell::new(replies.into()),
            prompts: RefCell::new(Vec::new()),
        }
    }

    pub fn prompts(&self) -> Vec<String> {
        self.prompts.borrow().clone()
    }

    fn next(&self, prompt: &str) -> Result<Option<String>, String> {
        self.prompts.borrow_mut().push(prompt.to_string());
        self.replies.borrow_mut().pop_front().unwrap_or(Ok(None))
    }
}

impl Oracle for ScriptedOracle {
    fn fire(&self, prompt: &str) -> Option<String> {
        self.next(prompt).ok().flatten()
    }

    fn try_fire(&self, prompt: &str) -> Result<Option<String>, String> {
        self.next(prompt)
    }
}

#[derive(Default)]
pub struct MemoryModules {
    sources: BTreeMap<String, Result<Option<String>, String>>,
    requests: RefCell<Vec<String>>,
}

impl MemoryModules {
    pub fn with(mut self, name: &str, source: &str) -> Self {
        self.sources
            .insert(name.to_string(), Ok(Some(source.to_string())));
        self
    }

    pub fn failing(mut self, name: &str, message: &str) -> Self {
        self.sources
            .insert(name.to_string(), Err(message.to_string()));
        self
    }

    pub fn requests(&self) -> Vec<String> {
        self.requests.borrow().clone()
    }
}

impl ModuleResolver for MemoryModules {
    fn resolve(&self, module: &ModuleName) -> Result<Option<String>, String> {
        self.requests.borrow_mut().push(module.to_string());
        self.sources
            .get(module.as_str())
            .cloned()
            .unwrap_or(Ok(None))
    }
}

/// A module store whose content can change mid-run, with a fingerprint that
/// changes exactly when the content set with [`LiveModules::set`] does — for
/// testing that a host reporting real freshness gets a module recompiled on
/// its next `(# name)` after an edit, and only then.
#[derive(Default)]
pub struct LiveModules {
    sources: RefCell<BTreeMap<String, (u64, String)>>,
    requests: RefCell<Vec<String>>,
}

impl LiveModules {
    pub fn with(self, name: &str, source: &str) -> Self {
        self.set(name, source);
        self
    }

    /// Replace `name`'s source, bumping its fingerprint so a resolver that
    /// checks it sees a change. Callable while a run is in progress — an
    /// [`Oracle`] can hold a reference to the same store and call this from
    /// [`Oracle::fire`], standing in for a file edited by hand mid-run.
    pub fn set(&self, name: &str, source: &str) {
        let mut sources = self.sources.borrow_mut();
        let fingerprint = sources
            .get(name)
            .map_or(0, |(fingerprint, _)| fingerprint + 1);
        sources.insert(name.to_string(), (fingerprint, source.to_string()));
    }

    pub fn requests(&self) -> Vec<String> {
        self.requests.borrow().clone()
    }
}

impl ModuleResolver for LiveModules {
    fn resolve(&self, module: &ModuleName) -> Result<Option<String>, String> {
        self.requests.borrow_mut().push(module.to_string());
        Ok(self
            .sources
            .borrow()
            .get(module.as_str())
            .map(|(_, source)| source.clone()))
    }

    fn fingerprint(&self, module: &ModuleName) -> u64 {
        self.sources
            .borrow()
            .get(module.as_str())
            .map_or(0, |(fingerprint, _)| *fingerprint)
    }
}

pub fn empty_record() -> Record {
    Record::from_texts::<&str>(&[])
}
