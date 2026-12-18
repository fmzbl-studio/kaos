/* views.js — simple digest, beings, network graph, universe memory */
"use strict";

const COLORS = {
  "God": "var(--gold)",
  "abraxas": "var(--gold)",
  "manager": "var(--violet)",
  "worker": "var(--cyan)",
  "peer": "var(--green)",
  "default": "var(--blue)",
};

const colorFor = (b) => COLORS[b.role] ?? COLORS[b.name] ?? COLORS.default;

function renderBeings() {
  const el = $("beings-grid");
  const beings = store.data.graph?.beings ?? [];
  if (!beings.length) { el.innerHTML = `<p class="dim">no beings found.</p>`; return; }
  el.innerHTML = beings.map((b) => `
    <div class="card being" data-id="${esc(b.id)}">
      <div class="card-title">
        <span class="dot" style="background:${colorFor(b)}"></span>
        <span>${esc(b.name)}</span>
        <span class="badge">${esc(b.role)}</span>
      </div>
      <div class="model">${esc(b.model)}</div>
      <div class="kv">
        <span>turns <b>${b.turns}</b></span>
        <span>degree <b>${b.degree}</b></span>
      </div>
      <div class="task">${esc(b.task)}</div>
    </div>`).join("");
  el.querySelectorAll(".being").forEach((n) =>
    n.addEventListener("click", () => focusBeing(n.dataset.id)));
  // the rebuild above wipes inline state; re-apply the focus highlight so the
  // card stays selected across the 5s auto-refresh, matching the SVG.
  if (graph.focus != null)
    el.querySelectorAll(".being").forEach((n) =>
      n.classList.toggle("selected", n.dataset.id === String(graph.focus)));
}

/* --- network graph (plain SVG, no deps) ----------------------------- */

const graph = { nodes: [], links: [], raf: null, focus: null, sig: null };

function buildGraph() {
  const g = store.data.graph ?? {};
  const beings = g.beings ?? [];
  const links = g.links ?? [];

  // A rebuild redraws the whole SVG and used to drop a user's click-focus
  // with it. When the payload is unchanged — the 5s auto-refresh asking
  // again — keep the live SVG exactly as it is. When the payload did change,
  // rebuild but keep graph.focus: drawGraph() re-applies the highlight to
  // the new geometry, so a focused being stays focused across real updates.
  const sig = JSON.stringify([beings, links]);
  if (sig === graph.sig) return;
  graph.sig = sig;

  const W = 900, H = 420;
  const cx = W / 2, cy = H / 2;

  // god/manager near the centre, peers on a ring by id order.
  const R = Math.min(W, H) * 0.36;
  const ordered = [...beings].sort((a, b) =>
    (a.role === "God" ? -1 : a.role === "manager" ? 0 : 1) -
    (b.role === "God" ? -1 : b.role === "manager" ? 0 : 1));
  graph.nodes = ordered.map((b, i) => {
    const onRing = b.role !== "God" && b.role !== "manager";
    const ang = (i / Math.max(1, ordered.length)) * Math.PI * 2 - Math.PI / 2;
    return {
      ...b,
      x: onRing ? cx + R * Math.cos(ang) : cx,
      y: onRing ? cy + R * Math.sin(ang) : cy,
      vx: 0, vy: 0,
    };
  });
  const byId = new Map(graph.nodes.map((n) => [n.id, n]));
  graph.links = links
    .filter((l) => byId.has(l.source) && byId.has(l.target))
    .map((l) => ({ ...l, a: byId.get(l.source), b: byId.get(l.target) }));
  // A being that left the universe takes its focus with it; the stale id
  // would otherwise dim every node (nothing is a neighbour of an absent id).
  if (graph.focus != null && !byId.has(graph.focus)) {
    graph.focus = null;
    document.querySelectorAll(".being.selected").forEach((el) =>
      el.classList.remove("selected"));
  }
  drawGraph();
}

function edgeKind(l) {
  if (l.kind === "manager") return "glink";
  return "edge";
}

function drawGraph() {
  const svg = $("net-graph");
  const parts = [];
  for (const l of graph.links) {
    const cls = edgeKind(l);
    const hot = graph.focus && (l.source === graph.focus || l.target === graph.focus);
    const dim = graph.focus && !hot;
    parts.push(`<line class="${cls}${hot ? " hot" : ""}${dim ? " dimmed" : ""}"
      x1="${l.a.x}" y1="${l.a.y}" x2="${l.b.x}" y2="${l.b.y}"/>`);
  }
  for (const n of graph.nodes) {
    const r = n.role === "God" || n.role === "manager" ? 11 : 7 + Math.min(6, n.degree);
    const dim = graph.focus && n.id !== graph.focus &&
      !graph.links.some((l) => (l.source === graph.focus && l.target === n.id) ||
                               (l.target === graph.focus && l.source === n.id));
    parts.push(`<g class="node${dim ? " dimmed" : ""}" data-id="${esc(n.id)}">
      <circle cx="${n.x}" cy="${n.y}" r="${r}" fill="${colorFor(n)}"/>
      ${n.role === "God" || n.role === "manager"
        ? `<circle class="halo" cx="${n.x}" cy="${n.y}" r="${r + 5}"/>` : ""}
      <text class="name" x="${n.x + r + 5}" y="${n.y + 4}">${esc(n.name)}</text>
    </g>`);
  }
  svg.innerHTML = parts.join("");
  svg.querySelectorAll(".node").forEach((gEl) => {
    gEl.addEventListener("click", () => focusBeing(gEl.dataset.id));
    gEl.addEventListener("mousemove", (ev) => showTip(ev, gEl.dataset.id));
    gEl.addEventListener("mouseleave", hideTip);
  });
}

function showTip(ev, id) {
  const tip = $("graph-tip");
  const n = graph.nodes.find((x) => x.id === id);
  if (!n) return;
  tip.hidden = false;
  tip.innerHTML = `<div class="tip-title">${esc(n.name)} <span class="badge">${esc(n.role)}</span></div>
    <div class="tip-dim">${esc(n.model)}</div>
    <div class="tip-dim">${n.turns} turns · degree ${n.degree}</div>
    <div>${esc(n.task).slice(0, 180)}</div>`;
  const wrap = tip.parentElement.getBoundingClientRect();
  tip.style.left = Math.min(ev.clientX - wrap.left + 12, wrap.width - 310) + "px";
  tip.style.top = (ev.clientY - wrap.top + 12) + "px";
}

function hideTip() { const t = $("graph-tip"); if (t) t.hidden = true; }

function focusBeing(id) {
  graph.focus = graph.focus === id ? null : id;
  document.querySelectorAll(".being").forEach((el) =>
    el.classList.toggle("selected", el.dataset.id === graph.focus));
  drawGraph();
}

/* --- simple view: one glance at the whole store ---------------------- */

function renderSimple() {
  const el = $("simple-cards");
  if (!el) return;
  const beings = store.data.graph?.beings ?? [];
  const runs = store.data.runs?.runs ?? [];
  const progs = store.data.programs?.programs ?? [];
  const gods = store.data.gods?.gods ?? [];
  const laws = store.data.laws?.laws ?? [];
  const running = runs.filter((r) => r.state === "RUN");
  const done = runs.filter((r) => r.state === "DONE").length;
  const cards = [
    {
      cls: "being", dot: "var(--cyan)", name: "Beings",
      line1: `${beings.length} beings · ${gods.length} gods · ${laws.length} laws`,
      line2: (store.data.summary?.text ?? "").slice(0, 120),
    },
    {
      cls: "run", dot: "var(--green)", name: "Runs",
      line1: `${runs.length} runs · ${running.length} running · ${done} done`,
      line2: running.length
        ? running.map((r) => `#${r.id} ${r.cwd ?? ""}`).slice(0, 3).join(" · ")
        : "the desk is quiet.",
    },
    {
      cls: "program", dot: "var(--violet)", name: "Rebis",
      line1: `${progs.length} programs`,
      line2: progs.map((p) => p.name).slice(0, 3).join(" · ") || "no .rebis programs found.",
    },
    {
      cls: "chron", dot: "var(--gold)", name: "Rituals",
      line1: `${laws.length} laws bind the universe`,
      line2: (store.data.laws?.laws ?? []).map((l) => l.name ?? "law").slice(0, 3).join(" · ")
        || "no laws decreed.",
    },
  ];
  el.innerHTML = cards.map((c) => `
    <div class="card simple">
      <div class="card-title">
        <span class="dot" style="background:${c.dot}"></span>
        <span>${esc(c.name)}</span>
      </div>
      <div class="kv"><span>${esc(c.line1)}</span></div>
      <div class="first dim">${esc(c.line2)}</div>
    </div>`).join("");
  // latest chronicle entries, head of the Rituals chronicle (most recent first)
  const entries = (store.data.chronicle?.entries ?? []).slice(0, 6);
  $("simple-chronicle").innerHTML = entries.length ? entries.map((e) => `
    <div class="chron ${esc(e.verb)}">
      <span class="t">${clock(e.at)}</span>
      <span class="who">${esc(e.subject)}</span>
      <span class="what"><span class="verb">${esc(e.verb)}</span> <span class="obj">${esc(e.object)}</span> — ${esc(e.note ?? "")}</span>
    </div>`).join("")
    : `<p class="dim">the chronicle is silent.</p>`;
}

/* --- universe memory ------------------------------------------------- */

function renderMemoryPanes() {
  const m = store.data.memory?.memory ?? "";
  for (const preId of ["memory-pre", "memory-pre-gods"]) {
    const el = $(preId);
    if (el) el.textContent = m || "the universe has not folded anything yet.";
  }
}

/* --- gods ------------------------------------------------------------- */

function renderGods() {
  const el = $("gods-cards");
  if (!el) return;
  const g = store.data.gods ?? {};
  const cards = [];
  for (const god of g.gods ?? []) {
    cards.push(`
      <div class="card">
        <div class="card-title">
          <span class="dot" style="background:var(--gold)"></span>
          <span>${esc(god.name ?? god.id)}</span>
          <span class="badge gold">god</span>
        </div>
        <div class="kv">
          <span>agents <b>${god.agents ?? 0}</b></span>
          <span>open <b>${god.open ? "yes" : "no"}</b></span>
        </div>
        <div class="first mono">${esc(god.id ?? "")}</div>
        <div class="first dim">${esc(god.cwd ?? "")}</div>
      </div>`);
  }
  const mv = store.data.summary?.multiverse?.multiverses ?? [];
  for (const m of mv) {
    cards.push(`
      <div class="card">
        <div class="card-title">
          <span class="dot" style="background:var(--violet)"></span>
          <span>${esc(m.name ?? m.id)}</span>
          <span class="badge violet">multiverse</span>
        </div>
        <div class="kv">
          <span>id <b class="mono">${esc(m.id ?? "—")}</b></span>
          <span>open <b>${esc(store.data.summary?.multiverse?.open ?? "—")}</b></span>
        </div>
      </div>`);
  }
  el.innerHTML = cards.length ? cards.join("")
    : `<p class="dim">the catalogue is empty.</p>`;
}

/* --- rituals: laws + chronicle ----------------------------------------- */

function renderLaws() {
  const el = $("laws-list");
  if (!el) return;
  const laws = store.data.laws?.laws ?? [];
  el.innerHTML = laws.length ? laws.map((l) => `
    <div class="law">
      <div class="law-name">${esc(l.name ?? "law")}</div>
      <div class="law-text">${esc(l.text)}</div>
      <div class="law-meta">${esc(l.universe ?? "origin")}</div>
    </div>`).join("")
    : `<p class="dim">no laws decreed.</p>`;
}

/* --- rituals: per-being rite records (controls/launches archive) ------- */

function renderRitualRecords() {
  const el = $("ritual-records");
  if (!el) return;
  const beings = store.data.turns?.beings ?? [];
  const cards = beings.map((b) => {
    const recs = b.records ?? [];
    const last = recs.slice(-1)[0];
    return `
      <div class="card">
        <div class="card-title"><span class="dot" style="background:var(--cyan)"></span><span>${esc(b.name)}</span></div>
        <div class="kv"><span>rite records <b>${recs.length}</b></span>
        <span class="mono dim">${esc(b.id)}</span></div>
        <div class="first">${esc(last ? `latest: ${last.name}` : "no records folded")}</div>
      </div>`;
  });
  el.innerHTML = cards.length ? cards.join("")
    : `<p class="dim">no rite records archived.</p>`;
}

function renderChronicle() {
  const el = $("chronicle");
  if (!el) return;
  const lines = store.data.chronicle?.entries ?? [];
  el.innerHTML = lines.length ? lines.map((e) => `
    <div class="chron ${esc(e.verb)}">
      <span class="t">${clock(e.at)}</span>
      <span class="who">${esc(e.subject)}</span>
      <span class="what"><span class="verb">${esc(e.verb)}</span> <span class="obj">${esc(e.object)}</span> — ${esc(e.note ?? "")}</span>
    </div>`).join("")
    : `<p class="dim">the chronicle is silent.</p>`;
}
