//! Provision Kaos's own browser. `cargo run -p kaos-browser --example install [-- full]`
fn main() {
    let full = std::env::args().any(|a| a == "full");
    let build = if full {
        kaos_browser::chromium::Build::Full
    } else {
        kaos_browser::chromium::Build::Shell
    };
    match kaos_browser::provision::ensure(build, kaos_browser::CHROMIUM_VERSION, |s| {
        println!("  {s}")
    }) {
        Ok(path) => {
            println!("ready: {}", path.display());
            println!(
                "read-capable: {}  watch-capable: {}",
                kaos_browser::ready(),
                kaos_browser::can_watch()
            );
        }
        Err(e) => {
            println!("failed: {e}");
            std::process::exit(1);
        }
    }
}
