# Examples

The `.rebis` files here demonstrate Kaos and Rebis workflows. Run commands from
the repository root, for example:

```sh
kaos rebis tree examples/theatron.rebis
```

`theatron/` contains a standalone project Pleroma, with its own manifest,
modules, rituals, and planner tests. Its programs may call models when cast;
inspect and plan them before execution.

Rust examples can be run using `cargo run --example NAME`.
