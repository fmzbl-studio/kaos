use kaos_core::amnesia::{Amnesia, Forget, Memory, RememberError};

fn memory(id: &str, generation: u64, pinned: bool) -> Memory {
    Memory {
        id: id.into(),
        content: format!("private content λ {id}"),
        tags: vec!["practice".into()],
        generation,
        pinned,
    }
}

#[test]
fn forget_removes_payload_and_blocks_resurrection() {
    let mut store = Amnesia::default();
    let entry = memory("m1", 0, false);
    let bytes = entry.content.len();
    store.remember(entry).unwrap();
    let report = store.forget(Forget::Ids(&["m1", "missing"]));
    assert_eq!(report.removed_ids, ["m1"]);
    assert_eq!(report.removed_bytes, bytes);
    assert!(store.visible().is_empty());
    assert!(store.is_forgotten("m1"));
    assert!(!store.is_forgotten("missing"));
    assert_eq!(
        store.remember(memory("m1", 9, false)),
        Err(RememberError::ForgottenId)
    );
    assert!(store.forget(Forget::AllUnpinned).removed_ids.is_empty());
}

#[test]
fn pins_survive_every_policy() {
    for policy in [
        Forget::Ids(&["pin"]),
        Forget::Tagged("practice"),
        Forget::Before(1),
        Forget::KeepNewest(0),
        Forget::AllUnpinned,
    ] {
        let mut store = Amnesia::default();
        store.remember(memory("pin", 0, true)).unwrap();
        store.forget(policy);
        assert_eq!(store.visible(), &[memory("pin", 0, true)]);
        assert!(!store.is_forgotten("pin"));
    }
}

#[test]
fn newest_counts_unpinned_in_insertion_order() {
    let mut store = Amnesia::default();
    for (id, generation, pin) in [("old", 100, false), ("pin", 0, true), ("new", 1, false)] {
        store.remember(memory(id, generation, pin)).unwrap();
    }
    let report = store.forget(Forget::KeepNewest(1));
    assert_eq!(report.removed_ids, ["old"]);
    assert_eq!(
        store
            .visible()
            .iter()
            .map(|e| e.id.as_str())
            .collect::<Vec<_>>(),
        ["pin", "new"]
    );
    assert!(store
        .forget(Forget::KeepNewest(usize::MAX))
        .removed_ids
        .is_empty());
}

#[test]
fn exact_tags_and_strict_age_boundary() {
    let mut store = Amnesia::default();
    store.remember(memory("old", 2, false)).unwrap();
    store.remember(memory("edge", 3, false)).unwrap();
    assert!(store.forget(Forget::Tagged("pract")).removed_ids.is_empty());
    assert_eq!(store.forget(Forget::Before(3)).removed_ids, ["old"]);
    assert_eq!(
        store.forget(Forget::Tagged("practice")).removed_ids,
        ["edge"]
    );
}

#[test]
fn invalid_insertions_do_not_replace_memory() {
    let mut store = Amnesia::default();
    assert_eq!(
        store.remember(memory("", 0, false)),
        Err(RememberError::EmptyId)
    );
    store.remember(memory("m1", 0, false)).unwrap();
    assert_eq!(
        store.remember(memory("m1", 1, true)),
        Err(RememberError::DuplicateId)
    );
    assert_eq!(store.visible(), &[memory("m1", 0, false)]);
}
