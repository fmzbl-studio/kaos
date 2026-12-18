# Vendored dependencies

`rebis-lang/` contains the host-neutral Rebis implementation from
[fmzbl/rebis](https://github.com/fmzbl/rebis). Kaos uses this checked-in copy
through the workspace path dependency, so builds do not require access to a
separate repository. Its source, tests, documentation, and license are retained.

When updating it, record the upstream revision and any local changes in the
update commit. Preserve the bundled `LICENSE` and keep the update separate from
unrelated application changes. Run the Rebis tests and Kaos integration checks
before merging. The vendored Rust implementation matches upstream Rebis commit
`3f22879` (including `daad0d5`), with `src/lib.rs` and `src/reference.rs`
retaining the bundled documentation paths required by this checkout. Its
update history is recorded by Git under `vendor/rebis-lang`.

Local repository maintenance removes print-only diagnostic probes and applies
formatting and Clippy fixes. The numeric-to-text crossing retains its existing
low-32-bit conversion behavior. The default recursion nesting guard is reduced
to 96 to prevent self-application from overflowing a default 2 MiB test thread
stack on the current Rust toolchain. Hosts can still set their own nesting
limit alongside an appropriately sized stack.
