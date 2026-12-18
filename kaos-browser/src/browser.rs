//! A browser that stays open, and the actions a model takes in it.
//!
//! [`crate::launch`] starts a browser, dumps one page, and kills it. That is
//! the right shape for a fetch and the wrong one for a session: every click
//! would be a fresh process with no history and nothing on screen to click.
//!
//! This holds one browser open and drives it over [`crate::cdp`]. A sequence of
//! actions is then a sequence *on one page*, which is what makes "click the
//! second result" mean anything at all.
//!
//! # It obeys the same gate
//!
//! Interaction is not a way around politeness. Every navigation passes
//! [`crate::politeness`] exactly as a fetch does — `robots.txt`, the per-host
//! rate limit, the backoff — because a browser that could reach what `curl` was
//! refused would make the rules decorative.
//!
//! What interaction does add is *within* a page: clicking a link the crawler
//! would have followed anyway, filling a search box, scrolling to load more.
//! None of that is a request the site did not invite.
//!
//! # Watched or not
//!
//! The same full Chromium session either way — see [`crate::visibility`]. The
//! only launch difference is whether `--headless=new` is present.

use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::cdp::{js_string, Session};
use crate::html;
use crate::json::Json;
use crate::politeness::{Decision, Politeness};
use crate::url::Url;
use crate::visibility::Visibility;

/// How long to wait for the browser to open its debugging port.
const STARTUP: Duration = Duration::from_secs(20);

/// How long a page is given to settle after a navigation.
const SETTLE: Duration = Duration::from_secs(15);

/// A browser process, its debugger, and the rules it browses under.
#[derive(Debug)]
pub struct Browser {
    child: Child,
    session: Session,
    gate: Politeness,
    visibility: Visibility,
    /// Where it has been, most recent last. `back` walks this.
    history: Vec<String>,
}

impl Browser {
    /// Start a browser and connect to its first page.
    ///
    /// # Errors
    ///
    /// When no browser is provisioned, it cannot be started, or it never opens
    /// its debugging port.
    pub fn open(visibility: Visibility) -> Result<Self, String> {
        let binary = crate::chromium::found(crate::chromium::Build::Full, crate::CHROMIUM_VERSION)
            .ok_or_else(|| {
                "no browser is provisioned \u{2014} /browser install fetches one".to_string()
            })?;

        // Port 0 asks the operating system for a free one, which it then writes
        // into the profile. Picking a number ourselves would collide with a
        // second Kaos on the same machine.
        let profile = std::env::temp_dir().join(format!(
            "kaos-browser-session-{}-{}",
            std::process::id(),
            crate::processes_now()
        ));
        let _ = std::fs::create_dir_all(&profile);

        let mut command = Command::new(&binary);
        command
            .args(visibility.flags())
            .arg("--remote-debugging-port=0")
            .arg(format!("--user-data-dir={}", profile.display()))
            .args(crate::launch::QUIET)
            .arg("--disable-gpu")
            // A blank first page, so nothing is fetched before the gate has
            // been consulted about anything.
            .arg("about:blank")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }

        let child = command
            .spawn()
            .map_err(|error| format!("could not start the browser: {error}"))?;

        let port = read_port(&profile, STARTUP).inspect_err(|_| {
            // Nothing useful can be done with a browser that never opened its
            // port, and leaving it running would leak a process per attempt.
            crate::launch::stop(child.id());
        })?;
        let websocket = page_websocket(port).inspect_err(|_| {
            crate::launch::stop(child.id());
        })?;
        let session = Session::connect(&websocket).inspect_err(|_| {
            crate::launch::stop(child.id());
        })?;

        Ok(Self {
            child,
            session,
            gate: Politeness::new(),
            visibility,
            history: Vec::new(),
        })
    }

    /// Whether a window is open.
    #[must_use]
    pub const fn visibility(&self) -> Visibility {
        self.visibility
    }

    /// Go to a URL, if the rules allow it.
    ///
    /// # Errors
    ///
    /// When the gate refuses, or the page will not load.
    pub fn go(&mut self, raw: &str) -> Result<String, String> {
        let url = Url::parse(raw).ok_or_else(|| format!("`{raw}` is not a fetchable URL"))?;
        self.allow(&url)?;
        self.session.navigate(&url.to_string(), SETTLE)?;
        self.history.push(url.to_string());
        self.describe()
    }

    /// Ask the gate about a URL, reading `robots.txt` first if need be.
    ///
    /// The browser is held to exactly the rules `curl` is. Reading the rules
    /// themselves goes over HTTP rather than through the browser: it is not a
    /// page, and rendering it would be slower and no more correct.
    fn allow(&mut self, url: &Url) -> Result<(), String> {
        if !self.gate.knows(url) {
            match crate::fetch::Request::get(url.robots()).send() {
                Ok(response) => self.gate.learn(url, response.status, &response.body),
                Err(_) => self.gate.learn_unreachable(url),
            }
        }
        match self.gate.wait_and_recheck(url) {
            Decision::Go => {
                self.gate.record(url);
                Ok(())
            }
            Decision::Wait(gap) => Err(format!(
                "{url}: the host asked us to wait {}s",
                gap.as_secs().max(1)
            )),
            Decision::Refused(why) => Err(why),
        }
    }

    /// Where the browser currently is.
    ///
    /// # Errors
    ///
    /// When the page cannot be questioned.
    pub fn location(&mut self) -> Result<String, String> {
        Ok(self.session.eval("location.href")?.to_text())
    }

    /// The current page, as text an agent can read.
    ///
    /// # Errors
    ///
    /// When the page cannot be read.
    pub fn read(&mut self) -> Result<String, String> {
        let source = self.session.eval("document.documentElement.outerHTML")?;
        let here = self.location()?;
        let base = Url::parse(&here)
            .unwrap_or_else(|| Url::parse("http://localhost/").expect("a valid fallback base"));
        let page = html::parse(&source.to_text(), &base);
        let mut out = String::new();
        if !page.title.is_empty() {
            out.push_str(&page.title);
            out.push('\n');
        }
        out.push_str(&here);
        out.push_str("\n\n");
        out.push_str(&page.text);
        Ok(out)
    }

    /// A one-line description of where we are, for an action's answer.
    fn describe(&mut self) -> Result<String, String> {
        let title = self.session.eval("document.title")?.to_text();
        let here = self.location()?;
        let words = self
            .session
            .eval("document.body ? document.body.innerText.split(/\\s+/).length : 0")?
            .as_i64()
            .unwrap_or(0);
        Ok(format!("{title}\n{here}\n{words} word(s) on the page"))
    }

    /// Click the first element matching a CSS selector.
    ///
    /// # Errors
    ///
    /// When nothing matches, or the click cannot be performed.
    pub fn click(&mut self, selector: &str) -> Result<String, String> {
        let script = format!(
            "(() => {{ const el = document.querySelector({});
               if (!el) return 'NOTFOUND';
               el.scrollIntoView({{block:'center'}});
               el.click();
               return 'OK'; }})()",
            js_string(selector)
        );
        self.act(&script, &format!("nothing matches `{selector}`"))
    }

    /// Click the first link or button whose visible text contains `phrase`.
    ///
    /// The way a person describes a click, and the way a model will want to:
    /// "the Downloads link", not `nav > ul > li:nth-child(3) > a`.
    ///
    /// # Errors
    ///
    /// When no element carries that text.
    pub fn click_text(&mut self, phrase: &str) -> Result<String, String> {
        let script = format!(
            "(() => {{ const want = {}.toLowerCase();
               const els = [...document.querySelectorAll('a,button,[role=button],input[type=submit]')];
               const hit = els.find(e => ((e.innerText || e.value || '').toLowerCase().includes(want)));
               if (!hit) return 'NOTFOUND';
               hit.scrollIntoView({{block:'center'}});
               hit.click();
               return 'OK'; }})()",
            js_string(phrase)
        );
        self.act(&script, &format!("nothing clickable says `{phrase}`"))
    }

    /// Type into the first element matching a selector.
    ///
    /// # Errors
    ///
    /// When nothing matches.
    pub fn type_into(&mut self, selector: &str, text: &str) -> Result<String, String> {
        let script = format!(
            "(() => {{ const el = document.querySelector({});
               if (!el) return 'NOTFOUND';
               el.focus();
               el.value = {};
               // Frameworks listen for these rather than reading `value`, so a
               // field filled without them looks empty to the page.
               el.dispatchEvent(new Event('input', {{bubbles:true}}));
               el.dispatchEvent(new Event('change', {{bubbles:true}}));
               return 'OK'; }})()",
            js_string(selector),
            js_string(text)
        );
        self.act(&script, &format!("nothing matches `{selector}`"))
    }

    /// Submit the form containing a selector, or the first form on the page.
    ///
    /// # Errors
    ///
    /// When there is no form to submit.
    pub fn submit(&mut self, selector: &str) -> Result<String, String> {
        let script = format!(
            "(() => {{ const el = document.querySelector({});
               const form = el ? el.closest('form') : document.querySelector('form');
               if (!form) return 'NOTFOUND';
               form.submit();
               return 'OK'; }})()",
            js_string(selector)
        );
        self.act(&script, "there is no form here to submit")
    }

    /// Scroll the page.
    ///
    /// # Errors
    ///
    /// When the page cannot be scripted.
    pub fn scroll(&mut self, amount: i64) -> Result<String, String> {
        self.session
            .eval(&format!("window.scrollBy(0, {amount}); 'OK'"))?;
        self.after_action()
    }

    /// Go back.
    ///
    /// # Errors
    ///
    /// When there is nowhere to go back to.
    pub fn back(&mut self) -> Result<String, String> {
        if self.history.len() < 2 {
            return Err("there is nowhere to go back to".to_string());
        }
        self.history.pop();
        let previous = self.history.last().cloned().unwrap_or_default();
        self.session.navigate(&previous, SETTLE)?;
        self.describe()
    }

    /// Every link on the current page, resolved.
    ///
    /// # Errors
    ///
    /// When the page cannot be read.
    pub fn links(&mut self, limit: usize) -> Result<Vec<(String, String)>, String> {
        let value = self.session.eval(
            "[...document.querySelectorAll('a[href]')].map(a => [a.innerText.trim().slice(0,80), a.href])",
        )?;
        let mut out = Vec::new();
        for item in value.as_array().unwrap_or_default() {
            let pair = item.as_array().unwrap_or_default();
            let text = pair.first().map(Json::to_text).unwrap_or_default();
            let href = pair.get(1).map(Json::to_text).unwrap_or_default();
            if href.starts_with("http") {
                out.push((text, href));
            }
            if out.len() >= limit {
                break;
            }
        }
        Ok(out)
    }

    /// Run one action script and report where it left us.
    fn act(&mut self, script: &str, not_found: &str) -> Result<String, String> {
        let outcome = self.session.eval(script)?;
        if outcome.to_text() == "NOTFOUND" {
            return Err(not_found.to_string());
        }
        self.after_action()
    }

    /// After a click or a scroll the page may have moved, loaded, or done
    /// neither. Wait briefly, then say where we are.
    fn after_action(&mut self) -> Result<String, String> {
        self.session.wait_for_load(SETTLE);
        let here = self.location()?;
        // A click can navigate. Record it, so `back` knows.
        if self.history.last().map(String::as_str) != Some(here.as_str()) {
            self.history.push(here);
        }
        self.describe()
    }
}

impl Drop for Browser {
    /// A held-open browser must not outlive the session that opened it.
    ///
    /// Unlike a detached run, this one is nobody's work — it is a window onto
    /// work — so leaving it running would be a leak with no record anywhere
    /// naming it.
    fn drop(&mut self) {
        crate::launch::stop(self.child.id());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Read the debugging port the browser wrote into its profile.
///
/// It is asked for port 0 and writes back whichever it got. Polling for the
/// file is the documented way to learn it, and is what avoids two Kaos
/// instances fighting over a hard-coded number.
fn read_port(profile: &std::path::Path, budget: Duration) -> Result<u16, String> {
    let path = profile.join("DevToolsActivePort");
    let deadline = Instant::now() + budget;
    while Instant::now() < deadline {
        if let Ok(text) = std::fs::read_to_string(&path) {
            if let Some(first) = text.lines().next() {
                if let Ok(port) = first.trim().parse::<u16>() {
                    return Ok(port);
                }
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err("the browser never opened its debugging port".to_string())
}

/// Ask the browser for a page to attach to.
fn page_websocket(port: u16) -> Result<String, String> {
    // Plain HTTP on loopback — no TLS, so `curl` is not needed either, but it
    // is already here and handles the details.
    let response = crate::fetch::Request::get(
        Url::parse(&format!("http://127.0.0.1:{port}/json/list"))
            .ok_or("could not build the debugger URL")?,
    )
    .send()
    .map_err(|error| format!("could not ask the browser for its pages: {error}"))?;

    let listing = Json::parse(&response.body)
        .map_err(|error| format!("the browser's page list was unreadable: {error}"))?;
    listing
        .as_array()
        .unwrap_or_default()
        .iter()
        .find(|entry| entry.get("type").and_then(Json::as_str) == Some("page"))
        .and_then(|entry| entry.get("webSocketDebuggerUrl"))
        .and_then(Json::as_str)
        .map(ToString::to_string)
        .ok_or_else(|| "the browser reported no page to attach to".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Everything a model types crosses into a script through `js_string`. If
    /// any action built a script by plain formatting, a quotation mark in a
    /// selector would end the literal and the rest would run as code.
    #[test]
    fn every_action_quotes_what_the_model_supplied() {
        let hostile = r#"a"); fetch("http://evil/"); ("#;
        let quoted = js_string(hostile);
        assert!(Json::parse(&quoted).is_ok());
        assert_eq!(Json::parse(&quoted).unwrap().as_str(), Some(hostile));
    }

    /// A browser cannot be opened without one provisioned, and the error says
    /// how to get one rather than naming a missing file.
    #[test]
    fn opening_without_a_browser_explains_how_to_get_one() {
        if crate::ready() {
            return; // A browser is installed here; nothing to assert.
        }
        let error = Browser::open(Visibility::Headless).expect_err("should refuse");
        assert!(error.contains("/browser install"), "{error}");
    }

    /// The port file is how the port is learned; a missing one is a timeout
    /// with a reason, not a hang.
    #[test]
    fn a_browser_that_never_opens_its_port_times_out() {
        let error = read_port(
            std::path::Path::new("/tmp/kaos-no-such-profile"),
            Duration::from_millis(200),
        )
        .expect_err("should time out");
        assert!(error.contains("never opened its debugging port"), "{error}");
    }
}
