# kaos · multiverse UI

A web interface for the kaos God workspace: Gods, beings (agents and their
network graph), rituals (universe rites), and Rebis programs/runs — all wired
to the real store under `~/.kaos/sessions/god/.universe`, the session context,
and the Rebis run desk. No mocks: what the UI shows is what the files say.

## Launch

```bash
cd kaos-visual/multiverse
./serve.sh              # starts the server on http://localhost:8787
```

Then open **http://localhost:8787**.

`serve.sh` kills any prior instance (`.server.pid`), starts `refresher.py`
with nohup, and smoke-checks index/css/js/summary endpoints. Logs go to
`/tmp/mv-server.log`. Stop with `kill $(cat .server.pid)`.

Run it any other way you like — it is a plain stdlib Python server:

```bash
python3 refresher.py            # foreground, default port 8787
python3 refresher.py --port 9000 --verbose
```

## Views

- **Beings** — every agent in the God session (name, role, model, turn count,
  degree) plus the network graph drawn from `network/graph.json`.
- **Gods** — the multiverse catalogue (`gods/index.json`) and every God in the
  origin universe's members.
- **Rituals** — the laws that bind every being (`origin/laws/`) and the
  chronicle of origin (folded universe memory), plus per-being rite records
  under `origin/rites/<agent>/`.
- **Rebis** — the repo's `.rebis` programs plus the session's orchestration
  source, with sizes and line counts.
- **Runs** — the Rebis run desk (`~/.kaos/runs/run-*.txt`), newest first,
  with a detail pane per run (state, lane, model, cwd, paths, errors).

## Verify

A headless DOM harness (no browser needed) checks that every view fills with
real data and no renderer errors surface:

```bash
node harness.mjs
```

It prints per-view counts (beings, gods, laws, chronicle rows, programs, run
rows), the rendered header/footer lines, and ends `HARNESS-PASS` on success.

## Files

| file | role |
| --- | --- |
| `refresher.py` | stdlib HTTP server + adapters from store/context/runs to JSON |
| `index.html` | shell: header, nav, five views, footer |
| `multiverse.css` | the visual language |
| `api.js` | fetch + cache helpers |
| `views.js` | renderers for beings, gods, rituals, graph |
| `app.js` | view switching, rebis + runs renderers, boot |
| `harness.mjs` | headless DOM verification |
| `serve.sh` | launch/relaunch on :8787 |
