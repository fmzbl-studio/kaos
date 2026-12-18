//! Shared adapter for chat history, role contexts and agent evidence.
//!
//! Hosts retain their complete transcripts and choose candidate excerpts. Rebis
//! interns those excerpts and emits a dictionary the agent can interpret. Symbol
//! handles are local to this projection; source keys identify durable originals.

use rebis_lang::memory::{MeaningKind, MemoryPacket, SymbolicMemory};
use rebis_lang::{ContextBudget, MAX_CONTEXT_VISITS};

mod retrieval;
pub mod when;
pub use rebis_lang::memory::evidence;
pub use retrieval::{retrieve, retrieve_weighted};

/// Project an opaque host-owned data block. Short data stays verbatim; long
/// data becomes query-relevant quotes plus opening/recent context. The caller
/// retains the original, and must keep instructions outside this function.
#[must_use]
pub fn project(scope: &str, text: &str, query: &str, budget: usize) -> String {
    if text.len() <= budget {
        return text.to_string();
    }
    // Tiny allocations cannot carry useful definitions plus provenance for
    // both ends. Preserve continuity as an explicitly marked plain excerpt.
    if budget <= 1024 {
        return crate::recall::conversation_excerpt(text, budget);
    }
    const HEADER: &str = "SYMBOLIC_CONTEXT (partial projection; originals retained by host)\n";
    if budget < HEADER.len() {
        return String::new();
    }
    let budget = budget - HEADER.len();
    let mut documents = Vec::new();
    let mut start = 0;
    while start < text.len() {
        let mut end = (start + 4096).min(text.len());
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        if end < text.len() {
            if let Some(at) = text[start..end].rfind('\n') {
                if at > 2048 {
                    end = start + at + 1;
                }
            }
        }
        documents.push(Excerpt {
            source: format!("bytes:{start}..{end}"),
            origin: scope.into(),
            text: text[start..end].into(),
            priority: 0,
        });
        start = end;
    }
    let continuity = (budget / 3).max(512).min(budget);
    let mut projected =
        retrieve(scope, &documents, query, budget - continuity, str::len).unwrap_or_default();
    let remaining = budget.saturating_sub(projected.len());
    let edges: Vec<_> = [0, documents.len().saturating_sub(1)]
        .into_iter()
        .filter_map(|index| documents.get(index))
        .map(|doc| Excerpt {
            source: doc.source.clone(),
            origin: doc.origin.clone(),
            priority: 0,
            text: crate::recall::conversation_excerpt(&doc.text, remaining.saturating_sub(256) / 4),
        })
        .collect();
    if let Ok(packet) = compact(&format!("{scope}-continuity"), &edges, remaining, str::len) {
        projected.push_str(&packet.text);
    }
    if projected.is_empty() {
        let notice = "[Context omitted; consult the retained source archive.]";
        if notice.len() <= budget {
            projected.push_str(notice);
        }
    }
    format!("{HEADER}{projected}")
}

/// Project only the structurally identified input of a Rebis model call.
/// Literal `INPUT:` text cannot create an input span. Original prompts remain
/// in the runtime archive and are used for checkpoint identity by the host.
#[must_use]
pub fn project_input(prompt: &str, input: Option<(usize, usize)>, budget: usize) -> String {
    let Some((start, end)) = input else {
        return prompt.into();
    };
    let Some(value) = prompt.get(start..end) else {
        return prompt.into();
    };
    let projection = project("rebis-input", value, &prompt[..start], budget);
    format!("{}{}{}", &prompt[..start], projection, &prompt[end..])
}

/// One host-selected excerpt. Ranking is host policy, not language semantics.
pub struct Excerpt {
    pub source: String,
    pub origin: String,
    pub text: String,
    pub priority: usize,
}

/// Build a self-contained dictionary within the caller's exact cost unit.
/// Equal-priority excerpts prefer recent sources. Full transcripts stay in the
/// host store; this temporary arena archives the supplied excerpts only.
pub fn compact(
    scope: &str,
    excerpts: &[Excerpt],
    maximum: usize,
    measure: impl Fn(&str) -> usize,
) -> Result<MemoryPacket, String> {
    let mut memory = SymbolicMemory::new(scope);
    let mut work = ContextBudget::new(MAX_CONTEXT_VISITS);
    let mut roots = Vec::new();
    for (index, excerpt) in excerpts.iter().enumerate() {
        if excerpt.text.trim().is_empty() {
            continue;
        }
        memory.archive(&excerpt.source, &excerpt.origin, &excerpt.text, &mut work)?;
        let id = memory.define(
            MeaningKind::Quote,
            &excerpt.text,
            &[&excerpt.source],
            &[],
            &mut work,
        )?;
        roots.push((excerpt.priority, index, id));
    }
    roots.sort_by_key(|(priority, index, _)| std::cmp::Reverse((*priority, *index)));
    memory.compact(
        &roots.into_iter().map(|(_, _, id)| id).collect::<Vec<_>>(),
        maximum,
        measure,
        &mut work,
    )
}

/// Compact completed agent exchanges as data. The caller passes chronological
/// receipts with stable step keys and retains native call/result pairs itself.
pub fn receipts<'a>(
    receipts: impl IntoIterator<Item = (usize, &'a str)>,
    budget: usize,
    measure: impl Fn(&str) -> usize,
) -> String {
    let receipts: Vec<_> = receipts
        .into_iter()
        .filter(|(_, text)| !text.is_empty())
        .collect();
    let each = budget.saturating_sub(128) / receipts.len().max(1);
    let excerpts: Vec<_> = receipts
        .into_iter()
        .map(|(step, text)| Excerpt {
            source: format!("step:{step}"),
            origin: "tool".into(),
            priority: 0,
            text: crate::recall::conversation_excerpt(text, each.saturating_sub(80)),
        })
        .collect();
    compact("agent", &excerpts, budget, &measure).map_or_else(
        |_| {
            let fallback = "[symbolic context unavailable; consult the retained tool trace]";
            if measure(fallback) <= budget {
                fallback.into()
            } else {
                String::new()
            }
        },
        |packet| packet.text,
    )
}
