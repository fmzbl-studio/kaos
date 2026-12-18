use kaos_plugin::registry::Registry;

/// Endpoints are operator configuration. Scheme can only propose text.
pub fn deliver(registry: &Registry, name: &str, id: &str, connector: &str) -> Result<(), String> {
    crate::plane::refuse("plugin delivery")?;
    Registry::validate_name(connector)?;
    if connector == "kaos-app" {
        return Err("run approved app operations in Plugins".into());
    }
    let key = format!(
        "KAOS_CONNECTOR_{}",
        connector.replace('-', "_").to_ascii_uppercase()
    );
    let url = std::env::var(&key).map_err(|_| format!("configure {key} with an HTTPS endpoint"))?;
    if !url.starts_with("https://") || url.len() <= 8 || url.chars().any(char::is_whitespace) {
        return Err(format!("{key} must be an HTTPS URL"));
    }
    registry.deliver(name, id, connector, |request| {
        post_action(&url, &request.id, &request.payload)
    })?;
    Ok(())
}

fn post_action(endpoint: &str, id: &str, payload: &str) -> Result<(), String> {
    let response = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .post(endpoint)
        .set("Content-Type", "text/plain; charset=utf-8")
        .set("Idempotency-Key", id)
        .send_string(payload);
    match response {
        Ok(r) if (200..300).contains(&r.status()) => Ok(()),
        _ => Err("delivery uncertain. Check the destination before retrying externally".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    #[test]
    fn delivery_preserves_body_and_identity_and_rejects_redirects() {
        for status in ["204 No Content", "302 Found", "503 Unavailable"] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let endpoint = format!("http://{}/receive", listener.local_addr().unwrap());
            let receiver = std::thread::spawn(move || {
                let (socket, _) = listener.accept().unwrap();
                socket
                    .set_read_timeout(Some(std::time::Duration::from_secs(3)))
                    .unwrap();
                let mut input = BufReader::new(socket);
                let mut headers = String::new();
                while !headers.ends_with("\r\n\r\n") {
                    assert_ne!(input.read_line(&mut headers).unwrap(), 0);
                }
                assert!(headers.starts_with("POST /receive "));
                assert!(headers
                    .to_ascii_lowercase()
                    .contains("idempotency-key: invoice-2"));
                let mut body = [0; 7];
                input.read_exact(&mut body).unwrap();
                assert_eq!(&body, b"payload");
                write!(
                    input.get_mut(),
                    "HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                )
                .unwrap();
            });
            assert_eq!(
                post_action(&endpoint, "invoice-2", "payload").is_ok(),
                status.starts_with('2')
            );
            receiver.join().unwrap();
        }
    }
}
