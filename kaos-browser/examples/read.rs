//! Read one page end to end, obeying robots.txt. `cargo run -p kaos-browser --example read -- URL`
fn main() {
    let Some(raw) = std::env::args().nth(1) else {
        eprintln!("usage: read <url>");
        std::process::exit(2);
    };
    let Some(url) = kaos_browser::Url::parse(&raw) else {
        eprintln!("not a fetchable url: {raw}");
        std::process::exit(2);
    };
    let mut reader = kaos_browser::Reader::without_rendering();
    match reader.read(&url) {
        Ok(reading) => {
            println!(
                "route   {}  status {}",
                reading.route.label(),
                reading.status
            );
            println!("links   {}", reading.page.links.len());
            println!("words   {}", reading.page.word_count());
            println!("---");
            let text = reading.to_text();
            println!("{}", &text[..text.len().min(600)]);
        }
        Err(error) => {
            println!("refused/failed: {error}");
            std::process::exit(1);
        }
    }
}
