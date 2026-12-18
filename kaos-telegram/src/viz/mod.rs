//! Figures from scratch: the ```viz fence. A model describes a figure as JSON
//! — a title, a grid of panels, each panel one mark (bar, line, scatter,
//! heatmap, graph, table, …) — and this module lays it out and draws it.
//!
//! Layered so each part stays small and replaceable:
//! - `canvas` — an SVG surface in local coordinates; paths, text, placement.
//! - `scale` — data to pixels: round-tick linear axes, category bands.
//! - `marks` — one renderer per panel type, each drawing into its own canvas.
//! - `spec` — the tolerant JSON reader that turns what a model wrote into
//!   typed panels, with the limits that keep a picture bounded.
//! - here — the grid: panels in cards, rows as tall as their tallest, the
//!   figure's title band and footnote.

mod canvas;
mod json;
mod marks;
mod scale;
mod spec;

pub use spec::{parse, Figure, Mark, Panel};

use crate::draw::{fit, DIM, DISPLAY, INK, PAD, PANEL, PAPER, RULE, SANS};
use canvas::{wrap, Anchor, Canvas, Font};

/// What Abraxas is told about the fence, and what `/viz` shows a person.
pub const GUIDE: &str = r#"```viz holds one JSON figure: {"title","subtitle","note","columns":1-4,"width":480-1200,"panels":[…]}; a single panel object alone is a figure too. Every panel has "type", optional "title","subtitle","span" (columns it covers) and "height". Types:
- bar: "x":[labels],"series":[{"name","values":[…],"color"}] (or "data":{"a":1}); "stacked":true, "horizontal":true|false
- line / area: "x":[labels, numbers, or YYYY-MM-DD / HH:MM],"series":[{"name","values","dashed":true}]; nulls break the line
- scatter: "series":[{"name","points":[[x,y,size?,"label"?]]}],"x_label","y_label"
- pie / donut: "data":{"a":1} or [{"label","value","color"}]
- heatmap: "rows":[…],"cols":[…],"values":[[…]] (negatives diverge red/blue)
- table: "columns":[…],"rows":[[…]]
- stats: "items":[{"label","value","delta":"+12%","color"}]
- gauge: "value","min","max","label","unit"
- progress: "items":[{"label","value","max","note"}]
- timeline: "items":[{"label","start","end"?,"group"}] (dates or numbers; no end = milestone)
- graph: "nodes":[{"id","label","color"}],"edges":[{"from","to","label"}] or ["A -> B: why"]
- tree: "root":{"label","value","children":[…]}
- histogram: "values":[…],"bins"
- radar: "axes":[…],"series":[{"name","values"}],"max"
- text: "text","color" (a colour makes it a callout)
"unit" ($, %, ms, tok…) applies to values. Colours: ink, info/blue, moss/green, amber, accent/red, purple, teal, brown, grey, or #rrggbb."#;

const GAP: f32 = 12.0;
const INSET: f32 = 16.0;

impl Figure {
    pub fn caption(&self) -> String {
        if self.title.is_empty() {
            "Figure".into()
        } else {
            self.title.clone()
        }
    }
}

/// One panel in its card, `w` wide; returns the card's canvas and height.
fn card(panel: &Panel, w: f32) -> (Canvas, f32) {
    let inner = w - 2.0 * INSET;
    let mut c = Canvas::default();
    let mut y = INSET;
    if !panel.title.is_empty() {
        y += 14.0;
        c.text(
            INSET,
            y,
            Font::strong(15.0),
            INK,
            Anchor::Start,
            &fit(&panel.title, 15.0, inner),
        );
        y += 8.0;
    }
    if !panel.subtitle.is_empty() {
        y += 12.0;
        c.text(
            INSET,
            y,
            Font::sans(12.0),
            DIM,
            Anchor::Start,
            &fit(&panel.subtitle, 12.0, inner),
        );
        y += 8.0;
    }
    let entries = marks::legend_entries(&panel.mark);
    if !entries.is_empty() {
        let mut legend = Canvas::default();
        let h = marks::legend(&mut legend, inner, &entries);
        c.place(INSET, y, legend);
        y += h + 4.0;
    }
    if y > INSET {
        y += 8.0;
    }
    let (body, h) = marks::draw(&panel.mark, inner, panel.height);
    c.place(INSET, y, body);
    (c, y + h + INSET)
}

/// The figure as SVG.
pub fn svg(figure: &Figure) -> String {
    let w = figure.width;
    let inner = w - 2.0 * PAD;
    let mut page = Canvas::default();
    let mut y = PAD;
    if !figure.title.is_empty() {
        y += 24.0;
        page.text(
            PAD,
            y,
            Font::strong(24.0).with(DISPLAY),
            INK,
            Anchor::Start,
            &fit(&figure.title, 24.0, inner),
        );
    }
    if !figure.subtitle.is_empty() {
        for line in wrap(&figure.subtitle, 14.0, inner).iter().take(3) {
            y += 21.0;
            page.text(PAD, y, Font::sans(14.0), DIM, Anchor::Start, line);
        }
    }
    if y > PAD {
        y += 18.0;
    }
    // Rows: panels flow left to right, a panel spanning several columns.
    let columns = figure.columns.max(1);
    let column = (inner - GAP * (columns - 1) as f32) / columns as f32;
    let mut row: Vec<(usize, &Panel)> = Vec::new();
    let mut used = 0;
    let flush = |row: &mut Vec<(usize, &Panel)>, y: &mut f32, page: &mut Canvas| {
        if row.is_empty() {
            return;
        }
        let cards: Vec<(f32, Canvas, f32)> = row
            .iter()
            .map(|(span, panel)| {
                let w = column * *span as f32 + GAP * (*span - 1) as f32;
                let (canvas, h) = card(panel, w);
                (w, canvas, h)
            })
            .collect();
        let tallest = cards.iter().map(|(_, _, h)| *h).fold(0.0, f32::max);
        let mut x = PAD;
        for (w, canvas, _) in cards {
            page.frame(x, *y, w, tallest, 10.0, PANEL, RULE, 1.0);
            page.place(x, *y, canvas);
            x += w + GAP;
        }
        *y += tallest + GAP;
        row.clear();
    };
    for panel in &figure.panels {
        let span = panel.span.clamp(1, columns);
        if used + span > columns {
            flush(&mut row, &mut y, &mut page);
            used = 0;
        }
        row.push((span, panel));
        used += span;
    }
    flush(&mut row, &mut y, &mut page);
    if !figure.note.is_empty() {
        for line in wrap(&figure.note, 12.0, inner).iter().take(6) {
            y += 17.0;
            page.text(PAD, y, Font::sans(12.0), DIM, Anchor::Start, line);
        }
        y += 6.0;
    }
    let h = (y + 26.0).ceil();
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}"><defs><marker id="arrow" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse"><path d="M0,0 L10,5 L0,10 z" fill="{DIM}"/></marker></defs><rect width="{w}" height="{h}" fill="{PAPER}"/>{}<text x="{:.1}" y="{:.1}" font-family="{SANS}" font-size="11" fill="{DIM}" text-anchor="end" opacity="0.7">Abraxas · Kaos</text></svg>"#,
        page.into_body(),
        w - PAD,
        h - 12.0
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every panel type in one figure, as a model would write it: it must
    /// parse, lay out and rasterise with real text. KAOS_TELEGRAM_SHOTS=DIR
    /// keeps the PNGs for a look.
    #[test]
    fn a_figure_with_every_mark_rasterises() {
        let source = r##"{
          "title": "Multiverse week",
          "subtitle": "Every panel type the viz fence draws, at once, to check layout and type",
          "columns": 2,
          "width": 1000,
          "note": "Synthetic numbers. Source: kaos test fixture.",
          "panels": [
            {"type":"stats","span":2,"items":[{"label":"Turns","value":"1,284","delta":"+12%"},{"label":"Spend","value":"$41.20","delta":"-3%","color":"amber"},{"label":"Archons","value":7},{"label":"Needs you","value":2,"color":"accent"}]},
            {"type":"bar","title":"Tokens by Archon","unit":"tok","x":["Hub","Shop","Ops","Docs"],"series":[{"name":"in","values":[120000,43000,9000,22000]},{"name":"out","values":[30000,12000,4000,8000]}],"stacked":true},
            {"type":"line","title":"Turns a day","x":["2026-10-01","2026-10-02","2026-10-03","2026-10-04","2026-10-05"],"series":[{"name":"done","values":[3,8,null,12,9]},{"name":"target","values":[6,6,6,6,6],"dashed":true,"color":"grey"}],"area":true},
            {"type":"scatter","title":"Cost vs time","x_label":"seconds","y_label":"$","series":[{"name":"opus","points":[[12,0.4,3,"a"],[30,0.9,8],[45,1.2,2]]},{"name":"local","points":[[60,0,1],[90,0,4]]}]},
            {"type":"donut","title":"Spend","unit":"$","data":{"Origin":0.42,"Ledger":0.13,"Docs":0.2}},
            {"type":"heatmap","title":"Activity","rows":["Mon","Tue","Wed"],"cols":["00","06","12","18"],"values":[[0,2,9,4],[1,null,7,3],[-2,5,12,6]]},
            {"type":"table","title":"Runs","columns":["Run","Model","Cost","Time"],"rows":[["r1","opus","$0.42","12s"],["r2 with a long name that needs cutting","local","0","3m"]]},
            {"type":"gauge","title":"Budget","value":64,"max":100,"unit":"%","label":"of October"},
            {"type":"progress","title":"Release","items":[{"label":"Tests","value":3,"max":4},{"label":"Docs","value":1,"max":1,"note":"done"}]},
            {"type":"timeline","title":"Plan","span":2,"items":[{"label":"Design","start":"2026-10-01","end":"2026-10-04","group":"a"},{"label":"Build","start":"2026-10-03","end":"2026-10-12","group":"b"},{"label":"Ship","start":"2026-10-13"}]},
            {"type":"graph","title":"Delegation","nodes":[{"id":"abraxas","label":"Abraxas","color":"accent"}],"edges":["abraxas -> Hub: charges","Hub -> Shop","Hub -> Ops","Shop -> Hub: reports","Ops -> Docs"]},
            {"type":"tree","title":"Pleroma","root":{"label":"Pleroma","children":[{"label":"Origin","value":"3","children":[{"label":"Hub"},{"label":"Shop"}]},{"label":"Ledger"}]}},
            {"type":"histogram","title":"Latency","unit":"ms","values":[12,15,18,22,22,25,31,40,41,42,55,60,61,90,120]},
            {"type":"radar","title":"Model fit","axes":["speed","cost","depth","tools","context"],"series":[{"name":"opus","values":[3,2,5,5,5]},{"name":"local","values":[4,5,2,2,3]}],"max":5},
            {"type":"text","span":2,"color":"amber","text":"Ledger spent 40% more than last week on retries; the Shop archon is idle since Tuesday."},
            {"type":"bar","span":2,"title":"Many labels lie across","data":{"alpha":1,"beta":2,"gamma":3,"delta":4,"epsilon":5,"zeta":6,"eta":7,"theta":8,"iota":9,"kappa":10,"lambda":11,"mu":12,"nu":13,"xi":14,"omicron":15}}
          ]
        }"##;
        let figure = parse(source).unwrap();
        assert_eq!(figure.panels.len(), 16);
        let svg = svg(&figure);
        let png = crate::draw::rasterise(&svg).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(&png[1..4], b"PNG");
        assert!(
            svg.contains("Multiverse week") && svg.contains("Delegation") && svg.contains("mean")
        );
        // One column on a phone draws the same panels.
        let narrow = parse(
            &source
                .replace("\"columns\": 2", "\"columns\": 1")
                .replace("\"width\": 1000", "\"width\": 480"),
        )
        .unwrap();
        let narrow_png = crate::draw::rasterise(&super::svg(&narrow)).unwrap();
        if let Ok(dir) = std::env::var("KAOS_TELEGRAM_SHOTS") {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(format!("{dir}/viz-wide.png"), &png).unwrap();
            std::fs::write(format!("{dir}/viz-narrow.png"), &narrow_png).unwrap();
        }
    }

    #[test]
    fn hostile_text_stays_text() {
        let figure = parse(
            r#"{"type":"table","title":"<script>","columns":["a&b"],"rows":[["</text><svg>"]]}"#,
        )
        .unwrap();
        let svg = svg(&figure);
        assert!(!svg.contains("<script>") && !svg.contains("</text><svg>"));
        crate::draw::rasterise(&svg).unwrap();
    }
}
