use serde_json::{json, Value};
use std::{io::Read, time::Duration};

pub const FILE_LIMIT: u64 = 20 * 1024 * 1024;

#[derive(Debug)]
pub struct Error {
    pub message: String,
    pub code: u64,
    pub retry_after: u64,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

#[derive(Clone)]
pub struct Api {
    agent: ureq::Agent,
    token: String,
}

impl Api {
    pub fn new(token: &str) -> Self {
        Self {
            agent: ureq::AgentBuilder::new()
                .timeout(Duration::from_secs(15))
                .redirects(0)
                .build(),
            token: token.to_string(),
        }
    }

    pub fn call(&self, method: &str, body: Value) -> Result<Value, Error> {
        self.response(
            self.agent
                .post(&format!("{}/bot{}/{method}", base(), self.token))
                .send_json(body),
        )
    }

    fn response(&self, response: Result<ureq::Response, ureq::Error>) -> Result<Value, Error> {
        let response = match response {
            Ok(r) | Err(ureq::Error::Status(_, r)) => r,
            // Transport errors include the URL, which contains the credential.
            Err(_) => {
                return Err(Error {
                    message: "Telegram connection failed; check network access".into(),
                    code: 0,
                    retry_after: 5,
                })
            }
        };
        let code = response.status() as u64;
        let value: Value = serde_json::from_reader(response.into_reader().take(4 * 1024 * 1024))
            .map_err(|_| Error {
                message: "Telegram returned an invalid response".into(),
                code,
                retry_after: 5,
            })?;
        if value["ok"] == true {
            return Ok(value["result"].clone());
        }
        Err(Error {
            message: value["description"]
                .as_str()
                .unwrap_or("Telegram request failed")
                .replace(&self.token, "[telegram token]"),
            code: value["error_code"].as_u64().unwrap_or(code),
            retry_after: value["parameters"]["retry_after"]
                .as_u64()
                .unwrap_or(5)
                .max(1),
        })
    }

    pub fn identity(&self) -> Result<String, Error> {
        let me = self.call("getMe", json!({}))?;
        Ok(me["username"].as_str().unwrap_or("bot").to_string())
    }

    pub fn updates(&self, offset: i64, timeout: u64) -> Result<Vec<Value>, Error> {
        let value = self.call(
            "getUpdates",
            json!({"offset": offset, "timeout": timeout,
            "limit": 30, "allowed_updates": ["message", "callback_query"]}),
        )?;
        value.as_array().cloned().ok_or_else(|| Error {
            message: "Telegram returned invalid updates".into(),
            code: 0,
            retry_after: 5,
        })
    }

    /// Send a message and return its id. `html` messages use Telegram's HTML
    /// subset; a caller that gets [`Error::markup`] retries in plain text.
    pub fn message(
        &self,
        chat: i64,
        text: &str,
        html: bool,
        keyboard: Option<Value>,
    ) -> Result<i64, Error> {
        let mut body =
            json!({"chat_id": chat, "text": text, "link_preview_options": {"is_disabled": true}});
        if html {
            body["parse_mode"] = json!("HTML");
        }
        if let Some(keyboard) = keyboard {
            body["reply_markup"] = keyboard;
        }
        let sent = self.call("sendMessage", body)?;
        Ok(sent["message_id"].as_i64().unwrap_or_default())
    }

    /// Replace a message's text. "Not modified" is success: the text already
    /// says what we wanted it to say.
    pub fn edit(
        &self,
        chat: i64,
        message: i64,
        text: &str,
        html: bool,
        keyboard: Option<Value>,
    ) -> Result<(), Error> {
        let mut body = json!({"chat_id": chat, "message_id": message, "text": text,
            "link_preview_options": {"is_disabled": true}});
        if html {
            body["parse_mode"] = json!("HTML");
        }
        body["reply_markup"] = keyboard.unwrap_or_else(|| json!({"inline_keyboard": []}));
        match self.call("editMessageText", body) {
            Err(error) if error.message.contains("message is not modified") => Ok(()),
            other => other.map(|_| ()),
        }
    }

    /// "typing…" or "sending photo…" under the chat title for a few seconds.
    pub fn action(&self, chat: i64, action: &str) -> Result<(), Error> {
        self.call("sendChatAction", json!({"chat_id": chat, "action": action}))
            .map(|_| ())
    }

    pub fn download(&self, id: &str) -> Result<Vec<u8>, String> {
        let file = self
            .call("getFile", json!({"file_id": id}))
            .map_err(|e| e.to_string())?;
        if file["file_size"].as_u64().unwrap_or(0) > FILE_LIMIT {
            return Err("File exceeds 20 MiB".into());
        }
        let path = file["file_path"]
            .as_str()
            .ok_or("Telegram did not return a file path")?;
        if path.contains("..") || path.starts_with('/') || path.contains(['?', '#']) {
            return Err("Invalid Telegram file path".into());
        }
        let response = self
            .agent
            .get(&format!("{}/file/bot{}/{path}", base(), self.token))
            .call()
            .map_err(|_| "Telegram file download failed".to_string())?;
        let mut bytes = Vec::new();
        response
            .into_reader()
            .take(FILE_LIMIT + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| "Telegram file download failed")?;
        if bytes.len() as u64 > FILE_LIMIT {
            return Err("File exceeds 20 MiB".into());
        }
        Ok(bytes)
    }

    pub fn document(&self, chat: i64, filename: &str, bytes: &[u8]) -> Result<(), Error> {
        self.upload(
            "sendDocument",
            chat,
            "document",
            filename,
            "application/octet-stream",
            bytes,
            "",
            None,
        )
    }

    /// A picture with an HTML caption.
    pub fn photo(
        &self,
        chat: i64,
        png: &[u8],
        caption: &str,
        keyboard: Option<Value>,
    ) -> Result<(), Error> {
        self.upload(
            "sendPhoto",
            chat,
            "photo",
            "kaos.png",
            "image/png",
            png,
            caption,
            keyboard,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn upload(
        &self,
        method: &str,
        chat: i64,
        field: &str,
        filename: &str,
        content_type: &str,
        bytes: &[u8],
        caption: &str,
        keyboard: Option<Value>,
    ) -> Result<(), Error> {
        let boundary = format!(
            "kaos-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let filename = safe_filename(filename);
        let mut text = String::new();
        let mut part = |name: &str, value: &str| {
            text.push_str(&format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"));
        };
        part("chat_id", &chat.to_string());
        if !caption.is_empty() {
            part("caption", caption);
            part("parse_mode", "HTML");
        }
        if let Some(keyboard) = keyboard {
            part("reply_markup", &keyboard.to_string());
        }
        let mut body = text.into_bytes();
        body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{field}\"; filename=\"{filename}\"\r\nContent-Type: {content_type}\r\n\r\n").as_bytes());
        body.extend_from_slice(bytes);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        self.response(
            self.agent
                .post(&format!("{}/bot{}/{method}", base(), self.token))
                .set(
                    "Content-Type",
                    &format!("multipart/form-data; boundary={boundary}"),
                )
                .send_bytes(&body),
        )
        .map(|_| ())
    }
}

impl Error {
    /// Telegram refused the message's markup, not the message.
    pub fn markup(&self) -> bool {
        self.code == 400 && self.message.contains("can't parse")
    }
}

/// The Bot API endpoint. `KAOS_TELEGRAM_API_URL` points the bot at a local
/// Bot API server or a test stub; otherwise Telegram's own.
fn base() -> String {
    std::env::var("KAOS_TELEGRAM_API_URL")
        .ok()
        .filter(|url| {
            url.starts_with("https://")
                || url.starts_with("http://127.0.0.1")
                || url.starts_with("http://localhost")
        })
        .map(|url| url.trim_end_matches('/').to_string())
        .unwrap_or_else(|| "https://api.telegram.org".into())
}

pub fn safe_filename(name: &str) -> String {
    let name: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .take(100)
        .collect();
    if name.is_empty() || name == "." || name == ".." {
        "upload.bin".into()
    } else {
        name
    }
}

/// UTF-16 is conservative for Telegram's text limit, including astral emoji.
pub fn chunks(text: &str) -> Vec<String> {
    let mut result = Vec::new();
    let mut current = String::new();
    let mut units = 0;
    for ch in text
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
    {
        if units + ch.len_utf16() > 3900 {
            result.push(std::mem::take(&mut current));
            units = 0;
        }
        current.push(ch);
        units += ch.len_utf16();
    }
    if !current.is_empty() {
        result.push(current);
    }
    if result.is_empty() {
        result.push("(no output)".into());
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn telegram_failures_preserve_retry_delays_and_redact_credentials() {
        let api = Api::new("123:private-test-token");
        let response = ureq::Response::new(429, "Too Many Requests", r#"{"ok":false,"error_code":429,"description":"retry 123:private-test-token","parameters":{"retry_after":73}}"#).unwrap();
        let error = api
            .response(Err(ureq::Error::Status(429, response)))
            .unwrap_err();
        assert_eq!(error.code, 429);
        assert_eq!(error.retry_after, 73);
        assert!(!error.message.contains("private-test-token"));
        let response = ureq::Response::new(200, "OK", r#"{"ok":true,"result":{"id":42}}"#).unwrap();
        assert_eq!(api.response(Ok(response)).unwrap()["id"], 42);
    }
    #[test]
    fn unicode_messages_are_lossless_and_fit_telegram() {
        let text = "a🌀界\n".repeat(3000);
        let parts = chunks(&text);
        assert_eq!(parts.concat(), text);
        assert!(parts.iter().all(|s| s.encode_utf16().count() <= 3900));
        assert_eq!(safe_filename("../../evil\r\n\""), ".._.._evil___");
    }
}
