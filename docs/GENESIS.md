# Controlling Genesis from KAOS

`kaos genesis ...` forwards directly to the Genesis DAW CLI with the original
argument boundaries, stdin, stdout and exit status. It does not initialize agents,
load credentials, fetch the collection, or call a model. Existing KAOS Bash tools
can use this bridge without another tool or provider dependency.

```sh
cargo build --bin kaos
./target/debug/kaos genesis control-schema
./target/debug/kaos genesis control --project /absolute/session.genesis
./target/debug/kaos genesis control --socket /private/directory/session.sock
```

Set `GENESIS_BINARY` to choose the executable. Default resolution searches
`~/code/music/genesis/dist/genesis/genesis`, then its release/development targets,
then `genesis` on PATH.

Send JSON-RPC 2.0 objects, one per line. Start with `schema` and `session.inspect`.
Copy the returned revision into `session.transaction.params.if_revision` and use
`dry_run: true` to preview an edit. Each transaction is one undo step. Save
explicitly with `session.save`. A live UI socket shares the human's current
session and undo history; stale revisions fail instead of overwriting new edits.

The full protocol and executable examples are in
`~/code/music/genesis/docs/CONTROL_PROTOCOL.md`. External VST3 import and hosting
limits are in `~/code/music/genesis/docs/VST3_HOSTING.md`.
