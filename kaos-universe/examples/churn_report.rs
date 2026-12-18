//! Prints the queue-discipline measurements used by CORE_RESET_DESIGN.md.
//!
//! Run with `cargo run -p kaos-universe --example churn_report`. No model is
//! called; this is arithmetic over the real `janitor::churn` implementation.

fn main() {
    let coordination: Vec<String> = (0..200)
        .map(|n| {
            if n % 5 == 0 {
                format!("Launch #{n} started")
            } else if n % 7 == 0 {
                "Acknowledged.".to_string()
            } else {
                format!("Repair module {n} and report the diff")
            }
        })
        .collect();
    let mixed = kaos_universe::janitor::churn(&coordination);
    println!("MIXED   {}", mixed.line());

    let notices: Vec<String> = (0..1012).map(|n| format!("Launch #{n} started")).collect();
    let flood = kaos_universe::janitor::churn(&notices);
    println!("FLOOD   {}", flood.line());

    let repeats: Vec<String> = (0..1012).map(|_| "Build the rotor".to_string()).collect();
    let echoed = kaos_universe::janitor::churn(&repeats);
    println!("REPEAT  {}", echoed.line());
}
