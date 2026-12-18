//! The two-tier fetch, proved against a real server.
//!
//! A tiny HTTP server on localhost rather than a third-party site: the whole
//! point is to show that an empty shell gets rendered and a real document does
//! not, and that needs pages whose contents are known exactly. It also means
//! the test neither depends on someone else's uptime nor sends them traffic.
//!
//! Skips itself when no browser has been provisioned — `cargo run -p
//! kaos-browser --example install` puts one there. A skip is honest; failing
//! for want of a 370 MB download is not.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};

/// A document with real prose. Should never be rendered — the HTTP tier has
/// everything, and paying for Chromium here would be pure waste.
const REAL: &str = "<html><head><title>A Real Document</title></head><body><p>\
This page is served complete. It has several sentences of genuine prose in it, \
which is what the extractor is looking for when it decides whether a browser is \
needed. Because this text arrives in the HTML itself, no rendering should ever \
happen for it, and the route must come back as http.</p></body></html>";

/// An empty shell whose text only exists after a script runs. This is the case
/// the browser tier exists for.
const SHELL: &str = "<html><head><title>Shell</title></head><body><div id=\"root\"></div>\
<script>document.getElementById('root').innerHTML = \
'<p>RENDERED-CONTENT-MARKER this text was written by JavaScript and cannot be seen \
by an HTTP fetch alone, so a reader that finds it has genuinely run the page.</p>';\
</script><script>void 0;</script></body></html>";

/// Serve until the test process ends.
///
/// Not a fixed request count: a browser fetches more than the page — a
/// favicon, sometimes a re-request — and a server that stopped counting at
/// three would starve the render and look like a rendering failure.
fn serve(listener: TcpListener) {
    while let Ok((stream, _)) = listener.accept() {
        std::thread::spawn(move || handle(stream));
    }
}

/// Start a server on a free port and answer with it.
fn start() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("binds");
    let port = listener.local_addr().expect("addr").port();
    // Detached: it lives as long as the test binary, which is what makes the
    // request count irrelevant.
    std::thread::spawn(move || serve(listener));
    port
}

fn handle(mut stream: TcpStream) {
    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(clone) => clone,
        Err(_) => return,
    });
    let mut request = String::new();
    if reader.read_line(&mut request).is_err() {
        return;
    }
    let path = request.split_whitespace().nth(1).unwrap_or("/").to_string();
    // Drain the headers so the client is not left writing into a full pipe.
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) if line.trim().is_empty() => break,
            Ok(_) => {}
            Err(_) => break,
        }
    }
    let (kind, body) = match path.as_str() {
        // Everything allowed: this test is about rendering, not about robots,
        // which has its own tests.
        "/robots.txt" => ("text/plain", "User-agent: *\nDisallow:\n".to_string()),
        "/shell" => ("text/html", SHELL.to_string()),
        _ => ("text/html", REAL.to_string()),
    };
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

/// A document that arrives complete is never rendered.
#[test]
fn a_real_document_is_read_over_http_and_never_rendered() {
    let port = start();

    let url = kaos_browser::Url::parse(&format!("http://127.0.0.1:{port}/real")).expect("parses");
    let mut reader = kaos_browser::Reader::new();
    let reading = reader.read(&url).expect("reads");

    assert_eq!(
        reading.route,
        kaos_browser::reader::Route::Http,
        "a complete document should not have cost a browser launch"
    );
    assert_eq!(reading.page.title, "A Real Document");
    assert!(reading.page.text.contains("served complete"));
}

/// A shell whose text only exists after JavaScript runs comes back rendered,
/// carrying the text that only a browser could have produced.
#[test]
fn an_empty_shell_is_rendered_and_yields_the_scripted_text() {
    if !kaos_browser::ready() {
        eprintln!(
            "skipping: no browser provisioned \
             (cargo run -p kaos-browser --example install)"
        );
        return;
    }
    let port = start();

    let url = kaos_browser::Url::parse(&format!("http://127.0.0.1:{port}/shell")).expect("parses");
    let mut reader = kaos_browser::Reader::new();
    let reading = reader.read(&url).expect("reads");

    assert_eq!(
        reading.route,
        kaos_browser::reader::Route::Rendered,
        "the shell should have needed a browser; got {:?}",
        reading.page.text
    );
    assert!(
        reading.page.text.contains("RENDERED-CONTENT-MARKER"),
        "the rendered text is missing, so the browser did not run the page: {:?}",
        reading.page.text
    );
}

/// With rendering off, the same shell comes back thin rather than failing —
/// a machine with no browser still has working web tools.
#[test]
fn without_a_browser_the_shell_is_read_thinly_rather_than_failing() {
    let port = start();

    let url = kaos_browser::Url::parse(&format!("http://127.0.0.1:{port}/shell")).expect("parses");
    let mut reader = kaos_browser::Reader::without_rendering();
    let reading = reader.read(&url).expect("still reads");

    assert_eq!(reading.route, kaos_browser::reader::Route::Http);
    assert_eq!(reading.page.title, "Shell");
    assert!(
        !reading.page.text.contains("RENDERED-CONTENT-MARKER"),
        "text appeared without a browser having run"
    );
}
