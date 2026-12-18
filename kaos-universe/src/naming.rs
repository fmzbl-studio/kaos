//! Generated names describe the work, without an extra model call.
//! Explicit names are kept by the callers. When no task is available, use a
//! plain role and a short identifier; never invent a domain or responsibility.

use crate::stamp;

/// Shared by the conversational and ritual-writing Abraxas prompts.
pub(crate) const GUIDANCE: &str = "GENERATED NAMES: Give new multiverses, universes, Gods, managers, workers, laws and programs short, concrete names describing their purpose or responsibility. Prefer 2–4 words, for example Kaos Development, API Testing, Release Coordinator, Deployment Monitor or Invoice Reconciliation. A person should understand the work from the name alone. Avoid mythological names, invented compounds, poetic metaphors and generic labels when the purpose is known. Honour names the user supplies and use existing names and IDs when addressing existing work.\n";

#[must_use]
pub fn universe() -> String {
    fresh("Work area")
}

#[must_use]
pub fn multiverse() -> String {
    fresh("Work collection")
}

#[must_use]
pub fn god() -> String {
    god_for("")
}

/// The objective is available when a ritual founds a new workspace.
#[must_use]
pub fn god_for(objective: &str) -> String {
    fresh(&purpose(objective, "Work coordinator"))
}

#[must_use]
pub fn agent(task: &str, role: &str) -> String {
    if role == "program" {
        // Its task is executable Rebis, not a prose description.
        return fresh("Rebis automation");
    }
    fresh(&purpose(
        task,
        if role == "manager" {
            "Team manager"
        } else {
            "Task worker"
        },
    ))
}

/// A stable, recognizable fallback for an older workspace with no saved name.
#[must_use]
pub fn for_id(id: &str) -> String {
    let identifier: String = id
        .chars()
        .filter(|c| c.is_alphanumeric())
        .take(20)
        .collect();
    if identifier.is_empty() {
        "Work coordinator".into()
    } else {
        format!("Coordinator-{identifier}")
    }
}

/// Keep a brief task readable and usable as a Rebis name. Three content words
/// fit the planner's literal-name grammar; separators in paths cannot become
/// God/agent addressing delimiters. This is a fallback, not a semantic summary.
fn purpose(text: &str, fallback: &str) -> String {
    let mut line = text
        .lines()
        .map(str::trim)
        .find(|s| !s.is_empty())
        .unwrap_or("")
        .trim_start_matches(['#', '*', '-', ' ']);
    loop {
        let prefix = [
            "your task is to ",
            "your task: ",
            "objective: ",
            "task: ",
            "please ",
            "you should ",
            "you need to ",
        ]
        .into_iter()
        .find(|prefix| {
            line.get(..prefix.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
        });
        match prefix {
            Some(prefix) => line = line[prefix.len()..].trim_start(),
            None => break,
        }
    }
    let mut result = String::new();
    for word in line
        .split(|c: char| !c.is_alphanumeric() && c != '-' && c != '_')
        .filter(|s| !s.is_empty())
        .filter(|s| {
            !matches!(
                s.to_lowercase().as_str(),
                "the"
                    | "a"
                    | "an"
                    | "to"
                    | "of"
                    | "for"
                    | "and"
                    | "in"
                    | "on"
                    | "with"
                    | "this"
                    | "that"
                    | "our"
                    | "your"
            )
        })
        .take(3)
    {
        if !result.is_empty() {
            result.push(' ');
        }
        result.push_str(word);
    }
    if result.is_empty() {
        return fallback.into();
    }
    let mut chars = result.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => fallback.into(),
    }
}

fn fresh(base: &str) -> String {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    // Do not wrap the counter: bursts of unnamed creations must stay distinct.
    let suffix = format!("-{:x}-{n:x}", stamp() % 0xffff);
    let limit = 48usize.saturating_sub(suffix.len());
    let mut end = base.len().min(limit);
    while !base.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{suffix}", base[..end].trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_describe_the_supplied_work_or_the_known_role() {
        assert!(agent("Please review the API changes", "worker").starts_with("Review API changes-"));
        assert!(agent("Objective: monitor deployment health", "manager")
            .starts_with("Monitor deployment health-"));
        assert!(
            god_for("Coordinate software delivery").starts_with("Coordinate software delivery-")
        );
        assert!(
            agent("((command \"secret\" \"body\"))", "program").starts_with("Rebis automation-")
        );
        assert!(agent("", "manager").starts_with("Team manager-"));
        assert!(agent("", "worker").starts_with("Task worker-"));
        assert!(universe().starts_with("Work area-"));
        assert!(multiverse().starts_with("Work collection-"));
        assert!(god().starts_with("Work coordinator-"));
    }

    #[test]
    fn generated_names_are_addressable_bounded_and_distinct_in_bursts() {
        for task in [
            "Fix /api/v1 errors\nThen run tests",
            "🦀 修复部署验证",
            &"超長任务".repeat(80),
        ] {
            let name = agent(task, "worker");
            assert!(name.len() <= 48, "{name}");
            assert!(!name.contains(['/', '\n', '\r', ':']));
            assert!(name.split_whitespace().count() <= 3);
        }
        let names: std::collections::HashSet<_> =
            (0..256).map(|_| god_for("Review API changes")).collect();
        assert_eq!(names.len(), 256);
        assert_eq!(for_id("a1b2c3"), "Coordinator-a1b2c3");
        assert_ne!(for_id("a1b2c3"), for_id("deadbeef"));
    }
}
