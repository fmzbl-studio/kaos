use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

/// This file contains a credential: never derive Debug or print its JSON.
#[derive(Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub token: String,
    pub allowed_users: Vec<i64>,
    pub workspace: PathBuf,
    /// Empty follows the main Kaos configuration on every command.
    pub model: String,
    pub max_jobs: usize,
    pub timeout_secs: u64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            token: String::new(),
            allowed_users: vec![],
            workspace: std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
            model: String::new(),
            max_jobs: 4,
            timeout_secs: 3600,
        }
    }
}

pub fn directory() -> Result<PathBuf, String> {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".config")))
        .map(|p| p.join("kaos").join("telegram"))
        .ok_or_else(|| "HOME or XDG_CONFIG_HOME is required".into())
}

pub fn path() -> Result<PathBuf, String> {
    Ok(directory()?.join("config.json"))
}

pub fn parse_users(text: &str) -> Result<Vec<i64>, String> {
    let mut ids = text
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|s| !s.is_empty())
        .map(|s| {
            s.parse::<i64>().ok().filter(|id| *id > 0).ok_or_else(|| {
                "Allowed users must be positive numeric Telegram user IDs".to_string()
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    ids.sort_unstable();
    ids.dedup();
    Ok(ids)
}

impl Config {
    pub fn load() -> Result<Self, String> {
        match fs::read(path()?) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| "Invalid Telegram config JSON; repair config.json or remove it to configure again".into()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.to_string()),
        }
    }

    pub fn effective(&self) -> Result<Self, String> {
        let mut c = self.clone();
        if let Ok(token) = std::env::var("KAOS_TELEGRAM_BOT_TOKEN") {
            c.token = token;
        }
        if let Ok(ids) = std::env::var("KAOS_TELEGRAM_ALLOWED_USERS") {
            c.allowed_users = parse_users(&ids)?;
        }
        c.validate()?;
        Ok(c)
    }

    pub fn validate(&self) -> Result<(), String> {
        let valid_token = self.token.split_once(':').is_some_and(|(id, secret)| {
            !id.is_empty()
                && id.bytes().all(|c| c.is_ascii_digit())
                && secret.len() >= 20
                && secret
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
        });
        if !valid_token {
            return Err("Enter a valid BotFather token (or set KAOS_TELEGRAM_BOT_TOKEN)".into());
        }
        // An empty list permits ID discovery during setup, never KAOS control.
        if self.allowed_users.iter().any(|id| *id <= 0) {
            return Err("Approved Telegram user IDs must be positive numbers".into());
        }
        if !self.workspace.is_absolute() || !self.workspace.is_dir() {
            return Err("Workspace must be an existing absolute directory".into());
        }
        if !(1..=16).contains(&self.max_jobs) {
            return Err("Concurrent jobs must be between 1 and 16".into());
        }
        if !(1..=86400).contains(&self.timeout_secs) {
            return Err("Job timeout must be between 1 and 86400 seconds".into());
        }
        Ok(())
    }

    pub fn save(&self) -> Result<(), String> {
        self.effective()?;
        private_write(
            &path()?,
            &serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?,
        )
    }

    pub fn redact(&self, text: &str) -> String {
        if self.token.is_empty() {
            text.to_string()
        } else {
            text.replace(&self.token, "[telegram token]")
        }
    }
}

pub fn private_dir(path: &Path) -> Result<(), String> {
    fs::create_dir_all(path).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn private_file(path: &Path) -> Result<fs::File, String> {
    let mut options = fs::OpenOptions::new();
    options.write(true).read(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path).map_err(|e| e.to_string())
}

pub fn private_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path.parent().ok_or("Missing parent directory")?;
    private_dir(parent)?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temporary = parent.join(format!(".write-{}-{stamp}", std::process::id()));
    let result = (|| {
        let mut file = private_file(&temporary)?;
        file.write_all(bytes)
            .and_then(|_| file.sync_all())
            .map_err(|e| e.to_string())?;
        fs::rename(&temporary, path).map_err(|e| e.to_string())
    })();
    let _ = fs::remove_file(temporary);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn private_settings_replace_atomically_without_following_file_symlinks() {
        let dir = std::env::temp_dir().join(format!(
            "kaos-telegram-config-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let path = dir.join("config.json");
        private_write(&path, b"first").unwrap();
        private_write(&path, b"second").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"second");
        #[cfg(unix)]
        {
            use std::os::unix::fs::{symlink, PermissionsExt};
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
            assert_eq!(
                fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
                0o700
            );
            let other = dir.join("other");
            fs::write(&other, "untouched").unwrap();
            fs::remove_file(&path).unwrap();
            symlink(&other, &path).unwrap();
            private_write(&path, b"replacement").unwrap();
            assert_eq!(fs::read_to_string(&other).unwrap(), "untouched");
            assert!(!fs::symlink_metadata(&path)
                .unwrap()
                .file_type()
                .is_symlink());
        }
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn access_is_explicit_and_ids_are_not_chat_ids() {
        assert_eq!(parse_users("42, 123 42\n456").unwrap(), [42, 123, 456]);
        for ids in ["@owner", "-100123", "0", "1,typo"] {
            assert!(parse_users(ids).is_err());
        }
        let mut c = Config {
            token: "123:abcdefghijklmnopqrstuvwxyz".into(),
            ..Config::default()
        };
        assert!(
            c.validate().is_ok(),
            "token-only setup must be able to start"
        );
        c.allowed_users = vec![0];
        assert!(c.validate().unwrap_err().contains("user ID"));
    }
}
