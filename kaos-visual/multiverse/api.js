/* shared helpers: $, escape, time, fetch */
"use strict";

const $ = (id) => document.getElementById(id);

const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => ({
  "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;",
}[c]));

const ago = (ms) => {
  if (!ms) return "—";
  const s = Math.max(1, Math.round((Date.now() - ms) / 1000));
  if (s < 60) return `${s}s ago`;
  const m = Math.round(s / 60);
  if (m < 60) return `${m}m ago`;
  const h = Math.round(m / 60);
  if (h < 48) return `${h}h ago`;
  return `${Math.round(h / 24)}d ago`;
};

const clock = (ms) => {
  if (!ms) return "—";
  const d = new Date(ms);
  return d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" });
};

async function getJSON(name) {
  const res = await fetch(`/api/${name}.json`, { cache: "no-store" });
  if (!res.ok) throw new Error(`${name}: HTTP ${res.status}`);
  return res.json();
}

/* A store with one typed slot per endpoint; refresh() refills every slot. */
const store = {
  data: {},
  errors: [],
  async refresh() {
    const names = ["graph", "workspace", "settings", "gods", "cosmos",
      "laws", "members", "memory", "summary", "runs", "programs", "chronicle",
      "turns"];
    this.errors = [];
    const results = await Promise.allSettled(names.map(getJSON));
    names.forEach((name, i) => {
      const r = results[i];
      if (r.status === "fulfilled") this.data[name] = r.value;
      else this.errors.push(`${name}: ${r.reason.message}`);
    });
    return this.data;
  },
};
