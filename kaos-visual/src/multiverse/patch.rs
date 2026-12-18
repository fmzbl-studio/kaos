//! A patchable multiverse. Geometry and view settings belong to the canvas;
//! actions belong to the existing typed-rite/inspector paths. No store reads,
//! model calls, or subprocesses happen while painting this surface.

use std::collections::{HashMap, HashSet};

use eframe::egui::{self, pos2, vec2, Color32, Pos2, Rect, Stroke, Vec2};
use kaos_universe::simulation::Key;
use serde_json::{json, Value};

use crate::multiverse::rack::{self, Kind as RackKind, Module};
use crate::multiverse::tree::{Action, Edit, Grove, Layers, Limb, Spot};
use crate::multiverse::Inspector;
use crate::theme::Ink;

const MODULE: Vec2 = vec2(244.0, 96.0);
const COLUMN: f32 = 320.0;
const ROW_GAP: f32 = 20.0;
const MIN_ZOOM: f32 = 0.00001;
const MAX_ZOOM: f32 = 2.0;

use crate::multiverse::chain::Status;

fn status_of(limb: &Limb) -> Status {
    let value = limb.note.split('·').next().unwrap_or("").trim();
    if matches!(limb.spot.key, Some(Key::Being(..))) {
        if let Some(status) = Status::ALL
            .into_iter()
            .find(|s| s.label().eq_ignore_ascii_case(value))
        {
            return status;
        }
        match value {
            "running" | "starting" => Status::Working,
            "cancelled" | "banished" | "held" => Status::Stopped,
            "error" | "failed" | "interrupted" | "blocked" => Status::Stalled,
            "awaiting confirmation" | "awaiting input" => Status::Waiting,
            "pending" => Status::Queued,
            "completed" | "finished" => Status::Done,
            _ if limb.hot => Status::Working,
            _ => Status::Idle,
        }
    } else if limb.hot {
        Status::Working
    } else {
        Status::Idle
    }
}
fn status_color(status: Status, ink: Ink) -> Color32 {
    match status {
        Status::Working | Status::Queued => ink.secondary,
        Status::Stalled => ink.danger,
        Status::Stopped | Status::Paused | Status::Waiting => ink.accent,
        _ => ink.faint,
    }
}

pub(super) struct Patch {
    positions: HashMap<Spot, Pos2>,
    collapsed: HashSet<Spot>,
    center: Pos2,
    zoom: f32,
    fit_pending: bool,
    initialized: bool,
    layout_stamp: u64,
    focus_pending: Option<Spot>,
    outline: bool,
    grid: bool,
    previews: bool,
    minimap: bool,
    configure: bool,
    create: bool,
    create_name: String,
    create_task: String,
    create_kind: usize,
    wiring: bool,
    filter: Status,
    query: String,
    scope: Option<Spot>,
    selected: Option<Spot>,
    external_selection: Option<Spot>,
    cable: Option<Spot>,
    cable_target: Option<Spot>,
    flows: [bool; 3],
    notice: String,
    presets: Vec<(String, Value)>,
    preset_name: String,
    pub(super) moved: bool,
    /// Allocated by the map before its canvas is painted. Studio paints its
    /// existing inspector here, clipped and scrolled within the same pane.
    pub(super) inspector_open: bool,
    pub(super) inspector_bounds: Option<Rect>,
    field: Option<Rect>,
    painted: usize,
    /// The rest of the Multiverse as modules of this canvas. See [`rack`].
    rack: Vec<Module>,
    rack_next: u64,
    /// The full rack was laid out once; a person's own arrangement is kept.
    rack_seeded: bool,
    /// Lay the full rack out again on the next frame.
    rack_reset: bool,
    /// Set by the Map: the rack plays only in the expanded Map, where the
    /// panels it replaces are not drawn beside it.
    pub(super) rack_live: bool,
    /// Where each playable module's panel is this frame.
    pub(super) frames: Vec<rack::Frame>,
}
impl Default for Patch {
    fn default() -> Self {
        Self {
            positions: HashMap::new(),
            collapsed: HashSet::new(),
            center: Pos2::ZERO,
            zoom: 1.0,
            fit_pending: true,
            initialized: false,
            layout_stamp: 0,
            focus_pending: None,
            outline: false,
            grid: false,
            previews: true,
            minimap: true,
            configure: false,
            create: false,
            create_name: String::new(),
            create_task: String::new(),
            create_kind: 0,
            wiring: false,
            filter: Status::All,
            query: String::new(),
            scope: None,
            selected: None,
            external_selection: None,
            cable: None,
            cable_target: None,
            flows: [true; 3],
            notice: String::new(),
            presets: Vec::new(),
            preset_name: String::new(),
            moved: false,
            inspector_open: false,
            inspector_bounds: None,
            field: None,
            painted: 0,
            rack: Vec::new(),
            rack_next: 1,
            rack_seeded: false,
            rack_reset: false,
            rack_live: false,
            frames: Vec::new(),
        }
    }
}

struct Node<'a> {
    limb: &'a Limb,
    parent: Option<usize>,
    depth: usize,
    status: Status,
    live: usize,
    gods: usize,
    agents: usize,
    visible: bool,
}
fn flatten<'a>(grove: &'a Grove, all: bool) -> Vec<Node<'a>> {
    fn walk<'a>(
        limb: &'a Limb,
        parent: Option<usize>,
        depth: usize,
        nodes: &mut Vec<Node<'a>>,
    ) -> (usize, usize, usize) {
        let index = nodes.len();
        let status = status_of(limb);
        let mut live =
            usize::from(status == Status::Working && matches!(limb.spot.key, Some(Key::Being(..))));
        let mut gods = usize::from(matches!(limb.spot.key, Some(Key::God(_))));
        let mut agents = usize::from(matches!(limb.spot.key, Some(Key::Being(..))));
        nodes.push(Node {
            limb,
            parent,
            depth,
            status,
            live,
            gods,
            agents,
            visible: true,
        });
        let mut children: Vec<_> = limb.children.iter().collect();
        children.sort_by(|a, b| {
            kind_order(a)
                .cmp(&kind_order(b))
                .then_with(|| a.label.cmp(&b.label))
                .then_with(|| a.spot.key.cmp(&b.spot.key))
        });
        for child in children {
            let (working, g, a) = walk(child, Some(index), depth + 1, nodes);
            live += working;
            gods += g;
            agents += a;
        }
        nodes[index].live = live;
        nodes[index].gods = gods;
        nodes[index].agents = agents;
        (live, gods, agents)
    }
    let mut nodes = Vec::new();
    for root in grove.roots.iter().take(if all { usize::MAX } else { 1 }) {
        walk(root, None, 0, &mut nodes);
    }
    nodes
}

fn kind_order(limb: &Limb) -> u8 {
    match &limb.spot.key {
        None => 0,
        Some(Key::Universe(_)) => 1,
        Some(Key::God(_)) => 2,
        Some(Key::Being(..)) => 3,
        Some(Key::Law(..)) => 4,
    }
}
fn kind_label(limb: &Limb) -> &'static str {
    match &limb.spot.key {
        None => "MULTIVERSE",
        Some(Key::Universe(_)) => "UNIVERSE",
        Some(Key::God(_)) => "GOD",
        Some(Key::Law(..)) => "LAW",
        Some(Key::Being(..)) if limb.kind.contains("manager") => "MANAGER",
        Some(Key::Being(..)) if limb.kind.contains("program") => "PROGRAM AGENT",
        _ => "AGENT",
    }
}
fn kind_color(limb: &Limb, ink: Ink) -> Color32 {
    match &limb.spot.key {
        None => ink.ink,
        Some(Key::Universe(_) | Key::God(_)) => ink.secondary,
        Some(Key::Law(..)) => ink.accent,
        _ => ink.faint,
    }
}
fn node_summary(node: &Node<'_>) -> String {
    let children = &node.limb.children;
    let count = |n: usize, one: &str| {
        if n == 1 {
            format!("1 {one}")
        } else {
            format!("{n} {one}s")
        }
    };
    match &node.limb.spot.key {
        None => format!(
            "{} · {}",
            count(children.len(), "universe"),
            count(node.gods, "God")
        ),
        Some(Key::Universe(_)) => format!(
            "{} · {}",
            count(node.gods, "God"),
            count(node.agents, "agent")
        ),
        Some(Key::God(_)) => format!("{} · {} working", count(node.agents, "agent"), node.live),
        Some(Key::Being(..)) if !children.is_empty() => format!(
            "{} · {}",
            node.status.label(),
            count(children.len(), "report")
        ),
        Some(Key::Being(..)) => node.status.label().into(),
        Some(Key::Law(..)) => "Applies to its universe".into(),
    }
}

/// Disjoint subtree intervals preserve parentage even for uneven teams. Each
/// parent is centered on its children; unrelated branches never interleave.
/// The compact alternative is the SAME preorder hierarchy, as an outline.
fn hierarchy_positions(nodes: &[Node<'_>], outline: bool) -> Vec<Pos2> {
    let base = nodes
        .iter()
        .filter(|n| n.visible)
        .map(|n| n.depth)
        .min()
        .unwrap_or(0);
    let mut out = vec![Pos2::ZERO; nodes.len()];
    if outline {
        for (row, (i, n)) in nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.visible)
            .enumerate()
        {
            out[i] = pos2(
                n.depth.saturating_sub(base) as f32 * 22.0,
                row as f32 * (MODULE.y + 12.0),
            );
        }
        return out;
    }
    let mut children = vec![Vec::new(); nodes.len()];
    let mut roots = Vec::new();
    for (i, n) in nodes.iter().enumerate().filter(|(_, n)| n.visible) {
        if let Some(parent) = n.parent.filter(|p| nodes[*p].visible) {
            children[parent].push(i);
        } else {
            roots.push(i);
        }
    }
    let mut height = vec![MODULE.y; nodes.len()];
    for i in (0..nodes.len()).rev() {
        if !children[i].is_empty() {
            height[i] = children[i].iter().map(|c| height[*c]).sum::<f32>()
                + ROW_GAP * (children[i].len() - 1) as f32;
        }
    }
    let mut stack = Vec::new();
    let mut top = 0.0;
    for root in roots {
        stack.push((root, top));
        top += height[root] + 64.0;
    }
    while let Some((i, top)) = stack.pop() {
        out[i] = pos2(
            nodes[i].depth.saturating_sub(base) as f32 * COLUMN,
            top + (height[i] - MODULE.y) * 0.5,
        );
        let mut y = top;
        for child in &children[i] {
            stack.push((*child, y));
            y += height[*child] + ROW_GAP;
        }
    }
    out
}

// Use structured identities: names and IDs may contain slashes, spaces and
// colons, and a God and one of its beings must never share a saved position.
fn spot_saved(spot: &Spot) -> Value {
    let key = match &spot.key {
        None => json!(["root"]),
        Some(Key::Universe(id)) => json!(["universe", id]),
        Some(Key::God(id)) => json!(["god", id]),
        Some(Key::Being(id, being)) => json!(["being", id, being]),
        Some(Key::Law(id, name)) => json!(["law", id, name]),
    };
    json!([spot.multiverse, key])
}
fn spot_restored(value: &Value) -> Option<Spot> {
    let multiverse = value[0].as_str()?;
    let id = || value[1][1].as_str().map(str::to_owned);
    let key = match value[1][0].as_str()? {
        "root" => return Some(Spot::multiverse(multiverse)),
        "universe" => Key::Universe(id()?),
        "god" => Key::God(id()?),
        "being" => Key::Being(id()?, value[1][2].as_u64()?),
        "law" => Key::Law(id()?, value[1][2].as_str()?.to_owned()),
        _ => return None,
    };
    Some(Spot::at(multiverse, key))
}
fn point(value: &Value) -> Option<Pos2> {
    let x = value[0].as_f64()? as f32;
    let y = value[1].as_f64()? as f32;
    (x.is_finite() && y.is_finite() && x.abs() <= 1e8 && y.abs() <= 1e8).then_some(pos2(x, y))
}

fn module_saved(module: &Module) -> Value {
    json!({"id":module.id,"kind":module.kind.saved(),
        "at":[module.at.x,module.at.y],"size":[module.size.x,module.size.y],
        "source":module.source.as_ref().map(spot_saved)})
}
fn module_restored(value: &Value) -> Option<Module> {
    let kind = RackKind::restored(value["kind"].as_str()?)?;
    let size = point(&value["size"])?;
    Some(Module {
        id: value["id"].as_u64()?,
        kind,
        at: point(&value["at"])?,
        size: vec2(size.x, size.y).clamp(rack::SMALLEST, rack::LARGEST),
        source: spot_restored(&value["source"]).filter(|s| kind.accepts(s)),
    })
}

/// Direction is explicit: a universe's receive port subscribes to another
/// universe's output. Rite::Bond(from, to) means `from` receives from `to`.
fn connection(source: &Spot, target: &Spot, flows: &[bool; 3]) -> Result<Edit, &'static str> {
    if source == target {
        return Err("Choose a different module.");
    }
    if source.multiverse != target.multiverse {
        return Err("Connections must stay inside one multiverse.");
    }
    match (&source.key, &target.key) {
        (Some(Key::Universe(_)), Some(Key::Universe(_))) => {
            let flows: Vec<String> = ["law", "memory", "proclaim"]
                .iter()
                .zip(flows)
                .filter(|(_, on)| **on)
                .map(|(s, _)| (*s).to_string())
                .collect();
            if flows.is_empty() {
                return Err("Choose at least one flow.");
            }
            Ok(Edit::Bond {
                from: target.clone(),
                to: source.clone(),
                flows,
            })
        }
        (Some(Key::God(_)), Some(Key::Universe(_))) => Ok(Edit::Place {
            archon: source.clone(),
            aeon: target.clone(),
        }),
        (Some(Key::Being(a, _)), Some(Key::Being(b, _))) if a == b => Ok(Edit::Link {
            a: source.clone(),
            b: target.clone(),
        }),
        _ => Err("Patch universe → universe, God → universe, or two agents of the same God."),
    }
}

impl Patch {
    pub(super) fn saved(&self) -> Value {
        let mut positions: Vec<_> = self
            .positions
            .iter()
            .map(|(spot, p)| json!([spot_saved(spot), [p.x, p.y]]))
            .collect();
        positions.sort_by_cached_key(Value::to_string);
        let mut collapsed: Vec<_> = self.collapsed.iter().map(spot_saved).collect();
        collapsed.sort_by_cached_key(Value::to_string);
        json!({"version":2,"positions":positions,"collapsed":collapsed,
            "center":[self.center.x,self.center.y],"zoom":self.zoom,"outline":self.outline,
            "grid":self.grid,"previews":self.previews,
            "minimap":self.minimap,"filter":self.filter.label(),"scope":self.scope.as_ref().map(spot_saved),
            "presets":self.presets.iter().map(|(name, view)|json!({"name":name,"view":view})).collect::<Vec<_>>(),
            "rack":self.rack.iter().map(module_saved).collect::<Vec<_>>(),"rack_seeded":self.rack_seeded})
    }
    pub(super) fn restore(&mut self, value: &Value) {
        if !value.is_object() {
            return;
        }
        self.positions = value["positions"]
            .as_array()
            .into_iter()
            .flatten()
            .take(100_000)
            .filter_map(|v| Some((spot_restored(&v[0])?, point(&v[1])?)))
            .collect();
        self.collapsed = value["collapsed"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(spot_restored)
            .collect();
        self.center = point(&value["center"]).unwrap_or(Pos2::ZERO);
        self.zoom = value["zoom"]
            .as_f64()
            .filter(|z| z.is_finite())
            .unwrap_or(1.0)
            .clamp(MIN_ZOOM as f64, MAX_ZOOM as f64) as f32;
        self.initialized = value["version"].as_u64() == Some(2);
        self.layout_stamp = 0;
        self.fit_pending = !self.initialized || self.positions.is_empty();
        self.outline = value["outline"].as_bool().unwrap_or(false);
        if !self.initialized {
            // Version 1's flat rack is the layout this view replaces. Old
            // named presets retain their names and migrate when restored too.
            self.positions.clear();
            self.collapsed.clear();
            self.scope = None;
            self.center = Pos2::ZERO;
            self.zoom = 1.0;
        }
        for (name, field) in [
            ("grid", &mut self.grid),
            ("previews", &mut self.previews),
            ("minimap", &mut self.minimap),
        ] {
            *field = value[name].as_bool().unwrap_or(name != "grid");
        }
        self.filter = Status::ALL
            .into_iter()
            .find(|s| Some(s.label()) == value["filter"].as_str())
            .unwrap_or_default();
        self.scope = self
            .initialized
            .then(|| spot_restored(&value["scope"]))
            .flatten();
        self.presets = value["presets"]
            .as_array()
            .into_iter()
            .flatten()
            .take(8)
            .filter_map(|v| Some((v["name"].as_str()?.to_owned(), v["view"].clone())))
            .collect();
        self.rack.clear();
        for module in value["rack"]
            .as_array()
            .into_iter()
            .flatten()
            .take(64)
            .filter_map(module_restored)
        {
            let singleton = !module.kind.patchable();
            let taken = self
                .rack
                .iter()
                .any(|m| m.id == module.id || singleton && m.kind == module.kind);
            if !taken {
                self.rack.push(module);
            }
        }
        self.rack_next = self.rack.iter().map(|m| m.id + 1).max().unwrap_or(1);
        self.rack_seeded = value["rack_seeded"].as_bool().unwrap_or(false);
    }
    pub(super) fn fit(&mut self) {
        self.fit_pending = true;
    }
    fn to_screen(&self, p: Pos2, field: Rect) -> Pos2 {
        field.center() + (p - self.center) * self.zoom
    }
    fn to_world(&self, p: Pos2, field: Rect) -> Pos2 {
        self.center + (p - field.center()) / self.zoom
    }
    fn zoom_at(&mut self, factor: f32, at: Pos2, field: Rect) {
        let anchor = self.to_world(at, field);
        self.zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        self.center = anchor - (at - field.center()) / self.zoom;
        self.moved = true;
    }
    fn overview(&mut self, nodes: &[Node<'_>]) {
        self.collapsed.clear();
        for n in nodes {
            if matches!(n.limb.spot.key, Some(Key::God(_) | Key::Being(..)))
                || matches!(n.limb.spot.key, Some(Key::Universe(_))) && n.limb.children.len() > 4
            {
                self.collapsed.insert(n.limb.spot.clone());
            }
        }
        self.scope = None;
        self.filter = Status::All;
        self.initialized = true;
        self.layout_stamp = 0;
        self.fit();
        self.moved = true;
    }

    fn arrange(&mut self, nodes: &[Node<'_>], outline: bool) {
        let coordinates = hierarchy_positions(nodes, outline);
        for (n, p) in nodes.iter().zip(coordinates) {
            self.positions.insert(n.limb.spot.clone(), p);
        }
        self.moved = true;
    }

    fn populate(&mut self, nodes: &[Node<'_>]) {
        if !self.initialized && !nodes.is_empty() {
            self.overview(nodes);
        }
    }

    fn layout(&mut self, nodes: &[Node<'_>], outline: bool) {
        use std::hash::{Hash, Hasher};
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        outline.hash(&mut hash);
        for n in nodes {
            n.limb.spot.hash(&mut hash);
            n.parent.hash(&mut hash);
            n.visible.hash(&mut hash);
        }
        let stamp = hash.finish();
        if self.layout_stamp != stamp {
            self.arrange(nodes, outline);
            self.layout_stamp = stamp;
        }
    }

    fn reveal(&mut self, spot: &Spot, nodes: &[Node<'_>]) {
        if let Some(mut i) = nodes.iter().position(|n| n.limb.spot == *spot) {
            self.scope = None;
            self.filter = Status::All;
            while let Some(parent) = nodes[i].parent {
                self.collapsed.remove(&nodes[parent].limb.spot);
                i = parent;
            }
        }
        self.focus_pending = Some(spot.clone());
        self.fit_pending = false;
        self.selected = Some(spot.clone());
        self.moved = true;
    }
    fn visibility(&self, nodes: &mut [Node<'_>]) {
        let mut inside = vec![false; nodes.len()];
        let mut blocked = vec![false; nodes.len()];
        let scope = self
            .scope
            .as_ref()
            .filter(|s| nodes.iter().any(|n| n.limb.spot == **s));
        let mut matches: Vec<bool> = nodes
            .iter()
            .map(|n| {
                self.filter == Status::All
                    || matches!(n.limb.spot.key, Some(Key::Being(..))) && n.status == self.filter
            })
            .collect();
        for i in (0..nodes.len()).rev() {
            if let Some(parent) = nodes[i].parent {
                matches[parent] |= matches[i];
            }
        }
        for i in 0..nodes.len() {
            let parent = nodes[i].parent;
            let is_scope = scope == Some(&nodes[i].limb.spot);
            inside[i] = scope.is_none() || is_scope || parent.is_some_and(|p| inside[p]);
            blocked[i] = self.filter == Status::All
                && !is_scope
                && parent
                    .is_some_and(|p| blocked[p] || self.collapsed.contains(&nodes[p].limb.spot));
            nodes[i].visible = inside[i] && !blocked[i] && matches[i];
        }
    }
    fn settings(&mut self, ui: &mut egui::Ui, nodes: &[Node<'_>]) {
        egui::ScrollArea::vertical().id_salt("patch-settings").max_height(125.0).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (label,value) in [("Grid",&mut self.grid),("Team summaries",&mut self.previews),("Navigator",&mut self.minimap)] {
                    self.moved |= ui.checkbox(value,label).changed();
                }
                if ui.checkbox(&mut self.outline,"Always use outline").changed() { self.fit(); self.moved = true; }
                if ui.button("Collapse teams").clicked() { self.overview(nodes); }
                if ui.button("Expand everything").clicked() { self.collapsed.clear(); self.fit(); self.moved = true; }
            });
            ui.horizontal_wrapped(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.preset_name).hint_text("Layout name").desired_width(130.0));
                if ui.add_enabled(!self.preset_name.trim().is_empty(), egui::Button::new("Save layout")).clicked() {
                    let name: String = self.preset_name.trim().chars().take(80).collect();
                    let mut view = self.saved(); view.as_object_mut().unwrap().remove("presets");
                    self.presets.retain(|(n,_)|n != &name);
                    if self.presets.len() == 8 { self.presets.remove(0); }
                    self.presets.push((name, view)); self.moved = true;
                }
                let mut restore = None;
                let mut remove = None;
                for (i,(name,_)) in self.presets.iter().enumerate() {
                    if ui.button(name).on_hover_text("Restore this layout").clicked() { restore = Some(i); }
                    if ui.small_button("×").on_hover_text(format!("Delete layout {name}")).clicked() { remove = Some(i); }
                }
                if let Some(i) = restore {
                    let view = self.presets[i].1.clone(); let presets = std::mem::take(&mut self.presets);
                    self.restore(&view); self.presets = presets; self.moved = true;
                }
                if let Some(i) = remove { self.presets.remove(i); self.moved = true; }
            });
            ui.small("Parents and their children stay together automatically. Click a card to select; double-click for output. Use + / − on a card to expand or collapse its branch. Drag to pan; scroll to zoom (or scroll the narrow outline). Wiring exposes additional connections and patch jacks.");
        });
    }

    fn create_ui(&mut self, ui: &mut egui::Ui, limb: &Limb, actions: &mut Vec<Action>) {
        let choices: &[&str] = match &limb.spot.key {
            None => &["Universe"],
            Some(Key::Universe(_)) => &["God", "Law"],
            Some(Key::God(_) | Key::Being(..)) => &["Worker agent", "Manager agent"],
            Some(Key::Law(..)) => &[],
        };
        if choices.is_empty() {
            ui.small("Select a universe or God to add modules under it.");
            return;
        }
        self.create_kind = self.create_kind.min(choices.len() - 1);
        ui.horizontal_wrapped(|ui| {
            for (i, label) in choices.iter().enumerate() {
                ui.selectable_value(&mut self.create_kind, i, *label);
            }
        });
        ui.add(
            egui::TextEdit::singleline(&mut self.create_name)
                .hint_text("Module name")
                .desired_width(ui.available_width()),
        );
        if limb.spot.key.is_some() {
            ui.add(
                egui::TextEdit::multiline(&mut self.create_task)
                    .hint_text("Objective, task or law text")
                    .desired_rows(2)
                    .desired_width(ui.available_width()),
            );
        }
        if ui
            .add_enabled(
                !self.create_name.trim().is_empty()
                    && (limb.spot.key.is_none() || !self.create_task.trim().is_empty()),
                egui::Button::new("Stage new module"),
            )
            .clicked()
        {
            let name = self.create_name.trim().to_owned();
            let task = self.create_task.trim().to_owned();
            let edit = match &limb.spot.key {
                None => Edit::CreateAeon { name },
                Some(Key::Universe(_)) if self.create_kind == 0 => Edit::FoundArchon {
                    aeon: limb.spot.clone(),
                    name,
                    objective: task,
                },
                Some(Key::Universe(_)) => Edit::Decree {
                    aeon: limb.spot.clone(),
                    name,
                    text: task,
                },
                _ => Edit::Invoke {
                    parent: limb.spot.clone(),
                    name,
                    task,
                    manager: self.create_kind == 1,
                },
            };
            actions.push(Action::Inspect(limb.spot.clone(), Inspector::Detail));
            actions.push(Action::Edit(edit));
            self.create = false;
            self.create_name.clear();
            self.create_task.clear();
        }
    }

    fn wiring_ui(
        &mut self,
        ui: &mut egui::Ui,
        grove: &Grove,
        limb: &Limb,
        actions: &mut Vec<Action>,
    ) {
        let mut count = 0;
        let names: HashMap<_, _> = flatten(grove, true)
            .into_iter()
            .map(|n| (&n.limb.spot, n.limb.label.as_str()))
            .collect();
        let name = |s: &Spot| names.get(s).copied().unwrap_or("missing module");
        for (receiver, source, flows) in &grove.bonds {
            if *receiver != limb.spot && *source != limb.spot {
                continue;
            }
            count += 1;
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("{} → {} · {flows}", name(source), name(receiver)));
                if ui.small_button("Disconnect").clicked() {
                    actions.push(Action::Inspect(receiver.clone(), Inspector::Detail));
                    actions.push(Action::Edit(Edit::Unbond {
                        from: receiver.clone(),
                        to: source.clone(),
                    }));
                }
            });
        }
        for (a, b) in &grove.links {
            if *a != limb.spot && *b != limb.spot {
                continue;
            }
            count += 1;
            ui.label(format!("Peer link: {} ↔ {}", name(a), name(b)));
        }
        if count == 0 {
            ui.small("No patch cables on this module. Hierarchy lines show where modules belong.");
        }
        ui.small("Right jack = output; left jack = receive. Universe cables carry selected laws, memory and proclamations. Agent cables allow peer communication. God → universe moves the God.");
    }

    /// Add a module at the middle of the view.
    fn add_module(&mut self, kind: RackKind) {
        let field = self
            .field
            .unwrap_or(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0)));
        let at = self.to_world(field.center(), field) - kind.size() * 0.5;
        let id = self.rack_next;
        self.rack_next += 1;
        self.rack.push(Module {
            id,
            kind,
            at,
            size: kind.size(),
            source: None,
        });
        self.rack_seeded = true;
        self.moved = true;
    }

    fn rack_menu(&mut self, ui: &mut egui::Ui) {
        ui.menu_button("Modules", |ui| {
            for kind in RackKind::ALL {
                let present = self.rack.iter().any(|m| m.kind == kind);
                let enabled = kind.patchable() || !present;
                let label = if kind.patchable() && present {
                    format!("Another {}", kind.title())
                } else {
                    kind.title().to_owned()
                };
                if ui
                    .add_enabled(enabled, egui::Button::new(label))
                    .on_hover_text(kind.hint())
                    .on_disabled_hover_text(format!("{} is already in the rack", kind.title()))
                    .clicked()
                {
                    self.add_module(kind);
                    ui.close_menu();
                }
            }
            ui.separator();
            if ui
                .button("Full rack")
                .on_hover_text("Lay every module out around the hierarchy again")
                .clicked()
            {
                self.rack_reset = true;
                ui.close_menu();
            }
            if ui
                .add_enabled(!self.rack.is_empty(), egui::Button::new("Clear rack"))
                .clicked()
            {
                self.rack.clear();
                self.rack_seeded = true;
                self.moved = true;
                ui.close_menu();
            }
        });
    }

    /// Paint the rack's modules: their faces, jacks, cables, grips. A module's
    /// panel is the Studio's to draw, into the frame recorded here.
    #[allow(clippy::too_many_arguments)]
    fn rack_paint(
        &mut self,
        ui: &mut egui::Ui,
        painter: &egui::Painter,
        ink: Ink,
        field: Rect,
        nodes: &[Node<'_>],
        rects: &[Rect],
        index: &HashMap<&Spot, usize>,
        selected: Option<&Spot>,
    ) {
        let zoom = self.zoom;
        let mut remove = None;
        let mut notice = None;
        for m in 0..self.rack.len() {
            let module = self.rack[m].clone();
            let rect = Rect::from_min_size(self.to_screen(module.at, field), module.size * zoom);
            let title = Rect::from_min_size(rect.min, vec2(rect.width(), rack::TITLE * zoom));
            let jack = rect.left_top() + vec2(0.0, rack::TITLE * 0.5 * zoom);
            // The cable first, so a module's face covers where it plugs in.
            let feed = match &module.source {
                Some(source) => index.get(source).map(|i| (*i, true)),
                None if module.kind.patchable() => selected
                    .filter(|s| module.kind.accepts(s))
                    .and_then(|s| index.get(s))
                    .map(|i| (*i, false)),
                None => None,
            };
            if let Some((i, patched)) = feed.filter(|(i, _)| nodes[*i].visible) {
                let from = rects[i].right_center();
                let sag = ((jack - from).length() * 0.18).clamp(20.0, 160.0) * zoom.max(0.2);
                let bend = ((jack.x - from.x).abs() * 0.4).max(40.0 * zoom);
                if Rect::from_two_pos(from, jack)
                    .expand(sag + bend)
                    .intersects(field)
                {
                    painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
                        [from, from + vec2(bend, sag), jack - vec2(bend, -sag), jack],
                        false,
                        Color32::TRANSPARENT,
                        if patched {
                            Stroke::new(2.4, ink.secondary)
                        } else {
                            Stroke::new(1.0, ink.mid)
                        },
                    ));
                }
            }
            if !rect.intersects(field) {
                continue;
            }
            let id = ui.id().with(("rack-module", module.id));
            painter.rect_filled(rect, 6.0, ink.ground);
            let accent = match module.kind {
                RackKind::Abraxas | RackKind::Chain => ink.ink,
                RackKind::Output | RackKind::Controls => ink.secondary,
                _ => ink.mid,
            };
            let grab = ui.interact(
                title.intersect(field),
                id.with("title"),
                egui::Sense::click_and_drag(),
            );
            painter.rect_stroke(
                rect,
                6.0,
                Stroke::new(
                    1.0,
                    if grab.hovered() || grab.dragged() {
                        ink.mid
                    } else {
                        ink.rule
                    },
                ),
            );
            painter.line_segment(
                [title.left_bottom(), title.right_bottom()],
                Stroke::new(1.0, ink.rule),
            );
            painter.line_segment(
                [
                    rect.left_top() + vec2(1.5, 6.0),
                    rect.left_bottom() - vec2(-1.5, 6.0),
                ],
                Stroke::new(3.0, accent),
            );
            if grab.dragged() {
                self.rack[m].at += ui.input(|i| i.pointer.delta()) / zoom;
                self.moved = true;
            }
            if grab.double_clicked() {
                self.center = module.rect().center();
                self.zoom = 1.0;
                self.moved = true;
            }
            let source = module.source.as_ref().map(|s| {
                index
                    .get(s)
                    .map_or_else(|| "missing".to_owned(), |i| nodes[*i].limb.label.clone())
            });
            let caption = match (&source, module.kind.patchable()) {
                (Some(name), _) => format!("{} · {name}", module.kind.title().to_uppercase()),
                (None, true) => {
                    format!("{} · follows selection", module.kind.title().to_uppercase())
                }
                (None, false) => module.kind.title().to_uppercase(),
            };
            let at = |x: f32, y: f32| rect.min + vec2(x, y) * zoom;
            let width = module.size.x;
            if rect.width() >= 60.0 {
                text(
                    painter,
                    Rect::from_min_max(at(16.0, 8.0), at(width - 40.0, rack::TITLE - 4.0)),
                    &caption,
                    (11.0 * zoom).max(8.0),
                    accent,
                    1,
                );
                if button(
                    ui,
                    painter,
                    Rect::from_min_size(at(width - 30.0, 4.0), vec2(24.0, 20.0) * zoom),
                    field,
                    id.with("close"),
                    "×",
                    ink,
                ) {
                    remove = Some(m);
                }
            }
            grab.on_hover_text(format!(
                "{} · {}\nDrag to move · double-click to bring it to full size",
                module.kind.title(),
                module.kind.hint()
            ));
            if module.kind.patchable() {
                painter.circle_filled(jack, 5.5 * zoom.max(0.4), ink.ground);
                painter.circle_stroke(
                    jack,
                    5.5 * zoom.max(0.4),
                    Stroke::new(
                        2.0,
                        if module.source.is_some() {
                            ink.secondary
                        } else {
                            ink.mid
                        },
                    ),
                );
                let hit =
                    Rect::from_center_size(jack, vec2(20.0, 22.0) * zoom.max(0.5)).intersect(field);
                if hit.is_positive() {
                    let response = ui.interact(hit, id.with("jack"), egui::Sense::click());
                    if response.clicked() {
                        match self.cable.take() {
                            Some(spot) if module.kind.accepts(&spot) => {
                                self.rack[m].source = Some(spot);
                                self.cable_target = None;
                                self.moved = true;
                            }
                            Some(spot) => {
                                notice = Some(format!(
                                    "{} takes a God or agent; that cable stays in your hand.",
                                    module.kind.title()
                                ));
                                self.cable = Some(spot);
                            }
                            None if module.source.is_some() => {
                                self.rack[m].source = None;
                                self.moved = true;
                                notice = Some(format!(
                                    "{} unpatched: it follows the selection again.",
                                    module.kind.title()
                                ));
                            }
                            None => {
                                notice = Some(
                                    "Start at a God or agent’s right output jack, then click this module’s input."
                                        .into(),
                                );
                            }
                        }
                    }
                    response.on_hover_text(if module.source.is_some() {
                        "Input · patched. Click to unpatch."
                    } else {
                        "Input · patch a God or agent here to give this module its own source"
                    });
                }
            }
            let body = Rect::from_min_max(rect.min + vec2(0.0, rack::TITLE * zoom), rect.max);
            if zoom >= rack::PLAYABLE && body.height() > 8.0 {
                let clip = body.intersect(field);
                if clip.is_positive() {
                    self.frames.push(rack::Frame {
                        id: module.id,
                        kind: module.kind,
                        source: module.source.clone(),
                        body,
                        clip,
                        zoom,
                    });
                }
            } else {
                text(
                    painter,
                    body.shrink(8.0 * zoom),
                    &format!("{}\n{}", module.kind.title(), module.kind.hint()),
                    (13.0 * zoom).max(8.0),
                    ink.faint,
                    3,
                );
            }
            // The grip, last, so it sits over the panel's corner.
            let corner = Rect::from_min_max(rect.max - vec2(16.0, 16.0) * zoom.max(0.5), rect.max)
                .intersect(field);
            if corner.is_positive() {
                let grip = ui.interact(corner, id.with("grip"), egui::Sense::drag());
                for k in 1..=3 {
                    let d = k as f32 * 4.0 * zoom.max(0.5);
                    painter.line_segment(
                        [rect.max - vec2(d, 2.0), rect.max - vec2(2.0, d)],
                        Stroke::new(1.0, if grip.hovered() { ink.mid } else { ink.rule }),
                    );
                }
                if grip.dragged() {
                    let size = self.rack[m].size + ui.input(|i| i.pointer.delta()) / zoom;
                    self.rack[m].size = size.clamp(rack::SMALLEST, rack::LARGEST);
                    self.moved = true;
                }
                grip.on_hover_cursor(egui::CursorIcon::ResizeNwSe);
            }
        }
        if let Some(m) = remove {
            self.rack.remove(m);
            self.moved = true;
        }
        if let Some(notice) = notice {
            self.notice = notice;
        }
    }

    /// Give a module a new source, or None to follow the selection again.
    pub(super) fn retarget(&mut self, id: u64, source: Option<Spot>) {
        if let Some(module) = self.rack.iter_mut().find(|m| m.id == id) {
            if source.as_ref().is_none_or(|s| module.kind.accepts(s)) && module.source != source {
                module.source = source;
                self.moved = true;
            }
        }
    }

    pub(super) fn rack(&self) -> &[Module] {
        &self.rack
    }

    /// Whether the pointer is over a playable module, whose panel owns the
    /// wheel: it scrolls the module, not the canvas.
    fn over_module(&self, field: Rect, pointer: Pos2) -> bool {
        self.rack_live
            && self.rack.iter().any(|m| {
                Rect::from_min_size(self.to_screen(m.at, field), m.size * self.zoom)
                    .intersect(field)
                    .contains(pointer)
            })
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn ui(
        &mut self,
        ui: &mut egui::Ui,
        ink: Ink,
        grove: &Grove,
        layers: Layers,
        selected: Option<&Spot>,
        bounds: Rect,
        unread: bool,
    ) -> Vec<Action> {
        let mut actions = Vec::new();
        self.frames.clear();
        let mut nodes = flatten(grove, layers.all);
        let first_view = !self.initialized;
        self.populate(&nodes);
        // Navigation from Chain or an inspector must reveal its destination,
        // but subsequent frames must not override navigation inside the Map.
        if selected != self.external_selection.as_ref() {
            if let Some(spot) = selected {
                if nodes.iter().any(|n| n.limb.spot == *spot) {
                    self.reveal(spot, &nodes);
                    self.external_selection = Some(spot.clone());
                }
            } else {
                self.external_selection = None;
            }
        }
        let mut reveal = None;
        egui::ScrollArea::vertical()
            .id_salt("patch-toolbar")
            .max_height((bounds.height() * 0.42).max(44.0))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Overview").clicked() {
                        self.overview(&nodes);
                    }
                    if ui.button("Fit").clicked() {
                        self.fit();
                    }
                    if let Some(scope) = self.scope.clone() {
                        if ui.button("Up").clicked() {
                            self.scope = nodes
                                .iter()
                                .find(|n| n.limb.spot == scope)
                                .and_then(|n| n.parent.map(|p| nodes[p].limb.spot.clone()));
                            self.fit();
                            self.moved = true;
                        }
                    }
                    ui.toggle_value(&mut self.configure, "Configure");
                    let before = self.filter;
                    egui::ComboBox::from_id_salt("patch-status")
                        .selected_text(self.filter.label())
                        .width(105.0)
                        .show_ui(ui, |ui| {
                            for status in Status::ALL {
                                ui.selectable_value(&mut self.filter, status, status.label());
                            }
                        });
                    if before != self.filter {
                        self.fit();
                        self.moved = true;
                    }
                    if self.rack_live {
                        self.rack_menu(ui);
                    }
                });
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.query)
                            .hint_text("Find a universe, God or agent…")
                            .desired_width((ui.available_width() - 58.0).max(1.0)),
                    );
                    if ui.small_button("Clear").clicked() {
                        self.query.clear();
                    }
                });
                if self.configure {
                    self.settings(ui, &nodes);
                }
                let chosen = self
                    .selected
                    .as_ref()
                    .or(selected)
                    .and_then(|s| nodes.iter().find(|n| n.limb.spot == *s))
                    .map(|n| n.limb);
                if let Some(limb) = chosen {
                    let mut trail = Vec::new();
                    let mut at = nodes.iter().position(|n| n.limb.spot == limb.spot);
                    while let Some(i) = at {
                        trail.push(i);
                        at = nodes[i].parent;
                    }
                    egui::ScrollArea::horizontal()
                        .id_salt("hierarchy-ancestors")
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                for (part, i) in trail.iter().rev().enumerate() {
                                    if part > 0 {
                                        ui.label("›");
                                    }
                                    if ui.small_button(&nodes[*i].limb.label).clicked() {
                                        reveal = Some(nodes[*i].limb.spot.clone());
                                    }
                                }
                            });
                        });
                    ui.horizontal_wrapped(|ui| {
                        if ui.small_button("Focus").clicked() {
                            reveal = Some(limb.spot.clone());
                        }
                        if !limb.children.is_empty() && ui.small_button("Inside").clicked() {
                            self.scope = Some(limb.spot.clone());
                            self.collapsed.remove(&limb.spot);
                            self.fit();
                            self.moved = true;
                        }
                        if ui.small_button("Output").clicked() {
                            actions.push(Action::Inspect(limb.spot.clone(), Inspector::Output));
                        }
                        if ui.small_button("Controls").clicked() {
                            actions.push(Action::Inspect(limb.spot.clone(), Inspector::Detail));
                        }
                        ui.toggle_value(&mut self.create, "Add child");
                        ui.toggle_value(&mut self.wiring, "Wiring");
                    });
                    if self.create {
                        self.create_ui(ui, limb, &mut actions);
                    }
                    if self.wiring {
                        self.wiring_ui(ui, grove, limb, &mut actions);
                    }
                }
                if !self.query.trim().is_empty() {
                    let query = self.query.trim().to_lowercase();
                    let matches: Vec<_> = nodes
                        .iter()
                        .filter(|n| {
                            n.limb.label.to_lowercase().contains(&query)
                                || n.limb.kind.to_lowercase().contains(&query)
                                || super::identity(&n.limb.spot)
                                    .to_lowercase()
                                    .contains(&query)
                        })
                        .collect();
                    egui::ScrollArea::vertical()
                        .id_salt("patch-search")
                        .max_height(96.0)
                        .show_rows(ui, 23.0, matches.len(), |ui, range| {
                            for i in range {
                                let n = matches[i];
                                if ui
                                    .add(
                                        egui::Button::new(format!(
                                            "{} · {} · {}",
                                            n.limb.label, n.limb.kind, n.limb.spot.multiverse
                                        ))
                                        .truncate(),
                                    )
                                    .clicked()
                                {
                                    reveal = Some(n.limb.spot.clone());
                                }
                            }
                        });
                }
                if let Some(scope) = &self.scope {
                    if let Some(n) = nodes.iter().find(|n| n.limb.spot == *scope) {
                        ui.small(format!("Inside {} · {}", n.limb.label, n.limb.kind));
                    }
                }
                if let Some(source) = self.cable.clone() {
                    ui.horizontal_wrapped(|ui| {
                        let name = |s: &Spot| {
                            nodes
                                .iter()
                                .find(|n| n.limb.spot == *s)
                                .map_or_else(|| super::identity(s), |n| n.limb.label.clone())
                        };
                        ui.label(format!("Patch from {}", name(&source)));
                        if let Some(target) = self.cable_target.clone() {
                            ui.label(format!("→ {}", name(&target)));
                            if matches!(
                                (&source.key, &target.key),
                                (Some(Key::Universe(_)), Some(Key::Universe(_)))
                            ) {
                                for (label, on) in ["Laws", "Memory", "Proclamations"]
                                    .into_iter()
                                    .zip(&mut self.flows)
                                {
                                    ui.checkbox(on, label);
                                }
                            }
                            match connection(&source, &target, &self.flows) {
                                Ok(edit) => {
                                    if ui.button("Stage connection").clicked() {
                                        // Select the owning multiverse before staging. The
                                        // dispatcher rejects cross-multiverse typed edits.
                                        actions.push(Action::Inspect(target, Inspector::Detail));
                                        actions.push(Action::Edit(edit));
                                        self.cable = None;
                                        self.cable_target = None;
                                    }
                                }
                                Err(message) => {
                                    ui.colored_label(ink.danger, message);
                                }
                            }
                        } else {
                            ui.small("Choose a receive jack. Escape cancels.");
                        }
                        if ui.small_button("Cancel patch").clicked() {
                            self.cable = None;
                            self.cable_target = None;
                        }
                    });
                }
                if !self.notice.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.small(&self.notice);
                        if ui.small_button("Dismiss").clicked() {
                            self.notice.clear();
                        }
                    });
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    self.cable = None;
                    self.cable_target = None;
                }
            });
        if let Some(spot) = reveal.take() {
            self.reveal(&spot, &nodes);
        }
        self.visibility(&mut nodes);
        let available = Rect::from_min_max(
            pos2(bounds.left(), ui.cursor().top().min(bounds.bottom())),
            bounds.max,
        );
        let opening_inspector = self.inspector_open && self.inspector_bounds.is_none();
        self.inspector_bounds = None;
        let mut field = available;
        if self.inspector_open && available.height() >= 180.0 {
            if available.width() >= 780.0 {
                let width = (available.width() * 0.38).min(480.0);
                let divider = available.right() - width;
                self.inspector_bounds = Some(Rect::from_min_max(
                    pos2(divider + 6.0, available.top()),
                    available.max,
                ));
                field.max.x = divider - 6.0;
            } else {
                let divider = available.top() + available.height() * 0.42;
                self.inspector_bounds = Some(Rect::from_min_max(
                    pos2(available.left(), divider + 6.0),
                    available.max,
                ));
                field.max.y = divider - 6.0;
            }
        }
        let outline = self.outline || field.width() < 620.0;
        let changed_shape = self
            .field
            .is_some_and(|previous| (previous.width() < 620.0) != (field.width() < 620.0));
        self.layout(&nodes, outline);
        if changed_shape {
            self.fit_pending = true;
            self.focus_pending = self
                .selected
                .as_ref()
                .or(selected)
                .filter(|s| nodes.iter().any(|n| n.visible && n.limb.spot == **s))
                .cloned();
        }
        if outline {
            self.zoom = 1.0;
        }
        let base_depth = nodes
            .iter()
            .filter(|n| n.visible)
            .map(|n| n.depth)
            .min()
            .unwrap_or(0);
        let indent = |n: &Node<'_>| {
            (n.depth.saturating_sub(base_depth) as f32 * 22.0).min((field.width() - 170.0).max(0.0))
        };
        if outline {
            for n in &nodes {
                if let Some(p) = self.positions.get_mut(&n.limb.spot) {
                    p.x = indent(n);
                }
            }
        }
        let size_of = |n: &Node<'_>| {
            if outline {
                vec2((field.width() - 38.0 - indent(n)).max(1.0), MODULE.y)
            } else {
                MODULE
            }
        };
        if opening_inspector && !first_view && !outline {
            if let Some(p) = self
                .selected
                .as_ref()
                .or(selected)
                .and_then(|s| self.positions.get(s))
            {
                self.center = *p + MODULE * 0.5;
                self.zoom = self.zoom.max(0.85);
                self.moved = true;
            }
        }
        self.field = Some(field);
        let (_, response) =
            ui.allocate_exact_size(available.size().max(Vec2::ZERO), egui::Sense::hover());
        let _ = response;
        if field.width() < 4.0 || field.height() < 4.0 {
            return actions;
        }
        let response = ui.interact(
            field,
            ui.id().with("patch-field"),
            egui::Sense::click_and_drag(),
        );
        let painter = ui.painter_at(field);
        painter.rect_filled(field, 4.0, ink.ground);
        painter.rect_stroke(field, 4.0, Stroke::new(1.0, ink.rule));
        let extent = nodes
            .iter()
            .filter(|n| n.visible)
            .fold(Rect::NOTHING, |r, n| {
                r.union(Rect::from_min_size(
                    self.positions[&n.limb.spot],
                    size_of(n),
                ))
            });
        if self.rack_live && !outline && (!self.rack_seeded || self.rack_reset) {
            self.rack = rack::full(extent, self.rack_next);
            self.rack_next += self.rack.len() as u64;
            self.rack_seeded = true;
            self.rack_reset = false;
            self.fit_pending = true;
            self.moved = true;
        }
        let rack_live = self.rack_live && !outline;
        let whole = if rack_live {
            self.rack.iter().fold(extent, |r, m| r.union(m.rect()))
        } else {
            extent
        };
        if self.fit_pending && whole.is_positive() {
            let extent = whole;
            if outline {
                self.zoom = 1.0;
                self.center = extent.min + field.size() * 0.5 - vec2(16.0, 36.0);
            } else {
                self.zoom = ((field.width() - 56.0).max(1.0) / extent.width())
                    .min((field.height() - 76.0).max(1.0) / extent.height())
                    .clamp(
                        if rack_live {
                            rack::PLAYABLE + 0.05
                        } else if first_view {
                            0.6
                        } else {
                            MIN_ZOOM
                        },
                        1.0,
                    );
                self.center = extent.center();
            }
            self.fit_pending = false;
            self.moved = true;
        }
        if let Some(spot) = self.focus_pending.take() {
            if let Some(n) = nodes.iter().find(|n| n.visible && n.limb.spot == spot) {
                self.zoom = 1.0;
                self.center = self.positions[&spot] + size_of(n) * 0.5;
                if outline {
                    self.center.x = field.width() * 0.5 - 16.0;
                    self.center.y = self.positions[&spot].y + field.height() * 0.5 - 36.0;
                }
                self.moved = true;
            }
        }
        if response.dragged() {
            self.center -= ui.input(|i| i.pointer.delta()) / self.zoom;
            self.moved = true;
        }
        if ui.rect_contains_pointer(field) {
            let (scroll, pinch, pointer) = ui.input(|i| {
                (
                    i.smooth_scroll_delta.y,
                    i.zoom_delta(),
                    i.pointer.hover_pos(),
                )
            });
            if let Some(pointer) = pointer.filter(|p| pinch != 1.0 || !self.over_module(field, *p))
            {
                if scroll != 0.0 || pinch != 1.0 {
                    if outline && pinch == 1.0 {
                        self.center.y -= scroll;
                        self.moved = true;
                    } else {
                        self.zoom_at((scroll * 0.002).exp() * pinch, pointer, field);
                    }
                }
            }
        }
        if outline {
            self.center.x = field.width() * 0.5 - 16.0;
            if extent.is_positive() {
                let min = field.height() * 0.5 - 36.0;
                let max = (extent.bottom() - field.height() * 0.5 + 20.0).max(min);
                self.center.y = self.center.y.clamp(min, max);
            }
        }
        if self.grid && self.zoom >= 0.3 {
            let spacing = 24.0 * self.zoom;
            let origin = self.to_screen(Pos2::ZERO, field);
            let mut x = field.left() + (origin.x - field.left()).rem_euclid(spacing);
            while x < field.right() {
                let mut y = field.top() + (origin.y - field.top()).rem_euclid(spacing);
                while y < field.bottom() {
                    painter.circle_filled(pos2(x, y), 0.65, ink.rule);
                    y += spacing;
                }
                x += spacing;
            }
        }
        let rects: Vec<_> = nodes
            .iter()
            .map(|n| {
                Rect::from_min_size(
                    self.to_screen(self.positions[&n.limb.spot], field),
                    size_of(n) * self.zoom,
                )
            })
            .collect();
        let index: HashMap<_, _> = nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (&n.limb.spot, i))
            .collect();
        let draw_cable = |a: usize, b: usize, color: Color32, width: f32| {
            if !nodes[a].visible || !nodes[b].visible {
                return;
            }
            let from = rects[a].right_center();
            let to = rects[b].left_center();
            if !Rect::from_two_pos(from, to)
                .expand(70.0 * self.zoom)
                .intersects(field)
            {
                return;
            }
            let bend = ((to.x - from.x).abs() * 0.4).max(45.0 * self.zoom);
            painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
                [from, from + vec2(bend, 0.0), to - vec2(bend, 0.0), to],
                false,
                Color32::TRANSPARENT,
                Stroke::new(width, color),
            ));
            if self.zoom > 0.2 {
                painter.circle_filled(to, 2.5, color);
            }
        };
        for (i, n) in nodes.iter().enumerate() {
            let Some(parent) = n.parent.filter(|p| nodes[*p].visible) else {
                continue;
            };
            if !n.visible {
                continue;
            }
            let color = if self
                .selected
                .as_ref()
                .or(selected)
                .is_some_and(|s| s == &n.limb.spot || s == &nodes[parent].limb.spot)
            {
                ink.secondary
            } else {
                ink.mid
            };
            let (from, to) = if outline {
                (
                    rects[parent].left_bottom() + vec2(10.0 * self.zoom, 0.0),
                    rects[i].left_center(),
                )
            } else {
                (rects[parent].right_center(), rects[i].left_center())
            };
            if !Rect::from_two_pos(from, to).expand(3.0).intersects(field) {
                continue;
            }
            if outline {
                painter.add(egui::Shape::line(
                    vec![from, pos2(from.x, to.y), to],
                    Stroke::new(1.4, color),
                ));
            } else {
                let mid = (from.x + to.x) * 0.5;
                painter.add(egui::Shape::line(
                    vec![from, pos2(mid, from.y), pos2(mid, to.y), to],
                    Stroke::new(1.4, color),
                ));
            }
        }
        if self.wiring && layers.bonds {
            for (receiver, source, _) in &grove.bonds {
                if let (Some(a), Some(b)) = (index.get(source), index.get(receiver)) {
                    draw_cable(*a, *b, ink.secondary, 2.0);
                }
            }
        }
        if self.wiring && layers.links {
            for (a, b) in &grove.links {
                if let (Some(a), Some(b)) = (index.get(a), index.get(b)) {
                    draw_cable(*a, *b, ink.mid, 1.5);
                }
            }
        }
        if self.wiring && layers.talk {
            for (a, b, _) in &grove.talk {
                if let (Some(a), Some(b)) = (index.get(a), index.get(b)) {
                    draw_cable(*a, *b, ink.accent, 2.5);
                }
            }
        }
        self.painted = 0;
        for (i, n) in nodes.iter().enumerate() {
            let rect = rects[i];
            if !n.visible || !rect.intersects(field) {
                continue;
            }
            self.painted += 1;
            let active = self.selected.as_ref().or(selected) == Some(&n.limb.spot);
            let id = ui.id().with(("hierarchy-node", &n.limb.spot));
            let hit = ui.interact(rect.intersect(field), id, egui::Sense::click());
            let accent = kind_color(n.limb, ink);
            painter.rect_filled(rect, 5.0, ink.ground);
            painter.rect_stroke(
                rect,
                5.0,
                Stroke::new(
                    if active { 2.0 } else { 1.0 },
                    if active {
                        ink.secondary
                    } else if hit.hovered() {
                        ink.mid
                    } else {
                        ink.rule
                    },
                ),
            );
            painter.line_segment(
                [
                    rect.left_top() + vec2(1.5, 5.0),
                    rect.left_bottom() - vec2(-1.5, 5.0),
                ],
                Stroke::new(3.0, accent),
            );
            if hit.clicked() {
                self.selected = Some(n.limb.spot.clone());
            }
            if hit.double_clicked() {
                self.selected = Some(n.limb.spot.clone());
                actions.push(Action::Inspect(n.limb.spot.clone(), Inspector::Output));
            }
            let parent_name = n
                .parent
                .map(|p| nodes[p].limb.label.as_str())
                .unwrap_or("Top level");
            hit.on_hover_text(format!(
                "{} · {}\nParent: {}\n{}\nDouble-click for output",
                n.limb.label,
                kind_label(n.limb),
                parent_name,
                n.limb.note.chars().take(500).collect::<String>()
            ));
            let scale = self.zoom;
            let at = |x, y| rect.min + vec2(x, y) * scale;
            let width = rect.width() / scale;
            if rect.width() >= 75.0 {
                text(
                    &painter,
                    Rect::from_min_max(at(12.0, 8.0), at(width - 38.0, 23.0)),
                    kind_label(n.limb),
                    (10.0 * scale).max(9.0),
                    accent,
                    1,
                );
                text(
                    &painter,
                    Rect::from_min_max(at(12.0, 27.0), at(width - 12.0, 61.0)),
                    &n.limb.label,
                    (14.0 * scale).max(10.0),
                    ink.ink,
                    2,
                );
                if self.previews {
                    let summary = node_summary(n);
                    text(
                        &painter,
                        Rect::from_min_max(at(12.0, 72.0), at(width - 12.0, 90.0)),
                        &summary,
                        (11.0 * scale).max(9.0),
                        ink.faint,
                        1,
                    );
                }
                if !n.limb.children.is_empty() {
                    let folded = self.collapsed.contains(&n.limb.spot);
                    if button(
                        ui,
                        &painter,
                        Rect::from_min_size(at(width - 32.0, 6.0), vec2(24.0, 22.0) * scale),
                        field,
                        id.with("branch"),
                        if folded { "+" } else { "−" },
                        ink,
                    ) {
                        if folded {
                            self.collapsed.remove(&n.limb.spot);
                        } else {
                            self.collapsed.insert(n.limb.spot.clone());
                        }
                        self.selected = Some(n.limb.spot.clone());
                        self.focus_pending = Some(n.limb.spot.clone());
                        self.moved = true;
                    }
                }
                if matches!(n.limb.spot.key, Some(Key::Being(..))) {
                    painter.circle_filled(
                        at(
                            width
                                - if n.limb.children.is_empty() {
                                    18.0
                                } else {
                                    50.0
                                },
                            17.0,
                        ),
                        3.0 * scale,
                        status_color(n.status, ink),
                    );
                }
            }
            if (self.wiring || self.cable.is_some() || rack_live)
                && matches!(
                    n.limb.spot.key,
                    Some(Key::Universe(_) | Key::Being(..) | Key::God(_))
                )
            {
                for (out, p) in [(false, rect.left_center()), (true, rect.right_center())] {
                    let jack = Rect::from_center_size(p, vec2(18.0, 22.0) * scale).intersect(field);
                    if !jack.is_positive() {
                        continue;
                    }
                    painter.circle_filled(p, 5.0 * scale, ink.ground);
                    painter.circle_stroke(
                        p,
                        5.0 * scale,
                        Stroke::new(2.0, if out { ink.secondary } else { ink.accent }),
                    );
                    let response = ui.interact(jack, id.with(out), egui::Sense::click());
                    if response.clicked() {
                        if out {
                            self.cable = Some(n.limb.spot.clone());
                            self.cable_target = None;
                        } else if self.cable.is_some() {
                            self.cable_target = Some(n.limb.spot.clone());
                        } else {
                            self.notice = "Start at a module’s right output jack, then choose a left receive jack.".into();
                        }
                    }
                    response.on_hover_text(if out {
                        "Output jack · start a connection"
                    } else {
                        "Receive jack · finish a connection"
                    });
                }
            }
        }
        if let Some(source) = &self.cable {
            if let (Some(i), Some(pointer)) =
                (index.get(source), ui.input(|i| i.pointer.hover_pos()))
            {
                if field.contains(pointer) {
                    painter.line_segment(
                        [rects[*i].right_center(), pointer],
                        Stroke::new(2.0, ink.secondary),
                    );
                }
            }
        }
        if rack_live {
            let chosen = self.selected.clone().or_else(|| selected.cloned());
            self.rack_paint(
                ui,
                &painter,
                ink,
                field,
                &nodes,
                &rects,
                &index,
                chosen.as_ref(),
            );
        }
        let extent = whole;
        if !outline
            && self.minimap
            && field.width() >= 360.0
            && field.height() >= 240.0
            && extent.is_positive()
        {
            let mini = Rect::from_min_size(
                field.right_bottom() - vec2(164.0, 112.0),
                vec2(152.0, 100.0),
            );
            painter.rect_filled(mini, 4.0, ink.ground);
            painter.rect_stroke(mini, 4.0, Stroke::new(1.0, ink.rule));
            let scale = ((mini.width() - 12.0) / extent.width())
                .min((mini.height() - 12.0) / extent.height());
            let transform = |p: Pos2| mini.center() + (p - extent.center()) * scale;
            let mini_painter = painter.with_clip_rect(mini);
            for n in nodes.iter().filter(|n| n.visible) {
                mini_painter.rect_filled(
                    Rect::from_min_size(
                        transform(self.positions[&n.limb.spot]),
                        (MODULE * scale).max(vec2(2.0, 2.0)),
                    ),
                    0.0,
                    status_color(n.status, ink),
                );
            }
            if rack_live {
                for m in &self.rack {
                    mini_painter.rect_stroke(
                        Rect::from_min_size(transform(m.at), (m.size * scale).max(vec2(2.0, 2.0))),
                        0.0,
                        Stroke::new(1.0, ink.mid),
                    );
                }
            }
            let viewport = Rect::from_min_max(
                transform(self.to_world(field.min, field)),
                transform(self.to_world(field.max, field)),
            );
            mini_painter.rect_stroke(viewport, 0.0, Stroke::new(1.0, ink.accent));
            let response = ui.interact(
                mini,
                ui.id().with("patch-navigator"),
                egui::Sense::click_and_drag(),
            );
            if response.clicked() || response.dragged() {
                if let Some(p) = response.interact_pointer_pos() {
                    self.center = extent.center() + (p - mini.center()) / scale;
                    self.moved = true;
                }
            }
        }
        let visible = nodes.iter().filter(|n| n.visible).count();
        text(
            &painter,
            Rect::from_min_size(
                field.min + vec2(10.0, 7.0),
                vec2((field.width() - 20.0).max(1.0), 20.0),
            ),
            &format!(
                "{visible} shown · {} total · Multiverse → Universe → God → Agent",
                nodes.len()
            ),
            11.0,
            ink.faint,
            1,
        );
        if visible == 0 {
            text(
                &painter,
                field.shrink(24.0),
                if unread {
                    "Reading the multiverse…"
                } else {
                    "No items in this view. Clear the filter or choose Overview."
                },
                14.0,
                ink.faint,
                3,
            );
        }
        if let Some(spot) = reveal {
            self.reveal(&spot, &nodes);
        }
        actions
    }
}

// A strict line limit, with bounded input: megabytes of model output must not
// cause a giant font layout simply to draw a two-line module preview.
fn text(painter: &egui::Painter, rect: Rect, value: &str, size: f32, color: Color32, rows: usize) {
    if !rect.is_positive() {
        return;
    }
    let bounded: String = value.chars().take(500).collect();
    let mut job = egui::text::LayoutJob::simple(
        bounded,
        egui::FontId::proportional(size),
        color,
        rect.width(),
    );
    job.wrap.max_rows = rows;
    job.wrap.break_anywhere = true;
    let galley = painter.layout_job(job);
    painter
        .with_clip_rect(painter.clip_rect().intersect(rect))
        .galley(rect.min, galley, color);
}
fn button(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    rect: Rect,
    field: Rect,
    id: egui::Id,
    label: &str,
    ink: Ink,
) -> bool {
    let visible = rect.intersect(field);
    if !visible.is_positive() {
        return false;
    }
    let response = ui.interact(visible, id, egui::Sense::click());
    painter.rect_stroke(
        rect,
        3.0,
        Stroke::new(
            1.0,
            if response.hovered() {
                ink.accent
            } else {
                ink.rule
            },
        ),
    );
    let font = egui::FontId::proportional((rect.height() * 0.45).clamp(9.0, 16.0));
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        font,
        ink.ink,
    );
    response.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::multiverse::heavens::tests::grove;

    fn frame(
        ctx: &egui::Context,
        patch: &mut Patch,
        grove: &Grove,
        size: Vec2,
        events: Vec<egui::Event>,
        time: f64,
    ) -> (Vec<Action>, egui::FullOutput) {
        frame_ink(ctx, patch, grove, size, events, time, Ink::load())
    }
    fn frame_ink(
        ctx: &egui::Context,
        patch: &mut Patch,
        grove: &Grove,
        size: Vec2,
        events: Vec<egui::Event>,
        time: f64,
        ink: Ink,
    ) -> (Vec<Action>, egui::FullOutput) {
        let mut actions = Vec::new();
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                time: Some(time),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let bounds = ui.available_rect_before_wrap();
                    actions = patch.ui(ui, ink, grove, Layers::default(), None, bounds, false);
                });
            },
        );
        (actions, output)
    }
    fn click(p: Pos2) -> Vec<egui::Event> {
        vec![
            egui::Event::PointerMoved(p),
            egui::Event::PointerButton {
                pos: p,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Default::default(),
            },
            egui::Event::PointerButton {
                pos: p,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            },
        ]
    }

    #[test]
    fn hierarchy_layout_roundtrips_structured_identities_and_rejects_invalid_coordinates() {
        let grove = grove(2, 3);
        let nodes = flatten(&grove, true);
        let mut patch = Patch::default();
        assert!(!patch.initialized);
        patch.populate(&nodes);
        let special = Spot::at("m/one", Key::Law("a/b".into(), "with / separators".into()));
        patch.positions.insert(special.clone(), pos2(-120.0, 360.0));
        patch.collapsed.insert(special.clone());
        patch.center = pos2(80.0, 220.0);
        patch.zoom = 0.77;
        patch.scope = Some(nodes[4].limb.spot.clone());
        patch.filter = Status::Paused;
        patch.grid = false;
        let view = patch.saved();
        let mut restored = Patch::default();
        restored.restore(&view);
        assert_eq!(restored.saved(), view);
        assert_eq!(restored.positions[&special], pos2(-120.0, 360.0));
        assert_eq!(
            spot_restored(&spot_saved(&Spot::at(
                "m",
                Key::Being("g/1".into(), u64::MAX)
            ))),
            Some(Spot::at("m", Key::Being("g/1".into(), u64::MAX)))
        );
        restored.restore(
            &json!({"version":2,"zoom":-12,"positions":[[spot_saved(&special),[1e100,0]]],"center":["bad",0]}),
        );
        assert!(restored.positions.is_empty());
        assert_eq!(restored.center, Pos2::ZERO);
        assert_eq!(restored.zoom, MIN_ZOOM);
    }

    #[test]
    fn hierarchy_keeps_subtrees_separate_and_parents_centered() {
        let grove = grove(3, 5);
        let nodes = flatten(&grove, true);
        let placed = hierarchy_positions(&nodes, false);
        for (i, n) in nodes.iter().enumerate() {
            let r = Rect::from_min_size(placed[i], MODULE);
            for (j, p) in placed.iter().enumerate().skip(i + 1) {
                assert!(
                    !r.intersects(Rect::from_min_size(*p, MODULE)),
                    "{} overlaps {}",
                    n.limb.label,
                    nodes[j].limb.label
                );
            }
            if let Some(parent) = n.parent {
                assert_eq!(placed[i].x - placed[parent].x, COLUMN);
            }
            let children: Vec<_> = nodes
                .iter()
                .enumerate()
                .filter(|(_, n)| n.parent == Some(i))
                .map(|(j, _)| placed[j].y)
                .collect();
            if !children.is_empty() {
                assert!(placed[i].y >= children[0] && placed[i].y <= children[children.len() - 1]);
            }
            // Every subtree is one contiguous band; its leaves cannot cross
            // the band assigned to a sibling, however uneven their sizes.
            if let Some(parent) = n.parent {
                for (j, other) in nodes
                    .iter()
                    .enumerate()
                    .skip(i + 1)
                    .filter(|(_, other)| other.parent == Some(parent))
                {
                    let branch_end = |at: usize| {
                        (at + 1..nodes.len())
                            .find(|k| nodes[*k].depth <= nodes[at].depth)
                            .unwrap_or(nodes.len())
                    };
                    let max = (i..branch_end(i))
                        .map(|k| placed[k].y + MODULE.y)
                        .fold(f32::MIN, f32::max);
                    let min = (j..branch_end(j))
                        .map(|k| placed[k].y)
                        .fold(f32::MAX, f32::min);
                    assert!(
                        max < min,
                        "{} interleaves {}",
                        n.limb.label,
                        other.limb.label
                    );
                }
            }
        }
    }

    #[test]
    fn hierarchy_is_stable_when_running_gods_change_listing_order() {
        let mut grove = grove(3, 4);
        let before: Vec<_> = flatten(&grove, true)
            .iter()
            .map(|n| n.limb.spot.clone())
            .collect();
        for root in &mut grove.roots {
            for universe in &mut root.children {
                universe.children.reverse();
            }
        }
        let after: Vec<_> = flatten(&grove, true)
            .iter()
            .map(|n| n.limb.spot.clone())
            .collect();
        assert_eq!(before, after);
    }

    #[test]
    fn old_flat_layouts_migrate_to_a_readable_overview() {
        let grove = grove(12, 30);
        let mut nodes = flatten(&grove, true);
        let mut patch = Patch::default();
        patch.restore(&json!({"version":1,"rack":true,"zoom":0.01,"positions":[[spot_saved(&nodes[0].limb.spot),[20000,40000]]]}));
        patch.populate(&nodes);
        patch.visibility(&mut nodes);
        patch.layout(&nodes, false);
        assert!(nodes.iter().filter(|n| n.visible).count() < 15);
        assert!(nodes
            .iter()
            .any(|n| n.visible && matches!(n.limb.spot.key, Some(Key::Universe(_)))));
        assert!(patch
            .positions
            .values()
            .all(|p| p.x < 1500.0 && p.y < 1500.0));
        assert_eq!(patch.saved()["version"], 2);
    }

    #[test]
    fn expanding_a_god_reveals_its_team_and_collapsing_removes_the_gap() {
        let grove = grove(1, 5);
        let mut nodes = flatten(&grove, true);
        let mut patch = Patch::default();
        patch.populate(&nodes);
        patch.visibility(&mut nodes);
        let god = nodes
            .iter()
            .find(|n| matches!(n.limb.spot.key, Some(Key::God(_))))
            .unwrap()
            .limb
            .spot
            .clone();
        let before = nodes.iter().filter(|n| n.visible).count();
        patch.collapsed.remove(&god);
        patch.visibility(&mut nodes);
        assert!(nodes.iter().filter(|n| n.visible).count() > before);
        let expanded = hierarchy_positions(&nodes, false);
        patch.collapsed.insert(god);
        patch.visibility(&mut nodes);
        assert_eq!(nodes.iter().filter(|n| n.visible).count(), before);
        let folded = hierarchy_positions(&nodes, false);
        let size = |positions: &[Pos2]| positions.iter().fold(0.0f32, |v, p| v.max(p.y));
        assert!(size(&folded) <= size(&expanded));
    }

    #[test]
    fn patch_connections_are_typed_directional_and_reject_invalid_targets() {
        let universe = |name| Spot::at("home", Key::Universe(String::from(name)));
        let a = universe("a");
        let b = universe("b");
        assert_eq!(
            connection(&a, &b, &[false, true, false]),
            Ok(Edit::Bond {
                from: b.clone(),
                to: a.clone(),
                flows: vec!["memory".into()]
            })
        );
        assert!(connection(&a, &b, &[false; 3]).is_err());
        assert!(connection(&a, &a, &[true; 3]).is_err());
        assert!(connection(
            &a,
            &Spot::at("foreign", Key::Universe("b".into())),
            &[true; 3]
        )
        .is_err());
        let god = Spot::at("home", Key::God("g".into()));
        assert_eq!(
            connection(&god, &b, &[true; 3]),
            Ok(Edit::Place {
                archon: god.clone(),
                aeon: b.clone()
            })
        );
        let worker = |god, id| Spot::at("home", Key::Being(String::from(god), id));
        let x = worker("g", 1);
        let y = worker("g", 2);
        assert_eq!(
            connection(&x, &y, &[true; 3]),
            Ok(Edit::Link { a: x.clone(), b: y })
        );
        assert!(connection(&x, &worker("other", 2), &[true; 3]).is_err());
        assert!(connection(&b, &god, &[true; 3]).is_err());
    }

    #[test]
    fn status_filter_and_search_keep_ancestry_and_reveal_folded_modules() {
        let mut grove = grove(1, 2);
        let agent = &mut grove.roots[0].children[0].children[0].children[0].children[0];
        agent.note = "Paused · 2 queued · model".into();
        agent.hot = true;
        let spot = agent.spot.clone();
        let parent = grove.roots[0].children[0].children[0].spot.clone();
        let mut nodes = flatten(&grove, true);
        let mut patch = Patch::default();
        patch.populate(&nodes);
        patch.filter = Status::Paused;
        patch.visibility(&mut nodes);
        assert_eq!(
            nodes.iter().find(|n| n.limb.spot == spot).unwrap().status,
            Status::Paused
        );
        assert!(
            nodes
                .iter()
                .find(|n| n.limb.spot == parent)
                .unwrap()
                .visible
        );
        assert!(
            !nodes
                .iter()
                .find(|n| n.limb.spot.multiverse == "sandbox")
                .unwrap()
                .visible
        );
        patch.collapsed.insert(parent.clone());
        patch.visibility(&mut nodes);
        assert!(
            nodes.iter().find(|n| n.limb.spot == spot).unwrap().visible,
            "status matches must be visible through folded teams"
        );
        patch.filter = Status::All;
        patch.visibility(&mut nodes);
        assert!(!nodes.iter().find(|n| n.limb.spot == spot).unwrap().visible);
        patch.reveal(&spot, &nodes);
        patch.visibility(&mut nodes);
        assert!(nodes.iter().find(|n| n.limb.spot == spot).unwrap().visible);
        assert!(!patch.collapsed.contains(&parent));
        assert_eq!(patch.filter, Status::All);
    }

    #[test]
    fn zoom_preserves_pointer_anchor_and_pan_persists() {
        let mut patch = Patch::default();
        let field = Rect::from_min_size(pos2(120.0, 80.0), vec2(850.0, 600.0));
        patch.center = pos2(650.0, 350.0);
        let pointer = pos2(333.0, 222.0);
        let before = patch.to_world(pointer, field);
        patch.zoom_at(1.7, pointer, field);
        assert!((patch.to_world(pointer, field) - before).length() < 0.001);
        let mut restored = Patch::default();
        restored.restore(&patch.saved());
        assert_eq!(restored.center, patch.center);
    }

    #[test]
    fn narrow_and_wide_maps_reserve_nonoverlapping_inspectors() {
        let grove = grove(1, 2);
        for size in [vec2(300.0, 250.0), vec2(430.0, 700.0), vec2(1200.0, 800.0)] {
            let ctx = crate::test_context();
            let mut patch = Patch {
                inspector_open: true,
                ..Default::default()
            };
            for i in 0..3 {
                frame(&ctx, &mut patch, &grove, size, vec![], i as f64);
            }
            let field = patch.field.unwrap();
            assert!(Rect::from_min_size(Pos2::ZERO, size).contains_rect(field));
            if let Some(dock) = patch.inspector_bounds {
                assert!(!field.intersects(dock));
                assert!(Rect::from_min_size(Pos2::ZERO, size).contains_rect(dock));
                if size.x >= 780.0 {
                    assert!(dock.left() > field.right());
                } else {
                    assert!(dock.top() > field.bottom());
                }
            } else {
                assert!(size.y < 300.0, "normal panes must reserve an inspector");
            }
        }
    }

    #[test]
    fn deep_outline_stays_inside_the_panel_when_resized() {
        let mut leaf = Limb::new(
            Spot::at("m", Key::Being("g".into(), 20)),
            "Worker",
            "agent",
            "",
        );
        for id in (0..20).rev() {
            let mut parent = Limb::new(
                Spot::at("m", Key::Being("g".into(), id)),
                format!("Manager {id}"),
                "agent · manager",
                "",
            );
            parent.hang(leaf);
            leaf = parent;
        }
        let grove = Grove {
            roots: vec![leaf],
            ..Default::default()
        };
        let ctx = crate::test_context();
        let mut patch = Patch {
            initialized: true,
            ..Default::default()
        };
        for width in [520.0, 260.0, 380.0] {
            for n in 0..3 {
                frame(
                    &ctx,
                    &mut patch,
                    &grove,
                    vec2(width, 720.0),
                    vec![],
                    n as f64,
                );
            }
            let field = patch.field.unwrap();
            for position in patch.positions.values() {
                let x = patch.to_screen(*position, field).x;
                assert!(
                    x >= field.left() && x < field.right() - 80.0,
                    "indent escaped {field:?}: {x}"
                );
            }
        }
    }

    #[test]
    fn external_navigation_reveals_the_selected_agent_without_undoing_map_navigation() {
        let ctx = crate::test_context();
        let grove = grove(6, 3);
        let mut patch = Patch::default();
        let mut nodes = flatten(&grove, true);
        let target = nodes
            .iter()
            .find(|n| matches!(n.limb.spot.key, Some(Key::Being(..))))
            .unwrap()
            .limb
            .spot
            .clone();
        let draw = |patch: &mut Patch, size: Vec2| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let bounds = ui.available_rect_before_wrap();
                        patch.ui(
                            ui,
                            Ink::load(),
                            &grove,
                            Layers::default(),
                            Some(&target),
                            bounds,
                            false,
                        );
                    });
                },
            );
        };
        for size in [vec2(430.0, 720.0), vec2(1400.0, 900.0)] {
            draw(&mut patch, size);
            patch.visibility(&mut nodes);
            assert!(
                nodes
                    .iter()
                    .find(|n| n.limb.spot == target)
                    .unwrap()
                    .visible
            );
            let field = patch.field.unwrap();
            assert!(field.contains(patch.to_screen(patch.positions[&target] + MODULE * 0.5, field)));
        }
        patch.overview(&nodes);
        draw(&mut patch, vec2(430.0, 720.0));
        patch.visibility(&mut nodes);
        assert!(
            !nodes
                .iter()
                .find(|n| n.limb.spot == target)
                .unwrap()
                .visible,
            "an unchanged external selection must not undo Overview"
        );
        assert!(patch.focus_pending.is_none());
        let local = nodes[0].limb.spot.clone();
        patch.selected = Some(local.clone());
        draw(&mut patch, vec2(430.0, 720.0));
        assert_eq!(patch.selected, Some(local));
    }

    #[test]
    fn pointer_selects_a_card_and_wiring_exposes_its_ports() {
        let ctx = crate::test_context();
        let grove = grove(1, 2);
        let size = vec2(1250.0, 850.0);
        let mut patch = Patch::default();
        frame(&ctx, &mut patch, &grove, size, vec![], 1.0);
        let nodes = flatten(&grove, true);
        let source = nodes
            .iter()
            .find(|n| matches!(n.limb.spot.key, Some(Key::Universe(_))))
            .unwrap()
            .limb
            .spot
            .clone();
        patch.reveal(&source, &nodes);
        frame(&ctx, &mut patch, &grove, size, vec![], 2.0);
        let at = patch.to_screen(
            patch.positions[&source] + vec2(70.0, 42.0),
            patch.field.unwrap(),
        );
        frame(
            &ctx,
            &mut patch,
            &grove,
            size,
            vec![egui::Event::PointerMoved(at)],
            2.1,
        );
        let (actions, _) = frame(&ctx, &mut patch, &grove, size, click(at), 2.2);
        assert_eq!(patch.selected, Some(source.clone()));
        assert!(
            actions.is_empty(),
            "selecting a node should not open a panel over the hierarchy"
        );
        patch.wiring = true;
        frame(&ctx, &mut patch, &grove, size, vec![], 3.0);
        let jack = patch.to_screen(
            patch.positions[&source] + vec2(MODULE.x, MODULE.y * 0.5),
            patch.field.unwrap(),
        );
        frame(
            &ctx,
            &mut patch,
            &grove,
            size,
            vec![egui::Event::PointerMoved(jack)],
            3.1,
        );
        frame(&ctx, &mut patch, &grove, size, click(jack), 3.2);
        assert_eq!(patch.cable, Some(source));
    }

    #[test]
    fn rack_modules_patch_from_a_jack_own_the_wheel_and_roundtrip() {
        let ctx = crate::test_context();
        let grove = grove(1, 2);
        let size = vec2(1400.0, 900.0);
        let mut patch = Patch {
            rack_live: true,
            ..Patch::default()
        };
        for i in 0..3 {
            frame(&ctx, &mut patch, &grove, size, vec![], i as f64);
        }
        assert_eq!(patch.rack.len(), RackKind::ALL.len());
        assert!(patch.zoom >= rack::PLAYABLE, "the first view is playable");
        assert!(!patch.frames.is_empty());
        let nodes = flatten(&grove, true);
        let god = nodes
            .iter()
            .find(|n| matches!(n.limb.spot.key, Some(Key::God(_))))
            .unwrap()
            .limb
            .spot
            .clone();
        // Hold a cable from the God, then click the scope's input jack.
        patch.cable = Some(god.clone());
        let scope = patch
            .rack
            .iter()
            .position(|m| m.kind == RackKind::Output)
            .unwrap();
        // Holding a cable adds its row to the toolbar; the canvas moves down.
        frame(&ctx, &mut patch, &grove, size, vec![], 3.5);
        let field = patch.field.unwrap();
        let jack = patch.to_screen(patch.rack[scope].at, field)
            + vec2(0.0, rack::TITLE * 0.5 * patch.zoom);
        frame(
            &ctx,
            &mut patch,
            &grove,
            size,
            vec![egui::Event::PointerMoved(jack)],
            4.0,
        );
        frame(&ctx, &mut patch, &grove, size, click(jack), 4.1);
        assert_eq!(patch.rack[scope].source, Some(god.clone()));
        assert_eq!(patch.cable, None);
        // Abraxas does not take a source; it keeps none.
        patch.retarget(patch.rack[0].id, Some(god.clone()));
        assert_eq!(patch.rack[0].source, None);
        // The wheel over a module scrolls the module, not the canvas.
        let zoom = patch.zoom;
        let inside = patch.to_screen(patch.rack[scope].rect().center(), field);
        let wheel = vec![
            egui::Event::PointerMoved(inside),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, -120.0),
                modifiers: Default::default(),
            },
        ];
        for i in 0..6 {
            frame(
                &ctx,
                &mut patch,
                &grove,
                size,
                if i == 0 { wheel.clone() } else { vec![] },
                5.0 + i as f64 * 0.1,
            );
        }
        assert_eq!(patch.zoom, zoom);
        // Saved with the layout; a restored rack never doubles a singleton.
        let mut saved = patch.saved();
        let mut restored = Patch::default();
        restored.restore(&saved);
        assert_eq!(restored.rack, patch.rack);
        assert!(restored.rack_seeded);
        let duplicate = saved["rack"][0].clone();
        let mut twin = duplicate.clone();
        twin["id"] = json!(999);
        saved["rack"].as_array_mut().unwrap().push(twin);
        restored.restore(&saved);
        assert_eq!(restored.rack.len(), patch.rack.len());
    }

    #[test]
    fn huge_hierarchy_culls_nodes_and_bounds_megabyte_notes() {
        let ctx = crate::test_context();
        let mut grove = grove(20, 80);
        let agent = &mut grove.roots[0].children[0].children[0].children[0].children[0];
        agent.note = "Output is bounded. ".repeat(80_000);
        let focus = agent.spot.clone();
        let nodes = flatten(&grove, true);
        assert!(nodes.len() > 4900);
        let mut patch = Patch::default();
        patch.populate(&nodes);
        patch.reveal(&focus, &nodes);
        let size = vec2(1250.0, 850.0);
        for i in 0..3 {
            frame(&ctx, &mut patch, &grove, size, vec![], i as f64);
        }
        let start = std::time::Instant::now();
        for i in 3..23 {
            frame(&ctx, &mut patch, &grove, size, vec![], i as f64);
        }
        let millis = start.elapsed().as_secs_f64() * 1000.0 / 20.0;
        eprintln!(
            "hierarchy audit: {} items, {} painted, {:.2} ms/frame",
            nodes.len(),
            patch.painted,
            millis
        );
        assert!(patch.painted <= 35, "only visible modules should paint");
        assert!(
            millis < 200.0,
            "seconds-long frame regression: {millis:.2}ms"
        );
    }

    #[test]
    fn hierarchy_screenshots() {
        let Some(dir) = std::env::var_os("KAOS_SKY_SHOTS") else {
            return;
        };
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        for light in [true, false] {
            let ink = Ink::in_mode(light);
            let ctx = crate::test_context();
            crate::theme::install_theme(&ctx, ink);
            let grove = grove(1, 3);
            let mut patch = Patch::default();
            let mut atlas = crate::multiverse::shot::Atlas::default();
            for (name, size) in [
                ("hierarchy", vec2(1400.0, 900.0)),
                ("hierarchy-narrow", vec2(430.0, 720.0)),
            ] {
                let mut output = None;
                for i in 0..4 {
                    let (_, next) =
                        frame_ink(&ctx, &mut patch, &grove, size, vec![], i as f64, ink);
                    atlas.absorb(&next);
                    output = Some(next);
                }
                crate::multiverse::shot::rasterise(&ctx, output.unwrap(), ink, &atlas)
                    .save_png(dir.join(format!(
                        "{name}-{}.png",
                        if light { "light" } else { "dark" }
                    )))
                    .unwrap();
            }
        }
    }
}
