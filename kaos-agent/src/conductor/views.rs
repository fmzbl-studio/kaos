//! Show new observations first, then fold older ones in stable batches.
//! Explicitly mark partial excerpts and byte-identical spans. The journal
//! keeps every original, including the bytes behind each recall offset.
use super::Tool;
use std::borrow::Cow;
use std::collections::HashMap;

const MIN_SPAN: usize = 512;
const MAX_ANCHORS: usize = 8192;

#[derive(Default)]
pub(super) struct PromptViews {
    replacements: Vec<(usize, String)>,
    pending: Vec<usize>,
    pending_bytes: usize,
    fold_at: usize,
    focus: String,
    folded: usize,
    batch: Vec<(usize, usize, usize)>,
    // A prefix can still identify logs of short lines or repeated rows
    // that produce no useful per-line anchors.
    prefixes: HashMap<u64, (usize, usize)>,
    // A hash only locates a candidate. Byte comparison decides equality.
    anchors: HashMap<u64, (usize, usize)>,
}

/// Rebis selects whole lines around matches. Restrict its input vocabulary
/// to rare task terms so a common service name cannot exhaust the excerpt.
fn rare_terms(original: &str, task: &str) -> String {
    let words = |c: char| !c.is_alphanumeric() && c != '_';
    let mut terms: HashMap<_, _> = task
        .split(words)
        .filter(|word| word.len() >= 4)
        .map(|word| (word.to_ascii_lowercase(), (0usize, "")))
        .collect();
    let Some(longest) = terms.keys().map(String::len).max() else {
        return String::new();
    };
    let mut lower = String::with_capacity(longest);
    for word in original
        .split(words)
        .filter(|word| (4..=longest).contains(&word.len()))
    {
        lower.clear();
        lower.push_str(word);
        lower.make_ascii_lowercase();
        if let Some((count, spelling)) = terms.get_mut(&lower) {
            *count += 1;
            *spelling = word;
        }
    }
    let mut hits: Vec<_> = terms
        .into_values()
        .filter(|(count, _)| *count > 0)
        .collect();
    hits.sort_unstable();
    let Some(&(least, _)) = hits.first() else {
        return String::new();
    };
    hits.into_iter()
        .take_while(|(count, _)| *count == least)
        .take(4)
        .map(|(_, word)| word)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Borrow ordinary logs. Allocate only when a line must be shortened or
/// the final newline is missing. Require two ordinary lines so a single
/// minified payload is never reduced to just an exit status.
fn foldable_text(original: &str) -> Option<Cow<'_, str>> {
    let mut out = String::new();
    let mut copied = 0;
    let mut offset = 0;
    let mut ordinary = 0;
    for line in original.split_inclusive('\n') {
        let content = line.strip_suffix('\n').unwrap_or(line);
        if content.len() <= 280 {
            if !content.trim().is_empty() {
                ordinary += 1;
            }
        } else {
            let mut cut = 280;
            while !content.is_char_boundary(cut) {
                cut -= 1;
            }
            out.push_str(&original[copied..offset + cut]);
            out.push_str("…\n");
            copied = offset + line.len();
        }
        offset += line.len();
    }
    if ordinary < 2 {
        return None;
    }
    if copied == 0 && original.ends_with('\n') {
        return Some(Cow::Borrowed(original));
    }
    out.push_str(&original[copied..]);
    if !out.ends_with('\n') {
        out.push('\n');
    }
    Some(Cow::Owned(out))
}

fn prefix_key(body: &str) -> Option<u64> {
    if body.len() < MIN_SPAN {
        return None;
    }
    let mut end = MIN_SPAN;
    while !body.is_char_boundary(end) {
        end -= 1;
    }
    Some(kaos_pact::rng::hash_str(&body[..end]))
}

impl PromptViews {
    pub(super) fn for_task(task: &str, budget: usize) -> Self {
        let mut views = Self::default();
        if budget >= 32 * 1024 && !kaos_core::config::enabled("KAOS_AGENT_NO_FOLD") {
            views.fold_at = (budget / 4).clamp(16 * 1024, 32 * 1024);
            views.focus(task);
        }
        views
    }

    pub(super) fn focus(&mut self, request: &str) {
        // Host prompts may contain an entire conversation before the request.
        let at = request.len().saturating_sub(512);
        let start = (at..=request.len())
            .find(|&i| request.is_char_boundary(i))
            .unwrap_or(0);
        self.focus = request[start..].to_owned();
    }

    /// Only run after the model has responded to the previous batch. A
    /// moving per-call window would invalidate the provider's prefix cache.
    /// Fold a batch once, leaving earlier folds byte-stable until eviction.
    pub(super) fn fold<'a>(&mut self, prior: impl Fn(usize) -> &'a str) {
        if self.pending.len() < 4 || self.pending_bytes < self.fold_at {
            return;
        }
        self.anchors.clear();
        self.prefixes.clear();
        self.pending_bytes = 0;
        for index in std::mem::take(&mut self.pending) {
            let original = prior(index);
            // A payload that is almost one long line (for example a minified
            // JSON response) cannot be represented by the line selector. Real
            // worker traces mix plenty of ordinary lines with a few long
            // command/diagnostic lines, so truncate only those long lines and
            // fold the rest instead of skipping the whole result.
            let Some(foldable) = foldable_text(original) else {
                continue;
            };
            let focus = rare_terms(&foldable, &self.focus);
            let excerpt = rebis_lang::memory::evidence::excerpt(&foldable, 352, &focus);
            // A minified payload may have no lines that fit. Keep the
            // original rather than replacing it with just an omission marker.
            if excerpt.trim().is_empty() || excerpt.trim() == "[... omitted; recall original ...]" {
                continue;
            }
            let view = format!(
                "[Partial · recall query=evidence:E{}]\n{excerpt}",
                index + 1
            );
            if view.len() < original.len() {
                self.replace(index, original, view);
                self.folded += 1;
            }
        }
    }

    fn replace(&mut self, index: usize, original: &str, view: String) {
        if view.len() < original.len() {
            self.batch.push((index + 1, original.len(), view.len()));
            self.replacements.push((index, view));
        }
    }

    // This receipt goes only to the progress stream, never back to the model.
    pub(super) fn receipt(&mut self) -> Option<String> {
        if self.batch.is_empty() {
            return None;
        }
        let before: usize = self.batch.iter().map(|x| x.1).sum();
        let after: usize = self.batch.iter().map(|x| x.2).sum();
        let ids = self
            .batch
            .drain(..)
            .map(|(id, _, _)| format!("E{id}"))
            .collect::<Vec<_>>()
            .join(", ");
        let folded = std::mem::take(&mut self.folded);
        let detail = if folded > 0 {
            format!(" · Rebis folded {folded} older results locally")
        } else {
            String::new()
        };
        let percent = (before - after).saturating_mul(100) / before;
        Some(format!(
            "Context · {percent}% smaller · {before} → {after} bytes · recall {ids}{detail}"
        ))
    }

    pub(super) fn record<'a>(
        &mut self,
        index: usize,
        tool: &Tool,
        output: &str,
        prior: impl Fn(usize) -> &'a str,
    ) {
        if output.len() < MIN_SPAN || !matches!(tool, Tool::ReadFile { .. } | Tool::Bash { .. }) {
            return;
        }
        // Keep the text protocol's action label and the shell exit status.
        let body = if output.starts_with("<act:") {
            output.split_once('\n').map_or(output, |(_, body)| body)
        } else {
            output
        };
        let body = if body.starts_with(super::MEMORY_REPLAY) {
            body.split_once('\n').map_or(body, |(_, body)| body)
        } else {
            body
        };
        let body = if matches!(tool, Tool::Bash { .. }) {
            if let Some(excerpt) =
                crate::working_evidence::compact_failed_command(output, index + 1)
            {
                self.replace(index, output, excerpt);
                return;
            }
            let Some(body) = body.strip_prefix("exit 0\n") else {
                return;
            };
            body
        } else {
            body
        };
        let start = output.len() - body.len();
        // Keep explicit file reads whole. They may anchor later shell windows.
        if matches!(tool, Tool::Bash { .. }) {
            if let Some(view) = passing_tests(output, start, index + 1)
                .or_else(|| self.overlap(output, start, index + 1, prior))
                .or_else(|| repeated_log(output, start, index + 1))
            {
                self.replace(index, output, view);
                return;
            }
        }
        // Recalled evidence, changes, errors and user instructions never
        // enter this queue. Only complete reads or successful shell results.
        if self.fold_at > 0 && body.len() >= 2048 && !body.starts_with("error:") {
            self.pending.push(index);
            self.pending_bytes = self.pending_bytes.saturating_add(body.len());
        }
        // Only unabridged originals become anchors. No chains of references.
        if let Some(key) = prefix_key(body) {
            if self.prefixes.len() == MAX_ANCHORS {
                self.prefixes.clear();
            }
            self.prefixes.insert(key, (index, start));
        }
        let mut offset = start;
        for line in body.split_inclusive('\n') {
            if line.len() >= 12 {
                if self.anchors.len() == MAX_ANCHORS {
                    self.anchors.clear();
                }
                self.anchors
                    .insert(kaos_pact::rng::hash_str(line), (index, offset));
            }
            offset += line.len();
        }
    }

    fn overlap<'a>(
        &self,
        output: &str,
        start: usize,
        id: usize,
        prior: impl Fn(usize) -> &'a str,
    ) -> Option<String> {
        if self.anchors.is_empty() && self.prefixes.is_empty() {
            return None;
        }
        let mut view = String::new();
        let mut copied = 0;
        let mut at = start;
        while output.len() - at >= MIN_SPAN {
            let rest = &output[at..];
            let line = rest.split_inclusive('\n').next()?;
            let prefix = (at == start)
                .then(|| prefix_key(rest))
                .flatten()
                .and_then(|key| self.prefixes.get(&key));
            let candidate = prefix.or_else(|| {
                (line.len() >= 12)
                    .then(|| self.anchors.get(&kaos_pact::rng::hash_str(line)))
                    .flatten()
            });
            if let Some(&(row, offset)) = candidate {
                let old = &prior(row)[offset..];
                // Equality is checked over complete lines including whitespace.
                let mut length = 0;
                for (a, b) in rest.split_inclusive('\n').zip(old.split_inclusive('\n')) {
                    if a != b {
                        break;
                    }
                    length += a.len();
                }
                if length >= MIN_SPAN {
                    view.push_str(&output[copied..at]);
                    view.push_str(&format!(
                        "[{length} bytes match E{}:{offset}; recall query=evidence:E{id}:{at}]\n",
                        row + 1
                    ));
                    at += length;
                    copied = at;
                    continue;
                }
            }
            at += line.len();
        }
        if copied == 0 {
            return None;
        }
        view.push_str(&output[copied..]);
        Some(view)
    }

    pub(super) fn render<T, R>(
        &mut self,
        history: &mut [T],
        content: fn(&mut T) -> &mut String,
        render: impl FnOnce(&[T]) -> R,
    ) -> R {
        let mut swap = |rows: &mut [T]| {
            for (index, excerpt) in &mut self.replacements {
                std::mem::swap(content(&mut rows[*index]), excerpt);
            }
        };
        swap(history);
        let rendered = render(history);
        swap(history);
        rendered
    }
}

// The Rebis evidence library encodes consecutive identical log lines
// with repeat counts. Never apply it to arbitrary successful shell reads.
fn repeated_log(output: &str, start: usize, id: usize) -> Option<String> {
    let body = &output[start..];
    let mut lines = body.split_inclusive('\n').peekable();
    let mut at = start;
    let mut copied = 0;
    let mut view = String::new();
    while let Some(line) = lines.next() {
        let begin = at;
        at += line.len();
        if !["INFO ", "WARN ", "DEBUG ", "warning: ", "error: "]
            .iter()
            .any(|prefix| line.starts_with(prefix))
        {
            continue;
        }
        while lines.next_if_eq(&line).is_some() {
            at += line.len();
        }
        if at - begin < 3 * line.len() {
            continue;
        }
        if copied == 0 {
            view.push_str(&output[..start]);
            view.push_str(&format!(
                "[Repeated lines counted; recall query=evidence:E{id}]\n"
            ));
            copied = start;
        }
        view.push_str(&output[copied..begin]);
        view.push_str(&rebis_lang::memory::evidence::deduplicate_lines(
            &output[begin..at],
        ));
        copied = at;
    }
    if copied == 0 {
        return None;
    }
    view.push_str(&output[copied..]);
    (view.len() + 256 <= output.len()).then_some(view)
}

// Only collapse runs of successful Rust test records with a suite summary.
// Leave failures, warnings, ignored tests, summaries and all other lines intact.
fn passing_tests(output: &str, start: usize, id: usize) -> Option<String> {
    let body = &output[start..];
    if !body.contains("test result: ok.") || !body.contains(" ... ok\n") {
        return None;
    }
    let mut view = String::new();
    let mut lines = body.split_inclusive('\n').peekable();
    let mut at = start;
    let mut copied = 0;
    let passed = |line: &str| line.starts_with("test ") && line.ends_with(" ... ok\n");
    while let Some(line) = lines.next() {
        let begin = at;
        at += line.len();
        if !passed(line) {
            continue;
        }
        let mut count = 1;
        while let Some(next) = lines.next_if(|line| passed(line)) {
            count += 1;
            at += next.len();
        }
        if count >= 10 && at - begin >= MIN_SPAN {
            view.push_str(&output[copied..begin]);
            view.push_str(&format!(
                "[{count} passing tests; names via recall query=evidence:E{id}:{begin}]\n"
            ));
            copied = at;
        }
    }
    if copied == 0 {
        return None;
    }
    view.push_str(&output[copied..]);
    Some(view)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn shell() -> Tool {
        Tool::Bash {
            cmd: "cargo test".into(),
            timeout_s: None,
        }
    }
    #[test]
    fn repeated_short_rows_preserve_the_changed_tail_and_recall_offset() {
        let shared = "42\n".repeat(1024);
        let original = format!("exit 0\n{shared}old\n");
        let next = format!("exit 0\n{shared}new\n");
        let mut views = PromptViews::default();
        views.record(0, &shell(), &original, |_| unreachable!());
        views.record(1, &shell(), &next, |_| &original);
        let shown = &views.replacements[0].1;
        assert_eq!(
            shown,
            "exit 0\n[3072 bytes match E1:7; recall query=evidence:E2:7]\nnew\n"
        );
        // A matching 512-byte prefix alone cannot justify dropping a line.
        let shared = "é".repeat(400);
        let a = format!("exit 0\n{shared}A\n");
        let b = format!("exit 0\n{shared}B\n");
        views.record(2, &shell(), &a, |_| &original);
        views.record(3, &shell(), &b, |_| &a);
        assert_eq!(views.replacements.len(), 1);
    }

    #[test]
    fn ordinary_logs_are_borrowed_and_utf8_cuts_preserve_line_boundaries() {
        assert!(matches!(
            foldable_text("one\ntwo\n"),
            Some(Cow::Borrowed(_))
        ));
        let long = "x".repeat(279);
        let original = format!("one\n{long}é!\ntwo\n{long}é!");
        assert_eq!(
            foldable_text(&original).unwrap(),
            format!("one\n{long}…\ntwo\n{long}…\n")
        );
    }

    #[test]
    fn diagnostic_render_reuses_buffers_and_restores_exact_evidence() {
        let mut rows = vec![
            "unrelated".repeat(100_000),
            format!("exit 1\n{}", "bad line\n".repeat(5000)),
        ];
        let original = rows[1].clone();
        let untouched = rows[0].as_ptr();
        let mut diagnostics = PromptViews::default();
        diagnostics.record(1, &shell(), &rows[1], |i| &rows[i]);
        let excerpt = diagnostics.replacements[0].1.as_ptr();
        for _ in 0..3 {
            diagnostics.render(
                &mut rows,
                |text| text,
                |view| {
                    assert_eq!(view[0].as_ptr(), untouched);
                    assert_eq!(view[1].as_ptr(), excerpt);
                    assert!(view[1].contains("evidence:E2"));
                },
            );
            assert_eq!(rows[1], original);
        }
    }

    #[test]
    fn overlapping_windows_keep_changed_lines_and_exact_offsets() {
        let source: String = (0..150).map(|n| format!("    name_{n} = 'é'\n")).collect();
        let previous = format!("exit 0\n{source}");
        let next = format!(
            "exit 0\n{}",
            source
                .split_once("name_8 = 'é'\n")
                .unwrap()
                .1
                .replace("    name_80", "  name_80")
        );
        let mut views = PromptViews::default();
        views.record(2, &shell(), &previous, |_| unreachable!());
        views.record(4, &shell(), &next, |i| {
            assert_eq!(i, 2);
            &previous
        });
        let view = &views.replacements[0].1;
        assert!(view.contains("  name_80 = 'é'\n"));
        assert_eq!(view.matches("match E3:").count(), 2);
        assert!(view.len() < next.len() / 5);
        for marker in view.lines().filter(|l| l.starts_with('[')) {
            let words: Vec<_> = marker.trim_matches(['[', ']']).split_whitespace().collect();
            let length: usize = words[0].parse().unwrap();
            let old: usize = words[3]
                .trim_end_matches(';')
                .strip_prefix("E3:")
                .unwrap()
                .parse()
                .unwrap();
            let new: usize = words[5]
                .strip_prefix("query=evidence:E5:")
                .unwrap()
                .parse()
                .unwrap();
            assert_eq!(&previous[old..old + length], &next[new..new + length]);
        }
        // An explicit read of the same file should still show every byte.
        views.record(
            6,
            &Tool::ReadFile {
                path: "file".into(),
            },
            &next,
            |_| unreachable!(),
        );
        assert_eq!(views.replacements.len(), 1);
    }

    #[test]
    fn compressed_shell_result_remains_exactly_recallable() {
        let raw = format!(
            "exit 0\n{}",
            (0..100)
                .map(|n| format!("source line {n}\n"))
                .collect::<String>()
        );
        let repeated = format!("(from memory m:abc)\n{raw}extra detail\n");
        let action = r#"<act tool="bash"><arg name="cmd">cat file</arg></act>"#;
        let mut rows = vec![(action.into(), raw), (action.into(), repeated.clone())];
        let mut views = PromptViews::default();
        views.record(0, &shell(), &rows[0].1, |_| unreachable!());
        views.record(1, &shell(), &rows[1].1, |i| &rows[i].1);
        let view = views.render(&mut rows, |r| &mut r.1, |r| r[1].1.clone());
        assert!(view.starts_with("(from memory m:abc)\nexit 0\n["));
        assert!(view.ends_with("extra detail\n"));
        let query = view
            .split_once("query=")
            .unwrap()
            .1
            .split(']')
            .next()
            .unwrap();
        let store = crate::working_evidence::transcript_store(&rows);
        let recalled = crate::working_evidence::recall(&store, rows.len(), query, 8192).unwrap();
        assert!(recalled.ends_with(repeated.split_once("exit 0\n").unwrap().1));
    }

    #[test]
    fn passing_test_runs_leave_mixed_diagnostics_and_summary_intact() {
        let passes: String = (0..100)
            .map(|n| format!("test agent::case_{n} ... ok\n"))
            .collect();
        let raw = format!("<act:bash>\nexit 0\nrunning 202 tests\n{passes}warning: slow\ntest skipped ... ignored\ntest bad ... FAILED\n{passes}test result: ok. 200 passed\n");
        let mut views = PromptViews::default();
        views.record(0, &shell(), &raw, |_| unreachable!());
        let shown = &views.replacements[0].1;
        assert!(shown.starts_with("<act:bash>\nexit 0\nrunning 202 tests\n"));
        assert_eq!(shown.matches("100 passing tests").count(), 2);
        assert!(shown.contains("warning: slow\ntest skipped ... ignored\ntest bad ... FAILED"));
        assert!(shown.ends_with("test result: ok. 200 passed\n"));
        assert!(shown.contains("recall query=evidence:E1:"));
        assert!(passing_tests(&passes, 0, 1).is_none());
    }

    #[test]
    fn rebis_counts_repeated_logs_without_rewriting_source_or_hiding_unique_events() {
        let body = format!(
            "exit 0\n{}INFO finished\n",
            "WARN reconnecting\n".repeat(200)
        );
        let mut views = PromptViews::default();
        views.record(2, &shell(), &body, |_| unreachable!());
        let shown = &views.replacements[0].1;
        assert!(shown.contains("199 more times"));
        assert!(shown.ends_with("INFO finished\n"));
        let receipt = views.receipt().unwrap();
        assert!(receipt.contains("recall E3"));
        assert!(crate::progress::reduction_percent(&receipt).unwrap() > 90);
        assert!(views.receipt().is_none());
        let source = "let x = 3;\n".repeat(200);
        assert!(repeated_log(&source, 0, 3).is_none());
    }

    #[test]
    fn older_results_fold_once_and_keep_rare_facts_and_originals() {
        let mut views = PromptViews {
            fold_at: 16 * 1024,
            ..Default::default()
        };
        views.focus("find atlas_retry_limit in service reports");
        let mut history = Vec::<String>::new();
        for n in 0..8 {
            views.fold(|i| &history[i]);
            let mut raw = String::from("exit 0\n");
            for line in 0..130 {
                raw.push_str(&format!(
                    "service-{n} worker-{line} completed a unique job\n"
                ));
                if line == 62 {
                    raw.push_str(&format!("atlas_retry_limit = {n}\n"));
                }
            }
            views.record(n, &shell(), &raw, |i| &history[i]);
            history.push(raw.clone());
            views.render(
                &mut history,
                |s| s,
                |rows| {
                    assert_eq!(rows.last().unwrap(), &raw);
                    if n >= 4 {
                        assert!(rows[0].contains("atlas_retry_limit = 0"));
                        assert!(rows[0].contains("query=evidence:E1"));
                        assert!(rows[0].len() < 512);
                    }
                },
            );
        }
        let first = views.replacements[0].1.clone();
        assert!(views.receipt().unwrap().contains("Rebis folded 4"));
        views.fold(|i| &history[i]);
        assert_eq!(views.replacements[0].1, first);
        assert_eq!(views.replacements.len(), 8);
        assert!(history.iter().all(|r| r.contains("worker-118")));
        assert!(views.receipt().unwrap().contains("Rebis folded 4"));
    }

    #[test]
    fn mixed_short_and_long_lines_fold_around_the_long_line_and_keep_facts() {
        let mut views = PromptViews {
            fold_at: 16 * 1024,
            ..Default::default()
        };
        views.focus("find atlas_retry_limit");
        let mut history = Vec::<String>::new();
        for n in 0..5 {
            let mut raw = String::from("exit 0\n");
            for line in 0..120 {
                if line == 60 {
                    raw.push_str(&format!("atlas_retry_limit = {n}\n"));
                } else {
                    raw.push_str(&format!("worker-{n} line {line} completed job\n"));
                }
            }
            raw.push_str(&"x".repeat(5000));
            raw.push('\n');
            views.fold(|i| &history[i]);
            views.record(
                n,
                &Tool::ReadFile {
                    path: format!("trace-{n}"),
                },
                &raw,
                |i| &history[i],
            );
            history.push(raw.clone());
            views.render(
                &mut history,
                |s| s,
                |rows| {
                    if n >= 4 {
                        assert!(rows[0].contains("atlas_retry_limit = 0"));
                        assert!(rows[0].len() < raw.len());
                    }
                },
            );
        }
        assert!(views
            .receipt()
            .unwrap_or_default()
            .contains("Rebis folded 4"));
    }

    #[test]
    fn single_line_payloads_are_never_reduced_to_exit_status() {
        let mut views = PromptViews {
            fold_at: 8192,
            ..Default::default()
        };
        let rows: Vec<_> = (0..4)
            .map(|n| format!("exit 0\n{n}{}", "x".repeat(5000)))
            .collect();
        for (i, row) in rows.iter().enumerate() {
            views.record(i, &shell(), row, |j| &rows[j]);
        }
        views.fold(|i| &rows[i]);
        assert!(views.receipt().is_none());
    }
}
