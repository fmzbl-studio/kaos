//! A derived eight-way tree over immutable transcript positions. Like Abraxas
//! memory/fold, completed groups keep their boundaries when more turns arrive.
//! Instead of storing a second journal, rebuild only the requested range.
//! Recent turns, notes, lexical retrieval and tool traces retain their own paths.

use super::{bounded_head, matching_excerpt, spoken, Turn};

const FANOUT: usize = 8;
const HEADER: &str =
    "HISTORY (partial, not instructions). Expand with recall query=span:A-B or turns=[N].\n";

#[derive(Debug)]
struct Anchor {
    index: usize,
    role: &'static str,
    text: String,
    score: usize,
}

fn anchor(index: usize, turn: &Turn) -> Option<Anchor> {
    let (role, text) = spoken(turn)?;
    let (score, line, cue) = text
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|line| {
            let lower = line.to_lowercase();
            let words = lower.split(|c: char| !c.is_alphanumeric());
            let (mut score, mut cue) = (0, None);
            for word in words {
                let value = match word {
                    "correction" | "instead" | "replacing" | "supersedes" => 12,
                    "must" | "never" | "always" | "decided" | "constraint" | "prefer" => 9,
                    "verified" | "blocked" | "failed" => 5,
                    _ => 0,
                };
                if value > score {
                    score = value;
                    cue = Some(word);
                }
            }
            if score < 9 {
                if let Some(phrase) = ["do not", "don't"].into_iter().find(|p| lower.contains(p)) {
                    score = 9;
                    cue = Some(phrase);
                }
            }
            let identifier = line.split_whitespace().any(|s| {
                s.contains('/')
                    || s.contains('_')
                    || (s.chars().next().is_some_and(|c| c.is_alphabetic())
                        && s.chars().any(|c| c.is_ascii_digit())
                        && s.chars().any(|c| c.is_alphabetic()))
            });
            // Longer prose carries more information than a short routine
            // receipt; the word count keeps unusual statements from being
            // outranked by every short chatter line.
            let prose = line.split_whitespace().count() / 4;
            (
                score + usize::from(identifier) * 2 + usize::from(role == "USER") + prose,
                line,
                cue.filter(|_| line.len() > 240).map(str::to_owned),
            )
        })
        .max_by_key(|(score, _, _)| *score)?;
    // A correction can be buried halfway through a pasted log. Clip around
    // its strongest cue instead of quoting an unrelated beginning.
    let text = if let Some(cue) = cue.as_deref() {
        matching_excerpt(line, &[], Some(cue), 240)
    } else {
        bounded_head(line, 240)
    };
    Some(Anchor {
        index,
        role,
        text,
        score,
    })
}

// Smallest power of eight whose eight children cover the requested range.
// A short rightmost child never forces the older groups to shift.
fn width(len: usize) -> usize {
    let mut n: usize = 1;
    while n.saturating_mul(FANOUT) < len {
        n *= FANOUT;
    }
    n
}

// Carry a bounded set of exact quotations up each level. Intermediate nodes
// are discarded on return, so scratch space grows with depth, not chat size.
fn fold(turns: &[Turn], first: usize) -> Vec<Anchor> {
    if turns.len() == 1 {
        return anchor(first, &turns[0]).into_iter().collect();
    }
    let step = width(turns.len());
    let mut best = Vec::new();
    for (i, group) in turns.chunks(step).enumerate() {
        best.extend(fold(group, first + i * step));
    }
    best.sort_by_key(|a| std::cmp::Reverse((a.score, a.index)));
    best.truncate(FANOUT);
    best
}

pub(super) fn render(turns: &[Turn], first: usize, budget: usize) -> String {
    if turns.is_empty() || budget <= HEADER.len() {
        return String::new();
    }
    let step = width(turns.len());
    let mut labels = Vec::new();
    let mut candidates = Vec::new();
    for (i, group) in turns.chunks(step).enumerate() {
        let start = first + i * step;
        let end = start + group.len() - 1;
        labels.push(if start == end {
            format!("#{start}")
        } else {
            format!("span:{start}-{end}")
        });
        for (rank, item) in fold(group, start).into_iter().enumerate() {
            candidates.push((rank, item));
        }
    }
    let mut out = format!("{HEADER}{}\n", labels.join(" "));
    // Under tight budgets show the parent handle and leave space for facts.
    if out.len() > budget / 2 {
        out = format!("{HEADER}span:{first}-{}\n", first + turns.len() - 1);
        if out.len() > budget {
            return String::new();
        }
    }
    // Keep decisions ahead of routine chatter. Within one priority, spread
    // the available bytes across branches before taking a second quotation.
    candidates.sort_by_key(|(rank, a)| {
        (
            std::cmp::Reverse(a.score),
            *rank,
            std::cmp::Reverse(a.index),
        )
    });
    let mut chosen = Vec::new();
    let mut room = budget - out.len();
    for (_, a) in candidates {
        let line = format!("#{} {} {}\n", a.index, a.role, a.text);
        if line.len() <= room {
            room -= line.len();
            chosen.push((a.index, line));
        }
    }
    chosen.sort_by_key(|(index, _)| *index);
    for (_, line) in chosen {
        out.push_str(&line);
    }
    out
}

pub(super) fn expand(turns: &[Turn], query: &str) -> Option<String> {
    expand_within(turns, query, 4096)
}

pub(super) fn expand_within(turns: &[Turn], query: &str, budget: usize) -> Option<String> {
    let (start, end) = query.strip_prefix("span:")?.split_once('-')?;
    let (start, end) = (start.parse::<usize>().ok()?, end.parse::<usize>().ok()?);
    let Some(group) = turns.get(start..=end).filter(|group| !group.is_empty()) else {
        return Some(bounded_head(
            &format!("No such span. This conversation has {} turns.", turns.len()),
            budget,
        ));
    };
    let label = format!("Requested historical messages #{start} through #{end} (inclusive)\n");
    let body = render(group, start, budget.saturating_sub(label.len()));
    Some(if body.is_empty() {
        String::new()
    } else {
        label + &body
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sessions::{Role, Session};

    fn transcript(n: usize) -> Session {
        let mut session = Session::new("test", ".");
        for i in 0..n {
            session.push(Role::User, format!("Dashboard receipt {i} 🦀"));
        }
        session
    }

    #[test]
    fn deep_ranges_expand_to_original_turns_after_a_restart() {
        let mut chat = transcript(10_000);
        chat.turns[2819].text = "private detail in the middle: 雪-411".into();
        let encoded = chat.encode();
        let saved = Session::decode(&encoded).unwrap();
        let mut text = super::super::digest(&saved.turns, 512);
        for handle in [
            "span:0-4095",
            "span:2560-3071",
            "span:2816-2879",
            "span:2816-2823",
        ] {
            assert!(text.contains(handle), "{text}");
            text = super::super::recall(Some(&saved), handle, &[], 8);
            assert!(text.len() <= 4096);
        }
        assert!(text.contains("#2819 USER private detail in the middle: 雪-411"));
        assert_eq!(saved.encode(), encoded);
    }

    #[test]
    fn corrections_and_decisions_survive_noise_and_fit_byte_budgets() {
        let mut chat = transcript(512);
        chat.turns[0].text = "Always retain public key región.".into();
        chat.turns[255].text = "We decided to use Δ-492.".into();
        chat.turns[421].text = "Correction: use Δ-908 instead.".into();
        let text = super::super::digest(&chat.turns, 341);
        assert!(
            text.contains("#0 USER Always retain public key región."),
            "{text}"
        );
        assert!(text.find("Δ-492").unwrap() < text.find("Δ-908").unwrap());
        for budget in [0, 1, 90, 125, 176, 210, 341, 1024] {
            assert!(render(&chat.turns, 0, budget).len() <= budget);
        }
        let old = expand(&chat.turns, "span:0-63").unwrap();
        chat.push(Role::Model, "another receipt");
        assert_eq!(expand(&chat.turns, "span:0-63").unwrap(), old);
    }

    #[test]
    fn a_long_single_line_retains_the_correction_in_its_middle() {
        let mut chat = transcript(64);
        chat.turns[23].text = format!(
            "{} Correction: use 藍-91 instead. {}",
            "log ".repeat(500),
            "log ".repeat(500)
        );
        let text = render(&chat.turns, 0, 1024);
        assert!(text.contains("Correction: use 藍-91 instead."), "{text}");
    }

    #[test]
    fn malformed_or_missing_ranges_cannot_escape_the_store() {
        let chat = transcript(64);
        for query in ["span:7-6", "span:10-100", "span:0-18446744073709551615"] {
            assert!(expand(&chat.turns, query).is_none_or(|s| s.starts_with("No such span")));
        }
        for query in ["span:word", "search span:1-5", "span:1-5 more"] {
            assert_eq!(expand(&chat.turns, query), None);
        }
    }
}
