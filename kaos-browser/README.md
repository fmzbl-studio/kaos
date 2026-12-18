# kaos-browser

Reading the open web: robots-respecting fetches, a crawler, a search index over
what was crawled, and Kaos's own headless browser for pages that only exist
after JavaScript runs.

**No dependencies.** `cargo tree -p kaos-browser` prints the crate alone.

```bash
cargo build --features browser        # from the workspace root
```

Full documentation: [`../docs/BROWSER.md`](../docs/BROWSER.md).

## Try it without an agent

```bash
cargo run -p kaos-browser --example read    -- https://example.com
cargo run -p kaos-browser --example search  -- https://doc.rust-lang.org/book/ "ownership"
cargo run -p kaos-browser --example install
cargo run -p kaos-browser --example drive           # click and type, live
cargo run -p kaos-browser --example drive -- watch  # and watch it happen
```

## The three rules

**No dependencies.** `std` has no TLS, and hand-writing TLS 1.3 is
security-critical cryptography where a subtle error means silent interception —
so it is not written here and will not be. The socket belongs to the system
`curl`, the same shell-out Kaos uses to reach `claude` and `ollama`. Everything
above it is `std`.

**Its own browser.** Kaos never launches the one you use. Your profile holds the
cookies and live sessions for everything you are signed into; an agent driving
it is an agent authenticated as you, everywhere — and it would break the promise
that this reads only what is *public*. The browser is
an [official open-source Chromium snapshot](https://www.chromium.org/getting-involved/download-chromium/),
pinned, installed under `~/.kaos/browser`, on a profile that starts empty. It
does not require Chrome or a system Chromium installation.

**Politeness is control flow.** `robots.txt`, per-host rate limits, byte and
depth caps, honest identification, `Retry-After`, `noindex` — these are the
crawler's branches, not a paragraph the code is trusted to honour.

## The line

This renders JavaScript, because much of the public web needs it and renderers
are what search engines have always used. It does **not** defeat bot detection,
spoof fingerprints, rotate identities, solve challenges, or reach anything
behind a login or a paywall. When a site declines to serve an honest client, it
stops and says so.

There is no `ignore_robots`, no `set_user_agent`, no stealth mode, and no
configuration flag will be added to make one easy.

## Layout

```text
json.rs         JSON, because the DevTools Protocol speaks it
ws.rs           a WebSocket client: handshake, masking, continuation frames
cdp.rs          the DevTools session: id-matched calls, evaluate, navigate
browser.rs      a browser held open, and the click/type/scroll actions on it
url.rs          parse, normalise, resolve links; refuses credentials
fetch.rs        HTTP through the system curl
robots.rs       robots.txt: groups, longest-match, wildcards, Crawl-delay
politeness.rs   the gate every fetch passes — robots cache, rate limit, backoff
html.rs         markup to text, links, title, canonical, meta-robots
reader.rs       the two-tier fetch: HTTP first, browser only for empty shells
crawl.rs        breadth-first, three budgets, honest about truncation
index.rs        inverted index and BM25 with a title boost
rank.rs         PageRank over the crawled link graph
store.rs        the corpus, kept between sessions
chromium.rs     which build, and where it lives
provision.rs    fetching and unpacking it
launch.rs       starting it, and the deadline that stops it
visibility.rs   the headless/watched toggle
ask.rs          the question both frontends put before a browsing run
tools.rs        the five model-facing verbs
```

## Tests

```bash
cargo test -p kaos-browser
```

`tests/rendering.rs` runs a `std`-only HTTP server on localhost and checks all
three paths: a complete document is read over HTTP and never rendered, an empty
shell is rendered and yields text that only JavaScript could have produced, and
a reader with no browser reads thinly rather than failing. It skips itself when
no browser has been provisioned.
