# theatron — a Kaos Pleroma

```sh
kaos pleroma check        # type- and budget-check every module, mystery and trial
kaos pleroma test         # run tests/*.rebis against the planner
kaos pleroma plan main    # what the declared world would do
kaos pleroma up           # cast it (rites converge)
kaos pleroma run          # the Demiurge: a background host for this project only
```

Modules in `modules/` are imported as `(# theatron/court)`. Runtime state is in
`state/` and is git-ignored.
