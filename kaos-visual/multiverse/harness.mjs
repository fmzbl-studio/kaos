import { readFileSync } from "node:fs";
const mkEl = (id) => ({
  id, innerHTML: "", textContent: "", hidden: true, dataset: {}, style: {},
  classList: { toggle(){}, add(){}, remove(){} },
  addEventListener(){}, querySelectorAll: () => [],
  parentElement: { getBoundingClientRect: () => ({ left: 0, top: 0, width: 900 }) },
});
const els = new Map();
globalThis.document = {
  getElementById: (id) => { if (!els.has(id)) els.set(id, mkEl(id)); return els.get(id); },
  createElement: () => mkEl("anon"),
  querySelectorAll: () => [],
  addEventListener(){},
};
globalThis.window = { addEventListener(){}, location: { reload(){} } };
globalThis.setInterval = () => 0;
const realFetch = globalThis.fetch;
globalThis.fetch = (u, o) => realFetch("http://localhost:8787" + u, o);
const base = "/home/facu/code/kaos/kaos-visual/multiverse/";
const { runInThisContext } = await import("node:vm");
for (const f of ["api.js", "views.js", "app.js"]) {
  runInThisContext(readFileSync(base + f, "utf8"), { filename: f });
}
const data = await store.refresh();
console.log("endpoints loaded:", Object.keys(data).length, Object.keys(data).sort().join(","));
console.log("store.errors:", store.errors.length ? store.errors : "none");
buildGraph(); drawGraph(); renderBeings(); renderGods(); renderLaws();
renderRitualRecords(); renderChronicle(); renderMemoryPanes();
const g = els.get("net-graph");
console.log("graph svg nodes:", (g.innerHTML.match(/class="node/g)||[]).length,
  "edges:", (g.innerHTML.match(/<line/g)||[]).length);
console.log("being cards:", (els.get("beings-grid").innerHTML.match(/class="card being"/g)||[]).length);
console.log("god+mv cards:", (els.get("gods-cards").innerHTML.match(/class="card"/g)||[]).length);
console.log("laws:", (els.get("laws-list").innerHTML.match(/class="law"/g)||[]).length);
console.log("chronicle rows:", (els.get("chronicle").innerHTML.match(/class="chron/g)||[]).length);
console.log("ritual records:", (els.get("ritual-records").innerHTML.match(/class="card"/g)||[]).length);
console.log("memory pane:", JSON.stringify(els.get("memory-pre").textContent.slice(0,60)));
renderPrograms(); renderRuns(); renderHeader();
const runRows = (els.get("runs-table").innerHTML.match(/class="runrow"/g)||[]).length;
console.log("program cards:", (els.get("rebis-programs").innerHTML.match(/class="card program"/g)||[]).length);
console.log("run rows:", runRows, "states present:", /DONE/.test(els.get("runs-table").innerHTML) && /RUNNING/.test(els.get("runs-table").innerHTML));
selectedRun = "229"; renderRunDetail();
console.log("run detail head:", els.get("run-detail").textContent.split("\n").slice(0,2).join(" | "));
console.log("header line:", JSON.stringify(els.get("summary-line").textContent));
console.log("paths line:", JSON.stringify(els.get("paths-line").textContent).slice(0,120));
switchView("runs");
console.log("error line:", JSON.stringify(els.get("error-line").textContent) , "errors are empty ->", els.get("error-line").textContent === "");
focusBeing("0");
console.log("HARNESS-PASS");
