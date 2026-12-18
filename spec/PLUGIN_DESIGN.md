# Plugin architecture

[API 1](../docs/PLUGINS.md) is the author contract. A package is a single
Scheme expression. The manifest names the entry points and the effects they
need. Hosts supply values, decide when to run hooks and own delivery.

## Ownership

| Component | Responsibility |
| --- | --- |
| kaos-scheme | Read and write portable data, compile procedures, bind host calls, interrupt long evaluations |
| kaos-plugin | Validate declarations, check capabilities, manage installations, execute hooks and commit per-plugin state |
| kaos-universe | Supply project scope, dispatch policies, check schedules, send approved HTTPS requests |
| kaos-agent | Expose explicitly published tools in authorized turns, pin their source and recheck availability |
| kaos-visual | Render administration, forms, settings, review and receipts. Route reviewed operations through the app |
| src/plugin_cmd.rs | Adapt shell arguments and standard streams to the shared registry |

A new trigger belongs in the host that observes it. Choose a stable name,
arity and argument types. Specify ordering, error handling and whether
delivery may repeat. Route it through the registry so the CLI, app and
background host agree about enablement and data. Use explicit events from
client scripts when they already observe the change.

## Invocation and persistence

1. Resolve a registry from the active project. Bundled sources provide the
   initial three filters. Local packages carry their own checked source.
2. Parse one manifest, validate hook references and compile each body.
   A hook receives already converted values. A string argument never becomes
   part of the compiled procedure.
3. Pure plugins can stream through a single VM. For durable hooks the store
   locks the installation, verifies source and enablement, reads the latest
   state and rechecks any schedule deadline.
4. Host procedures check the requested capability. Durable writes and
   proposed actions share the hook's state snapshot. Successful execution
   publishes the snapshot by renaming a complete file. Exceptions discard
   the staged durable writes. The in-memory record has instance lifetime.
5. An operator reviews a request separately. Delivery claims the approved ID
   under lock, releases the lock before calling the transport, then records
   the result. A second sender cannot claim a sending or completed request.
   A crash during transport needs reconciliation with the receiver.

The app adapter only dispatches reviewed operations in the public operation
catalog outside plugin administration. Existing confirmation paths remain
in force. The Abraxas management interface excludes decisions and delivery.
An export is an additional entry point for an authorized agent. It grants
no extra capabilities to the Scheme program.

## Replacing the Scheme implementation

Only kaos-scheme imports Steel. Its public Value carries empty lists, booleans,
signed 64-bit integers, strings, symbols, pairs and vectors. Preserve read_all
and write, Runtime construction, define and call, and HostDispatch::apply.
Keep VM handles and error types private. Bind the procedures in procedures.txt
and load base.scm. Preserve argument conversion, lexical scope, proper tail
calls, host errors and cooperative interruption. Review each new procedure
for host effects before making it available. A different backend can implement
the same interface without changes to a manifest or downstream crate.

Run these checks from the Kaos checkout. The author guide's complete
manifests are exercised by the plugin tests. The catalog fixtures provide
an independent check through the executable.

```sh
cargo test --locked -p kaos-scheme -p kaos-plugin
cargo test --locked --workspace --all-features --lib -- plugin
cargo build --locked --all-features -p kaos --bin kaos
KAOS="$PWD/target/debug/kaos" ../kaos-plugins/test.sh
```

This is an in-process extension interface for reviewed code. The capability
checks cover registered host procedures. The watchdog cannot bound native
allocations. Run untrusted client code in a separate isolation boundary.
