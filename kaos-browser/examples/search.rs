//! Crawl a site then search it. `cargo run -p kaos-browser --example search -- SEED QUERY`
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [seed, query, ..] = args.as_slice() else {
        eprintln!("usage: search <seed-url> <query>");
        std::process::exit(2);
    };
    let store = std::env::temp_dir().join("kaos-browser-demo-index.txt");
    let _ = std::fs::remove_file(&store);
    let mut session = kaos_browser::Session::new().with_store(&store);

    println!("{}", session.status());
    println!("--- crawling {seed} ---");
    let budget = kaos_browser::Budget {
        pages: 12,
        depth: 2,
        per_host: 12,
    };
    println!(
        "{}",
        session.crawl(
            std::slice::from_ref(seed),
            kaos_browser::Scope::Origin,
            budget
        )
    );
    println!("\n--- searching {query:?} ---");
    println!("{}", session.search(query, 3));
    let _ = std::fs::remove_file(&store);
}
