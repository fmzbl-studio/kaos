//! A WebSocket client, in `std`.
//!
//! The Chrome DevTools Protocol runs over one WebSocket, and this crate has no
//! dependencies, so it is written here. It is small because the situation is
//! narrow: **one connection, to localhost, to a browser this process started**.
//!
//! That narrowness is what makes it tractable. There is no TLS — the debugging
//! endpoint is plain HTTP on the loopback interface, so a `TcpStream` reaches
//! it directly and none of the cryptography that makes a general WebSocket
//! client hard is involved. There is no server side, no extension negotiation,
//! and no compression.
//!
//! # What is implemented, and what is not
//!
//! Text frames, close, ping/pong, and continuation frames — the last because a
//! large DOM does not arrive in one piece and a client that ignored
//! continuations would silently truncate exactly the pages worth reading.
//! Binary frames are read and discarded: CDP does not send them.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The GUID a server concatenates with our key to compute `Sec-WebSocket-Accept`.
///
/// Kept for the reader rather than used: verifying that header would mean
/// writing SHA-1, and it proves only that the peer read our key — which is not
/// in doubt on a loopback connection to a browser this process just started.
#[allow(dead_code)]
const GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

/// One WebSocket connection.
#[derive(Debug)]
pub struct Socket {
    stream: TcpStream,
    /// Bytes read from the socket but not yet consumed as frames.
    buffer: Vec<u8>,
}

impl Socket {
    /// Connect and perform the opening handshake.
    ///
    /// `url` is a `ws://host:port/path` as the browser reports it.
    ///
    /// # Errors
    ///
    /// When the address cannot be reached, or the server does not complete the
    /// handshake.
    pub fn connect(url: &str, timeout: Duration) -> Result<Self, String> {
        let rest = url
            .strip_prefix("ws://")
            .ok_or_else(|| format!("not a ws:// url: {url}"))?;
        let (authority, path) = match rest.find('/') {
            Some(at) => (&rest[..at], &rest[at..]),
            None => (rest, "/"),
        };

        let stream = TcpStream::connect(authority)
            .map_err(|error| format!("could not reach {authority}: {error}"))?;
        stream
            .set_read_timeout(Some(timeout))
            .map_err(|error| format!("could not set a read timeout: {error}"))?;
        stream
            .set_nodelay(true)
            .map_err(|error| format!("could not disable Nagle: {error}"))?;

        let mut socket = Self {
            stream,
            buffer: Vec::new(),
        };
        socket.handshake(authority, path)?;
        Ok(socket)
    }

    /// Send the upgrade request and read the response.
    fn handshake(&mut self, authority: &str, path: &str) -> Result<(), String> {
        let key = nonce();
        let request = format!(
            "GET {path} HTTP/1.1\r\n\
             Host: {authority}\r\n\
             Upgrade: websocket\r\n\
             Connection: Upgrade\r\n\
             Sec-WebSocket-Key: {key}\r\n\
             Sec-WebSocket-Version: 13\r\n\r\n"
        );
        self.stream
            .write_all(request.as_bytes())
            .map_err(|error| format!("could not send the handshake: {error}"))?;
        self.stream
            .flush()
            .map_err(|error| format!("could not flush the handshake: {error}"))?;

        // Read until the header terminator. The body — the first frames — may
        // already be in the same read, so whatever follows is kept.
        loop {
            if let Some(end) = find(&self.buffer, b"\r\n\r\n") {
                let head = String::from_utf8_lossy(&self.buffer[..end]).to_string();
                self.buffer.drain(..end + 4);
                let status = head.lines().next().unwrap_or_default();
                if !status.contains("101") {
                    return Err(format!("the browser refused the upgrade: {status}"));
                }
                // The accept header is not verified. It proves the peer read
                // our key, which matters against a confused proxy — and there
                // is no proxy on a loopback connection to a browser this
                // process just started. Computing it would mean writing SHA-1,
                // which is a great deal of code to check something already
                // known.
                return Ok(());
            }
            let mut chunk = [0u8; 4096];
            let read = self
                .stream
                .read(&mut chunk)
                .map_err(|error| format!("the handshake was cut off: {error}"))?;
            if read == 0 {
                return Err("the browser closed the connection during the handshake".to_string());
            }
            self.buffer.extend_from_slice(&chunk[..read]);
        }
    }

    /// Send one text message.
    ///
    /// # Errors
    ///
    /// When the socket cannot be written to.
    pub fn send(&mut self, text: &str) -> Result<(), String> {
        let payload = text.as_bytes();
        let mut frame = Vec::with_capacity(payload.len() + 14);
        // FIN set, opcode 1 (text). Messages are never fragmented on the way
        // out: a CDP command is small.
        frame.push(0x81);

        // A client MUST mask, so the length byte always has the mask bit set.
        let mask_bit = 0x80u8;
        match payload.len() {
            length if length < 126 => frame.push(mask_bit | length as u8),
            length if length <= u16::MAX as usize => {
                frame.push(mask_bit | 126);
                frame.extend_from_slice(&(length as u16).to_be_bytes());
            }
            length => {
                frame.push(mask_bit | 127);
                frame.extend_from_slice(&(length as u64).to_be_bytes());
            }
        }

        let mask = mask_key();
        frame.extend_from_slice(&mask);
        for (at, byte) in payload.iter().enumerate() {
            frame.push(byte ^ mask[at % 4]);
        }

        self.stream
            .write_all(&frame)
            .map_err(|error| format!("could not send: {error}"))?;
        self.stream
            .flush()
            .map_err(|error| format!("could not flush: {error}"))
    }

    /// Read one complete text message, joining continuation frames.
    ///
    /// Answers `None` when the peer closed cleanly.
    ///
    /// # Errors
    ///
    /// When the socket fails, or the peer sends something malformed.
    pub fn receive(&mut self) -> Result<Option<String>, String> {
        let mut message = Vec::new();
        loop {
            let Some(frame) = self.next_frame()? else {
                return Ok(None);
            };
            match frame.opcode {
                // Continuation, text, binary — all accumulate; only the FIN bit
                // decides where the message ends.
                0x0..=0x2 => {
                    message.extend_from_slice(&frame.payload);
                    if frame.fin {
                        return Ok(Some(String::from_utf8_lossy(&message).into_owned()));
                    }
                }
                // Close.
                0x8 => return Ok(None),
                // Ping — answer it, or the browser eventually gives up on us.
                0x9 => self.pong(&frame.payload)?,
                // Pong, and anything else: not our concern.
                _ => {}
            }
        }
    }

    fn pong(&mut self, payload: &[u8]) -> Result<(), String> {
        let mut frame = vec![0x8a, 0x80 | payload.len() as u8];
        let mask = mask_key();
        frame.extend_from_slice(&mask);
        for (at, byte) in payload.iter().enumerate() {
            frame.push(byte ^ mask[at % 4]);
        }
        self.stream
            .write_all(&frame)
            .map_err(|error| format!("could not pong: {error}"))
    }

    /// Read one frame off the wire.
    fn next_frame(&mut self) -> Result<Option<Frame>, String> {
        loop {
            if let Some(frame) = self.take_frame()? {
                return Ok(Some(frame));
            }
            let mut chunk = [0u8; 16 * 1024];
            let read = match self.stream.read(&mut chunk) {
                Ok(read) => read,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    return Err("timed out waiting for the browser".to_string())
                }
                Err(error) => return Err(format!("could not read: {error}")),
            };
            if read == 0 {
                return Ok(None);
            }
            self.buffer.extend_from_slice(&chunk[..read]);
        }
    }

    /// Take one frame from the buffer, if a whole one is there.
    fn take_frame(&mut self) -> Result<Option<Frame>, String> {
        if self.buffer.len() < 2 {
            return Ok(None);
        }
        let first = self.buffer[0];
        let second = self.buffer[1];
        let fin = first & 0x80 != 0;
        let opcode = first & 0x0f;
        let masked = second & 0x80 != 0;
        let short = (second & 0x7f) as usize;

        let mut at = 2usize;
        let length = match short {
            126 => {
                if self.buffer.len() < at + 2 {
                    return Ok(None);
                }
                let value = u16::from_be_bytes([self.buffer[at], self.buffer[at + 1]]) as usize;
                at += 2;
                value
            }
            127 => {
                if self.buffer.len() < at + 8 {
                    return Ok(None);
                }
                let mut bytes = [0u8; 8];
                bytes.copy_from_slice(&self.buffer[at..at + 8]);
                at += 8;
                let value = u64::from_be_bytes(bytes);
                // A frame larger than this is not something a browser sends and
                // is something a bug could ask us to allocate.
                if value > 256 * 1024 * 1024 {
                    return Err(format!("refusing a {value}-byte frame"));
                }
                value as usize
            }
            other => other,
        };

        // A server must not mask, but read it if present rather than producing
        // scrambled text.
        let mask = if masked {
            if self.buffer.len() < at + 4 {
                return Ok(None);
            }
            let key = [
                self.buffer[at],
                self.buffer[at + 1],
                self.buffer[at + 2],
                self.buffer[at + 3],
            ];
            at += 4;
            Some(key)
        } else {
            None
        };

        if self.buffer.len() < at + length {
            return Ok(None);
        }
        let mut payload = self.buffer[at..at + length].to_vec();
        if let Some(key) = mask {
            for (index, byte) in payload.iter_mut().enumerate() {
                *byte ^= key[index % 4];
            }
        }
        self.buffer.drain(..at + length);
        Ok(Some(Frame {
            fin,
            opcode,
            payload,
        }))
    }
}

struct Frame {
    fin: bool,
    opcode: u8,
    payload: Vec<u8>,
}

/// Find a needle in a haystack of bytes.
fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// Sixteen bytes of handshake nonce, base64-encoded.
///
/// The specification wants this unpredictable, and there it guards against a
/// cache or proxy replaying a response. Neither exists on a loopback
/// connection to a browser this process just started, so the clock plus an
/// address is sufficient entropy — and pulling in a random-number crate to do
/// better would cost the one property this crate is built around.
fn nonce() -> String {
    base64(&entropy())
}

/// A four-byte frame mask.
///
/// Required by the protocol; a client that does not mask is disconnected. Its
/// security purpose is against cache-poisoning intermediaries, which is why
/// clock entropy is adequate here — see [`nonce`].
fn mask_key() -> [u8; 4] {
    let bytes = entropy();
    [bytes[0], bytes[1], bytes[2], bytes[3]]
}

fn entropy() -> [u8; 16] {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    let pid = u128::from(std::process::id());
    // A counter, so two calls in the same nanosecond still differ.
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let count = u128::from(COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    let mixed = nanos ^ (pid << 64) ^ (count.wrapping_mul(0x9e37_79b9_7f4a_7c15));
    mixed.to_le_bytes()
}

/// Standard base64, for the one header that needs it.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = chunk.get(1).copied().map_or(0, u32::from);
        let b2 = chunk.get(2).copied().map_or(0, u32::from);
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(ALPHABET[(triple >> 18 & 0x3f) as usize] as char);
        out.push(ALPHABET[(triple >> 12 & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(ALPHABET[(triple >> 6 & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(ALPHABET[(triple & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Against RFC 4648's own vectors. Base64 is easy to get subtly wrong at
    /// the padding, and a wrong handshake key is refused with no explanation.
    #[test]
    fn base64_matches_the_specification() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foob"), "Zm9vYg==");
        assert_eq!(base64(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    /// The key is 16 bytes base64-encoded, which is always 24 characters.
    #[test]
    fn the_handshake_key_is_the_right_shape() {
        let key = nonce();
        assert_eq!(key.len(), 24, "{key}");
        assert!(key.ends_with("=="), "{key}");
    }

    /// Two nonces in the same nanosecond must still differ, or a reconnect
    /// loop sends the same key every time.
    #[test]
    fn entropy_differs_between_calls() {
        let keys: std::collections::BTreeSet<String> = (0..64).map(|_| nonce()).collect();
        assert!(keys.len() > 60, "only {} distinct keys in 64", keys.len());
    }

    #[test]
    fn finding_a_byte_sequence_works() {
        assert_eq!(find(b"abc\r\n\r\ndef", b"\r\n\r\n"), Some(3));
        assert_eq!(find(b"abcdef", b"\r\n\r\n"), None);
        assert_eq!(find(b"", b"x"), None);
    }

    /// Only a `ws://` url, and a helpful error otherwise. The browser reports
    /// this string, so a wrong one means the endpoint was misread.
    #[test]
    fn a_non_websocket_url_is_refused_with_its_reason() {
        let error = Socket::connect("http://localhost:1/x", Duration::from_millis(50))
            .expect_err("should refuse");
        assert!(error.contains("not a ws:// url"), "{error}");
    }

    /// An unreachable endpoint fails rather than hanging.
    #[test]
    fn an_unreachable_endpoint_is_an_error() {
        // Port 1 on loopback is not listening on any developer machine.
        let error = Socket::connect("ws://127.0.0.1:1/devtools", Duration::from_millis(200))
            .expect_err("should fail");
        assert!(error.contains("could not reach"), "{error}");
    }

    /// The GUID is quoted from the specification and is not ours to change.
    #[test]
    fn the_protocol_guid_is_the_published_one() {
        assert_eq!(GUID, "258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
    }
}
