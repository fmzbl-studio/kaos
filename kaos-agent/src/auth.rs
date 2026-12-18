//! Persistent provider auth. API keys live in a 0600 credentials file so you set
//! them once (`kaos auth <provider> <key>`) instead of exporting env vars every
//! session. [`load`] seeds the process env from that file at startup — but never
//! over an env var you set explicitly, so an export still wins. Every hosted
//! mind is reached through one of these keys: there is no separate account or
//! login path, so a provider with no key simply contributes no models.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::io::Write;
use std::path::PathBuf;

/// The providers kaos can hold a key for, in display order: (name, env var).
pub const PROVIDERS: &[(&str, &str)] = &[
    ("openrouter", "OPENROUTER_API_KEY"),
    ("openai", "OPENAI_API_KEY"),
    ("anthropic", "ANTHROPIC_API_KEY"),
    // Search providers use the same store: a key is a key, and having two
    // places to put one is how a host ends up with the wrong one set.
    ("serper", "SERPER_API_KEY"),
    ("tavily", "TAVILY_API_KEY"),
];

/// Map a friendly provider name (or an alias) to the env var the backends read.
pub fn var_for(provider: &str) -> Option<&'static str> {
    match provider.to_lowercase().as_str() {
        "openrouter" | "or" => Some("OPENROUTER_API_KEY"),
        "openai" | "oai" | "gpt" => Some("OPENAI_API_KEY"),
        "anthropic" | "claude-api" => Some("ANTHROPIC_API_KEY"),
        "serper" | "google" => Some("SERPER_API_KEY"),
        "tavily" => Some("TAVILY_API_KEY"),
        _ => None,
    }
}

/// `~/.config/kaos/credentials` (honours `XDG_CONFIG_HOME`).
fn cred_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("kaos").join("credentials"))
}

/// Parse the credentials file into KEY→value (blank/`#` lines skipped).
fn read_all() -> BTreeMap<String, String> {
    try_read_all().unwrap_or_default()
}

fn try_read_all() -> io::Result<BTreeMap<String, String>> {
    let mut map = BTreeMap::new();
    if let Some(p) = cred_path() {
        match fs::read_to_string(p) {
            Ok(s) => {
                for line in s.lines() {
                    let line = line.trim();
                    if line.is_empty() || line.starts_with('#') {
                        continue;
                    }
                    if let Some((k, v)) = line.split_once('=') {
                        map.insert(k.trim().to_string(), v.trim().to_string());
                    }
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(map)
}

fn write_all(map: &BTreeMap<String, String>) -> io::Result<PathBuf> {
    let path = cred_path()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no HOME or XDG_CONFIG_HOME"))?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let body: String = map.iter().map(|(k, v)| format!("{k}={v}\n")).collect();
    // Create owner-only before writing a byte, then atomically replace the
    // old file so an interrupted save leaves the previous credentials intact.
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let pending = path.with_extension(format!("{}-{nonce}.tmp", std::process::id()));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&pending)?;
    let result = file
        .write_all(body.as_bytes())
        .and_then(|()| file.sync_all());
    drop(file);
    if let Err(error) = result.and_then(|()| fs::rename(&pending, &path)) {
        let _ = fs::remove_file(&pending);
        return Err(error);
    }
    Ok(path)
}

/// Validate a pasted key without including its contents in an error message.
pub fn validate_key(key: &str) -> io::Result<&str> {
    let key = key.trim();
    if key.is_empty() || key.chars().any(|ch| ch.is_whitespace() || ch.is_control()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "API key must be non-empty and contain no whitespace or control characters",
        ));
    }
    Ok(key)
}

/// Seed the process env from stored credentials at startup — but only for vars not
/// already set, so an explicit `export` overrides the stored default.
pub fn load() {
    for (k, v) in read_all() {
        if !v.is_empty() && std::env::var_os(&k).is_none() {
            std::env::set_var(&k, v);
        }
    }
}

/// Store `key` for `provider`: persist to the 0600 file AND set it live in this
/// process. Returns the env var written and the file path.
pub fn store(provider: &str, key: &str) -> io::Result<(&'static str, PathBuf)> {
    let key = validate_key(key)?;
    let var = var_for(provider).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "unknown provider '{provider}' — try openrouter | openai | anthropic \
                 | serper | tavily"
            ),
        )
    })?;
    let mut map = try_read_all()?;
    map.insert(var.to_string(), key.to_string());
    let path = write_all(&map)?;
    std::env::set_var(var, key);
    Ok((var, path))
}

/// Forget a stored key for `provider` (and clear it from this process).
pub fn forget(provider: &str) -> io::Result<&'static str> {
    let var = var_for(provider).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "unknown provider '{provider}' — try openrouter | openai | anthropic \
                 | serper | tavily"
            ),
        )
    })?;
    let mut map = try_read_all()?;
    map.remove(var);
    write_all(&map)?;
    std::env::remove_var(var);
    Ok(var)
}

/// One status row per provider: (name, env var, whether a non-empty key is live,
/// whether that key is stored in the credentials file).
pub fn status() -> Vec<(&'static str, &'static str, bool, bool)> {
    let stored = read_all();
    PROVIDERS
        .iter()
        .map(|(name, var)| {
            let live = std::env::var(var).ok().filter(|v| !v.is_empty()).is_some();
            let saved = stored.get(*var).map(|v| !v.is_empty()).unwrap_or(false);
            (*name, *var, live, saved)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_load_forget_roundtrip() {
        // isolate the config dir so we don't touch a real one
        let dir = std::env::temp_dir().join(format!(
            "kaos-auth-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::env::set_var("XDG_CONFIG_HOME", &dir);
        std::env::remove_var("OPENROUTER_API_KEY");

        for invalid in ["", "  ", "key\nOPENAI_API_KEY=injected", "key\0suffix"] {
            assert!(store("openrouter", invalid).is_err());
        }
        assert!(!dir.join("kaos/credentials").exists());

        let (var, path) = store("openrouter", "sk-test-123").unwrap();
        assert_eq!(var, "OPENROUTER_API_KEY");
        assert!(path.exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        assert_eq!(std::env::var("OPENROUTER_API_KEY").unwrap(), "sk-test-123");
        let original = fs::read_to_string(&path).unwrap();
        assert!(store("openrouter", "key\nOPENAI_API_KEY=injected").is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), original);

        // a fresh process (env cleared) would repopulate from the file via load()
        std::env::remove_var("OPENROUTER_API_KEY");
        load();
        assert_eq!(std::env::var("OPENROUTER_API_KEY").unwrap(), "sk-test-123");

        // an explicit env var must win over the stored one
        std::env::set_var("OPENROUTER_API_KEY", "sk-explicit");
        load();
        assert_eq!(std::env::var("OPENROUTER_API_KEY").unwrap(), "sk-explicit");

        forget("openrouter").unwrap();
        assert!(std::env::var_os("OPENROUTER_API_KEY").is_none());

        assert!(var_for("nope").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
