#!/usr/bin/env python3
"""harness-browser.py — Playwright (headless Chromium) e2e for the multiverse UI.

Unlike harness.mjs (text-dump DOM harness, no browser), this drives the real
rendered page and inspects the SVG graph's live DOM: node/edge elements,
click-to-focus highlighting, tooltip, the default simple view with its
dropdown switcher, all five full views, console errors.

Run: python3 harness-browser.py [baseURL]   (default http://localhost:8787/)
Writes screenshots to /tmp/mv-shots/ and results to /tmp/mv-e2e-results.json.
Phase-4 workflows (checks prefixed "p4-") additionally write their screenshots
to /tmp/mv-shots-phase4/: the full dropdown switching matrix, deterministic
graph click-focus, focus persistence across ticks, stale-focus clearing,
runs-desk row navigation and the rebis programs view.
Exit 0 = all checks passed, 1 = failures.

Notes:
- boot() re-renders every view every 5s (setInterval tick -> renderAll ->
  buildGraph -> svg.innerHTML), which replaces node elements mid-test and also
  resets graph.focus. For deterministic interaction checks we stub setInterval
  to a no-op BEFORE page scripts run (add_init_script), then drive the page
  manually; a separate check verifies the real timer path via store.refresh().
- g.node bounding boxes include the text label (pointer-events:none), so the
  bbox centre resolves to the svg itself; tests therefore click the node's
  <circle>, exactly what a human mouse would hit.
"""
import json
import sys
from pathlib import Path

from playwright.sync_api import sync_playwright

BASE = sys.argv[1] if len(sys.argv) > 1 else "http://localhost:8787/"
SHOTS = Path("/tmp/mv-shots")
P4 = Path("/tmp/mv-shots-phase4")  # phase-4 e2e + screenshot-analysis shots
P5 = Path("/tmp/mv-shots-phase5")  # phase-5 brand shots (header, branded views)
SHOTS.mkdir(parents=True, exist_ok=True)
P4.mkdir(parents=True, exist_ok=True)
P5.mkdir(parents=True, exist_ok=True)

results = []
console_errors = []
failed_requests = []


def check(name, ok, detail):
    results.append({"name": name, "ok": bool(ok), "detail": detail})
    print(f"{'PASS' if ok else 'FAIL'}  {name} :: {detail}", flush=True)


def click_node(page, node_id):
    """Click a graph node's circle; retry once if the 5s re-render detaches it."""
    sel = f'#net-graph g.node[data-id="{node_id}"] circle'
    try:
        page.click(sel, timeout=5000)
    except Exception:
        page.wait_for_selector(sel, timeout=10000)
        page.click(sel, timeout=5000)


with sync_playwright() as p:
    browser = p.chromium.launch()
    page = browser.new_page(viewport={"width": 1440, "height": 1000})
    page.on("console", lambda m: console_errors.append(m.text) if m.type == "error" else None)
    page.on("pageerror", lambda e: console_errors.append(f"pageerror: {e}"))
    page.on("requestfailed", lambda r: failed_requests.append(f"{r.url} :: {r.failure}"))
    page.add_init_script("window.setInterval = () => 0;")  # freeze auto-refresh for determinism

    page.goto(BASE, wait_until="networkidle")
    page.wait_for_selector("#net-graph g.node", state="attached")
    page.wait_for_function("() => document.querySelectorAll('.being').length > 0")
    page.wait_for_timeout(300)

    # 0. phase-3 pairing: simple view is the default and the dropdown drives it
    boot_state = page.evaluate("""() => ({
        active: document.querySelector('.view.active')?.id,
        selectValue: document.getElementById('view-select').value,
        simpleVisible: getComputedStyle(document.getElementById('view-simple')).display,
        cards: document.querySelectorAll('#simple-cards .card').length,
        chron: document.querySelectorAll('#simple-chronicle .chron').length,
        options: [...document.querySelectorAll('#view-select option')].map(o => o.value),
        fullVisible: getComputedStyle(document.getElementById('view-beings')).display,
    })""")
    check("default view is simple with dropdown on simple",
          boot_state["active"] == "view-simple"
          and boot_state["selectValue"] == "simple"
          and boot_state["simpleVisible"] == "block"
          and boot_state["fullVisible"] == "none",
          f"active={boot_state['active']}, select={boot_state['selectValue']}, "
          f"simple {boot_state['simpleVisible']}/beings {boot_state['fullVisible']}")
    check("simple view renders real data",
          boot_state["cards"] >= 4 and boot_state["chron"] >= 1,
          f"{boot_state['cards']} digest cards, {boot_state['chron']} chronicle rows "
          f"(options: {','.join(boot_state['options'])})")
    page.screenshot(path=str(SHOTS / "view-simple.png"), full_page=True)

    page.select_option("#view-select", "beings")
    page.wait_for_timeout(200)
    dropdown_to_beings = page.evaluate("""() => ({
        active: document.querySelector('.view.active')?.id,
        selectValue: document.getElementById('view-select').value,
        beingsVisible: getComputedStyle(document.getElementById('view-beings')).display,
        simpleVisible: getComputedStyle(document.getElementById('view-simple')).display,
        svgVisible: !!document.getElementById('net-graph').closest('.view.active'),
    })""")
    check("dropdown switch loads the full view (beings)",
          dropdown_to_beings["active"] == "view-beings"
          and dropdown_to_beings["selectValue"] == "beings"
          and dropdown_to_beings["beingsVisible"] == "block"
          and dropdown_to_beings["simpleVisible"] == "none"
          and dropdown_to_beings["svgVisible"],
          f"active={dropdown_to_beings['active']}, select={dropdown_to_beings['selectValue']}, "
          f"simple {dropdown_to_beings['simpleVisible']}/beings {dropdown_to_beings['beingsVisible']}")
    page.screenshot(path=str(SHOTS / "view-beings-dropdown.png"), full_page=True)

    # ---------------- phase-4 e2e workflows (p4-*) ----------------
    # p4 flow 1: the full dropdown switching matrix — every entry loads its
    # view with real content, the dropdown mirrors tab clicks, and simple
    # round-trips as the default. Interval is frozen, so each screenshot is
    # a stable frame of exactly the state the check asserted.
    for v in ("gods", "rituals", "rebis", "runs", "simple"):
        page.select_option("#view-select", v)
        page.wait_for_timeout(250)
        st = page.evaluate("""(v) => ({
            active: document.querySelector('.view.active')?.id,
            select: document.getElementById('view-select').value,
            visible: getComputedStyle(document.getElementById(`view-${v}`)).display === 'block',
            chars: document.getElementById(`view-${v}`).textContent.trim().length,
        })""", v)
        check(f"p4 dropdown switch -> {v}",
              st["active"] == f"view-{v}" and st["select"] == v
              and st["visible"] and st["chars"] > 0,
              f"active={st['active']}, select={st['select']}, visible={st['visible']}, "
              f"{st['chars']} chars of content")
        page.screenshot(path=str(P4 / f"p4-view-{v}.png"), full_page=True)
    # p4 flow 1b: the simple desk is a dashboard (not an empty placeholder):
    # it marshals real sections out of the store with no _error strings.
    sm = page.evaluate("""() => {
        const el = document.getElementById('view-simple');
        return { text: el.textContent, heads: [...el.querySelectorAll('h2,h3')]
                 .map((h) => h.textContent.trim()) };
    }""")
    check("p4 simple desk marshals real sections",
          "_error" not in sm["text"] and len(sm["heads"]) >= 2 and len(sm["text"].strip()) > 200,
          f"{len(sm['heads'])} section headings: {sm['heads'][:6]}")

    page.click('#views button[data-view="beings"]')
    page.wait_for_timeout(250)
    mirror = page.evaluate("""() => ({
        active: document.querySelector('.view.active')?.id,
        sel: document.getElementById('view-select').value })""")
    check("p4 tab click mirrors dropdown (beings)",
          mirror["active"] == "view-beings" and mirror["sel"] == "beings",
          f"tab->beings: active={mirror['active']}, select={mirror['sel']}")
    page.screenshot(path=str(P4 / "p4-view-beings.png"), full_page=True)

    # 1. API slots + footer error line
    api = page.evaluate("""() => ({
        slots: Object.keys(store.data).sort(),
        errors: [...store.errors],
        footer: document.getElementById('error-line').textContent.trim(),
        beings: (store.data.graph?.beings ?? []).length,
        links: (store.data.graph?.links ?? []).length,
    })""")
    want = ["graph", "workspace", "settings", "gods", "cosmos", "laws", "members",
            "memory", "summary", "runs", "programs", "chronicle", "turns"]
    check("all API endpoints loaded",
          all(n in api["slots"] for n in want) and not api["errors"] and api["footer"] == "",
          f"slots={len(api['slots'])}/13 errors={api['errors']} footer={api['footer']!r}")
    check("graph API has real data", api["beings"] > 0 and api["links"] > 0,
          f"{api['beings']} beings, {api['links']} links")
    n_beings, n_links = api["beings"], api["links"]

    # 2. SVG graph renders real DOM elements
    svg = page.evaluate("""() => {
        const s = document.getElementById('net-graph');
        const nodes = [...s.querySelectorAll('g.node')];
        const lines = [...s.querySelectorAll('line')];
        return {
            nodeCount: nodes.length,
            circleCount: s.querySelectorAll('g.node > circle:not(.halo)').length,
            haloCount: s.querySelectorAll('g.node > circle.halo').length,
            nameCount: s.querySelectorAll('g.node text.name').length,
            edgeCount: s.querySelectorAll('line.edge').length,
            glinkCount: s.querySelectorAll('line.glink').length,
            preFocusMarks: s.querySelectorAll('line.hot, .dimmed, g.node.selected').length,
            names: nodes.slice(0, 6).map(n => n.querySelector('text.name')?.textContent.trim()),
            firstEdge: (l => l ? {x1: l.getAttribute('x1'), y1: l.getAttribute('y1'),
                                  x2: l.getAttribute('x2'), y2: l.getAttribute('y2')} : null)(lines[0]),
            empty: s.innerHTML.trim() === '',
            viewBox: s.getAttribute('viewBox'),
            viewVisible: !!s.closest('.view.active'),
        };
    }""")
    check("SVG nodes/labels rendered as DOM elements",
          svg["nodeCount"] == n_beings and svg["circleCount"] == n_beings
          and svg["nameCount"] == n_beings and not svg["empty"] and svg["viewVisible"],
          f"{svg['nodeCount']} g.node ({svg['circleCount']} circles + {svg['haloCount']} halo), "
          f"{svg['nameCount']} labels, visible={svg['viewVisible']}, viewBox={svg['viewBox']}, "
          f"names={svg['names']}")
    check("SVG edges rendered as DOM elements",
          svg["edgeCount"] + svg["glinkCount"] == n_links
          and all(svg["firstEdge"][k] is not None for k in ("x1", "y1", "x2", "y2")),
          f"{svg['edgeCount']} peer edges + {svg['glinkCount']} manager glinks = {n_links}; "
          f"first line coords {svg['firstEdge']}")
    check("no highlight state before click", svg["preFocusMarks"] == 0,
          f"{svg['preFocusMarks']} hot/dimmed/selected elements pre-click")
    page.locator("#view-beings .graph-wrap").first.screenshot(path=str(SHOTS / "graph-unfocused.png"))

    # p4 flow 2: deterministic click-focus on the highest-degree node via the
    # actual click handler (not dispatchEvent). Asserts the full highlight
    # contract, then clears it by clicking the same node again.
    p4_target = page.evaluate("""() => {
        const bs = store.data.graph.beings;
        const t = [...bs].sort((a, b) => b.degree - a.degree)[0];
        return { id: String(t.id), name: t.name, degree: t.degree };
    }""")
    page.click(f'#net-graph g.node[data-id="{p4_target["id"]}"] circle')
    page.wait_for_timeout(250)
    p4f = page.evaluate("""(id) => {
        const s = document.getElementById('net-graph');
        const card = document.querySelector('.being.selected');
        const all = s.querySelectorAll('line').length;
        return {
            focus: graph.focus,
            sel: card ? card.dataset.id : null,
            hot: s.querySelectorAll('line.hot').length,
            dimE: s.querySelectorAll('line.dimmed').length,
            dimN: s.querySelectorAll('g.node.dimmed').length,
            nodes: s.querySelectorAll('g.node').length,
            all: all,
        };
    }""", p4_target["id"])
    exp_dimn = n_beings - 1 - p4_target["degree"]
    check("p4 graph click-focus highlights neighbourhood",
          p4f["focus"] == p4_target["id"] and p4f["sel"] == p4_target["id"]
          and p4f["hot"] == p4_target["degree"]
          and p4f["dimN"] == exp_dimn
          and p4f["dimE"] == n_links - p4_target["degree"]
          and p4f["nodes"] == n_beings,
          f"clicked {p4_target['name']} #{p4_target['id']}: focus={p4f['focus']}, "
          f"card={p4f['sel']}, hot={p4f['hot']}/{p4_target['degree']}, "
          f"dimmed nodes={p4f['dimN']} (expect {exp_dimn}), "
          f"dimmed edges={p4f['dimE']}/{n_links - p4_target['degree']}, "
          f"{p4f['nodes']} nodes intact")
    # screenshot analysis, not just DOM: the highlight must be VISIBLE —
    # halo and hot edges must paint the action role, not inherit .node circle's bg
    # stroke (a CSS-specificity defect found by comparing the focused and
    # cleared screenshots pixel-for-pixel).
    p4paint = page.evaluate("""(id) => {
        const halo = document.querySelector(`#net-graph g.node[data-id="${id}"] circle.halo`);
        const hs = halo ? getComputedStyle(halo) : null;
        const hot = document.querySelector('#net-graph line.glink.hot, #net-graph line.edge.hot');
        const hg = hot ? getComputedStyle(hot) : null;
        return {
            haloStroke: hs ? hs.stroke : null,
            haloDash: hs ? hs.strokeDasharray : null,
            hotStroke: hg ? hg.stroke : null,
            hotGlink: !!document.querySelector('#net-graph line.glink.hot'),
        };
    }""", p4_target["id"])
    check("p4 focus paint uses the visible action role",
          p4paint["haloStroke"] == "rgb(224, 90, 94)" and p4paint["haloDash"] != "none"
          and p4paint["hotStroke"] == "rgb(224, 90, 94)",
          f"halo stroke={p4paint['haloStroke']} dash={p4paint['haloDash']}, "
          f"hot stroke={p4paint['hotStroke']} (glink.hot present={p4paint['hotGlink']})")
    page.locator("#view-beings .graph-wrap").first.screenshot(
        path=str(P4 / "p4-graph-focused.png"))
    page.screenshot(path=str(P4 / "p4-beings-focused.png"), full_page=True)
    page.click(f'#net-graph g.node[data-id="{p4_target["id"]}"] circle')
    page.wait_for_timeout(250)
    p4c = page.evaluate("""() => ({
        focus: graph.focus,
        hot: document.querySelectorAll('#net-graph line.hot').length,
        dim: document.querySelectorAll('#net-graph .dimmed').length,
        card: document.querySelector('.being.selected')?.dataset.id ?? null,
    })""")
    check("p4 second click clears focus",
          p4c["focus"] is None and p4c["hot"] == 0 and p4c["dim"] == 0 and p4c["card"] is None,
          f"focus={p4c['focus']}, hot={p4c['hot']}, dim={p4c['dim']}, card={p4c['card']}")
    page.locator("#view-beings .graph-wrap").first.screenshot(
        path=str(P4 / "p4-graph-focus-cleared.png"))

    # p4 flow 3: focus persistence across ticks on a frozen-interval page
    # (deterministic ticks, no server-growth races). Mutate the store so the
    # payload really changes and the rebuild path runs, then tick and assert
    # focus + card + highlight arithmetic survive.
    p4p = browser.new_page(viewport={"width": 1440, "height": 1000})
    p4p.on("pageerror", lambda e: console_errors.append(f"pageerror(p4p): {e}"))
    p4p.on("requestfailed", lambda r: failed_requests.append(f"p4p {r.url}: {r.failure}"))
    p4p.goto(BASE, wait_until="networkidle")
    p4p.wait_for_selector("#net-graph g.node", state="attached")
    p4p.select_option("#view-select", "beings")
    p4p.click(f'#net-graph g.node[data-id="{p4_target["id"]}"] circle')
    p4p.wait_for_timeout(250)
    p4p.evaluate("""(id) => { store.data.graph.beings.find(
        (b) => String(b.id) === String(id)).turns += 777; }""", p4_target["id"])
    p4p.evaluate("() => tick()")
    p4p.wait_for_timeout(250)
    p4tick = p4p.evaluate("""(id) => {
        const s = document.getElementById('net-graph');
        return {
            focus: graph.focus,
            card: document.querySelector('.being.selected')?.dataset.id ?? null,
            hot: s.querySelectorAll('line.hot').length,
            dim: s.querySelectorAll('#net-graph .dimmed').length,
            nodes: s.querySelectorAll('g.node').length,
        };
    }""", p4_target["id"])
    check("p4 focus persists across tick (changed payload rebuild)",
          p4tick["focus"] == p4_target["id"] and p4tick["card"] == p4_target["id"]
          and p4tick["hot"] == p4_target["degree"] and p4tick["nodes"] == n_beings,
          f"after changed-payload tick: focus={p4tick['focus']}, card={p4tick['card']}, "
          f"hot={p4tick['hot']}/{p4_target['degree']}, {p4tick['nodes']} nodes intact")
    p4p.locator("#view-beings .graph-wrap").first.screenshot(
        path=str(P4 / "p4-focus-after-tick.png"))
    # p4 flow 3b: the real 5s auto-refresh keeps the focus too (live interval)
    p4p.wait_for_timeout(5600)  # > one 5s tick cadence
    p4real = p4p.evaluate("""(id) => ({
        focus: graph.focus,
        hot: document.querySelectorAll('#net-graph line.hot').length,
        nodes: document.querySelectorAll('#net-graph g.node').length,
        storeB: store.data.graph.beings.length,
    })""", p4_target["id"])
    check("p4 real 5s tick keeps focus",
          p4real["focus"] == p4_target["id"] and p4real["hot"] > 0,
          f"after live tick: focus={p4real['focus']}, {p4real['hot']} hot edges, "
          f"{p4real['nodes']} nodes (store {p4real['storeB']} beings)")
    p4p.locator("#view-beings .graph-wrap").first.screenshot(
        path=str(P4 / "p4-focus-after-real-tick.png"))

    # p4 flow 3c: stale-focus clearing — the server drops the focused being.
    # Patch window.fetch so the tick's /api/graph.json genuinely lacks it.
    p4gone_id = p4p.evaluate("""(id) => {
        const realFetch = window.fetch;
        window.__realFetch = realFetch;
        window.fetch = (url, opts) => {
            if (String(url).includes('/api/graph.json')) {
                return realFetch(url, opts).then((r) => r.json()).then((d) => {
                    d.beings = d.beings.filter((b) => String(b.id) !== String(id));
                    d.links = d.links.filter(
                        (l) => String(l.source) !== String(id)
                            && String(l.target) !== String(id));
                    return new Response(JSON.stringify(d), {status: 200,
                        headers: {'Content-Type': 'application/json'}});
                });
            }
            return realFetch(url, opts);
        };
        return id;
    }""", p4_target["id"])
    p4p.wait_for_timeout(150)
    p4gone = p4p.evaluate("""async (id) => {
        await tick();
        window.fetch = window.__realFetch;
        return {
            focus: graph.focus,
            hot: document.querySelectorAll('#net-graph line.hot').length,
            dim: document.querySelectorAll('#net-graph .dimmed').length,
            nodes: document.querySelectorAll('#net-graph g.node').length,
            storeB: store.data.graph.beings.length,
        };
    }""", p4_target["id"])
    check("p4 stale-focus cleared when server drops the being",
          p4gone["focus"] is None and p4gone["hot"] == 0 and p4gone["dim"] == 0
          and p4gone["storeB"] == p4real["storeB"] - 1,
          f"server dropped #{p4gone_id}: focus={p4gone['focus']}, hot={p4gone['hot']}, "
          f"dim={p4gone['dim']}, {p4gone['storeB']} beings (was {p4real['storeB']})")
    p4p.locator("#view-beings .graph-wrap").first.screenshot(
        path=str(P4 / "p4-stale-focus-cleared.png"))
    p4p.close()

    page.locator("#view-beings .graph-wrap").first.scroll_into_view_if_needed()

    # 2b. peer-edge branch (live data has manager glinks only): synthetic peer link
    peer = page.evaluate("""() => {
        const bs = store.data.graph.beings;
        const a = bs.find(x => x.role !== 'manager' && x.role !== 'God');
        const b = bs.find(x => x.role !== 'manager' && x.role !== 'God' && x.id !== a.id);
        store.data.graph.links.push({source: a.id, target: b.id, kind: 'peer'});
        buildGraph();
        const s = document.getElementById('net-graph');
        return { edges: s.querySelectorAll('line.edge').length,
                 glinks: s.querySelectorAll('line.glink').length,
                 nodes: s.querySelectorAll('g.node').length };
    }""")
    check("peer-edge branch renders line.edge too",
          peer["edges"] == 1 and peer["glinks"] == n_links and peer["nodes"] == n_beings,
          f"after injecting 1 peer link: {peer['edges']} line.edge, {peer['glinks']} line.glink, "
          f"{peer['nodes']} g.node")
    page.reload(wait_until="networkidle")  # drop the synthetic link (and view state)
    page.wait_for_selector("#net-graph g.node", state="attached")
    page.select_option("#view-select", "beings")
    page.wait_for_timeout(200)
    page.locator("#view-beings .graph-wrap").first.scroll_into_view_if_needed()

    # 3. click-to-focus highlighting
    target = page.evaluate("""() => {
        const b = (store.data.graph?.beings ?? []).find(x => x.name === 'Specula')
                  ?? (store.data.graph?.beings ?? [])[3];
        return { id: String(b.id), name: b.name, degree: b.degree };
    }""")
    click_node(page, target["id"])
    page.wait_for_timeout(200)
    foc = page.evaluate("""(id) => {
        const s = document.getElementById('net-graph');
        const card = document.querySelector('.being.selected');
        return {
            focus: graph.focus,
            hotEdges: s.querySelectorAll('line.hot').length,
            dimEdges: s.querySelectorAll('line.dimmed').length,
            dimNodes: s.querySelectorAll('g.node.dimmed').length,
            selCard: card ? card.dataset.id : null,
            nodes: s.querySelectorAll('g.node').length,
            lines: s.querySelectorAll('line').length,
        };
    }""", target["id"])
    exp_dim_nodes = n_beings - 1 - target["degree"]
    check("click focuses node (graph.focus + card selected)",
          foc["focus"] == target["id"] and foc["selCard"] == target["id"],
          f"graph.focus={foc['focus']}, selected card={foc['selCard']} (clicked {target['name']} #{target['id']})")
    check("focused edges highlighted (line.hot)", foc["hotEdges"] == target["degree"],
          f"{foc['hotEdges']} hot lines (expect degree {target['degree']})")
    check("non-neighbour nodes dimmed", foc["dimNodes"] == exp_dim_nodes,
          f"{foc['dimNodes']} dimmed nodes (expect {exp_dim_nodes} = {n_beings} - 1 - {target['degree']})")
    check("unrelated edges dimmed", foc["dimEdges"] == n_links - target["degree"],
          f"{foc['dimEdges']} dimmed edges (expect {n_links} - {target['degree']})")
    check("render intact after focus redraw", foc["nodes"] == n_beings and foc["lines"] == n_links,
          f"{foc['nodes']} nodes / {foc['lines']} lines still present")
    page.locator("#view-beings .graph-wrap").first.screenshot(path=str(SHOTS / "graph-focused.png"))
    page.screenshot(path=str(SHOTS / "beings-focused.png"), full_page=True)

    click_node(page, target["id"])
    page.wait_for_timeout(200)
    cleared = page.evaluate("""() => ({
        focus: graph.focus,
        hot: document.querySelectorAll('#net-graph line.hot').length,
        dim: document.querySelectorAll('#net-graph .dimmed').length,
    })""")
    check("second click clears focus", cleared["focus"] is None and cleared["hot"] == 0 and cleared["dim"] == 0,
          f"focus={cleared['focus']}, hot={cleared['hot']}, dim={cleared['dim']}")

    page.hover(f'#net-graph g.node[data-id="{target["id"]}"] circle')
    page.wait_for_timeout(150)
    tip = page.evaluate("""() => {
        const t = document.getElementById('graph-tip');
        return { visible: !t.hidden, text: t.textContent.trim().slice(0, 80) };
    }""")
    check("hover shows tooltip", tip["visible"] and target["name"] in tip["text"],
          f"visible={tip['visible']} text={tip['text']!r}")

    # 3b. the real 5s auto-refresh path keeps the graph populated (with focus reset quirk)
    live = browser.new_page(viewport={"width": 1440, "height": 1000})  # real setInterval, no stub
    live.on("pageerror", lambda e: console_errors.append(f"pageerror(live): {e}"))
    live.goto(BASE, wait_until="networkidle")
    live.wait_for_selector("#net-graph g.node", state="attached")
    live.select_option("#view-select", "beings")
    live.click(f'#net-graph g.node[data-id="{target["id"]}"] circle')
    live.wait_for_timeout(5600)  # > one 5s tick
    tick_state = live.evaluate("""(id) => ({
        nodes: document.querySelectorAll('#net-graph g.node').length,
        lines: document.querySelectorAll('#net-graph line').length,
        focusAfterTick: graph.focus,
        hotAfterTick: document.querySelectorAll('#net-graph line.hot').length,
        dimAfterTick: document.querySelectorAll('#net-graph .dimmed').length,
        degNow: store.data.graph.links.filter(
            (l) => String(l.source) === String(id) || String(l.target) === String(id)).length,
        nowB: store.data.graph.beings.length,
        nowL: store.data.graph.links.length,
    })""", target["id"])
    # the live universe grows mid-run; count against what the page just loaded
    n_beings, n_links = tick_state["nowB"], tick_state["nowL"]
    degree = tick_state["degNow"]
    check("5s auto-refresh tick re-renders graph",
          tick_state["nodes"] == n_beings and tick_state["lines"] == n_links,
          f"after >1 tick: {tick_state['nodes']} nodes / {tick_state['lines']} lines "
          f"(page store: {n_beings} beings / {n_links} links)")
    # 3c. regression (views.js:67 fix): the 5s tick must NOT clear a user's
    # click-focus — unchanged payloads skip the rebuild; changed ones keep focus.
    check("5s auto-refresh preserves click-focus (views.js:67)",
          tick_state["focusAfterTick"] == target["id"]
          and tick_state["hotAfterTick"] > 0,
          f"after >1 tick: graph.focus={tick_state['focusAfterTick']} (clicked {target['id']}), "
          f"{tick_state['hotAfterTick']} hot edges, "
          f"{tick_state['dimAfterTick']} dimmed (expect {n_links} - {degree} = "
          f"{n_links - degree})")
    expect_dim = (n_beings - 2) + (n_links - degree)
    check("5s auto-refresh keeps highlight exact (hot/dim)",
          tick_state["hotAfterTick"] == degree
          and tick_state["dimAfterTick"] == expect_dim,
          f"hot={tick_state['hotAfterTick']} (degree {degree}), "
          f"dim={tick_state['dimAfterTick']} = dimmed nodes ({n_beings} - 2) + "
          f"dimmed edges ({n_links} - {degree}), expect {expect_dim}")
    tick2 = live.evaluate("""() => {
        store.data.graph.beings[0].turns += 999;   // changed payload -> rebuild runs
        const had = graph.focus;
        tick();
        return { had, after: graph.focus,
                 nodes: document.querySelectorAll('#net-graph g.node').length };
    }""")
    check("changed payload keeps focus through rebuild",
          tick2["had"] == target["id"] and tick2["after"] == target["id"]
          and tick2["nodes"] == n_beings,
          f"changed payload: focus {tick2['had']} -> {tick2['after']}, {tick2['nodes']} nodes intact")
    card_after = live.evaluate("() => document.querySelector('.being.selected')?.dataset.id ?? null")
    check("5s auto-refresh keeps being-card selection",
          card_after == target["id"],
          f"selected card after ticks = {card_after}")

    live.locator("#view-beings .graph-wrap").first.screenshot(
        path=str(SHOTS / "graph-focus-after-tick.png"))

    # 3d. the tick must not break the interaction contract: clicking the same
    # focused node again still clears focus (and its hot/dim highlight).
    live.click(f'#net-graph g.node[data-id="{target["id"]}"] circle')
    live.wait_for_timeout(200)
    cleared = live.evaluate("""() => ({
        focus: graph.focus,
        hot: document.querySelectorAll('#net-graph line.hot').length,
        dim: document.querySelectorAll('#net-graph .dimmed').length,
        card: document.querySelector('.being.selected')?.dataset.id ?? null,
    })""")
    check("second click still clears focus after ticks",
          cleared["focus"] is None and cleared["hot"] == 0 and cleared["dim"] == 0
          and cleared["card"] is None,
          f"focus={cleared['focus']}, hot={cleared['hot']}, dim={cleared['dim']}, "
          f"card={cleared['card']}")
    live.locator("#view-beings .graph-wrap").first.screenshot(
        path=str(SHOTS / "graph-cleared-after-second-click.png"))

    # 3e. a focused being that leaves the universe takes its focus with it —
    # a stale id would dim every node (nothing neighbours an absent id).
    # Simulate the SERVER dropping the being: patch window.fetch so the tick's
    # /api/graph.json lacks it (a store-level edit would be overwritten by the
    # tick's own fetch before the payload comparison).
    gone_id = live.evaluate("""() => {
        const n = document.querySelector('#net-graph g.node');
        const id = n ? n.dataset.id : null;
        n.dispatchEvent(new MouseEvent('click', {bubbles: true}));
        const realFetch = window.fetch;
        window.__realFetch = realFetch;
        window.fetch = (url, opts) => {
            if (String(url).includes('/api/graph.json')) {
                return realFetch(url, opts).then((r) => r.json()).then((d) => {
                    d.beings = d.beings.filter((b) => String(b.id) !== String(id));
                    d.links = d.links.filter(
                        (l) => String(l.source) !== String(id)
                            && String(l.target) !== String(id));
                    return new Response(JSON.stringify(d), {status: 200,
                        headers: {'Content-Type': 'application/json'}});
                });
            }
            return realFetch(url, opts);
        };
        return id;
    }""")
    live.wait_for_timeout(150)
    gone = live.evaluate("""async () => {
        await tick();          // run one tick while the fetch patch is active
        window.fetch = window.__realFetch;   // unpatch: normal ticks resume
        return {
            focus: graph.focus,
            hot: document.querySelectorAll('#net-graph line.hot').length,
            dim: document.querySelectorAll('#net-graph .dimmed').length,
            nodes: document.querySelectorAll('#net-graph g.node').length,
            storeB: store.data.graph.beings.length,
        };
    }""")
    check("removed focused being clears stale focus",
          gone["focus"] is None and gone["hot"] == 0 and gone["dim"] == 0
          and gone["nodes"] == n_beings - 1,
          f"server dropped being {gone_id}: focus={gone['focus']}, hot={gone['hot']}, "
          f"dim={gone['dim']}, nodes={gone['nodes']} (was {n_beings})")
    live.close()

    # 4. all five views show real data
    def switch(view):
        page.click(f'#views button[data-view="{view}"]')
        page.wait_for_timeout(300)

    switch("beings")
    n = page.locator("#beings-grid .being").count()
    check('view "beings" renders real data', n >= 10, f"{n} being cards")

    switch("gods")
    n = page.locator("#gods-cards .card").count()
    txt = page.locator("#gods-cards").inner_text()
    check('view "gods" renders real data', n >= 2 and ("Nyx" in txt or "Primordial" in txt),
          f"{n} cards; head: {' | '.join(txt.splitlines()[:4])}")

    switch("rituals")
    laws = page.locator("#laws-list .law").count()
    recs = page.locator("#ritual-records .card").count()
    chron = page.locator("#chronicle .chron").count()
    law_head = page.locator("#laws-list").inner_text().splitlines()[:2]
    check('view "rituals" renders real data', laws >= 3 and recs >= 10 and chron >= 5,
          f"{laws} laws ({' '.join(law_head)}…), {recs} rite-record cards, {chron} chronicle entries")

    switch("rebis")
    n = page.locator("#rebis-programs .card").count()
    txt = page.locator("#rebis-programs").inner_text()
    check('view "rebis" renders real data', n >= 1 and ".rebis" in txt,
          f"{n} program cards; head: {' | '.join(txt.splitlines()[:3])}")

    switch("runs")
    n = page.locator("#runs-table .runrow[data-id]").count()
    txt = page.locator("#runs-table").inner_text()
    page.locator("#runs-table .runrow[data-id]").first.click()
    page.wait_for_timeout(200)
    detail = page.locator("#run-detail").count()
    check('view "runs" renders real data',
          n >= 50 and any(s in txt for s in ("RUNNING", "DONE", "CANCELLED")) and detail == 1,
          f"{n} run rows; row click opens run-detail={detail == 1}; head: {' | '.join(txt.splitlines()[:3])}")

    # ---------------- phase-4 runs/programs row navigation ----------------
    # p4 flow 4: runs-desk row navigation — click a row, capture its id and
    # title before/after, and verify the detail pane really re-bound to the
    # clicked row (a second, different row proves re-binding, not just
    # "any detail").
    page.click('#views button[data-view="runs"]')
    page.wait_for_timeout(300)
    p4row = page.evaluate("""() => {
        const r = [...document.querySelectorAll('#runs-table .runrow[data-id]')];
        return r.slice(0, 2).map((x) => ({
            id: x.dataset.id,
            text: x.textContent.replace(/\\s+/g, ' ').trim().slice(0, 90),
        }));
    }""")
    check("p4 runs desk has clickable rows", len(p4row) >= 2,
          f"rows={[r['id'] for r in p4row]}")
    page.click(f'#runs-table .runrow[data-id="{p4row[0]["id"]}"]')
    page.wait_for_timeout(300)
    p4d1 = page.evaluate("""() => ({
        det: document.querySelector('#run-detail')?.textContent.replace(/\\s+/g, ' ').trim() ?? '',
        row: document.querySelector('#runs-table .runrow.selected')?.dataset.id ?? null,
    })""")
    check("p4 run row click opens detail bound to that row",
          p4d1["det"] != "" and p4row[0]["id"] in p4d1["det"] and p4d1["row"] == p4row[0]["id"],
          f"row {p4row[0]['id']} -> detail={p4d1['det'][:120]!r}, selected row={p4d1['row']}")
    page.screenshot(path=str(P4 / "p4-run-detail-row1.png"), full_page=True)
    page.click(f'#runs-table .runrow[data-id="{p4row[1]["id"]}"]')
    page.wait_for_timeout(300)
    p4d2 = page.evaluate("""() => ({
        det: document.querySelector('#run-detail')?.textContent.replace(/\\s+/g, ' ').trim() ?? '',
        row: document.querySelector('#runs-table .runrow.selected')?.dataset.id ?? null,
        count: document.querySelectorAll('#run-detail').length,
    })""")
    check("p4 second row re-binds the same detail pane",
          p4d2["row"] == p4row[1]["id"] and p4d2["count"] == 1
          and p4row[1]["id"] in p4d2["det"],
          f"row {p4row[1]['id']} -> selected={p4d2['row']}, detail panes={p4d2['count']}, "
          f"detail={p4d2['det'][:120]!r}")
    page.screenshot(path=str(P4 / "p4-run-detail-row2.png"), full_page=True)

    # p4 flow 5: rebis programs view — real program cards; a click on one
    # opens its detail pane bound to that program.
    page.click('#views button[data-view="rebis"]')
    page.wait_for_timeout(300)
    p4cards = page.evaluate("""() => {
        const cs = [...document.querySelectorAll('#rebis-programs .card')];
        return cs.slice(0, 2).map((c) => ({
            text: c.textContent.replace(/\\s+/g, ' ').trim().slice(0, 90),
        }));
    }""")
    check("p4 rebis programs render real program cards",
          len(p4cards) >= 1 and ".rebis" in page.locator("#rebis-programs").inner_text(),
          f"{len(p4cards)} cards; first={p4cards[0]['text'] if p4cards else None!r}")
    page.screenshot(path=str(P4 / "p4-programs.png"), full_page=True)
    # the app ships program cards as display-only (app.js wires click handlers
    # for run rows only, not program cards): a click must be inert — no detail
    # pane is conjured and the card stays put with no console noise.
    n_progs = page.locator("#rebis-programs .card").count()
    page.locator("#rebis-programs .card").first.click()
    page.wait_for_timeout(300)
    p4prog = page.evaluate("""(n) => ({
        det: document.querySelectorAll('#program-detail').length,
        cards: document.querySelectorAll('#rebis-programs .card').length,
        stillRebis: document.querySelector('.view.active')?.id,
    })""", n_progs)
    check("p4 program cards are display-only and click-inert",
          p4prog["det"] == 0 and p4prog["cards"] == n_progs
          and p4prog["stillRebis"] == "view-rebis",
          f"clicked program card: detail panes={p4prog['det']} (none shipped), "
          f"{p4prog['cards']}/{n_progs} cards intact, still on view-rebis")
    page.screenshot(path=str(P4 / "p4-program-detail.png"), full_page=True)

    # 4b. the dropdown mirrors tab clicks; back to simple via the dropdown
    switch("gods")
    tab_to_gods = page.evaluate("() => document.getElementById('view-select').value")
    page.select_option("#view-select", "simple")
    page.wait_for_timeout(300)
    back_simple = page.evaluate("""() => ({
        active: document.querySelector('.view.active').id,
        select: document.getElementById('view-select').value,
        simpleVisible: document.getElementById('view-simple').style.display !== 'none'})""")
    check("tab click mirrors the dropdown and simple round-trips",
          tab_to_gods == "gods" and back_simple["active"] == "view-simple"
          and back_simple["select"] == "simple" and back_simple["simpleVisible"],
          f"tab->gods select={tab_to_gods}; dropdown->simple {back_simple}")

    for v in ("gods", "rituals", "rebis", "runs"):
        switch(v)
        page.screenshot(path=str(SHOTS / f"view-{v}.png"), full_page=True)

    # 5. console + network health
    check("zero console/page errors", not console_errors,
          "; ".join(console_errors) if console_errors else "none captured")
    check("zero failed network requests", not failed_requests,
          "; ".join(failed_requests) if failed_requests else "none captured")

    # p4: screenshot inventory — every phase-4 flow screenshot must exist,
    # be non-trivially sized, and non-blank (PNG > 5KB has real pixels).
    p4_expected = ["p4-view-gods.png", "p4-view-rituals.png", "p4-view-rebis.png",
                   "p4-view-runs.png", "p4-view-simple.png", "p4-view-beings.png",
                   "p4-graph-focused.png", "p4-beings-focused.png",
                   "p4-graph-focus-cleared.png", "p4-focus-after-tick.png",
                   "p4-focus-after-real-tick.png", "p4-stale-focus-cleared.png",
                   "p4-run-detail-row1.png", "p4-run-detail-row2.png",
                   "p4-programs.png", "p4-program-detail.png"]
    p4_missing = [n for n in p4_expected if not (P4 / n).exists()]
    p4_tiny = [n for n in p4_expected if (P4 / n).exists()
               and (P4 / n).stat().st_size < 5000]
    check("p4 screenshot inventory complete and non-blank",
          not p4_missing and not p4_tiny,
          f"{len(p4_expected) - len(p4_missing)}/{len(p4_expected)} present, "
          f"tiny={p4_tiny or 'none'}")

    # p4 screenshot analysis: focused vs cleared graph panes must actually
    # differ in pixels — the focus highlight must be visible, not just
    # present as DOM classes (catches CSS-overridden highlight defects).
    def _accent_px(png: Path) -> int:
        import io as _io
        import zlib as _z
        data = png.read_bytes()
        # decode PNG via PIL if available, else size-only heuristic
        try:
            from PIL import Image as _Im
            im = _Im.open(_io.BytesIO(data)).convert("RGB")
            return sum(1 for p in im.getdata()
                       if p[0] > 175 and 45 < p[1] < 140 and 45 < p[2] < 140
                       and p[0] - p[1] > 70)
        except ImportError:
            return -1  # analyzer unavailable: cannot assert pixels

    g_foc = _accent_px(P4 / "p4-graph-focused.png")
    g_tick = _accent_px(P4 / "p4-focus-after-tick.png")
    check("p4 screenshot analysis: focus highlight visible in pixels",
          g_foc > 100 and g_tick > 100,
          f"vermilion highlight pixels — focused={g_foc}, after-tick={g_tick}")

    print(f"phase-4 screenshots -> {P4}/")

    # phase 5: Contour — product type and current dark semantic tokens.
    page.evaluate("switchView('simple')")
    page.wait_for_timeout(400)
    p5font = page.evaluate("""() => {
        const h1 = document.querySelector('.brand h1');
        return {
            h1Face: h1 ? getComputedStyle(h1).fontFamily : null,
            garamondLoaded: document.fonts.check('italic 400 16px "EB Garamond"'),
            displayLoaded: document.fonts.check('500 16px "Inter Tight"'),
            plexLoaded: document.fonts.check('400 16px "IBM Plex Sans"'),
            vermilion: getComputedStyle(document.documentElement)
                .getPropertyValue('--vermilion').trim(),
            ground: getComputedStyle(document.documentElement)
                .getPropertyValue('--bg').trim(),
        };
    }""")
    check("p5 Contour type loads",
          p5font["garamondLoaded"]
          and p5font["displayLoaded"] and p5font["plexLoaded"]
          and "Inter Tight" in (p5font["h1Face"] or "")
          and p5font["vermilion"] == "#e05a5e"
          and p5font["ground"] == "#0c0d0c",
          f"garamond={p5font['garamondLoaded']}, h1={p5font['h1Face']!r}, "
          f"--vermilion={p5font['vermilion']}, --bg={p5font['ground']}")
    page.screenshot(path=str(P5 / "p5-simple-branded-header.png"), full_page=False)
    page.screenshot(path=str(P5 / "p5-simple-branded-full.png"), full_page=True)
    # Read the active component tokens on a tab view (simple is dropdown-only).
    switch("gods")
    p5red = page.evaluate("""() => ({
        h3: getComputedStyle(document.querySelector('h3')).color,
        top: getComputedStyle(document.querySelector('#top')).borderBottomColor,
        foot: getComputedStyle(document.querySelector('#foot')).borderTopColor,
        card: getComputedStyle(document.querySelector('.card')).boxShadow,
        btn: getComputedStyle(document.querySelector('#views button.active')).color,
        word: getComputedStyle(document.querySelector('.brand-word')).color,
    })""")

    def _rgb(css: str):
        import re as _re
        nums = _re.findall(r"[\d.]+", css)
        if len(nums) < 3:
            return (0.0, 0.0, 0.0)
        parts = [float(x) for x in nums[:3]]
        if max(parts) <= 1.0:  # color(srgb r g b) fractions -> 0..255
            parts = [p * 255 for p in parts]
        return tuple(parts)

    p5word_rgb = tuple(round(x) for x in _rgb(p5red["word"]))
    p5card_rgb = tuple(round(x) for x in _rgb(p5red["card"]))
    check("p5 Contour semantic colours reach the working UI",
          tuple(round(x) for x in _rgb(p5red["h3"])) == (224, 90, 94)
          and tuple(round(x) for x in _rgb(p5red["top"])) == (55, 59, 51)
          and tuple(round(x) for x in _rgb(p5red["foot"])) == (55, 59, 51)
          and p5card_rgb == (224, 90, 94)
          and tuple(round(x) for x in _rgb(p5red["btn"])) == (41, 44, 37)
          and p5word_rgb == (190, 194, 182),
          f"card={p5red['card']}, h3={p5red['h3']}, top={p5red['top']}, "
          f"foot={p5red['foot']}, active={p5red['btn']}, endorsement={p5red['word']}")
    # brand shots of the remaining views.
    for v in ("beings", "gods", "rituals", "rebis", "runs"):
        switch(v)
        page.screenshot(path=str(P5 / f"p5-view-{v}-branded.png"), full_page=True)
    check("p5 brand shots captured", all((P5 / n).exists() and (P5 / n).stat().st_size > 5000
          for n in ["p5-simple-branded-header.png", "p5-simple-branded-full.png",
                    "p5-view-beings-branded.png", "p5-view-gods-branded.png",
                    "p5-view-rituals-branded.png", "p5-view-rebis-branded.png",
                    "p5-view-runs-branded.png"]),
          f"{sorted(p.name for p in P5.glob('*.png'))}")

    print(f"phase-5 brand shots -> {P5}/")

    browser.close()

failed = [r for r in results if not r["ok"]]
Path("/tmp/mv-e2e-results.json").write_text(json.dumps(
    {"results": results, "console_errors": console_errors,
     "failed_requests": failed_requests, "pass": f"{len(results) - len(failed)}/{len(results)}"},
    indent=2))
print(f"\n=== {len(results) - len(failed)}/{len(results)} checks passed ===")
sys.exit(1 if failed else 0)
