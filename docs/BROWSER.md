# Reading the open web

`kaos-browser` is how an agent reads the web: robots-respecting fetches, a
crawler, a search index over what was crawled, and Kaos's own headless browser
for pages that only exist after JavaScript runs.

It is **optional and dependency-free**. `cargo tree -p kaos-browser` prints the
crate alone.

```bash
cargo build --features browser
```

---

## The one thing to understand first

**`site_search` is not a web search engine.** It searches only the pages
`crawl` has already read.

```
crawl a site  →  extract text  →  index it  →  search the index
```

If a search returns nothing, that means nothing relevant has been crawled — not
that nothing exists. The tool descriptions and the empty-corpus message both say
so outright, because a model that mistakes this for a web search reads an empty
result as "this does not exist".

### Why it is built this way

Every keyless web-search option is somebody else's index, wrapped, and the usual
free one — scraping a search engine's HTML endpoint — is against their terms.
Crawling and indexing yourself removes third-party terms from the question
entirely. What remains is `robots.txt`, and that is honoured as control flow
rather than as a promise in a README.

### What it is good at

A **bounded corpus**: a documentation set, a reference site, an organisation's
own pages. There it beats a search API outright — local, instant, free per
query, no rate limit, and better the more you crawl. It will not compete with a
general search engine on open-ended questions, and is not meant to.

---

## The rules, as code

These are the crawler's actual branches, not documentation of intent.

| rule | where |
|---|---|
| `robots.txt` fetched, parsed, obeyed — groups, longest-match, `Allow` ties, wildcards | `robots.rs` |
| one request per second per **host** (not per origin) | `politeness.rs` |
| `Crawl-delay` honoured; over 30s read as "do not crawl" | `politeness.rs` |
| `429`/`503` and `Retry-After` back off the whole host | `politeness.rs` |
| `<meta name="robots">` and `X-Robots-Tag` `noindex`/`nofollow` | `html.rs`, `fetch.rs` |
| page, depth, and per-host budgets, with truncation reported | `crawl.rs` |
| honest `User-Agent`, no credentials, no cookie jar, no `.netrc` | `fetch.rs` |

Two distinctions worth knowing, because both are easy to get wrong:

**An absent `robots.txt` is not an unreadable one.** A `404` means "no rules,
go ahead". A timeout, a `500`, or a `403` means the rules are unknown — and
unknown forbids everything. A closed door is not an invitation.

**An empty `Disallow:` allows everything.** It is the spelling for "no
restrictions". Read as a path prefix it matches every path and silently forbids
the entire site.

### The line that is not crossed

This renders JavaScript, because much of the public web needs it and renderers
are what search engines have always used. It does **not** defeat bot detection,
spoof fingerprints, rotate identities, solve challenges, or reach anything
behind a login or a paywall. When a site declines to serve an honest client, it
stops and says so.

No tool offers a way around this — there is no `ignore_robots`, no
`set_user_agent`, no stealth mode — and tests assert those names never appear
and that the `User-Agent` contains no borrowed browser string.

---

## Kaos brings its own browser

**Kaos never launches the browser you use.** Your profile holds the cookies and
live sessions for everything you are signed into; an agent driving it is an
agent authenticated as you, everywhere. It would also break the one promise this
crate makes: that it reads what is *public*.

The browser is an [official Chromium snapshot](https://www.chromium.org/getting-involved/download-chromium/),
pinned by revision for each supported platform and provisioned into
`~/.kaos/browser`, and run on a profile that starts empty every time.

```
/browser install        fetch it (about 100 MB, once)
/browser status         what the tools can currently do
/browser uninstall      drop it; pages then read over HTTP only
```

Nothing is ever downloaded as a side effect of a fetch.

### One browser, two visibility modes

Both modes use Kaos's own full Chromium through CDP and execute JavaScript.
Headless adds `--headless=new`; watched mode omits it, so the window is the
actual agent session rather than a replay or a second browser.

### macOS unpacks with `ditto`

`unzip` extracts the bytes but breaks a signed `.app` bundle's code signature,
after which macOS refuses to run it — silently. No error, no output, a process
that sits there until killed. Linux uses `unzip`; macOS uses `ditto`.

---

## Watching it work

Rendering is normally invisible. The **watch** stance opens a real window so you
can see every page as it is read.

```
/browser watch          a window opens when a page needs rendering
/browser headless       same pages, no window
```

Kaos also asks once per session, before the first live run, when a browser is
provisioned: `w` watches, `h` is headless, Enter takes your configured default.
The visual editor has the same toggle in its **web** tab.

Headless is the default because it works over ssh, in CI, and on a fan-out that
would otherwise open one window per branch.

---

## Two tiers, so Chromium stays off the hot path

A rendered fetch costs a process launch and seconds. An HTTP fetch costs a
socket. Most of what an agent reads — documentation, reference material,
articles, source forges — is real HTML.

1. fetch over HTTP and extract;
2. if the result is a near-empty page with several `<script>` tags, it is the
   shape of an unrendered application — **only then** launch the browser;
3. keep the rendered version only if it is actually better.

The detection is deliberately conservative. Being wrong toward "do not render"
costs a thin result; being wrong the other way costs seconds on every page.

---

## The live browser

Fetching reads a page. **A live browser lets a model use one** — click a link,
fill a search box, scroll a list that loads as you go, and go back.

This is a different capability from `fetch`, and the difference is whether the
browser stays put. `fetch` returns text and forgets the page; `browse_open`
leaves the browser *on* that page, so the next click happens there. That is what
makes "click the second result" mean anything.

| tool | what it does |
|---|---|
| `browse_open` | go to a page and stay on it |
| `browse_page` | read the page as it is now, after any clicking |
| `browse_click` | click by visible text (`"Downloads"`) or CSS selector |
| `browse_type` | fill a field; `submit` also sends the form |
| `browse_scroll` | scroll, for pages that load more as you go |
| `browse_back` | return to the previous page |

`browse_click` takes visible text because that is how a person describes a
click. `"next page"` beats `nav > ul > li:nth-child(3) > a`, and a model writes
the first far more reliably than the second.

### It obeys the same gate

Interaction is not a way around politeness. Every navigation passes
`robots.txt`, the per-host rate limit, and the backoff exactly as a `curl` fetch
does — a browser that could reach what `curl` was refused would make the rules
decorative.

What interaction adds is *within* a page: clicking a link the crawler would have
followed anyway, filling a search box, scrolling. None of that is a request the
site did not invite.

### One browser, opened lazily

The browser starts on the first interactive tool call and is killed when the
session ends. Unlike a detached run it is a window onto work rather than the
work itself, so leaving it resident would be a leak with nothing naming it.

A session that only fetches and searches never starts one.

### How it is driven

The Chrome DevTools Protocol, over one WebSocket — and since this crate has no
dependencies, the stack underneath is written here:

```text
json.rs   JSON, because CDP speaks it
ws.rs     a WebSocket client: handshake, masking, continuation frames
cdp.rs    the session: id-matched calls, evaluate, navigate
browser.rs  a browser held open, and the actions on it
```

There is no TLS anywhere in it. The debugging endpoint is plain HTTP on
loopback, so a `TcpStream` reaches it directly — which is exactly why this was
tractable without a crate.

Replies and events share one socket, and a reply can arrive after several
unrelated events, so every command carries an id and the session reads until it
sees that id. A client assuming the next message was its answer would work until
the first page that fired a lifecycle event at the wrong moment.

### Everything the model types is quoted

A selector or a search phrase containing `"` would otherwise close the string
literal it is placed in and the remainder would run as code — script injection
into our own page. Every value crosses into a script through JSON encoding, and
a test asserts it using a real injection payload.

### Watching it

This is where the watch toggle earns its place: with a live session there is
something to watch. `/browser watch` opens a real window and you see the model
click and type, in the actual navigation rather than a replay.

Headless and watched both use the same full Chromium process and tool path.

---

## Ranking

BM25 with a title boost, multiplied by PageRank over the crawled link graph.
BM25 says "this page is about your words"; PageRank says "the rest of the site
treats this page as important". A documentation index wants both — the tutorial
everything links to should beat the changelog entry mentioning the same term
once.

The index is persisted to `~/.kaos/browser/index.txt` and survives between
sessions, which is the whole reason a crawled corpus beats a search API: the
crawling is paid for once.

---

## The tools an agent gets

Available when built with `--features browser`, and taught in the system prompt
only then.

| tool | what it does |
|---|---|
| `fetch` | read one page as text (routed through the polite path) |
| `crawl` | read a site and add it to the searchable corpus |
| `site_search` | search the pages `crawl` has read — **not** the open web |
| `browse_open` | open a page in a live browser and stay on it |
| `browse_page` | read the page the browser is on now |
| `browse_click` | click by visible text or selector |
| `browse_type` | fill a field, optionally submitting |
| `browse_scroll` | scroll the current page |
| `browse_back` | return to the previous page |

`crawl` takes `seeds`, `scope` (`origin`, `site`, `anywhere`), `pages`, and
`depth`. Budgets are clamped, not trusted: 200 pages and depth 5 are ceilings a
model cannot raise by asking, and an unrecognised scope narrows to `origin`
rather than widening.

---

## Where you can reach it

| surface | how |
|---|---|
| **Model tools** | `fetch`, `crawl`, `site_search` |
| **Visual** | the **web** tab — read / crawl / search, install, watch toggle |
| **Terminal / TUI** | `/browser [watch\|headless\|install\|uninstall\|status]` |
| **Shell / Bash** | `kaos browser [watch\|headless\|install\|uninstall\|status]` |

Directly, without an agent:

```bash
cargo run -p kaos-browser --example read   -- https://example.com
cargo run -p kaos-browser --example search -- https://doc.rust-lang.org/book/ "ownership"
cargo run -p kaos-browser --example install
```

The installed `kaos` binary exposes the same management commands to scripts:

```bash
kaos browser install
kaos browser status
kaos browser headless
kaos browser watch
kaos browser uninstall
```

Shell commands exit non-zero when provisioning, removal, configuration, or
argument validation fails, so they can be used safely with `set -e`.

**There is no `/crawl` or web `/search` command in the terminal.** From the
terminal the corpus tools are reachable only by an agent calling them; `/browser`
manages the browser itself. The visual **web** tab is the only place with direct
buttons.

Note also that **`/search` in the terminal is the sigil-library search**, which
predates this and is unrelated.

---

## Settings

```text
KAOS_BROWSER_VISIBLE   open a window when rendering (false)
KAOS_BROWSER_BINARY    an already-provisioned browser to use instead
```

`KAOS_BROWSER_BINARY` is for a host that has placed an automation build
somewhere itself. It is not a way to point Kaos at your everyday Chrome; see
above for why that would be a bad idea.

---

## Transport

`std` has no TLS, and hand-writing TLS 1.3 is security-critical cryptography
where a subtle error means silent interception. So the socket belongs to the
system `curl` — the same shell-out Kaos already uses to reach `claude` and
`ollama`, and exactly what the no-default-features build calls itself:
shell-out backends only. Everything above the socket is `std`.
