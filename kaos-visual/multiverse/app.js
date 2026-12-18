/* app.js — view switching, rebis programs, runs, boot */
"use strict";

const VIEW_NAMES = ["simple", "beings", "gods", "rituals", "rebis", "runs"];

function switchView(name) {
  if (!VIEW_NAMES.includes(name)) name = "simple";
  document.querySelectorAll("#views button").forEach((b) =>
    b.classList.toggle("active", b.dataset.view === name));
  document.querySelectorAll(".view").forEach((v) =>
    v.classList.toggle("active", v.id === `view-${name}`));
  const sel = $("view-select");
  if (sel && sel.value !== name) sel.value = name;   // dropdown mirrors the tabs
}

const ST_CLS = {
  RUN: "cyan", DONE: "green", WAIT: "gold", HOLD: "gold",
  FAIL: "red", ERROR: "red", KILLED: "red", IDLE: "gold",
};
const stateCls = (s) => ST_CLS[s] ?? "gold";

/* --- Rebis programs --------------------------------------------------- */

function renderPrograms() {
  const el = $("rebis-programs");
  const progs = store.data.programs?.programs ?? [];
  if (!progs.length) { el.innerHTML = `<p class="dim">no .rebis programs found.</p>`; return; }
  el.innerHTML = progs.map((p) => `
    <div class="card program">
      <div class="card-title"><span class="name">${esc(p.name)}</span></div>
      <div class="kv"><span>size <b>${p.bytes}</b> bytes</span><span>lines <b>${p.lines}</b></span></div>
      <div class="first mono">${esc(p.first)}</div>
    </div>`).join("");
}

/* --- Runs desk --------------------------------------------------------- */

let selectedRun = null;

function renderRuns() {
  const el = $("runs-table");
  const runs = store.data.runs?.runs ?? [];
  if (!runs.length) { el.innerHTML = `<p class="dim">no runs found.</p>`; return; }
  el.innerHTML = `<div class="runrow head">
      <span>run</span><span>state</span><span>mode</span><span>lane</span>
      <span class="cmd">run desk</span><span class="mdl">model</span>
    </div>` + runs.map((r) => `
    <div class="runrow" data-id="${esc(r.id)}">
      <span class="rn">#${esc(r.id)}</span>
      <span class="st badge ${stateCls(r.state)}">${esc(r.state)}</span>
      <span>${esc(r.mode ?? "—")}</span>
      <span class="lane">${esc(r.lane ?? "—")}</span>
      <span class="cmd" title="${esc(r.cwd ?? "")}">${esc(r.cwd ?? "—")}</span>
      <span class="mdl" title="${esc(r.model ?? "")}">${esc(r.model ?? "—")}</span>
    </div>`).join("");
  el.querySelectorAll(".runrow[data-id]").forEach((row) =>
    row.addEventListener("click", () => { selectedRun = row.dataset.id; renderRunDetail(); highlightRun(); }));
  highlightRun();
}

function highlightRun() {
  document.querySelectorAll(".runrow[data-id]").forEach((row) =>
    row.classList.toggle("selected", row.dataset.id === selectedRun));
}

function renderRunDetail() {
  let el = $("run-detail");
  const r = (store.data.runs?.runs ?? []).find((x) => String(x.id) === String(selectedRun));
  if (!r) { if (el) el.remove(); return; }
  if (!el) {
    el = document.createElement("div");
    el.id = "run-detail";
    el.className = "run-detail";
    $("runs-table").after(el);
  }
  el.textContent =
    `run #${r.id} — ${r.state}\n` +
    Object.entries(r)
      .filter(([k]) => k !== "id" && k !== "n")
      .map(([k, v]) => `${k}: ${v}`).join("\n") + "\n";
}

/* --- header + boot ------------------------------------------------------ */

function renderHeader() {
  const s = store.data.summary ?? {};
  $("summary-line").textContent = s.text ?? "";
  $("freshness").textContent = store.fetchedAt ? `read ${clock(store.fetchedAt)}` : "";
  $("paths-line").textContent = s.paths ?? "";
  $("error-line").textContent = store.errors.join(" · ");
}

function renderAll() {
  renderSimple();
  renderBeings();
  buildGraph();
  renderMemoryPanes();
  renderGods();
  renderLaws();
  renderRitualRecords();
  renderChronicle();
  renderPrograms();
  renderRuns();
  renderHeader();
}

async function tick() {
  await store.refresh();
  store.fetchedAt = Date.now();
  renderAll();
}

function boot() {
  document.querySelectorAll("#views button").forEach((b) =>
    b.addEventListener("click", () => switchView(b.dataset.view)));
  $("view-select").addEventListener("change", (e) => switchView(e.target.value));
  switchView("simple");   // phase-3 pairing: the simple view is the default
  $("refresh").addEventListener("click", tick);
  $("autoload").addEventListener("change", (e) => {
    if (e.target.checked) timer = setInterval(tick, 5000); else { clearInterval(timer); }
  });
  let timer = setInterval(tick, 5000);
  tick();
}

window.addEventListener("DOMContentLoaded", boot);
