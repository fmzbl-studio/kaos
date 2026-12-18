# Two Pleromas, one built on the other

`platform/` is a platform court's Pleroma. Its module `platform/sre` turns how
the company runs services into typed rites: `slo`, `on-call` and
`service-archon`. `bookshop/` is a service's Pleroma that depends on it
(`(depends "platform" "../platform")` in its manifest) and describes itself in
that vocabulary: three service Archons each with an SLO, a sale that is an
age freezing checkout, and an incident mystery fenced to stay small and
reversible.

```sh
cd examples/pleroma/bookshop
kaos pleroma check     # every module, mystery and trial type-checks; mysteries plan
kaos pleroma test      # the trials
kaos pleroma plan main # what the declared world would do
kaos pleroma up        # make it so, in .pleroma/state/ (git-ignored)
```

Nothing either project does leaves its own `.pleroma/state/`, and neither sees
the other's Archons: a dependency shares its modules, never its world.
