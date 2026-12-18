use std::sync::{Arc, Barrier};

#[test]
fn concurrent_atomic_writers_keep_complete_files_and_distinct_temporaries() {
    let root = std::env::temp_dir().join(format!(
        "kaos-atomic-{}-{}",
        std::process::id(),
        kaos_universe::stamp()
    ));
    std::fs::create_dir_all(&root).unwrap();
    let gate = Arc::new(Barrier::new(8));
    std::thread::scope(|scope| {
        for writer in 0..8 {
            let root = &root;
            let gate = gate.clone();
            scope.spawn(move || {
                let path = root.join(if writer % 2 == 0 {
                    "same.json"
                } else {
                    "same.txt"
                });
                let payload =
                    serde_json::json!({"writer":writer,"body":"x".repeat(16384)}).to_string();
                gate.wait();
                for _ in 0..64 {
                    kaos_universe::atomic_write(&path, &payload).unwrap();
                    let found: serde_json::Value =
                        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
                    assert_eq!(found["body"].as_str().unwrap().len(), 16384);
                    assert_eq!(found["writer"].as_u64().unwrap() % 2, writer % 2);
                }
            });
        }
    });
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 2);
    std::fs::remove_dir_all(root).unwrap();
}
