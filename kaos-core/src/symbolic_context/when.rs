//! Relative time in a request, resolved against the current clock.
//!
//! "What did I buy ten days ago?" names its evidence by *when*, and the turn
//! that answers it ("I just got a smoker today") often shares no word with the
//! question. Retrieval therefore needs the date the request points at. This is
//! deterministic English pattern matching, not inference: an expression it does
//! not recognise yields no window, and retrieval proceeds lexically as before.

const DAY: u64 = 86_400;

/// A resolved reference: the inclusive span of seconds it points at, and the
/// byte range of the phrase in the request (so callers can drop time words
/// from a lexical query, where "days" or "ago" would match unrelated turns).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    pub from: u64,
    pub to: u64,
    pub phrase: (usize, usize),
}

fn count(word: &str) -> Option<u64> {
    Some(match word {
        "a" | "an" | "one" => 1,
        "two" | "couple" => 2,
        "three" | "few" => 3,
        "four" => 4,
        "five" => 5,
        "six" => 6,
        "seven" | "several" => 7,
        "eight" => 8,
        "nine" => 9,
        "ten" => 10,
        "eleven" => 11,
        "twelve" => 12,
        _ => word.parse().ok().filter(|n| (1..=400).contains(n))?,
    })
}

const WEEKDAYS: [&str; 7] = [
    "thursday",
    "friday",
    "saturday",
    "sunday",
    "monday",
    "tuesday",
    "wednesday",
];

/// The first relative time reference in `text`, resolved against `now`
/// (Unix seconds, UTC). Spans are padded by a tolerance that grows with the
/// distance, because people round ("a couple of weeks ago").
#[must_use]
pub fn window(text: &str, now: u64) -> Option<Window> {
    if now < DAY * 30 {
        return None;
    }
    let lower = text.to_ascii_lowercase();
    // Words with their byte offsets in the original text.
    let mut words: Vec<(usize, usize, &str)> = Vec::new();
    let mut start = None;
    for (i, c) in lower
        .char_indices()
        .chain(std::iter::once((lower.len(), ' ')))
    {
        let part = c.is_ascii_alphanumeric() || c == '\'';
        match (part, start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                words.push((s, i, &lower[s..i]));
                start = None;
            }
            _ => {}
        }
    }
    let today = now - now % DAY;
    let span = |center: u64, before: u64, after: u64, phrase: (usize, usize)| Window {
        from: center.saturating_sub(before),
        to: center.saturating_add(after).min(now),
        phrase,
    };
    for (k, &(s, e, w)) in words.iter().enumerate() {
        let next = |n: usize| words.get(k + n).map(|x| x.2);
        let end = |n: usize| words.get(k + n).map_or(e, |x| x.1);
        match w {
            "today" | "tonight" => return Some(span(today, 0, DAY, (s, e))),
            "yesterday" => return Some(span(today - DAY, DAY / 2, DAY + DAY / 2, (s, e))),
            "last" | "past" | "previous" => {
                let Some(unit) = next(1) else { continue };
                let p = (s, end(1));
                match unit {
                    "week" => return Some(span(today - 7 * DAY, 4 * DAY, 7 * DAY, p)),
                    "weekend" => {
                        // The Saturday before today (Saturday is index 2 of WEEKDAYS).
                        let mut back = ((today / DAY) % 7 + 7 - 2) % 7;
                        if back == 0 {
                            back = 7;
                        }
                        let saturday = today - back * DAY;
                        return Some(span(saturday, DAY, 2 * DAY, p));
                    }
                    "month" => return Some(span(today - 30 * DAY, 12 * DAY, 18 * DAY, p)),
                    "year" => return Some(span(today - 365 * DAY, 120 * DAY, 150 * DAY, p)),
                    day if WEEKDAYS.contains(&day) => {
                        let target = WEEKDAYS.iter().position(|d| *d == day)? as u64;
                        let current = (today / DAY) % 7; // 1970-01-01 was a Thursday
                        let mut back = (current + 7 - target) % 7;
                        if back == 0 {
                            back = 7;
                        }
                        return Some(span(today - back * DAY, DAY, DAY, p));
                    }
                    _ => {}
                }
            }
            "this" => match next(1) {
                Some("morning" | "afternoon" | "evening") => {
                    return Some(span(today, 0, DAY, (s, end(1))))
                }
                Some("week") => return Some(span(today - 6 * DAY, 0, 7 * DAY, (s, end(1)))),
                _ => {}
            },
            _ => {
                // "<n> days ago", "a couple of weeks ago", "a few months ago"
                let (n, skip) = match (count(w), next(1)) {
                    (Some(1), Some(q @ ("couple" | "few"))) => {
                        (count(q)?, if next(2) == Some("of") { 3 } else { 2 })
                    }
                    (Some(n), _) => (n, 1),
                    _ => continue,
                };
                let unit = next(skip).unwrap_or_default();
                if next(skip + 1) != Some("ago") {
                    continue;
                }
                let days = match unit.trim_end_matches('s') {
                    "day" => n,
                    "week" => 7 * n,
                    "month" => 30 * n,
                    "year" => 365 * n,
                    _ => continue,
                };
                let tolerance = (days / 7).max(1) * DAY;
                let center = today.saturating_sub(days * DAY);
                return Some(span(center, tolerance, tolerance + DAY, (s, end(skip + 1))));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2023-05-30T23:40:00Z, a Tuesday.
    const NOW: u64 = 1_685_490_000;

    fn day(w: &Window) -> (u64, u64) {
        (w.from / DAY, w.to / DAY)
    }

    #[test]
    fn counts_resolve_against_today() {
        let w = window("What kitchen appliance did I buy 10 days ago?", NOW).unwrap();
        let center = NOW / DAY - 10;
        assert!(day(&w).0 <= center && center <= day(&w).1);
        assert_eq!(
            &"What kitchen appliance did I buy 10 days ago?"[w.phrase.0..w.phrase.1],
            "10 days ago"
        );
        let couple = window("I mentioned cooking something a couple of days ago.", NOW).unwrap();
        assert!(day(&couple).0 <= NOW / DAY - 2 && NOW / DAY - 2 <= day(&couple).1);
    }

    #[test]
    fn named_weekdays_are_the_most_recent_one() {
        // The Saturday before Tuesday 2023-05-30 is 2023-05-27.
        let w = window("I received jewelry last Saturday from whom?", NOW).unwrap();
        let saturday = 1_685_145_600 / DAY;
        assert!(
            day(&w).0 <= saturday && saturday <= day(&w).1,
            "{:?}",
            day(&w)
        );
        assert!(day(&w).1 < NOW / DAY);
    }

    #[test]
    fn unknown_or_absent_references_yield_nothing() {
        assert_eq!(window("What is my favourite colour?", NOW), None);
        assert_eq!(window("the last thing I said", NOW), None);
        assert_eq!(window("10 days ago", 5), None);
        assert!(window("What did I do yesterday?", NOW).is_some());
    }
}
