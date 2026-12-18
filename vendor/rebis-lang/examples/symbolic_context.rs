//! Backend compaction with no new Rebis syntax or model calls.
use rebis_lang::memory::SymbolicMemory;
use rebis_lang::{ContextBudget, ContextSelection, Record, MAX_CONTEXT_VISITS};

fn main() -> Result<(), String> {
    let record = Record::from_texts(&[
        "The prototype must work offline. Production is undecided.",
        "The prototype must work offline. Production is undecided.",
    ]);
    let mut work = ContextBudget::new(MAX_CONTEXT_VISITS);
    let selection = ContextSelection::all(record.context(), &mut work)?;
    let mut memory = SymbolicMemory::from_selection("prototype", &selection, &mut work)?;
    let roots: Vec<_> = memory.meanings().iter().map(|meaning| meaning.id).collect();
    let packet = memory.compact(&roots, 1024, str::len, &mut work)?;

    // A real host passes this dictionary as context data to its provider.
    print!("{}", packet.text);
    Ok(())
}
