//! One directory per installed plugin. A missing registry is empty.
use crate::{Manifest, Plugin};
use rebis_lang::Record;
use std::{
    fs,
    io::{self, ErrorKind, Write},
    path::{Path, PathBuf},
};

const FILE: &str = "manifest.rebis";
const OFF: &str = ".disabled";

const DEFAULTS: &[(&str, &str)] = &[
    (
        "log-alerts",
        include_str!("../../examples/plugins/log-alerts.scm"),
    ),
    (
        "number-lines",
        include_str!("../../examples/plugins/number-lines.scm"),
    ),
    (
        "task-list",
        include_str!("../../examples/plugins/task-list.scm"),
    ),
];

pub type Entry = (String, bool, Result<Manifest, String>);

// Keep explicit single-directory registries isolated for embedders and tests.
// Only the effective view reads through to another directory.
enum View {
    Single,
    Effective { global: PathBuf },
    Global { project: PathBuf },
}

/// An installation target and its lookup policy.
pub struct Registry {
    pub(crate) root: PathBuf,
    defaults: bool,
    view: View,
}

fn at(path: &Path) -> impl Fn(io::Error) -> String + '_ {
    move |error| format!("{}: {error}", path.display())
}

fn regular(path: &Path) -> Result<bool, String> {
    match path.symlink_metadata() {
        Ok(meta) if meta.is_file() => Ok(true),
        Ok(_) => Err(format!("{}: expected a regular file", path.display())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(at(path)(e)),
    }
}

impl Registry {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            defaults: false,
            view: View::Single,
        }
    }

    /// Embedded defaults need no writable home or first-run setup.
    pub fn standard(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            defaults: true,
            view: View::Single,
        }
    }

    /// Standard app view. A custom session store also isolates global plugins.
    pub fn for_project(project: impl Into<PathBuf>) -> Self {
        let global = kaos_core::sessions::Store::default_store()
            .dir()
            .join("plugins");
        Self::layered(project, global)
    }

    pub fn layered(project: impl Into<PathBuf>, global: impl Into<PathBuf>) -> Self {
        let mut reg = Self::standard(project);
        let global = global.into();
        if reg.root != global {
            reg.view = View::Effective { global };
        }
        reg
    }

    pub fn global_view(&self) -> Result<Self, String> {
        let View::Effective { global } = &self.view else {
            return Err("Global plugin storage is unavailable".into());
        };
        Ok(Self {
            root: global.clone(),
            defaults: false,
            view: View::Global {
                project: self.root.clone(),
            },
        })
    }

    pub fn path(&self) -> &Path {
        &self.root
    }

    // Decide by installation ID, never by whether compilation or enablement
    // succeeds. A broken local policy must not silently activate a global one.
    fn present(root: &Path, name: &str) -> bool {
        Self::validate_name(name).is_ok() && root.join(name).join(FILE).try_exists().unwrap_or(true)
    }

    pub fn inherited(&self, name: &str) -> bool {
        matches!(&self.view, View::Effective { global }
            if !Self::present(&self.root,name) && Self::present(global,name))
    }

    pub fn scope(&self, name: &str) -> &'static str {
        if self.is_bundled(name) {
            "bundled"
        } else if matches!(self.view, View::Global { .. }) || self.inherited(name) {
            "global"
        } else {
            "project"
        }
    }

    pub fn collision_warning(&self, name: &str) -> Option<String> {
        let (project, global) = match &self.view {
            View::Effective { global } => (&self.root, global),
            View::Global { project } => (project, &self.root),
            View::Single => return None,
        };
        if !Self::present(project, name) || !Self::present(global, name) {
            return None;
        }
        let local = Self::new(project);
        let status = match local.is_enabled(name) {
            Ok(false) => "The project copy is disabled. Neither copy runs here.",
            Ok(true) if local.read(name).is_ok() => "Only the project copy is selected here.",
            _ => "The project copy is unreadable or invalid. The global copy stays blocked.",
        };
        Some(format!("{name} is installed in both Project and Global. {status} Remove the project copy to use Global here."))
    }

    pub(crate) fn managed_directory(&self, name: &str) -> Result<PathBuf, String> {
        Self::validate_name(name)?;
        if self.inherited(name) {
            return Err(format!("{name} is global. Select Global in Plugins or use kaos plugin --global to manage it."));
        }
        Self::new(&self.root).directory(name)
    }

    pub(crate) fn resolved_path(&self, name: &str) -> PathBuf {
        if let View::Effective { global } = &self.view {
            if self.inherited(name) {
                return global.join(name);
            }
        }
        self.root.join(name)
    }

    fn bundled(&self, name: &str) -> Option<&'static str> {
        if !self.defaults {
            return None;
        }
        DEFAULTS
            .iter()
            .find(|(id, _)| *id == name)
            .map(|(_, src)| *src)
    }

    pub fn is_bundled(&self, name: &str) -> bool {
        self.bundled(name).is_some() && !Self::present(&self.root, name) && !self.inherited(name)
    }

    fn marker(&self, name: &str, suffix: &str) -> PathBuf {
        self.root.join(format!(".{name}.{suffix}"))
    }

    pub fn restore_defaults(&self) -> Result<(), String> {
        for &(name, _) in DEFAULTS {
            if self.is_bundled(name) {
                for suffix in ["removed", "disabled"] {
                    let path = self.marker(name, suffix);
                    if regular(&path)? {
                        fs::remove_file(&path).map_err(at(&path))?;
                    }
                }
            }
        }
        Ok(())
    }

    pub fn source(&self, name: &str) -> Result<String, String> {
        Self::validate_name(name)?;
        if self.is_bundled(name) {
            if regular(&self.marker(name, "removed"))? {
                return Err(format!("{name} was removed"));
            }
            return Ok(self.bundled(name).unwrap().into());
        }
        let path = self.directory(name)?.join(FILE);
        fs::read_to_string(&path).map_err(at(&path))
    }

    pub fn entries(&self) -> Result<Vec<Entry>, String> {
        self.names()?
            .into_iter()
            .map(|name| {
                let enabled = self.is_enabled(&name)?;
                let manifest = self.read(&name).map(|(m, _)| m);
                Ok((name, enabled, manifest))
            })
            .collect()
    }

    pub fn validate_name(name: &str) -> Result<(), String> {
        if !name.starts_with(|c: char| c.is_ascii_alphanumeric())
            || !name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        {
            return Err(format!("invalid plugin name {name:?}: use ASCII letters, digits, '-' or '_', starting with a letter or digit"));
        }
        Ok(())
    }

    fn directory(&self, name: &str) -> Result<PathBuf, String> {
        Self::validate_name(name)?;
        let dir = self.resolved_path(name);
        if !dir.symlink_metadata().map_err(at(&dir))?.is_dir() || !regular(&dir.join(FILE))? {
            return Err(format!(
                "{}: missing plugin manifest or invalid directory",
                dir.display()
            ));
        }
        Ok(dir)
    }

    fn read(&self, name: &str) -> Result<(Manifest, String), String> {
        let path = self.resolved_path(name).join(FILE);
        let source = self.source(name)?;
        let manifest = Manifest::parse(&source).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok((manifest, source))
    }

    pub fn names(&self) -> Result<Vec<String>, String> {
        let mut names = match &self.view {
            View::Effective { global } => Self::new(global).names()?,
            _ => Vec::new(),
        };
        for &(name, _) in DEFAULTS {
            if self.is_bundled(name) && !regular(&self.marker(name, "removed"))? {
                names.push(name.to_string());
            }
        }
        let entries = match fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(e) if e.kind() == ErrorKind::NotFound => {
                names.sort();
                names.dedup();
                return Ok(names);
            }
            Err(e) => return Err(at(&self.root)(e)),
        };

        for entry in entries {
            let entry = entry.map_err(at(&self.root))?;
            let path = entry.path();
            let kind = entry.file_type().map_err(at(&path))?;
            if kind.is_symlink() {
                return Err(format!(
                    "{}: plugin symlinks are unsupported",
                    path.display()
                ));
            }
            if kind.is_dir() && regular(&path.join(FILE))? {
                names.push(
                    entry
                        .file_name()
                        .into_string()
                        .map_err(|_| format!("invalid plugin directory {}", path.display()))?,
                );
            }
        }
        names.sort();
        names.dedup();
        Ok(names)
    }

    pub fn list(&self) -> Result<Vec<Manifest>, String> {
        self.names()?
            .iter()
            .map(|name| {
                let (mut manifest, _) = self.read(name)?;
                // Legacy gate folders can differ from the declared name.
                // List the installation ID accepted by management commands.
                manifest.name.clone_from(name);
                Ok(manifest)
            })
            .collect()
    }

    /// Disabled plugins are skipped before parsing so a broken hook can be isolated.
    pub fn enabled_sources(&self) -> Result<Vec<String>, String> {
        let mut sources = Vec::new();
        for name in self.names()? {
            if self.is_enabled(&name)? {
                sources.push(self.read(&name)?.1);
            }
        }
        Ok(sources)
    }

    pub fn load(&self, name: &str) -> Result<Plugin, String> {
        if !self.is_enabled(name)? {
            return Err(format!("plugin {name} is disabled"));
        }
        let mut p = Plugin::install(&self.source(name)?, Record::from_texts::<&str>(&[]))?;
        if !p.manifest.settings.is_empty()
            || p.manifest.has("app")
            || p.manifest.has("state")
            || p.manifest.has("propose")
            || !p.manifest.schedules.is_empty()
        {
            p.store = Some(crate::automation::Store(self.directory(name)?));
        }
        Ok(p)
    }

    /// Reserve the directory exclusively and publish only complete manifests.
    pub fn install(&self, source: &str) -> Result<(), String> {
        let name = crate::check(source)?.name;
        Self::validate_name(&name)?;
        if self.is_bundled(&name) && !regular(&self.marker(&name, "removed"))? {
            return Err(format!("{name} is bundled and already installed"));
        }
        fs::create_dir_all(&self.root).map_err(at(&self.root))?;
        let dir = self.root.join(name);
        let _lock = crate::automation::Store(dir.clone()).lock()?;
        fs::create_dir(&dir).map_err(at(&dir))?;
        let temp = dir.join(".installing");
        let publish = || -> io::Result<()> {
            let mut file = fs::File::create_new(&temp)?;
            file.write_all(source.as_bytes())?;
            drop(file);
            fs::rename(&temp, dir.join(FILE))
        };
        if let Err(error) = publish() {
            let _ = fs::remove_file(temp);
            let _ = fs::remove_dir(&dir);
            return Err(at(&dir)(error));
        }
        Ok(())
    }

    /// Explicit replacement keeps local state and the enable flag.
    /// A failed compile or write leaves the prior source intact.
    pub fn update(&self, source: &str) -> Result<(), String> {
        let name = crate::check(source)?.name;
        let dir = self.managed_directory(&name)?;
        let _lock = crate::automation::Store(dir.clone()).lock()?;
        let path = dir.join(FILE);
        let temp = dir.join(".updating");
        let mut file = fs::File::create_new(&temp).map_err(at(&temp))?;
        let publish = || -> io::Result<()> {
            file.write_all(source.as_bytes())?;
            file.sync_all()?;
            drop(file);
            fs::rename(&temp, &path)
        };
        if let Err(e) = publish() {
            let _ = fs::remove_file(&temp);
            return Err(at(&path)(e));
        }
        Ok(())
    }

    pub fn is_enabled(&self, name: &str) -> Result<bool, String> {
        if self.is_bundled(name) {
            self.source(name)?;
            return Ok(!regular(&self.marker(name, "disabled"))?);
        }
        Ok(!regular(&self.directory(name)?.join(OFF))?)
    }

    pub fn set_enabled(&self, name: &str, enabled: bool) -> Result<(), String> {
        let marker = if self.is_bundled(name) {
            self.source(name)?;
            fs::create_dir_all(&self.root).map_err(at(&self.root))?;
            self.marker(name, "disabled")
        } else {
            self.managed_directory(name)?.join(OFF)
        };
        if regular(&marker)? == enabled {
            if enabled {
                self.read(name)?;
                fs::remove_file(&marker).map_err(at(&marker))?;
            } else {
                fs::File::create_new(&marker).map_err(at(&marker))?;
            }
        }
        Ok(())
    }

    /// Never recursively remove user files.
    pub fn remove(&self, name: &str) -> Result<(), String> {
        if self.is_bundled(name) {
            self.source(name)?;
            fs::create_dir_all(&self.root).map_err(at(&self.root))?;
            let path = self.marker(name, "removed");
            fs::File::create_new(&path).map_err(at(&path))?;
            return Ok(());
        }
        let dir = self.managed_directory(name)?;
        let marker = dir.join(OFF);
        let disabled = regular(&marker)?;
        let path = dir.join(FILE);
        let store = crate::automation::Store(dir.clone());
        let _lock = store.lock()?;
        store.archive()?;
        fs::remove_file(&path).map_err(at(&path))?;
        if disabled {
            fs::remove_file(&marker).map_err(at(&marker))?;
        }
        match fs::remove_dir(&dir) {
            Err(e) if e.kind() == ErrorKind::DirectoryNotEmpty => Ok(()),
            result => result.map_err(at(&dir)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lifecycle() {
        let root = std::env::temp_dir().join(format!(
            "kaos-registry-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let registry = Registry::new(&root);
        assert!(registry.list().unwrap().is_empty());
        for invalid in ["", ".", "..", "../a", "/tmp", "a/b", "a\\b"] {
            assert!(Registry::validate_name(invalid).is_err());
        }
        let a = r#"(plugin "a" (hook run () 1))"#;
        let b = r#"(plugin "b" (hook run () 2))"#;
        registry.install(b).unwrap();
        registry.install(a).unwrap();
        assert!(registry.install(a).is_err());
        assert_eq!(registry.enabled_sources().unwrap(), [a, b]);
        registry.set_enabled("a", false).unwrap();
        assert!(registry.load("a").is_err());
        assert_eq!(registry.enabled_sources().unwrap(), [b]);
        registry.set_enabled("a", true).unwrap();
        registry.load("a").unwrap().fire("run", &[]).unwrap();
        let extra = root.join("a/notes");
        fs::write(&extra, "keep").unwrap();
        registry.remove("a").unwrap();
        assert!(extra.exists());
        fs::write(root.join("b").join(FILE), a).unwrap();
        assert_eq!(registry.list().unwrap()[0].name, "b");
        assert_eq!(registry.enabled_sources().unwrap(), [a]);
        fs::write(root.join("b").join(FILE), "(").unwrap();
        assert!(registry.enabled_sources().is_err());
        registry.set_enabled("b", false).unwrap();
        assert!(registry.enabled_sources().unwrap().is_empty());
        registry.remove("b").unwrap();
        assert!(registry.list().unwrap().is_empty());
        fs::remove_dir_all(root).unwrap();
    }
}
