//! The figure a model writes, read into typed panels. JSON, because models
//! write it reliably at any size; read tolerantly, because they vary the
//! shape: `data` may be a map, pairs or objects, numbers may be strings with
//! units, a lone panel may stand for a whole figure.

use super::json::{Json as Value, Map};
use crate::draw::{ACCENT, AMBER, INFO, INK, MOSS, SERIES};

/// Upper bounds that keep one answer from becoming a huge picture.
const MAX_PANELS: usize = 24;
const MAX_SERIES: usize = 12;
const MAX_POINTS: usize = 4000;
const MAX_ROWS: usize = 200;
const MAX_NODES: usize = 120;

#[derive(Clone, Debug, PartialEq)]
pub struct Figure {
    pub title: String,
    pub subtitle: String,
    pub note: String,
    pub columns: usize,
    pub width: f32,
    pub panels: Vec<Panel>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    pub title: String,
    pub subtitle: String,
    pub span: usize,
    pub height: Option<f32>,
    pub mark: Mark,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Series {
    pub name: String,
    pub values: Vec<Option<f64>>,
    pub colour: String,
    /// Line only: drawn dashed, for targets and forecasts.
    pub dashed: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Points {
    pub name: String,
    pub colour: String,
    /// x, y, optional size, optional label.
    pub points: Vec<(f64, f64, Option<f64>, String)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Slice {
    pub label: String,
    pub value: f64,
    pub colour: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stat {
    pub label: String,
    pub value: String,
    pub delta: String,
    pub colour: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub label: String,
    pub start: f64,
    pub end: Option<f64>,
    pub colour: String,
    pub group: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: String,
    pub label: String,
    pub colour: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Edge {
    pub from: String,
    pub to: String,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Branch {
    pub label: String,
    pub note: String,
    pub colour: String,
    pub children: Vec<Branch>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    /// Evenly spaced categories.
    Category,
    /// Numbers on a linear axis.
    Number,
    /// Dates (`YYYY-MM-DD`) or times (`HH:MM`), read as numbers of days.
    Time,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    Bar {
        x: Vec<String>,
        series: Vec<Series>,
        stacked: bool,
        horizontal: Option<bool>,
        unit: String,
    },
    Line {
        x: Vec<String>,
        at: Vec<f64>,
        axis: Axis,
        series: Vec<Series>,
        area: bool,
        unit: String,
    },
    Scatter {
        series: Vec<Points>,
        x_label: String,
        y_label: String,
    },
    Pie {
        slices: Vec<Slice>,
        donut: bool,
        unit: String,
    },
    Heatmap {
        rows: Vec<String>,
        cols: Vec<String>,
        values: Vec<Vec<Option<f64>>>,
        unit: String,
    },
    Table {
        columns: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    Stats {
        items: Vec<Stat>,
    },
    Gauge {
        value: f64,
        min: f64,
        max: f64,
        label: String,
        unit: String,
        colour: String,
    },
    Progress {
        items: Vec<(String, f64, f64, String)>,
    },
    Timeline {
        items: Vec<Span>,
        axis: Axis,
    },
    Graph {
        nodes: Vec<Node>,
        edges: Vec<Edge>,
    },
    Tree {
        roots: Vec<Branch>,
    },
    Histogram {
        values: Vec<f64>,
        bins: usize,
        unit: String,
    },
    Radar {
        axes: Vec<String>,
        series: Vec<Series>,
        max: Option<f64>,
    },
    Text {
        text: String,
        colour: String,
    },
}

impl Mark {
    pub fn is_empty(&self) -> bool {
        match self {
            Mark::Bar { series, .. } | Mark::Line { series, .. } | Mark::Radar { series, .. } => {
                series.iter().all(|s| s.values.iter().all(Option::is_none))
            }
            Mark::Scatter { series, .. } => series.iter().all(|s| s.points.is_empty()),
            Mark::Pie { slices, .. } => slices.iter().all(|s| s.value <= 0.0),
            Mark::Heatmap { values, .. } => values.iter().flatten().all(Option::is_none),
            Mark::Table { rows, columns } => rows.is_empty() && columns.is_empty(),
            Mark::Stats { items } => items.is_empty(),
            Mark::Gauge { .. } => false,
            Mark::Progress { items } => items.is_empty(),
            Mark::Timeline { items, .. } => items.is_empty(),
            Mark::Graph { nodes, .. } => nodes.is_empty(),
            Mark::Tree { roots } => roots.is_empty(),
            Mark::Histogram { values, .. } => values.is_empty(),
            Mark::Text { text, .. } => text.trim().is_empty(),
        }
    }
}

/// Read a figure from the text inside a ```viz fence.
pub fn parse(text: &str) -> Result<Figure, String> {
    let text = text.trim();
    let value: Value = serde_json::from_str(text)
        .or_else(|_| serde_json::from_str(&loosen(text)))
        .map_err(|e| format!("not a figure: {e}"))?;
    figure(&value)
}

/// Trailing commas are the one JSON slip models make often enough to forgive.
fn loosen(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_string = false;
    let mut escaped = false;
    let chars: Vec<char> = text.chars().collect();
    for (index, &c) in chars.iter().enumerate() {
        if in_string {
            out.push(c);
            match (escaped, c) {
                (true, _) => escaped = false,
                (false, '\\') => escaped = true,
                (false, '"') => in_string = false,
                _ => {}
            }
            continue;
        }
        if c == '"' {
            in_string = true;
        }
        if c == ','
            && chars[index + 1..]
                .iter()
                .find(|c| !c.is_whitespace())
                .is_some_and(|n| *n == ']' || *n == '}')
        {
            continue;
        }
        out.push(c);
    }
    out
}

fn figure(value: &Value) -> Result<Figure, String> {
    let empty = Map::default();
    let (object, panels) = match value {
        // A bare list of panels.
        Value::Array(items) => (&empty, items.clone()),
        Value::Object(object) => match object.get("panels").or_else(|| object.get("charts")) {
            Some(Value::Array(items)) => (object, items.clone()),
            // One panel standing for the figure: its title titles the figure.
            _ => (&empty, vec![value.clone()]),
        },
        _ => return Err("a figure is a JSON object with \"panels\"".into()),
    };
    let mut figure = Figure {
        title: text(object, &["title"]),
        subtitle: text(object, &["subtitle", "description"]),
        note: text(object, &["note", "footer", "caption", "source"]),
        columns: count(object, "columns").unwrap_or(0).clamp(0, 4),
        width: number_at(object, "width")
            .map_or(crate::draw::W, |w| (w as f32).clamp(480.0, 1200.0)),
        panels: Vec::new(),
    };
    for (index, item) in panels.iter().take(MAX_PANELS).enumerate() {
        let panel = panel(item).map_err(|e| format!("panel {}: {e}", index + 1))?;
        if !panel.mark.is_empty() {
            figure.panels.push(panel);
        }
    }
    if figure.panels.is_empty() {
        return Err("nothing to draw: every panel was empty".into());
    }
    // A lone panel's title is the figure's.
    if figure.panels.len() == 1 && figure.title.is_empty() {
        let only = &mut figure.panels[0];
        figure.title = std::mem::take(&mut only.title);
        if figure.subtitle.is_empty() {
            figure.subtitle = std::mem::take(&mut only.subtitle);
        }
    }
    if figure.columns == 0 {
        figure.columns = if figure.panels.len() > 1 && figure.width >= 900.0 {
            2
        } else {
            1
        };
    }
    Ok(figure)
}

fn panel(value: &Value) -> Result<Panel, String> {
    let object = value.as_object().ok_or("a panel is an object")?;
    let kind = text(object, &["type", "kind", "mark", "chart"]).to_lowercase();
    let unit = text(object, &["unit", "units"]);
    let mark = match kind.as_str() {
        "bar" | "bars" | "column" | "columns" | "stacked" | "hbar" => {
            let (x, series) = categorical(object)?;
            Mark::Bar {
                x,
                series,
                stacked: kind == "stacked" || flag(object, "stacked"),
                horizontal: if kind == "hbar" {
                    Some(true)
                } else {
                    object.get("horizontal").and_then(Value::as_bool)
                },
                unit,
            }
        }
        "line" | "lines" | "area" | "sparkline" => {
            let (x, series) = categorical(object)?;
            let axis = match text(object, &["axis", "x_axis", "scale"])
                .to_lowercase()
                .as_str()
            {
                "time" | "date" | "dates" => Axis::Time,
                "number" | "numeric" | "linear" => Axis::Number,
                "category" | "categories" => Axis::Category,
                _ if !x.is_empty()
                    && x.iter().all(|x| day(x).is_some())
                    && x.iter().any(|x| x.contains('-') || x.contains(':')) =>
                {
                    Axis::Time
                }
                _ if !x.is_empty() && x.iter().all(|x| x.trim().parse::<f64>().is_ok()) => {
                    Axis::Number
                }
                _ => Axis::Category,
            };
            let at = match axis {
                Axis::Time => x.iter().map(|x| day(x).unwrap_or(0.0)).collect(),
                Axis::Number => x.iter().map(|x| x.trim().parse().unwrap_or(0.0)).collect(),
                Axis::Category => (0..x.len()).map(|i| i as f64).collect(),
            };
            Mark::Line {
                x,
                at,
                axis,
                series,
                area: kind == "area" || flag(object, "area"),
                unit,
            }
        }
        "scatter" | "bubble" | "points" => Mark::Scatter {
            series: scatter(object),
            x_label: text(object, &["x_label", "xlabel", "x_title"]),
            y_label: text(object, &["y_label", "ylabel", "y_title"]),
        },
        "pie" | "donut" | "doughnut" => Mark::Pie {
            slices: pairs(object)
                .into_iter()
                .enumerate()
                .map(|(i, (label, value, colour))| Slice {
                    label,
                    value,
                    colour: colour.unwrap_or_else(|| SERIES[i % SERIES.len()].into()),
                })
                .collect(),
            donut: kind != "pie" || flag(object, "donut"),
            unit,
        },
        "heatmap" | "matrix" | "grid" => {
            let values: Vec<Vec<Option<f64>>> = object
                .get("values")
                .or_else(|| object.get("data"))
                .and_then(Value::as_array)
                .map(|rows| {
                    rows.iter()
                        .take(MAX_ROWS)
                        .map(|row| {
                            row.as_array()
                                .map(|r| r.iter().take(MAX_ROWS).map(num).collect())
                                .unwrap_or_default()
                        })
                        .collect()
                })
                .unwrap_or_default();
            let width = values.iter().map(Vec::len).max().unwrap_or(0);
            let mut rows = strings(object, &["rows", "y"]);
            let mut cols = strings(object, &["cols", "columns", "x"]);
            rows.resize(values.len(), String::new());
            cols.resize(width, String::new());
            Mark::Heatmap {
                rows,
                cols,
                values,
                unit,
            }
        }
        "table" => {
            let rows: Vec<Vec<String>> = object
                .get("rows")
                .or_else(|| object.get("data"))
                .and_then(Value::as_array)
                .map(|rows| {
                    rows.iter()
                        .take(MAX_ROWS)
                        .map(|row| match row {
                            Value::Array(cells) => cells.iter().map(plain).collect(),
                            Value::Object(cells) => cells.values().map(plain).collect(),
                            other => vec![plain(other)],
                        })
                        .collect()
                })
                .unwrap_or_default();
            let mut columns = strings(object, &["columns", "header", "headers"]);
            if columns.is_empty() {
                if let Some(Value::Object(first)) = object.get("rows").and_then(|r| r.at(0)) {
                    columns = first.keys().cloned().collect();
                }
            }
            Mark::Table { columns, rows }
        }
        "stats" | "stat" | "kpi" | "kpis" | "tiles" | "numbers" => Mark::Stats {
            items: items(object)
                .iter()
                .filter_map(Value::as_object)
                .map(|item| Stat {
                    label: text(item, &["label", "name", "title"]),
                    value: item.get("value").map(plain).unwrap_or_default(),
                    delta: item
                        .get("delta")
                        .or_else(|| item.get("change"))
                        .map(plain)
                        .unwrap_or_default(),
                    colour: colour(item).unwrap_or_else(|| INK.into()),
                })
                .collect(),
        },
        "gauge" | "meter" | "dial" => Mark::Gauge {
            value: object.get("value").and_then(num).unwrap_or(0.0),
            min: number_at(object, "min").unwrap_or(0.0),
            max: number_at(object, "max").unwrap_or(100.0),
            label: text(object, &["label", "name"]),
            unit,
            colour: colour(object).unwrap_or_else(|| INFO.into()),
        },
        "progress" | "bars-progress" | "checklist" => Mark::Progress {
            items: items(object)
                .iter()
                .filter_map(|item| match item {
                    Value::Object(item) => {
                        let value = item
                            .get("value")
                            .or_else(|| item.get("done"))
                            .and_then(num)?;
                        let max = item
                            .get("max")
                            .or_else(|| item.get("total"))
                            .and_then(num)
                            .unwrap_or(if value <= 1.0 { 1.0 } else { 100.0 });
                        Some((
                            text(item, &["label", "name"]),
                            value,
                            max,
                            text(item, &["note", "detail"]),
                        ))
                    }
                    Value::Array(pair) if pair.len() >= 2 => Some((
                        plain(&pair[0]),
                        num(&pair[1])?,
                        pair.get(2).and_then(num).unwrap_or(1.0),
                        String::new(),
                    )),
                    _ => None,
                })
                .collect(),
        },
        "timeline" | "gantt" | "schedule" => {
            type TimelineRow = (String, Value, Option<Value>, Option<String>, String);
            let raw: Vec<TimelineRow> = items(object)
                .iter()
                .filter_map(Value::as_object)
                .take(MAX_ROWS)
                .filter_map(|item| {
                    let start = item
                        .get("start")
                        .or_else(|| item.get("at"))
                        .or_else(|| item.get("date"))?
                        .clone();
                    Some((
                        text(item, &["label", "name", "task"]),
                        start,
                        item.get("end").cloned(),
                        colour(item),
                        text(item, &["group", "lane"]),
                    ))
                })
                .collect();
            let time = raw
                .iter()
                .any(|(_, start, ..)| start.as_str().is_some_and(|s| day(s).is_some()));
            let read = |v: &Value| {
                if time {
                    v.as_str().and_then(day).or_else(|| v.as_f64())
                } else {
                    num(v)
                }
            };
            let mut groups: Vec<String> = Vec::new();
            let mut items = Vec::new();
            for (label, start, end, colour, group) in raw {
                let Some(start) = read(&start) else { continue };
                if !group.is_empty() && !groups.contains(&group) {
                    groups.push(group.clone());
                }
                let index = groups
                    .iter()
                    .position(|g| *g == group)
                    .unwrap_or(items.len());
                items.push(Span {
                    label,
                    start,
                    end: end.as_ref().and_then(read).filter(|end| *end >= start),
                    colour: colour.unwrap_or_else(|| SERIES[index % SERIES.len()].into()),
                    group,
                });
            }
            Mark::Timeline {
                items,
                axis: if time { Axis::Time } else { Axis::Number },
            }
        }
        "graph" | "network" | "flow" | "dag" | "diagram" => {
            let mut nodes: Vec<Node> = object
                .get("nodes")
                .and_then(Value::as_array)
                .map(|nodes| {
                    nodes
                        .iter()
                        .take(MAX_NODES)
                        .filter_map(|node| match node {
                            Value::String(name) => Some(Node {
                                id: name.clone(),
                                label: name.clone(),
                                colour: INFO.into(),
                            }),
                            Value::Object(node) => {
                                let id = text(node, &["id", "name", "label"]);
                                (!id.is_empty()).then(|| Node {
                                    label: Some(text(node, &["label", "name"]))
                                        .filter(|l| !l.is_empty())
                                        .unwrap_or_else(|| id.clone()),
                                    id,
                                    colour: colour(node).unwrap_or_else(|| INFO.into()),
                                })
                            }
                            _ => None,
                        })
                        .collect()
                })
                .unwrap_or_default();
            let edges: Vec<Edge> = object
                .get("edges")
                .or_else(|| object.get("links"))
                .and_then(Value::as_array)
                .map(|edges| {
                    edges
                        .iter()
                        .take(MAX_NODES * 3)
                        .filter_map(|edge| match edge {
                            Value::Object(edge) => Some(Edge {
                                from: text(edge, &["from", "source"]),
                                to: text(edge, &["to", "target"]),
                                label: text(edge, &["label", "why"]),
                            }),
                            Value::Array(pair) if pair.len() >= 2 => Some(Edge {
                                from: plain(&pair[0]),
                                to: plain(&pair[1]),
                                label: pair.get(2).map(plain).unwrap_or_default(),
                            }),
                            Value::String(line) => {
                                let (from, rest) = line.split_once("->")?;
                                let (to, label) = rest.split_once(':').unwrap_or((rest, ""));
                                Some(Edge {
                                    from: from.trim().into(),
                                    to: to.trim().into(),
                                    label: label.trim().into(),
                                })
                            }
                            _ => None,
                        })
                        .filter(|edge| !edge.from.is_empty() && !edge.to.is_empty())
                        .collect()
                })
                .unwrap_or_default();
            // Nodes an edge names but the list forgot.
            for edge in &edges {
                for id in [&edge.from, &edge.to] {
                    if nodes.len() < MAX_NODES && !nodes.iter().any(|n| n.id == *id) {
                        nodes.push(Node {
                            id: id.clone(),
                            label: id.clone(),
                            colour: INFO.into(),
                        });
                    }
                }
            }
            let edges = edges
                .into_iter()
                .filter(|e| {
                    nodes.iter().any(|n| n.id == e.from) && nodes.iter().any(|n| n.id == e.to)
                })
                .collect();
            Mark::Graph { nodes, edges }
        }
        "tree" | "hierarchy" | "outline" => {
            let roots = match object
                .get("root")
                .or_else(|| object.get("data"))
                .or_else(|| object.get("children"))
                .or_else(|| object.get("items"))
            {
                Some(Value::Array(items)) => items.iter().filter_map(|v| branch(v, 0)).collect(),
                Some(value) => branch(value, 0).into_iter().collect(),
                None => Vec::new(),
            };
            Mark::Tree { roots }
        }
        "histogram" | "hist" | "distribution" => Mark::Histogram {
            values: object
                .get("values")
                .or_else(|| object.get("data"))
                .and_then(Value::as_array)
                .map(|v| v.iter().take(MAX_POINTS * 5).filter_map(num).collect())
                .unwrap_or_default(),
            bins: count(object, "bins").unwrap_or(0).min(60),
            unit,
        },
        "radar" | "spider" => {
            let (axes, series) = categorical(object)?;
            Mark::Radar {
                axes,
                series,
                max: number_at(object, "max"),
            }
        }
        "text" | "note" | "markdown" | "callout" => Mark::Text {
            text: text(object, &["text", "body", "content", "value"]),
            colour: colour(object).unwrap_or_else(|| INK.into()),
        },
        "" => return Err("no \"type\"".into()),
        other => return Err(format!("unknown type {other:?}")),
    };
    Ok(Panel {
        title: text(object, &["title", "name"]),
        subtitle: text(object, &["subtitle", "description"]),
        span: count(object, "span").unwrap_or(1).max(1),
        height: number_at(object, "height").map(|h| (h as f32).clamp(80.0, 1600.0)),
        mark,
    })
}

/// Category labels and one or more series of values over them, from any of
/// `x` + `series`, `x` + `values`, or `data` as a map/pairs/objects.
fn categorical(object: &Map) -> Result<(Vec<String>, Vec<Series>), String> {
    let mut x = strings(object, &["x", "labels", "categories", "axes"]);
    let mut series: Vec<Series> = Vec::new();
    if let Some(Value::Array(list)) = object.get("series") {
        for (i, item) in list.iter().take(MAX_SERIES).enumerate() {
            let fallback = SERIES[i % SERIES.len()].to_string();
            match item {
                Value::Object(item) => {
                    let values = item
                        .get("values")
                        .or_else(|| item.get("data"))
                        .map(values)
                        .unwrap_or_default();
                    series.push(Series {
                        name: text(item, &["name", "label"]),
                        values,
                        colour: colour(item).unwrap_or(fallback),
                        dashed: flag(item, "dashed"),
                    });
                }
                Value::Array(_) => series.push(Series {
                    name: String::new(),
                    values: values(item),
                    colour: fallback,
                    dashed: false,
                }),
                _ => {}
            }
        }
    } else if let Some(Value::Object(map)) = object.get("series") {
        for (i, (name, item)) in map.iter().take(MAX_SERIES).enumerate() {
            series.push(Series {
                name: name.clone(),
                values: values(item),
                colour: SERIES[i % SERIES.len()].into(),
                dashed: false,
            });
        }
    } else if let Some(list @ Value::Array(_)) = object.get("values") {
        series.push(Series {
            name: text(object, &["label"]),
            values: values(list),
            colour: colour(object).unwrap_or_else(|| INFO.into()),
            dashed: false,
        });
    } else {
        let data = pairs(object);
        if x.is_empty() {
            x = data.iter().map(|(label, ..)| label.clone()).collect();
        }
        series.push(Series {
            name: String::new(),
            values: data.iter().map(|(_, value, _)| Some(*value)).collect(),
            colour: colour(object).unwrap_or_else(|| INFO.into()),
            dashed: false,
        });
    }
    let longest = series.iter().map(|s| s.values.len()).max().unwrap_or(0);
    if x.is_empty() {
        x = (1..=longest).map(|i| i.to_string()).collect();
    }
    x.truncate(MAX_POINTS);
    for s in &mut series {
        s.values.resize(x.len(), None);
    }
    if series.is_empty() || x.is_empty() {
        return Err("no data: give \"x\" with \"series\", or \"data\"".into());
    }
    Ok((x, series))
}

/// Label/value pairs from `data` (or `values`/`items`): a map, `[label,
/// value]` pairs, or objects with label and value.
fn pairs(object: &Map) -> Vec<(String, f64, Option<String>)> {
    let source = object
        .get("data")
        .or_else(|| object.get("items"))
        .or_else(|| object.get("slices"))
        .or_else(|| object.get("values"));
    match source {
        Some(Value::Object(map)) => map
            .iter()
            .filter_map(|(k, v)| Some((k.clone(), num(v)?, None)))
            .collect(),
        Some(Value::Array(list)) => list
            .iter()
            .take(MAX_POINTS)
            .filter_map(|item| match item {
                Value::Array(pair) if pair.len() >= 2 => {
                    Some((plain(&pair[0]), num(&pair[1])?, None))
                }
                Value::Object(item) => Some((
                    text(item, &["label", "name", "x", "key"]),
                    num(item.get("value").or_else(|| item.get("y"))?)?,
                    colour(item),
                )),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn scatter(object: &Map) -> Vec<Points> {
    let read = |list: &Value| -> Vec<(f64, f64, Option<f64>, String)> {
        list.as_array()
            .map(|points| {
                points
                    .iter()
                    .take(MAX_POINTS)
                    .filter_map(|p| match p {
                        Value::Array(p) if p.len() >= 2 => Some((
                            num(&p[0])?,
                            num(&p[1])?,
                            p.get(2).and_then(num),
                            p.get(3).map(plain).unwrap_or_default(),
                        )),
                        Value::Object(p) => Some((
                            num(p.get("x")?)?,
                            num(p.get("y")?)?,
                            p.get("size").or_else(|| p.get("r")).and_then(num),
                            text(p, &["label", "name"]),
                        )),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    match object.get("series") {
        Some(Value::Array(list)) => list
            .iter()
            .take(MAX_SERIES)
            .enumerate()
            .filter_map(|(i, item)| {
                let item = item.as_object()?;
                Some(Points {
                    name: text(item, &["name", "label"]),
                    colour: colour(item).unwrap_or_else(|| SERIES[i % SERIES.len()].into()),
                    points: read(item.get("points").or_else(|| item.get("data"))?),
                })
            })
            .collect(),
        _ => object
            .get("points")
            .or_else(|| object.get("data"))
            .map(|list| {
                vec![Points {
                    name: String::new(),
                    colour: colour(object).unwrap_or_else(|| INFO.into()),
                    points: read(list),
                }]
            })
            .unwrap_or_default(),
    }
}

fn branch(value: &Value, depth: usize) -> Option<Branch> {
    if depth > 12 {
        return None;
    }
    match value {
        Value::String(label) => Some(Branch {
            label: label.clone(),
            note: String::new(),
            colour: INK.into(),
            children: Vec::new(),
        }),
        Value::Object(object) => Some(Branch {
            label: text(object, &["label", "name", "title", "id"]),
            note: object
                .get("value")
                .or_else(|| object.get("note"))
                .map(plain)
                .unwrap_or_default(),
            colour: colour(object).unwrap_or_else(|| INK.into()),
            children: object
                .get("children")
                .and_then(Value::as_array)
                .map(|c| {
                    c.iter()
                        .take(MAX_NODES)
                        .filter_map(|v| branch(v, depth + 1))
                        .collect()
                })
                .unwrap_or_default(),
        }),
        _ => None,
    }
}

fn items(object: &Map) -> Vec<Value> {
    ["items", "data", "rows", "values", "tasks", "events"]
        .iter()
        .find_map(|key| object.get(key).and_then(Value::as_array))
        .map(|list| list.iter().take(MAX_ROWS).cloned().collect())
        .unwrap_or_default()
}

fn values(value: &Value) -> Vec<Option<f64>> {
    value
        .as_array()
        .map(|list| list.iter().take(MAX_POINTS).map(num).collect())
        .unwrap_or_default()
}

/// A number from a number or a string with commas, a currency or a unit.
pub(crate) fn num(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => Some(*n).filter(|n| n.is_finite()),
        Value::String(s) => number_text(s),
        _ => None,
    }
}

/// `$2,000`, `12%`, `340ms` read as numbers.
pub(crate) fn number_text(text: &str) -> Option<f64> {
    let cleaned: String = text
        .trim()
        .trim_start_matches(['$', '€', '£'])
        .trim_end_matches(|c: char| c.is_alphabetic() || c == '%' || c.is_whitespace())
        .replace(',', "");
    cleaned.parse::<f64>().ok().filter(|n| n.is_finite())
}

fn plain(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        Value::Number(n) => {
            if n.fract() == 0.0 && n.abs() < 1e15 {
                format!("{n:.0}")
            } else {
                n.to_string()
            }
        }
        Value::Bool(b) => b.to_string(),
        other => other.to_string(),
    }
}

fn text(object: &Map, keys: &[&str]) -> String {
    keys.iter()
        .find_map(|key| object.get(key).filter(|v| !v.is_null()).map(plain))
        .unwrap_or_default()
        .trim()
        .to_string()
}

fn strings(object: &Map, keys: &[&str]) -> Vec<String> {
    keys.iter()
        .find_map(|key| object.get(key).and_then(Value::as_array))
        .map(|list| list.iter().take(MAX_POINTS).map(plain).collect())
        .unwrap_or_default()
}

fn flag(object: &Map, key: &str) -> bool {
    object.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn count(object: &Map, key: &str) -> Option<usize> {
    object
        .get(key)
        .and_then(num)
        .filter(|n| *n >= 0.0)
        .map(|n| n as usize)
}

fn number_at(object: &Map, key: &str) -> Option<f64> {
    object.get(key).and_then(num)
}

/// `colour`/`color`/`tone`: a Contour tone name, a series index, or `#rrggbb`.
/// Anything else is ignored, so nothing but a colour reaches the SVG.
fn colour(object: &Map) -> Option<String> {
    let value = object
        .get("colour")
        .or_else(|| object.get("color"))
        .or_else(|| object.get("tone"))?;
    if let Some(index) = value.as_u64() {
        return Some(SERIES[index as usize % SERIES.len()].into());
    }
    let name = value.as_str()?.trim().to_lowercase();
    Some(
        match name.as_str() {
            "ink" | "neutral" | "black" | "default" => INK,
            "info" | "blue" | "primary" => INFO,
            "moss" | "green" | "good" | "ok" | "success" => MOSS,
            "amber" | "yellow" | "orange" | "warn" | "warning" => AMBER,
            "accent" | "red" | "bad" | "error" | "danger" | "alert" => ACCENT,
            "purple" | "violet" => SERIES[4],
            "teal" | "cyan" => SERIES[5],
            "brown" => SERIES[6],
            "grey" | "gray" | "muted" => SERIES[7],
            hex if is_hex(hex) => return Some(expand_hex(hex)),
            _ => return None,
        }
        .into(),
    )
}

fn is_hex(text: &str) -> bool {
    text.strip_prefix('#')
        .is_some_and(|h| (h.len() == 3 || h.len() == 6) && h.chars().all(|c| c.is_ascii_hexdigit()))
}

fn expand_hex(hex: &str) -> String {
    let h = &hex[1..];
    if h.len() == 3 {
        h.chars().fold(String::from("#"), |mut s, c| {
            s.push(c);
            s.push(c);
            s
        })
    } else {
        hex.to_string()
    }
}

/// Days since 1970 for `YYYY-MM-DD` (time of day optional), or a fraction of
/// a day for `HH:MM`, so dates and times share one numeric axis.
pub(crate) fn day(text: &str) -> Option<f64> {
    let text = text.trim();
    if let Some((h, m)) = text.split_once(':').filter(|_| !text.contains('-')) {
        let (h, m): (f64, f64) = (h.trim().parse().ok()?, m.trim().get(..2)?.parse().ok()?);
        return (h < 48.0 && m < 60.0).then_some((h * 60.0 + m) / 1440.0);
    }
    let (date, time) = text.split_once(['T', ' ']).unwrap_or((text, ""));
    let mut parts = date.split('-');
    let y: i64 = parts.next()?.parse().ok()?;
    let m: u32 = parts.next().map_or(Some(1), |m| m.parse().ok())?;
    let d: u32 = parts.next().map_or(Some(1), |d| d.parse().ok())?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || !(1000..=9999).contains(&y) {
        return None;
    }
    // Days from civil (Howard Hinnant).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (i64::from(m) + 9) % 12;
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = (era * 146_097 + doe - 719_468) as f64;
    let fraction = if time.is_empty() {
        0.0
    } else {
        day(time.get(..5).unwrap_or(time)).unwrap_or(0.0)
    };
    Some(days + fraction)
}

/// The label for a day number on a time axis: a date, or a time when the
/// whole axis spans under two days.
pub(crate) fn day_label(value: f64, span: f64) -> String {
    if span < 2.0 {
        let minutes = (value.rem_euclid(1.0) * 1440.0).round() as i64;
        return format!("{:02}:{:02}", minutes / 60 % 24, minutes % 60);
    }
    // Civil from days.
    let z = value.floor() as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let month = MONTHS[(m - 1) as usize];
    if span > 500.0 {
        let y = yoe + era * 400 + i64::from(m <= 2);
        format!("{month} {y}")
    } else {
        format!("{d} {month}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lone_panel_is_a_figure_and_data_may_be_a_map() {
        let figure =
            parse(r#"{"type":"bar","title":"Spend","unit":"$","data":{"Mon":1.5,"Tue":"$2,000"}}"#)
                .unwrap();
        assert_eq!(figure.title, "Spend");
        let Mark::Bar { x, series, .. } = &figure.panels[0].mark else {
            panic!()
        };
        assert_eq!(x, &["Mon", "Tue"]);
        assert_eq!(series[0].values, vec![Some(1.5), Some(2000.0)]);
    }

    #[test]
    fn panels_series_and_trailing_commas() {
        let figure = parse(
            r#"{"title":"Week","columns":2,"panels":[
                {"type":"line","x":["2026-10-01","2026-10-02","2026-10-03"],"series":[{"name":"a","values":[1,null,3]},{"name":"b","values":[2,2,2],"dashed":true,"tone":"amber"},]},
                {"type":"stats","items":[{"label":"Turns","value":42,"delta":"+3"}]},
                {"type":"graph","edges":["A -> B: charges",["B","C"]]},
            ]}"#,
        )
        .unwrap();
        assert_eq!(figure.columns, 2);
        assert_eq!(figure.panels.len(), 3);
        let Mark::Line { axis, series, .. } = &figure.panels[0].mark else {
            panic!()
        };
        assert_eq!(*axis, Axis::Time);
        assert_eq!(series[1].colour, AMBER);
        assert!(series[1].dashed);
        let Mark::Graph { nodes, edges } = &figure.panels[2].mark else {
            panic!()
        };
        assert_eq!(nodes.len(), 3);
        assert_eq!(edges[0].label, "charges");
    }

    #[test]
    fn only_colours_reach_the_svg() {
        let figure = parse(r##"{"type":"pie","data":[{"label":"a","value":1,"color":"#abc"},{"label":"b","value":2,"color":"red\"/><script>"}]}"##).unwrap();
        let Mark::Pie { slices, .. } = &figure.panels[0].mark else {
            panic!()
        };
        assert_eq!(slices[0].colour, "#aabbcc");
        assert_eq!(
            slices[1].colour, SERIES[1],
            "an unreadable colour falls back to the series"
        );
    }

    #[test]
    fn days_round_trip() {
        assert_eq!(day("1970-01-01"), Some(0.0));
        assert_eq!(day_label(day("2026-10-08").unwrap(), 30.0), "8 Oct");
        assert_eq!(day_label(day("2026-03-01").unwrap(), 900.0), "Mar 2026");
        assert_eq!(day("09:30"), Some(570.0 / 1440.0));
        assert_eq!(day_label(570.0 / 1440.0, 1.0), "09:30");
        assert!(day("hello").is_none());
    }

    #[test]
    fn bad_figures_say_why() {
        assert!(parse("not json").is_err());
        assert!(parse(r#"{"type":"wat"}"#)
            .unwrap_err()
            .contains("unknown type"));
        assert!(parse(r#"{"panels":[{"type":"bar","data":{}}]}"#).is_err());
    }
}
