//! Drive a live browser. `cargo run -p kaos-browser --example drive [-- watch]`
fn main() {
    let watch = std::env::args().any(|a| a == "watch");
    let vis = if watch {
        kaos_browser::Visibility::Visible
    } else {
        kaos_browser::Visibility::Headless
    };
    println!("opening browser ({})...", vis.label());
    let mut b = match kaos_browser::browser::Browser::open(vis) {
        Ok(b) => b,
        Err(e) => {
            println!("failed: {e}");
            std::process::exit(1);
        }
    };
    println!(
        "--- go ---\n{}",
        b.go("https://example.com").unwrap_or_else(|e| e)
    );
    println!("--- read ---");
    let t = b.read().unwrap_or_else(|e| e);
    println!("{}", &t[..t.len().min(220)]);
    println!("--- links ---");
    for (text, href) in b.links(5).unwrap_or_default() {
        println!("  {text:?} -> {href}");
    }
    println!("--- click text 'Learn more' ---");
    println!("{}", b.click_text("Learn more").unwrap_or_else(|e| e));
    println!("--- back ---");
    println!("{}", b.back().unwrap_or_else(|e| e));
    println!("--- type into a real search box and submit ---");
    println!(
        "{}",
        b.go("https://doc.rust-lang.org/std/").unwrap_or_else(|e| e)
    );
    match b.type_into(
        "input.search-input, input[type=search], #search-input",
        "BTreeMap",
    ) {
        Ok(_) => println!("typed"),
        Err(e) => println!("type failed: {e}"),
    }
    println!("--- scroll ---");
    println!("{}", b.scroll(400).unwrap_or_else(|e| e));
}
