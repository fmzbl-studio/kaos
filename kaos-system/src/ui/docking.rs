//! A small shared window manager. Layout owns only stable panel ids: callers
//! keep documents, workers and editor state in their original owners.
//!
//! Splits consume the entire available rectangle. Removing a leaf collapses
//! its split, and minimum sizes propagate through the tree. On very small
//! screens minima compress proportionally, so no panel ends up off screen.
use egui::{pos2, vec2, Id, Pos2, Rect, Sense, Stroke, Ui, Vec2};

const BAR: f32 = 34.0;
const GAP: f32 = 6.0;

#[derive(Clone, Debug)]
pub struct Panel {
    pub id: u64,
    pub title: String,
    pub min: Vec2,
    /// Whether the owner lets the user close this panel from its own chrome.
    /// Sections of a workspace are not closable; documents are.
    pub closable: bool,
    /// A purple dot on the tab: something behind it wants the person and the
    /// person is not already looking at it. What "wants" means is the owner's
    /// answer — a chat that finished answering, a run stopped at a question —
    /// and it is recomputed from the owner's live state every frame.
    pub attention: bool,
    /// A section that travels with its containing panel, such as a chat's
    /// transcript and composer. Its divider still resizes normally.
    pub attached: bool,
    /// An attached section can share its containing panel's title bar.
    pub header: bool,
}

impl Panel {
    pub fn new(id: u64, title: impl Into<String>, min: [f32; 2]) -> Self {
        Self {
            id,
            title: title.into(),
            min: vec2(min[0].max(80.0), min[1].max(60.0) + BAR),
            closable: false,
            attention: false,
            attached: false,
            header: true,
        }
    }

    pub fn closable(mut self, closable: bool) -> Self {
        self.closable = closable;
        self
    }

    /// Keep this section inside its parent instead of offering another window.
    pub fn attached(mut self) -> Self {
        self.attached = true;
        self
    }

    /// Keep a resizable body within its parent without a redundant title bar.
    pub fn without_header(mut self) -> Self {
        self.attached = true;
        if self.header {
            self.min.y = (self.min.y - BAR).max(60.0);
        }
        self.header = false;
        self
    }

    /// Mark the tab as wanting the person. Cleared by the dock itself the
    /// moment the tab is the one showing.
    pub fn attention(mut self, attention: bool) -> Self {
        self.attention = attention;
        self
    }
}

/// The modifier that forces a drag to float, by the name the keyboard wears.
const FLOAT_KEY: &str = if cfg!(target_os = "macos") {
    "Option"
} else {
    "Alt"
};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Edge {
    Center,
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Clone, Debug)]
enum Node {
    Tabs {
        ids: Vec<u64>,
        active: u64,
    },
    Split {
        horizontal: bool,
        ratio: f32,
        first: Box<Node>,
        second: Box<Node>,
    },
}

impl Node {
    fn leaf(id: u64) -> Self {
        Self::Tabs {
            ids: vec![id],
            active: id,
        }
    }
    fn contains(&self, id: u64) -> bool {
        match self {
            Self::Tabs { ids, .. } => ids.contains(&id),
            Self::Split { first, second, .. } => first.contains(id) || second.contains(id),
        }
    }
    fn first(&self) -> u64 {
        match self {
            Self::Tabs { ids, .. } => ids[0],
            Self::Split { first, .. } => first.first(),
        }
    }
    fn last(&self) -> u64 {
        match self {
            Self::Tabs { ids, .. } => *ids.last().unwrap(),
            Self::Split { second, .. } => second.last(),
        }
    }
    fn select(&mut self, id: u64) {
        match self {
            Self::Tabs { ids, active } if ids.contains(&id) => *active = id,
            Self::Split { first, second, .. } => {
                first.select(id);
                second.select(id);
            }
            _ => {}
        }
    }
    fn retain(self, keep: &impl Fn(u64) -> bool) -> Option<Self> {
        match self {
            Self::Tabs { mut ids, active } => {
                ids.retain(|id| keep(*id));
                let active = if ids.contains(&active) {
                    active
                } else {
                    *ids.first()?
                };
                Some(Self::Tabs { ids, active })
            }
            Self::Split {
                horizontal,
                ratio,
                first,
                second,
            } => match (first.retain(keep), second.retain(keep)) {
                (Some(first), Some(second)) => Some(Self::Split {
                    horizontal,
                    ratio,
                    first: Box::new(first),
                    second: Box::new(second),
                }),
                (first, second) => first.or(second),
            },
        }
    }
    fn insert(&mut self, id: u64, anchor: u64, edge: Edge, before: bool) -> bool {
        match self {
            Self::Tabs { ids, active } if ids.contains(&anchor) => {
                if edge == Edge::Center {
                    let at = ids.iter().position(|x| *x == anchor).unwrap() + usize::from(!before);
                    ids.insert(at, id);
                    *active = id;
                } else {
                    let old = std::mem::replace(self, Self::leaf(id));
                    let (first, second) = if matches!(edge, Edge::Left | Edge::Top) {
                        (Self::leaf(id), old)
                    } else {
                        (old, Self::leaf(id))
                    };
                    *self = Self::Split {
                        horizontal: matches!(edge, Edge::Left | Edge::Right),
                        ratio: 0.5,
                        first: Box::new(first),
                        second: Box::new(second),
                    };
                }
                true
            }
            Self::Split { first, second, .. } => {
                first.insert(id, anchor, edge, before) || second.insert(id, anchor, edge, before)
            }
            _ => false,
        }
    }
    /// Where `id` sits relative to its neighbours: the panel beside it, the
    /// edge it is on, and whether it comes before that panel in a tab group.
    fn spot(&self, id: u64) -> Option<(u64, Edge, bool)> {
        match self {
            Self::Tabs { ids, .. } => {
                let at = ids.iter().position(|x| *x == id)?;
                match (ids.get(at + 1), at.checked_sub(1).map(|before| ids[before])) {
                    (Some(next), _) => Some((*next, Edge::Center, true)),
                    (None, Some(previous)) => Some((previous, Edge::Center, false)),
                    (None, None) => None,
                }
            }
            Self::Split {
                horizontal,
                first,
                second,
                ..
            } => {
                if first.contains(id) {
                    first.spot(id).or_else(|| {
                        Some((
                            second.first(),
                            if *horizontal { Edge::Left } else { Edge::Top },
                            false,
                        ))
                    })
                } else if second.contains(id) {
                    second.spot(id).or_else(|| {
                        Some((
                            first.last(),
                            if *horizontal {
                                Edge::Right
                            } else {
                                Edge::Bottom
                            },
                            false,
                        ))
                    })
                } else {
                    None
                }
            }
        }
    }
    /// The same arrangement of the same panels, whatever the ratios and the
    /// selected tabs are.
    fn same_shape(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Tabs { ids: a, .. }, Self::Tabs { ids: b, .. }) => a == b,
            (
                Self::Split {
                    horizontal: h1,
                    first: f1,
                    second: s1,
                    ..
                },
                Self::Split {
                    horizontal: h2,
                    first: f2,
                    second: s2,
                    ..
                },
            ) => h1 == h2 && f1.same_shape(f2) && s1.same_shape(s2),
            _ => false,
        }
    }
    fn ids(&self) -> Vec<u64> {
        match self {
            Self::Tabs { ids, .. } => ids.clone(),
            Self::Split { first, second, .. } => {
                let mut ids = first.ids();
                ids.extend(second.ids());
                ids
            }
        }
    }
    fn minimum(&self, panels: &[Panel]) -> Vec2 {
        match self {
            Self::Tabs { ids, .. } => ids.iter().fold(vec2(80.0, BAR + 40.0), |min, id| {
                min.max(panels.iter().find(|p| p.id == *id).map_or(min, |p| p.min))
            }),
            Self::Split {
                horizontal,
                first,
                second,
                ..
            } => {
                let a = first.minimum(panels);
                let b = second.minimum(panels);
                if *horizontal {
                    vec2(a.x + GAP + b.x, a.y.max(b.y))
                } else {
                    vec2(a.x.max(b.x), a.y + GAP + b.y)
                }
            }
        }
    }
    fn leaves(&self, rect: Rect, panels: &[Panel], out: &mut Vec<Leaf>) {
        match self {
            Self::Tabs { ids, active } => out.push(Leaf {
                rect,
                ids: ids.clone(),
                active: *active,
            }),
            Self::Split {
                horizontal,
                ratio,
                first,
                second,
            } => {
                let (a, _, b) = partition(
                    rect,
                    *horizontal,
                    *ratio,
                    first.minimum(panels),
                    second.minimum(panels),
                );
                first.leaves(a, panels, out);
                second.leaves(b, panels, out);
            }
        }
    }
}

fn partition(rect: Rect, horizontal: bool, ratio: f32, a: Vec2, b: Vec2) -> (Rect, Rect, Rect) {
    let axis = usize::from(!horizontal);
    let gap = GAP.min(rect.size()[axis] * 0.1);
    let total = (rect.size()[axis] - gap).max(0.0);
    let scale = (total / (a[axis] + b[axis]).max(1.0)).min(1.0);
    let low = (a[axis] * scale).min(total);
    let high = (total - b[axis] * scale).max(low);
    let length = (total * ratio).clamp(low, high);
    let mut first = rect;
    first.max[axis] = rect.min[axis] + length;
    let mut second = rect;
    second.min[axis] = first.max[axis] + gap;
    let mut divider = rect;
    divider.min[axis] = first.max[axis];
    divider.max[axis] = second.min[axis];
    (first, divider, second)
}

#[derive(Clone, Debug)]
struct Floating {
    id: u64,
    /// Where the panel was dropped, in this viewport's coordinates. It is the
    /// window's whole geometry when the window is drawn here, and only its
    /// opening placement when the window manager owns it.
    rect: Rect,
    /// The desktop position the operating system window was opened at, fixed
    /// on first sight. Recomputing it every frame would drag every torn-off
    /// window along whenever the main window moved.
    desktop: Option<Pos2>,
    /// The dock as it was the moment this panel left it, so closing the window
    /// puts the panel back where it came from rather than somewhere new.
    origin: Option<Node>,
}
#[derive(Clone, Debug)]
struct Leaf {
    rect: Rect,
    ids: Vec<u64>,
    active: u64,
}
#[derive(Clone, Debug)]
struct Drag {
    id: u64,
    offset: Vec2,
    original: Option<Rect>,
    size: Vec2,
}
#[derive(Clone, Debug)]
enum Destination {
    Dock {
        anchor: Option<u64>,
        edge: Edge,
        before: bool,
    },
    Float(Rect),
}

/// What a window this module draws needs from the frame around it, so the
/// window body reads as one argument rather than six.
/// A place in the dock, relative to the panel beside it. See
/// [`DockLayout::home_of`].
#[derive(Clone, Debug)]
pub struct DockHome {
    anchor: u64,
    edge: Edge,
    before: bool,
}

#[derive(Clone, Copy)]
struct Chrome<'a> {
    scope: Id,
    panel: &'a Panel,
    enabled: bool,
    accent: egui::Color32,
    screen: Rect,
}

#[derive(Clone, Copy)]
struct DropSpace<'a> {
    rect: Rect,
    screen: Rect,
    leaves: &'a [Leaf],
    tabs: &'a [(u64, Rect)],
    panels: &'a [Panel],
}

/// Reusable for whole document tabs and for sections within a document.
#[derive(Clone, Debug, Default)]
pub struct DockLayout {
    root: Option<Node>,
    floating: Vec<Floating>,
    drag: Option<Drag>,
    external_tabs: Vec<(u64, Rect)>,
    focused: Option<u64>,
    keyboard_panel: Option<u64>,
    /// A panel the user asked to close. The layout never drops a panel itself;
    /// the owner decides, so confirmations and runtimes stay with it.
    closed: Option<u64>,
}

impl DockLayout {
    /// Which panel receives the keyboard before the user picks one.
    pub fn start_on(mut self, id: u64) -> Self {
        self.keyboard_panel = Some(id);
        self
    }

    /// The panel whose close button was pressed since the last call.
    pub fn take_closed(&mut self) -> Option<u64> {
        self.closed.take()
    }

    /// Retain a local section layout in egui memory, scoped to its owner.
    pub fn stored(
        ui: &mut Ui,
        salt: impl std::hash::Hash,
        initial: impl FnOnce() -> Self,
        panels: &[Panel],
        active: Option<u64>,
        content: impl FnMut(&mut Ui, u64),
    ) -> Option<u64> {
        let id = ui.id().with(salt);
        ui.ctx().data_mut(|data| {
            let seen: &mut Vec<Id> = data.get_temp_mut_or_default(Self::registry());
            if !seen.contains(&id) {
                seen.push(id);
            }
        });
        let mut layout = ui
            .ctx()
            .data_mut(|data| data.remove_temp::<Self>(id))
            .unwrap_or_else(initial);
        layout.sync(panels, active);
        let focused = layout.show(ui, id, panels, content);
        ui.ctx().data_mut(|data| data.insert_temp(id, layout));
        focused
    }

    /// Where the ids of every retained section layout are kept.
    fn registry() -> Id {
        Id::new("dock-layout-registry")
    }

    /// Forget every retained section layout in this context.
    ///
    /// A section's arrangement lives in egui memory, keyed by the ui that drew
    /// it, and nothing outside that call site knows the key — so "back to
    /// default" is one sweep over the ids [`Self::stored`] recorded, not a
    /// reset each owner has to remember to ask for. The next frame rebuilds
    /// each one from its own initial arrangement.
    pub fn reset_all(ctx: &egui::Context) {
        let ids: Vec<Id> = ctx.data(|data| data.get_temp(Self::registry()).unwrap_or_default());
        ctx.data_mut(|data| {
            for id in ids {
                data.remove_temp::<Self>(id);
            }
        });
    }

    pub fn rows(rows: &[(u64, f32)]) -> Self {
        fn vertical(node: &mut Node) {
            if let Node::Split {
                horizontal,
                first,
                second,
                ..
            } = node
            {
                *horizontal = false;
                vertical(first);
                vertical(second);
            }
        }
        let mut layout = Self::columns(rows);
        if let Some(root) = &mut layout.root {
            vertical(root);
        }
        layout
    }
    /// Initial left-to-right arrangement, with relative column weights.
    pub fn columns(columns: &[(u64, f32)]) -> Self {
        fn build(columns: &[(u64, f32)]) -> Option<Node> {
            let &(id, weight) = columns.first()?;
            let first = Node::leaf(id);
            Some(if columns.len() == 1 {
                first
            } else {
                Node::Split {
                    horizontal: true,
                    ratio: weight / columns.iter().map(|(_, w)| w).sum::<f32>().max(1.0),
                    first: Box::new(first),
                    second: Box::new(build(&columns[1..]).unwrap()),
                }
            })
        }
        Self {
            root: build(columns),
            ..Self::default()
        }
    }

    /// Golden spiral: each panel takes the long golden section of what is
    /// left, and the cut turns a quarter each step — left, top, right,
    /// bottom — so the remaining space spirals inward like divine rectangles.
    pub fn fib(panels: &[u64]) -> Self {
        /// 1/φ, the long part of a golden section.
        const GOLDEN: f32 = 0.618_034;
        fn build(panels: &[u64], step: usize) -> Option<Node> {
            let &id = panels.first()?;
            let leaf = Node::leaf(id);
            let Some(rest) = build(&panels[1..], step + 1) else {
                return Some(leaf);
            };
            let horizontal = step.is_multiple_of(2);
            Some(if step % 4 < 2 {
                Node::Split {
                    horizontal,
                    ratio: GOLDEN,
                    first: Box::new(leaf),
                    second: Box::new(rest),
                }
            } else {
                Node::Split {
                    horizontal,
                    ratio: 1.0 - GOLDEN,
                    first: Box::new(rest),
                    second: Box::new(leaf),
                }
            })
        }
        Self {
            root: build(panels, 0),
            ..Self::default()
        }
    }

    pub fn sync(&mut self, panels: &[Panel], active: Option<u64>) {
        let exists = |id| panels.iter().any(|p| p.id == id);
        self.root = self.root.take().and_then(|root| root.retain(&exists));
        self.floating.retain(|p| exists(p.id));
        for panel in panels.iter().filter(|p| p.attached) {
            if self.floating.iter().any(|f| f.id == panel.id) {
                self.return_home(panel.id);
            }
        }
        if self
            .drag
            .as_ref()
            .is_some_and(|d| !exists(d.id) || panels.iter().any(|p| p.id == d.id && p.attached))
        {
            self.drag = None;
        }
        for panel in panels {
            if !self.contains(panel.id) {
                if let Some(root) = &mut self.root {
                    root.insert(panel.id, root.last(), Edge::Center, false);
                } else {
                    self.root = Some(Node::leaf(panel.id));
                }
            }
        }
        if active.is_some_and(&exists) {
            self.keyboard_panel = active;
        }
        if !self.keyboard_panel.is_some_and(exists) {
            self.keyboard_panel = self
                .root
                .as_ref()
                .map(Node::first)
                .or_else(|| self.floating.first().map(|window| window.id));
        }
        if let (Some(root), Some(id)) = (&mut self.root, active) {
            root.select(id);
        }
    }

    fn contains(&self, id: u64) -> bool {
        self.root.as_ref().is_some_and(|n| n.contains(id))
            || self.floating.iter().any(|f| f.id == id)
    }

    pub fn panel_order(&self) -> Vec<u64> {
        let mut leaves = Vec::new();
        if let Some(root) = &self.root {
            root.leaves(Rect::ZERO, &[], &mut leaves);
        }
        leaves
            .into_iter()
            .flat_map(|leaf| leaf.ids)
            .chain(self.floating.iter().map(|f| f.id))
            .collect()
    }

    /// Add a drag source from an existing application tab strip.
    pub fn tab_response(&mut self, id: u64, response: &egui::Response) {
        self.external_tabs.push((id, response.rect));
        if response.drag_started() {
            self.start_drag(
                id,
                response.rect,
                response.ctx.input(|i| i.pointer.press_origin()),
            );
        }
    }

    fn start_drag(&mut self, id: u64, rect: Rect, pointer: Option<Pos2>) {
        let original = self.floating.iter().find(|f| f.id == id).map(|f| f.rect);
        let offset = original
            .and_then(|r| pointer.map(|p| p - r.min))
            .unwrap_or(vec2(50.0, BAR * 0.5));
        self.drag = Some(Drag {
            id,
            offset,
            original,
            size: original.unwrap_or(rect).size().max(vec2(360.0, 260.0)),
        });
    }

    pub fn float(&mut self, id: u64, rect: Rect) {
        if self.contains(id) {
            self.place(id, Destination::Float(rect));
        }
    }

    fn place(&mut self, id: u64, destination: Destination) {
        // Resolve the anchor before removal: a same-group move may remove its
        // first tab. A singleton dropped onto itself is a harmless no-op.
        let destination = match destination {
            Destination::Dock {
                anchor: Some(anchor),
                edge,
                before,
            } if anchor == id => {
                let mut leaves = Vec::new();
                if let Some(root) = &self.root {
                    root.leaves(Rect::ZERO, &[], &mut leaves);
                }
                let replacement = leaves
                    .iter()
                    .find(|l| l.ids.contains(&id))
                    .and_then(|l| l.ids.iter().copied().find(|x| *x != id));
                let floating = self.floating.iter().any(|window| window.id == id);
                if replacement.is_none() && !floating {
                    return;
                }
                Destination::Dock {
                    anchor: replacement.or_else(|| self.root.as_ref().map(Node::first)),
                    edge,
                    before,
                }
            }
            destination => destination,
        };
        // A window moved to another place on the desktop still came from the
        // same spot in the dock.
        let origin = self
            .floating
            .iter()
            .find(|f| f.id == id)
            .map(|f| f.origin.clone())
            .unwrap_or_else(|| self.root.clone().filter(|root| root.contains(id)));
        self.root = self.root.take().and_then(|n| n.retain(&|x| x != id));
        self.floating.retain(|f| f.id != id);
        match destination {
            Destination::Float(rect) => self.floating.push(Floating {
                id,
                rect,
                desktop: None,
                origin,
            }),
            Destination::Dock {
                anchor,
                edge,
                before,
            } => {
                if let Some(root) = &mut self.root {
                    let anchor = anchor
                        .filter(|id| root.contains(*id))
                        .unwrap_or_else(|| root.first());
                    root.insert(id, anchor, edge, before);
                } else {
                    self.root = Some(Node::leaf(id));
                }
            }
        }
        self.focused = Some(id);
        self.keyboard_panel = Some(id);
    }

    /// Dock `id` to the right of `anchor`, splitting the space between them:
    /// how a side panel opens beside the one it belongs to, both in view.
    /// When `anchor` is not docked, `id` goes beside the first docked panel.
    pub fn dock_beside(&mut self, id: u64, anchor: u64) {
        self.place(
            id,
            Destination::Dock {
                anchor: Some(anchor),
                edge: Edge::Right,
                before: false,
            },
        );
        // A panel opened from `anchor` was briefly the active tab of its
        // group; leaving it, the group would fall back to its first tab. The
        // point is to keep `anchor` in view beside it.
        if let Some(root) = &mut self.root {
            root.select(anchor);
        }
    }

    /// Where a panel sits in the dock, to put another panel back in the same
    /// place later — a tab torn out into a window of its own returns under a
    /// new id, so the layout cannot remember it by name.
    pub fn home_of(&self, id: u64) -> Option<DockHome> {
        let floating = self.floating.iter().find(|f| f.id == id);
        let tree = match floating {
            Some(window) => window.origin.as_ref()?,
            None => self.root.as_ref()?,
        };
        let (anchor, edge, before) = tree.spot(id)?;
        Some(DockHome {
            anchor,
            edge,
            before,
        })
    }

    /// Dock `id` at a place taken with [`Self::home_of`], when the panel it
    /// was beside is still docked. Otherwise the next sync places it as usual.
    pub fn dock_home(&mut self, id: u64, home: &DockHome) {
        if self
            .root
            .as_ref()
            .is_some_and(|root| root.contains(home.anchor) && home.anchor != id)
        {
            self.place(
                id,
                Destination::Dock {
                    anchor: Some(home.anchor),
                    edge: home.edge,
                    before: home.before,
                },
            );
        }
    }

    /// Put a floating panel back where it was docked before it floated.
    ///
    /// When the rest of the dock has not been rearranged since, the old
    /// arrangement comes back exactly, ratios included. Otherwise the panel
    /// returns beside the neighbour it left, on the same edge; and when that
    /// neighbour is gone too, into the dock as a tab.
    fn return_home(&mut self, id: u64) {
        let Some(origin) = self
            .floating
            .iter()
            .find(|f| f.id == id)
            .and_then(|f| f.origin.clone())
        else {
            self.place(
                id,
                Destination::Dock {
                    anchor: None,
                    edge: Edge::Center,
                    before: false,
                },
            );
            return;
        };
        let docked = self.root.as_ref().map(Node::ids).unwrap_or_default();
        let restored = origin.clone().retain(&|x| x == id || docked.contains(&x));
        let unchanged = match (&restored, &self.root) {
            (Some(restored), Some(root)) => restored
                .clone()
                .retain(&|x| x != id)
                .is_some_and(|rest| rest.same_shape(root)),
            (Some(_), None) => true,
            _ => false,
        };
        if unchanged {
            self.floating.retain(|f| f.id != id);
            self.root = restored;
            if let Some(root) = &mut self.root {
                root.select(id);
            }
            self.focused = Some(id);
            self.keyboard_panel = Some(id);
            return;
        }
        let destination = match origin.spot(id) {
            Some((anchor, edge, before)) if docked.contains(&anchor) => Destination::Dock {
                anchor: Some(anchor),
                edge,
                before,
            },
            _ => Destination::Dock {
                anchor: None,
                edge: Edge::Center,
                before: false,
            },
        };
        self.place(id, destination);
    }

    /// Render the layout; return the last panel explicitly focused by the user.
    /// Panel bodies use globally stable ids, retaining egui's caret, selection,
    /// undo and scroll memory even when their containing window changes.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        salt: impl std::hash::Hash,
        panels: &[Panel],
        mut content: impl FnMut(&mut Ui, u64),
    ) -> Option<u64> {
        self.sync(panels, None);
        let scope = ui.id().with(salt);
        let rect = ui.available_rect_before_wrap();
        let screen = ui.ctx().screen_rect();
        // A floating panel that becomes a window of the operating system can
        // go anywhere on the desktop, so only a window drawn inside this
        // viewport is kept within it.
        let placement = if ui.ctx().embed_viewports() {
            screen
        } else {
            Rect::EVERYTHING
        };
        let accent = ui.visuals().selection.stroke.color;
        let enabled = ui.is_enabled();
        if !enabled || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            if let Some(drag) = self.drag.take() {
                if let Some(original) = drag.original {
                    if let Some(window) = self.floating.iter_mut().find(|f| f.id == drag.id) {
                        window.rect = original;
                    }
                }
            }
        }
        if let Some(root) = &mut self.root {
            splitters(ui, scope, root, rect, panels);
        }
        let mut leaves = Vec::new();
        if let Some(root) = &self.root {
            root.leaves(rect, panels, &mut leaves);
        }
        if leaves.is_empty() {
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Drag a window here to dock",
                egui::FontId::proportional(14.0),
                ui.visuals().weak_text_color(),
            );
        }
        let mut tabs = std::mem::take(&mut self.external_tabs);
        let windows = self.floating.clone();
        for leaf in &leaves {
            let header = panels
                .iter()
                .find(|p| p.id == leaf.active)
                .is_none_or(|p| p.header);
            if header {
                let bar = Rect::from_min_max(
                    leaf.rect.min,
                    pos2(
                        leaf.rect.right(),
                        (leaf.rect.top() + BAR).min(leaf.rect.bottom()),
                    ),
                );
                // The strip reads as the leaf's own header: a quiet band with a
                // hairline under it, the active tab lifted onto the page colour
                // and underlined in the accent.
                ui.painter().rect_filled(bar, 0.0, ui.visuals().panel_fill);
                ui.painter().hline(
                    bar.x_range(),
                    bar.bottom() - 0.5,
                    ui.visuals().widgets.noninteractive.bg_stroke,
                );
                let mut header = stable_ui(ui, scope.with(("bar", leaf.ids[0])), bar);
                let attached = panels.iter().any(|p| p.id == leaf.active && p.attached);
                header.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let button_width = if attached { 0.0 } else { 27.0 };
                let strip_width = (bar.width() - button_width - 8.0).max(1.0);
                egui::ScrollArea::horizontal().id_salt("strip").max_width(strip_width)
                    .auto_shrink([false, true]).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            for id in &leaf.ids {
                                let Some(panel) = panels.iter().find(|p| p.id == *id) else { continue; };
                                let selected = *id == leaf.active;
                                // Looking at a tab is answering it. The dot is
                                // cleared the moment the tab is the one shown,
                                // here rather than at every place that might
                                // select it — a click, a drag, a keyboard
                                // cycle, a torn window returning — so no
                                // selection path can forget to.
                                let attention = panel.attention && !selected;
                                let response = dock_tab(ui, &panel.title, selected, accent, attention, !panel.attached)
                                    .on_hover_text(if panel.attached {
                                        "This section stays with its chat. Move the containing chat panel to put the conversation and message box in another window.".into()
                                    } else {
                                        format!("Drag to split or reorder · drag out for a window of its own · {FLOAT_KEY}-drag to force one · Esc to cancel")
                                    });
                                tabs.push((*id, response.rect.intersect(ui.clip_rect())));
                                // A tab's verbs on a right-click, beside the
                                // drag that already does them.
                                let (mut show, mut window, mut close) = (false, false, false);
                                response.context_menu(|ui| {
                                    show = ui.button("Show").clicked();
                                    if !panel.attached {
                                        window = ui.button("Give it a window of its own").clicked();
                                    }
                                    if panel.closable {
                                        ui.separator();
                                        close = ui.button("Close").clicked();
                                    }
                                    if show || window || close {
                                        ui.close_menu();
                                    }
                                });
                                if show {
                                    if let Some(root) = &mut self.root { root.select(*id); }
                                    self.focus(ui.ctx(), *id);
                                }
                                if window {
                                    self.float(*id, fit_window(leaf.rect.translate(vec2(24.0, 24.0)), panel_min(panels, *id), placement));
                                }
                                if close {
                                    self.closed = Some(*id);
                                }
                                // The close mark belongs to the tab you are on or
                                // reaching for; the others keep the strip quiet.
                                if panel.closable {
                                    let (close, hand) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::click());
                                    let near = selected || response.hovered() || hand.hovered();
                                    if near {
                                        if hand.hovered() {
                                            ui.painter().rect_filled(close, 4.0, ui.visuals().widgets.hovered.weak_bg_fill);
                                        }
                                        ui.painter().text(close.center(), egui::Align2::CENTER_CENTER, "×",
                                            egui::FontId::proportional(13.0),
                                            if hand.hovered() { ui.visuals().strong_text_color() } else { ui.visuals().weak_text_color() });
                                    }
                                    if near && hand.on_hover_text("Close").clicked() {
                                        self.closed = Some(*id);
                                    }
                                }
                                ui.add_space(6.0);
                                if response.clicked() {
                                    if let Some(root) = &mut self.root { root.select(*id); }
                                    self.focus(ui.ctx(), *id);
                                }
                                if !panel.attached && response.drag_started() { self.start_drag(*id, leaf.rect, ui.input(|i| i.pointer.press_origin())); }
                            }
                        });
                    });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(4.0);
                    if !attached && strip_glyph(ui, "⇱").on_hover_text("Give this panel a window of its own").clicked() {
                        self.float(leaf.active, fit_window(leaf.rect.translate(vec2(24.0, 24.0)), panel_min(panels, leaf.active), placement));
                    }
                });
            });
            }
            let body = if header {
                body_rect(leaf.rect)
            } else {
                leaf.rect.shrink(4.0)
            };
            if clicked_in(ui, body) {
                self.focus(ui.ctx(), leaf.active);
            }
            let mut panel_ui = stable_ui(ui, scope.with(("panel", leaf.active)), body);
            if self.drag.is_some() {
                panel_ui.disable();
            }
            self.draw_content(&mut panel_ui, leaf.active, &mut content);
        }
        // A panel taken out of the dock becomes a window of the operating
        // system: its own place on the desktop, its own entry in the task bar,
        // moved and resized by the window manager. The panel keeps its
        // identity — the body below is the same body, drawn under the same
        // ids, by the same owner. Where the backend has no second window to
        // give (a test harness, the web build) the window is drawn as a layer
        // of this viewport instead, with the title bar and resize handles this
        // module supplies.
        let desktop = ui
            .ctx()
            .input(|input| input.viewport().inner_rect.map(|r| r.min))
            .unwrap_or(Pos2::ZERO);
        for window in windows {
            let Some(panel) = panels.iter().find(|p| p.id == window.id) else {
                continue;
            };
            let Some(home) = self
                .floating
                .iter_mut()
                .find(|f| f.id == window.id)
                .map(|f| *f.desktop.get_or_insert(desktop + f.rect.min.to_vec2()))
            else {
                continue;
            };
            let mut bounds = fit_window(window.rect, panel.min, screen);
            if let Some(drag) = &self.drag {
                if drag.id == window.id {
                    if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                        bounds = fit_window(
                            Rect::from_min_size(pos - drag.offset, bounds.size()),
                            panel.min,
                            screen,
                        );
                    }
                }
            }
            let mut dock = false;
            // The opening geometry is all this builder ever carries: an extra
            // position or size here would be replayed as a command and undo
            // whatever the user had done with the window.
            let embedded = ui.ctx().show_viewport_immediate(
                egui::ViewportId::from_hash_of(("kaos-dock-window", scope, window.id)),
                egui::ViewportBuilder::default()
                    .with_title(&panel.title)
                    .with_position(home)
                    .with_inner_size(window.rect.size().max(panel.min))
                    .with_min_inner_size(panel.min),
                |ctx, class| {
                    if class == egui::ViewportClass::Embedded {
                        dock |= self.drawn_window(
                            ctx,
                            Chrome {
                                scope,
                                panel,
                                enabled,
                                accent,
                                screen,
                            },
                            &mut bounds,
                            &mut content,
                        );
                        true
                    } else {
                        dock |= self.native_window(ctx, scope, panel, &mut content);
                        false
                    }
                },
            );
            // Only a window this module draws has geometry this module owns.
            if embedded {
                if let Some(stored) = self.floating.iter_mut().find(|f| f.id == window.id) {
                    stored.rect = bounds;
                }
            }
            if dock {
                self.return_home(window.id);
            }
        }
        if let Some(drag) = self.drag.clone() {
            if let Some(pointer) = ui.input(|i| i.pointer.interact_pos()) {
                let destination = self.destination(
                    &drag,
                    pointer,
                    DropSpace {
                        rect,
                        screen: placement,
                        leaves: &leaves,
                        tabs: &tabs,
                        panels,
                    },
                    ui.input(|input| {
                        input
                            .events
                            .iter()
                            .find_map(|event| match event {
                                egui::Event::PointerButton {
                                    button: egui::PointerButton::Primary,
                                    pressed: false,
                                    modifiers,
                                    ..
                                } => Some(modifiers.alt),
                                _ => None,
                            })
                            .unwrap_or(input.modifiers.alt)
                    }),
                );
                let preview = self.preview(drag.id, &destination, rect, panels);
                if let Some(preview) = preview {
                    let painter = ui.ctx().layer_painter(egui::LayerId::new(
                        egui::Order::Tooltip,
                        scope.with("preview"),
                    ));
                    painter.rect_filled(preview, 4.0, accent.gamma_multiply(0.23));
                    painter.rect_stroke(preview, 4.0, Stroke::new(2.0, accent));
                    let label = match destination {
                        Destination::Float(_) => "Its own window · release to place",
                        Destination::Dock {
                            edge: Edge::Center, ..
                        } => "Dock as tab",
                        Destination::Dock {
                            edge: Edge::Left, ..
                        } => "Dock left",
                        Destination::Dock {
                            edge: Edge::Right, ..
                        } => "Dock right",
                        Destination::Dock {
                            edge: Edge::Top, ..
                        } => "Dock above",
                        Destination::Dock {
                            edge: Edge::Bottom, ..
                        } => "Dock below",
                    };
                    let caption = painter.layout_no_wrap(
                        format!("{label}\n{:.0} × {:.0}", preview.width(), preview.height()),
                        egui::FontId::proportional(15.0),
                        ui.visuals().text_color(),
                    );
                    // An opaque caption stays legible over dense code or chat.
                    let plate =
                        Rect::from_center_size(preview.center(), caption.size() + vec2(24.0, 16.0));
                    painter.rect_filled(plate, 4.0, ui.visuals().extreme_bg_color);
                    painter.rect_stroke(plate, 4.0, Stroke::new(1.0, accent));
                    painter.galley(
                        plate.min + vec2(12.0, 8.0),
                        caption,
                        ui.visuals().text_color(),
                    );
                }
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                if ui.input(|i| i.pointer.button_released(egui::PointerButton::Primary)) {
                    self.place(drag.id, destination);
                    self.drag = None;
                }
                ui.ctx().request_repaint();
            }
            if !ui.input(|i| i.pointer.primary_down()) {
                self.drag = None;
            }
        }
        ui.allocate_rect(rect, Sense::hover());
        self.focused.take()
    }

    /// One floating window drawn by this module, for a backend with no second
    /// window to give. It carries the chrome the window manager would have
    /// carried: a title to drag, a border to resize, a button to dock.
    /// Returns whether the panel was asked back into the dock.
    fn drawn_window(
        &mut self,
        ctx: &egui::Context,
        chrome: Chrome<'_>,
        bounds: &mut Rect,
        content: &mut impl FnMut(&mut Ui, u64),
    ) -> bool {
        let Chrome {
            scope,
            panel,
            enabled,
            accent,
            screen,
        } = chrome;
        let id = panel.id;
        let attention = panel.attention;
        let mut dock = false;
        egui::Area::new(scope.with(("window", id)))
            .order(egui::Order::Middle)
            .movable(false)
            .fixed_pos(bounds.min)
            .constrain(false)
            .enabled(enabled)
            .fade_in(false)
            .show(ctx, |area| {
                area.set_min_size(bounds.size());
                area.set_max_size(bounds.size());
                // A window of its own still wants the person, and the title
                // bar is where a window says so.
                if attention {
                    area.painter().circle_filled(
                        pos2(
                            area.max_rect().right() - 16.0,
                            area.max_rect().top() + BAR / 2.0,
                        ),
                        3.5,
                        crate::ui::theme::Ink::light().gold,
                    );
                }
                area.painter()
                    .rect_filled(*bounds, 4.0, area.visuals().window_fill());
                area.painter()
                    .rect_stroke(*bounds, 4.0, area.visuals().window_stroke());
                let buttons = if panel.closable { 70.0 } else { 38.0 };
                let title = Rect::from_min_max(
                    bounds.min + vec2(5.0, 3.0),
                    pos2(bounds.right() - buttons, bounds.top() + BAR),
                );
                let response = area
                    .interact(title, scope.with(("move", id)), Sense::click_and_drag())
                    .on_hover_cursor(egui::CursorIcon::Grab);
                area.painter().text(
                    title.left_center() + vec2(5.0, 0.0),
                    egui::Align2::LEFT_CENTER,
                    &panel.title,
                    egui::FontId::proportional(13.0),
                    accent,
                );
                if response.clicked() {
                    self.focus(area.ctx(), id);
                }
                if response.drag_started() {
                    self.start_drag(id, *bounds, area.input(|i| i.pointer.press_origin()));
                }
                let return_rect = Rect::from_min_size(
                    pos2(bounds.right() - 32.0, bounds.top() + 3.0),
                    vec2(27.0, 22.0),
                );
                dock = area
                    .put(return_rect, egui::Button::new("↙"))
                    .on_hover_text("Return to dock (or drag the title to choose a location)")
                    .clicked();
                if panel.closable
                    && area
                        .put(
                            return_rect.translate(vec2(-32.0, 0.0)),
                            egui::Button::new("×"),
                        )
                        .on_hover_text("Close")
                        .clicked()
                {
                    self.closed = Some(id);
                }
                let mut body = stable_ui(area, scope.with(("panel", id)), body_rect(*bounds));
                if clicked_in(area, body.max_rect()) {
                    self.focus(area.ctx(), id);
                }
                if self.drag.is_some() {
                    body.disable();
                }
                self.draw_content(&mut body, id, content);
                resize_window(area, scope.with(id), bounds, panel.min, screen);
            });
        dock
    }

    /// The same panel inside a window of the operating system. Position, size,
    /// stacking and the title bar belong to the window manager there, so the
    /// only chrome added is the button that puts the panel back — and closing
    /// the window means the same thing, since a panel is never thrown away.
    /// Returns whether the panel was asked back into the dock.
    fn native_window(
        &mut self,
        ctx: &egui::Context,
        scope: Id,
        panel: &Panel,
        content: &mut impl FnMut(&mut Ui, u64),
    ) -> bool {
        let id = panel.id;
        let focused = ctx.input(|input| input.viewport().focused).unwrap_or(true);
        let mut dock = ctx.input(|input| input.viewport().close_requested());
        egui::TopBottomPanel::top(scope.with(("window-bar", id))).show(ctx, |ui| {
            ui.horizontal(|ui| {
                let accent = ui.visuals().selection.stroke.color;
                ui.label(egui::RichText::new(&panel.title).color(accent));
                if panel.closable && ui.small_button("×").on_hover_text("Close").clicked() {
                    self.closed = Some(id);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    dock |= ui
                        .small_button("↙")
                        .on_hover_text("Return this panel to the main window")
                        .clicked();
                });
            });
        });
        egui::CentralPanel::default().show(ctx, |ui| {
            let rect = ui.max_rect();
            let mut body = stable_ui(ui, scope.with(("panel", id)), rect);
            // Which window the keyboard reaches is the window manager's answer
            // here, not this module's: a panel of its own window is typed into
            // whenever that window is the focused one.
            let keyboard = KeyboardInput::new(ctx, !focused);
            content(&mut body, id);
            drop(keyboard);
        });
        // Working in the window is what makes this the panel in hand, the same
        // as clicking a docked one.
        if focused && ctx.input(|input| input.pointer.any_pressed()) {
            self.focus(ctx, id);
        }
        dock
    }

    fn focus(&mut self, ctx: &egui::Context, id: u64) {
        self.focused = Some(id);
        self.keyboard_panel = Some(id);
        ctx.data_mut(|data| {
            let key = Id::new("kaos-dock-focus-generation");
            let generation = data.get_temp::<u64>(key).unwrap_or(0);
            data.insert_temp(key, generation.wrapping_add(1));
        });
    }

    fn draw_content(&mut self, ui: &mut Ui, id: u64, content: &mut impl FnMut(&mut Ui, u64)) {
        let ctx = ui.ctx().clone();
        let generation = || {
            ctx.data(|data| {
                data.get_temp::<u64>(Id::new("kaos-dock-focus-generation"))
                    .unwrap_or(0)
            })
        };
        let before = generation();
        let widget = ctx.memory(|memory| memory.focused());
        let keyboard =
            KeyboardInput::new(&ctx, self.keyboard_panel != Some(id) || self.drag.is_some());
        content(ui, id);
        drop(keyboard);
        let after_widget = ctx.memory(|memory| memory.focused());
        if generation() != before || (after_widget.is_some() && after_widget != widget) {
            // A nested floating section or an editor popup belongs to this
            // panel even when its pointer sits outside the docked body.
            self.focus(&ctx, id);
        }
    }

    fn destination(
        &self,
        drag: &Drag,
        pointer: Pos2,
        space: DropSpace<'_>,
        force_float: bool,
    ) -> Destination {
        let DropSpace {
            rect,
            screen,
            leaves,
            tabs,
            panels,
        } = space;
        if !force_float {
            if let Some((anchor, tab)) = tabs.iter().find(|(_, r)| r.contains(pointer)) {
                return Destination::Dock {
                    anchor: Some(*anchor),
                    edge: Edge::Center,
                    before: pointer.x < tab.center().x,
                };
            }
            if let Some(leaf) = leaves.iter().find(|l| l.rect.contains(pointer)) {
                let edge = edge_at(leaf.rect, pointer);
                return Destination::Dock {
                    anchor: Some(leaf.ids[0]),
                    edge,
                    before: false,
                };
            }
            if leaves.is_empty() && rect.contains(pointer) {
                return Destination::Dock {
                    anchor: None,
                    edge: Edge::Center,
                    before: false,
                };
            }
        }
        Destination::Float(fit_window(
            Rect::from_min_size(pointer - drag.offset, drag.size),
            panel_min(panels, drag.id),
            screen,
        ))
    }

    fn preview(
        &self,
        id: u64,
        destination: &Destination,
        rect: Rect,
        panels: &[Panel],
    ) -> Option<Rect> {
        if let Destination::Float(rect) = destination {
            return Some(*rect);
        }
        let mut prospective = self.clone();
        prospective.place(id, destination.clone());
        let mut leaves = Vec::new();
        prospective.root.as_ref()?.leaves(rect, panels, &mut leaves);
        leaves
            .into_iter()
            .find(|l| l.ids.contains(&id))
            .map(|l| l.rect)
    }
}

fn edge_at(rect: Rect, pointer: Pos2) -> Edge {
    let x = (pointer.x - rect.left()) / rect.width().max(1.0);
    let y = (pointer.y - rect.top()) / rect.height().max(1.0);
    let edges = [
        (x, Edge::Left),
        (1.0 - x, Edge::Right),
        (y, Edge::Top),
        (1.0 - y, Edge::Bottom),
    ];
    let (distance, edge) = edges
        .into_iter()
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .unwrap();
    if distance < 0.24 {
        edge
    } else {
        Edge::Center
    }
}

fn panel_min(panels: &[Panel], id: u64) -> Vec2 {
    panels
        .iter()
        .find(|p| p.id == id)
        .map_or(vec2(180.0, 140.0), |p| p.min)
}

/// One tab in a leaf's strip: its title on the band, lifted onto the page
/// and underlined in the accent while it is the one shown. A tab with
/// `attention` carries a purple dot after its name — the same brand purple the
/// app spends nowhere else, so a dot is never read as anything but "wants you".
fn dock_tab(
    ui: &mut Ui,
    title: &str,
    selected: bool,
    accent: egui::Color32,
    attention: bool,
    movable: bool,
) -> egui::Response {
    // Contour: a selected tab is told apart by a rule and by its type, not by
    // a raised block. The strip stays one quiet band; the chosen tab's words
    // are the strongest ink and the accent runs under them.
    const DOT: f32 = 6.0;
    const DOT_GAP: f32 = 6.0;
    let galley = ui.painter().layout_no_wrap(
        title.to_string(),
        crate::ui::theme::weighted(ui.ctx(), crate::ui::theme::medium(13.0)),
        egui::Color32::PLACEHOLDER,
    );
    let dot_room = if attention { DOT + DOT_GAP } else { 0.0 };
    let size = vec2(galley.size().x + 26.0 + dot_room, BAR - 1.0);
    let (rect, response) = ui.allocate_exact_size(
        size,
        if movable {
            Sense::click_and_drag()
        } else {
            Sense::click()
        },
    );
    let visuals = ui.visuals();
    let color = if selected || response.hovered() {
        visuals.strong_text_color()
    } else {
        visuals.weak_text_color()
    };
    if selected {
        ui.painter().rect_filled(
            Rect::from_min_max(
                pos2(rect.left() + 8.0, rect.bottom() - 2.0),
                pos2(rect.right() - 8.0, rect.bottom()),
            ),
            1.0,
            accent,
        );
    } else if response.hovered() {
        ui.painter().rect_filled(
            rect.shrink2(vec2(2.0, 5.0)),
            6.0,
            visuals.widgets.hovered.weak_bg_fill,
        );
    }
    let text_width = galley.size().x;
    let text_top = rect.center().y - galley.size().y / 2.0 - 1.0;
    if attention {
        ui.painter().circle_filled(
            pos2(
                rect.left() + 13.0 + text_width + DOT_GAP + DOT / 2.0,
                rect.center().y - 1.0,
            ),
            DOT / 2.0,
            crate::ui::theme::Ink::light().gold,
        );
    }
    ui.painter()
        .galley(pos2(rect.left() + 13.0, text_top), galley, color);
    response
}

/// A small frameless glyph control on a tab strip.
fn strip_glyph(ui: &mut Ui, glyph: &str) -> egui::Response {
    ui.add(
        egui::Button::new(
            egui::RichText::new(glyph)
                .size(12.0)
                .color(ui.visuals().weak_text_color()),
        )
        .frame(false)
        .min_size(vec2(20.0, 20.0)),
    )
}

fn body_rect(rect: Rect) -> Rect {
    let min = pos2(
        (rect.left() + 4.0).min(rect.right()),
        (rect.top() + BAR).min(rect.bottom()),
    );
    Rect::from_min_max(min, (rect.max - vec2(4.0, 4.0)).max(min))
}

fn stable_ui(parent: &Ui, id: Id, rect: Rect) -> Ui {
    let mut ui = Ui::new(
        parent.ctx().clone(),
        parent.layer_id(),
        id,
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::Min))
            .style(parent.style().clone()),
    );
    ui.set_clip_rect(rect.intersect(parent.clip_rect()));
    // `is_visible` is also false during a discarded layout pass (for
    // example, a newly wrapped notification asks egui to measure again).
    // That is not a hidden/disabled owner: disabling its text edits would
    // surrender their focus before the replacement pass can draw them.
    if !parent.is_visible() && !parent.ctx().will_discard() {
        ui.set_invisible();
    }
    if !parent.is_enabled() {
        ui.disable();
    }
    ui
}

/// Keep pointer interactions live in every panel, while global key handlers
/// (canvas navigation, System Delete, etc.) run only in the focused panel.
struct KeyboardInput {
    ctx: egui::Context,
    saved: Option<egui::InputState>,
}
impl KeyboardInput {
    fn new(ctx: &egui::Context, blocked: bool) -> Self {
        let saved = blocked.then(|| {
            ctx.input_mut(|input| {
                let saved = input.clone();
                let pointer_event = |event: &egui::Event| {
                    !matches!(
                        event,
                        egui::Event::Key { .. }
                            | egui::Event::Text(_)
                            | egui::Event::Copy
                            | egui::Event::Cut
                            | egui::Event::Paste(_)
                            | egui::Event::Ime(_)
                    )
                };
                input.events.retain(pointer_event);
                input.raw.events.retain(pointer_event);
                input.keys_down.clear();
                saved
            })
        });
        Self {
            ctx: ctx.clone(),
            saved,
        }
    }
}
impl Drop for KeyboardInput {
    fn drop(&mut self) {
        if let Some(saved) = self.saved.take() {
            self.ctx.input_mut(|input| {
                input.events = saved.events;
                input.raw.events = saved.raw.events;
                input.keys_down = saved.keys_down;
            });
        }
    }
}

fn clicked_in(ui: &Ui, rect: Rect) -> bool {
    let pointer = ui.input(|i| {
        i.pointer
            .any_pressed()
            .then(|| i.pointer.interact_pos())
            .flatten()
    });
    ui.is_enabled()
        && pointer
            .is_some_and(|p| rect.contains(p) && ui.ctx().layer_id_at(p) == Some(ui.layer_id()))
}

fn fit_window(rect: Rect, minimum: Vec2, screen: Rect) -> Rect {
    let size = rect.size().max(minimum).min(screen.size().max(Vec2::ZERO));
    let max = (screen.max - size).max(screen.min);
    Rect::from_min_size(rect.min.clamp(screen.min, max), size)
}

fn splitters(ui: &Ui, id: Id, node: &mut Node, rect: Rect, panels: &[Panel]) {
    if let Node::Split {
        horizontal,
        ratio,
        first,
        second,
    } = node
    {
        let (mut a, mut divider, mut b) = partition(
            rect,
            *horizontal,
            *ratio,
            first.minimum(panels),
            second.minimum(panels),
        );
        let response = ui
            .interact(divider, id.with("divider"), Sense::click_and_drag())
            .on_hover_cursor(if *horizontal {
                egui::CursorIcon::ResizeHorizontal
            } else {
                egui::CursorIcon::ResizeVertical
            })
            .on_hover_text("Drag to resize · double-click to balance · arrow keys to adjust");
        let axis = usize::from(!*horizontal);
        let total = (rect.size()[axis] - GAP).max(1.0);
        if response.dragged() {
            if let Some(pointer) = response.interact_pointer_pos() {
                *ratio = ((pointer[axis] - rect.min[axis] - GAP * 0.5) / total).clamp(0.0, 1.0);
            }
        }
        if response.double_clicked() {
            *ratio = 0.5;
        }
        let mut keyboard_delta = 0.0;
        if response.has_focus() {
            let decrease = if *horizontal {
                egui::Key::ArrowLeft
            } else {
                egui::Key::ArrowUp
            };
            let increase = if *horizontal {
                egui::Key::ArrowRight
            } else {
                egui::Key::ArrowDown
            };
            keyboard_delta = ui.input_mut(|i| {
                (i.consume_key(egui::Modifiers::NONE, increase) as i32
                    - i.consume_key(egui::Modifiers::NONE, decrease) as i32) as f32
                    * 12.0
                    / total
            });
        }
        *ratio += keyboard_delta;
        if response.dragged() || response.double_clicked() || keyboard_delta != 0.0 {
            (a, divider, b) = partition(
                rect,
                *horizontal,
                *ratio,
                first.minimum(panels),
                second.minimum(panels),
            );
            *ratio = a.size()[axis] / total;
        }
        // The whole divider is the grip; only a hairline down its middle is
        // drawn, so panels read as one page cut by a rule rather than tiles
        // on a grey bar. Hover and drag light the rule in the accent.
        let active = response.hovered() || response.dragged();
        let color = if active {
            ui.visuals().selection.stroke.color
        } else {
            ui.visuals().widgets.noninteractive.bg_stroke.color
        };
        let width = if active { 2.0 } else { 1.0 };
        let line = if *horizontal {
            Rect::from_center_size(divider.center(), vec2(width, divider.height()))
        } else {
            Rect::from_center_size(divider.center(), vec2(divider.width(), width))
        };
        ui.painter().rect_filled(line, 1.0, color);
        splitters(ui, id.with(0), first, a, panels);
        splitters(ui, id.with(1), second, b, panels);
    }
}

fn resize_window(ui: &Ui, id: Id, rect: &mut Rect, minimum: Vec2, screen: Rect) {
    let original = *rect;
    for (index, (x, y)) in [
        (-1, 0),
        (1, 0),
        (0, -1),
        (0, 1),
        (-1, -1),
        (1, -1),
        (-1, 1),
        (1, 1),
    ]
    .into_iter()
    .enumerate()
    {
        let mut handle = original.shrink(6.0);
        if x != 0 {
            let at = if x < 0 {
                original.left()
            } else {
                original.right()
            };
            handle.min.x = at - 3.0;
            handle.max.x = at + 3.0;
        }
        if y != 0 {
            let at = if y < 0 {
                original.top()
            } else {
                original.bottom()
            };
            handle.min.y = at - 3.0;
            handle.max.y = at + 3.0;
        }
        let cursor = match (x, y) {
            (_, 0) => egui::CursorIcon::ResizeHorizontal,
            (0, _) => egui::CursorIcon::ResizeVertical,
            (-1, -1) | (1, 1) => egui::CursorIcon::ResizeNwSe,
            _ => egui::CursorIcon::ResizeNeSw,
        };
        let response = ui
            .interact(handle, id.with(("resize", index)), Sense::drag())
            .on_hover_cursor(cursor);
        let start_id = id.with(("resize-start", index));
        if response.drag_started() {
            let origin = ui
                .input(|i| i.pointer.press_origin())
                .unwrap_or(original.min);
            ui.ctx()
                .data_mut(|data| data.insert_temp(start_id, (original, origin)));
        }
        if let Some(pointer) = ui
            .input(|i| i.pointer.interact_pos())
            .filter(|_| response.dragged() || response.drag_stopped())
        {
            let (start, origin) = ui
                .ctx()
                .data(|data| data.get_temp::<(Rect, Pos2)>(start_id))
                .unwrap_or((original, pointer));
            let delta = pointer - origin;
            let min = minimum.min(screen.size());
            let mut resized = start;
            if x < 0 {
                resized.min.x = (start.min.x + delta.x)
                    .clamp(screen.left(), (start.right() - min.x).max(screen.left()));
            }
            if x > 0 {
                resized.max.x = (start.max.x + delta.x)
                    .clamp((start.left() + min.x).min(screen.right()), screen.right());
            }
            if y < 0 {
                resized.min.y = (start.min.y + delta.y)
                    .clamp(screen.top(), (start.bottom() - min.y).max(screen.top()));
            }
            if y > 0 {
                resized.max.y = (start.max.y + delta.y)
                    .clamp((start.top() + min.y).min(screen.bottom()), screen.bottom());
            }
            *rect = fit_window(resized, minimum, screen);
        }
        if response.drag_stopped() {
            ui.ctx()
                .data_mut(|data| data.remove::<(Rect, Pos2)>(start_id));
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_panel_docked_beside_another_leaves_both_in_view() {
        let panels: Vec<Panel> = [1, 2, 3]
            .iter()
            .map(|id| Panel::new(*id, format!("p{id}"), [10.0, 10.0]))
            .collect();
        let mut layout = DockLayout::default();
        layout.sync(&panels[..2], Some(2));
        // Panel 3 opens from panel 2 and becomes active, as a new tab does.
        layout.sync(&panels, Some(3));
        layout.dock_beside(3, 2);
        let mut leaves = Vec::new();
        layout
            .root
            .as_ref()
            .unwrap()
            .leaves(Rect::ZERO, &[], &mut leaves);
        let shown: Vec<u64> = leaves.iter().map(|leaf| leaf.active).collect();
        assert_eq!(shown, vec![2, 3], "the panel it was opened from, then it");
    }

    use super::*;
    use std::cell::RefCell;
    use std::collections::{BTreeMap, BTreeSet};

    fn panels() -> Vec<Panel> {
        vec![
            Panel::new(1, "Alpha", [180.0, 120.0]),
            Panel::new(2, "Beta", [220.0, 160.0]),
            Panel::new(3, "Gamma", [160.0, 100.0]),
        ]
    }
    fn screen() -> Rect {
        Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 700.0))
    }
    fn leaves(layout: &DockLayout, rect: Rect) -> Vec<Leaf> {
        let mut leaves = Vec::new();
        if let Some(root) = &layout.root {
            root.leaves(rect, &panels(), &mut leaves);
        }
        leaves
    }
    fn dock(anchor: u64, edge: Edge) -> Destination {
        Destination::Dock {
            anchor: Some(anchor),
            edge,
            before: false,
        }
    }
    fn assert_unique(layout: &DockLayout, expected: &[u64]) {
        let order = layout.panel_order();
        assert_eq!(order.len(), expected.len());
        assert_eq!(
            order.into_iter().collect::<BTreeSet<_>>(),
            expected.iter().copied().collect()
        );
    }

    #[test]
    fn tabs_append_in_order_and_survive_reorder_split_float_and_return() {
        let mut layout = DockLayout::default();
        layout.sync(&panels(), Some(2));
        assert_eq!(layout.panel_order(), [1, 2, 3]);
        layout.place(
            3,
            Destination::Dock {
                anchor: Some(1),
                edge: Edge::Center,
                before: true,
            },
        );
        assert_eq!(layout.panel_order(), [3, 1, 2]);
        layout.place(2, dock(1, Edge::Right));
        assert_eq!(leaves(&layout, screen()).len(), 2);
        layout.float(2, Rect::from_min_size(pos2(90.0, 70.0), vec2(400.0, 300.0)));
        assert_eq!(leaves(&layout, screen()).len(), 1);
        assert_eq!(leaves(&layout, screen())[0].rect, screen());
        layout.place(2, dock(3, Edge::Top));
        assert!(layout.floating.is_empty());
        assert_unique(&layout, &[1, 2, 3]);
    }

    #[test]
    fn adding_removing_and_resizing_panels_fills_the_parent_without_overlap() {
        let mut layout = DockLayout::columns(&[(1, 1.0), (2, 1.0), (3, 1.0)]);
        let initial = leaves(&layout, screen());
        assert!((initial[0].rect.width() - initial[2].rect.width()).abs() < GAP);
        layout.sync(&panels()[..2], None);
        let remaining = leaves(&layout, screen());
        assert_eq!(remaining.len(), 2);
        assert_eq!(remaining[0].rect.left(), screen().left());
        assert_eq!(remaining[1].rect.right(), screen().right());
        for rect in [
            screen(),
            Rect::from_min_size(pos2(12.0, 15.0), vec2(220.0, 180.0)),
            Rect::from_min_size(Pos2::ZERO, vec2(1.0, 1.0)),
        ] {
            let items = leaves(&layout, rect);
            for leaf in &items {
                assert!(rect.contains_rect(leaf.rect));
                assert!(leaf.rect.is_positive());
            }
            assert!(!items[0].rect.intersects(items[1].rect));
        }
        layout.sync(&panels()[..1], None);
        assert_eq!(leaves(&layout, screen())[0].rect, screen());
    }

    #[test]
    fn preview_matches_the_actual_result_after_source_split_collapses() {
        for edge in [
            Edge::Left,
            Edge::Right,
            Edge::Top,
            Edge::Bottom,
            Edge::Center,
        ] {
            let mut layout = DockLayout::columns(&[(1, 1.0), (2, 1.0), (3, 1.0)]);
            let destination = dock(1, edge);
            let preview = layout
                .preview(2, &destination, screen(), &panels())
                .unwrap();
            layout.place(2, destination);
            let actual = leaves(&layout, screen())
                .into_iter()
                .find(|leaf| leaf.ids.contains(&2))
                .unwrap()
                .rect;
            assert_eq!(preview, actual);
            assert_unique(&layout, &[1, 2, 3]);
        }
    }

    #[test]
    fn dropping_onto_self_never_loses_a_panel_and_tab_group_anchor_can_move() {
        let mut layout = DockLayout::columns(&[(1, 1.0), (2, 1.0)]);
        for edge in [Edge::Center, Edge::Top, Edge::Left] {
            layout.place(1, dock(1, edge));
            assert_unique(&layout, &[1, 2]);
        }
        layout.sync(&panels(), None);
        layout.place(3, dock(1, Edge::Center));
        layout.place(1, dock(1, Edge::Bottom));
        assert_eq!(leaves(&layout, screen()).len(), 3);
        assert_unique(&layout, &[1, 2, 3]);
    }

    #[test]
    fn every_docking_edge_and_force_float_are_hit_tested() {
        let layout = DockLayout::columns(&[(1, 1.0)]);
        let drag = Drag {
            id: 2,
            original: None,
            offset: vec2(20.0, 10.0),
            size: vec2(400.0, 300.0),
        };
        let leaves = leaves(&layout, screen());
        for (point, expected) in [
            (pos2(2.0, 350.0), Edge::Left),
            (pos2(998.0, 350.0), Edge::Right),
            (pos2(500.0, 2.0), Edge::Top),
            (pos2(500.0, 698.0), Edge::Bottom),
            (pos2(500.0, 350.0), Edge::Center),
        ] {
            let destination = layout.destination(
                &drag,
                point,
                DropSpace {
                    rect: screen(),
                    screen: screen(),
                    leaves: &leaves,
                    tabs: &[],
                    panels: &panels(),
                },
                false,
            );
            assert!(matches!(destination, Destination::Dock { edge, .. } if edge == expected));
            assert!(matches!(
                layout.destination(
                    &drag,
                    point,
                    DropSpace {
                        rect: screen(),
                        screen: screen(),
                        leaves: &leaves,
                        tabs: &[],
                        panels: &panels()
                    },
                    true
                ),
                Destination::Float(_)
            ));
        }
    }

    #[test]
    fn floating_windows_fit_screen_changes_and_honor_minimums() {
        let min = vec2(220.0, 180.0);
        let fitted = fit_window(
            Rect::from_min_size(pos2(980.0, 650.0), vec2(50.0, 40.0)),
            min,
            screen(),
        );
        assert_eq!(fitted.size(), min);
        assert!(screen().contains_rect(fitted));
        let small = Rect::from_min_size(Pos2::ZERO, vec2(100.0, 90.0));
        assert_eq!(fit_window(fitted, min, small), small);
    }

    struct Harness {
        ctx: egui::Context,
        layout: DockLayout,
        texts: BTreeMap<u64, String>,
        widgets: BTreeMap<u64, Id>,
        rendered: Vec<u64>,
        keyboard_hits: Vec<u64>,
        time: f64,
        scope: Id,
        rect: Rect,
        viewport: Rect,
        /// Where the main window sits on the desktop, when a test cares.
        desktop: Option<Rect>,
        /// What the window manager reports about a torn-off window.
        window_focused: bool,
        window_closing: bool,
        window_events: Vec<egui::Event>,
        /// Which panels offer a close button.
        closable: Vec<u64>,
        /// Which panels want the person right now.
        attention: Vec<u64>,
        attached: Vec<u64>,
    }
    impl Harness {
        fn new(layout: DockLayout) -> Self {
            Self {
                ctx: egui::Context::default(),
                layout,
                texts: [
                    (1, "first draft".into()),
                    (2, "second draft".into()),
                    (3, "third draft".into()),
                ]
                .into(),
                widgets: BTreeMap::new(),
                rendered: Vec::new(),
                keyboard_hits: Vec::new(),
                time: 0.0,
                scope: Id::NULL,
                rect: Rect::ZERO,
                viewport: screen(),
                desktop: None,
                window_focused: true,
                window_closing: false,
                window_events: Vec::new(),
                closable: Vec::new(),
                attention: Vec::new(),
                attached: Vec::new(),
            }
        }
        fn frame(
            &mut self,
            events: Vec<egui::Event>,
            modifiers: egui::Modifiers,
        ) -> egui::FullOutput {
            self.time += 0.05;
            self.rendered.clear();
            self.keyboard_hits.clear();
            DESKTOP.with(|desktop| {
                let mut desktop = desktop.borrow_mut();
                desktop.windows.clear();
                desktop.focused = self.window_focused;
                desktop.closing = self.window_closing;
                desktop.events = std::mem::take(&mut self.window_events);
            });
            let mut input = egui::RawInput {
                screen_rect: Some(self.viewport),
                time: Some(self.time),
                events,
                modifiers,
                ..Default::default()
            };
            if let Some(desktop) = self.desktop {
                input.viewports.insert(
                    egui::ViewportId::ROOT,
                    egui::ViewportInfo {
                        inner_rect: Some(desktop),
                        outer_rect: Some(desktop),
                        focused: Some(true),
                        ..Default::default()
                    },
                );
            }
            self.ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    self.scope = ui.id().with("test");
                    self.rect = ui.available_rect_before_wrap();
                    let panels: Vec<_> = panels()
                        .into_iter()
                        .map(|mut p| {
                            p.closable = self.closable.contains(&p.id);
                            p.attention = self.attention.contains(&p.id);
                            p.attached = self.attached.contains(&p.id);
                            p
                        })
                        .collect();
                    self.layout.show(ui, "test", &panels, |ui, id| {
                        self.rendered.push(id);
                        if ui.input(|i| i.key_pressed(egui::Key::ArrowUp)) {
                            self.keyboard_hits.push(id);
                        }
                        let widget = ui.make_persistent_id("draft");
                        self.widgets.insert(id, widget);
                        ui.add(
                            egui::TextEdit::multiline(self.texts.get_mut(&id).unwrap()).id(widget),
                        );
                    });
                });
            })
        }
        fn idle(&mut self) -> egui::FullOutput {
            self.frame(vec![], egui::Modifiers::NONE)
        }
        fn pointer(
            &mut self,
            point: Pos2,
            pressed: Option<bool>,
            modifiers: egui::Modifiers,
        ) -> egui::FullOutput {
            let mut events = vec![egui::Event::PointerMoved(point)];
            if let Some(pressed) = pressed {
                events.push(egui::Event::PointerButton {
                    pos: point,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers,
                });
            }
            self.frame(events, modifiers)
        }
    }
    fn caption(output: &egui::FullOutput, text: &str) -> Rect {
        painted(&output.shapes, text).unwrap_or_else(|| panic!("missing caption {text}"))
    }
    /// Every filled circle the last frame painted, as the centre egui gives it.
    fn painted_circles(output: &egui::FullOutput) -> Vec<egui::epaint::CircleShape> {
        fn walk(shape: &egui::Shape, out: &mut Vec<egui::epaint::CircleShape>) {
            match shape {
                egui::Shape::Circle(circle) => out.push(*circle),
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        let mut out = Vec::new();
        output.shapes.iter().for_each(|s| walk(&s.shape, &mut out));
        out
    }
    fn painted(shapes: &[egui::epaint::ClippedShape], text: &str) -> Option<Rect> {
        fn find(shape: &egui::Shape, text: &str) -> Option<Rect> {
            match shape {
                egui::Shape::Text(t) if t.galley.text() == text => {
                    Some(t.galley.rect.translate(t.pos.to_vec2()))
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| find(s, text)),
                _ => None,
            }
        }
        shapes.iter().find_map(|s| find(&s.shape, text))
    }

    /// A stand-in for the window manager. A backend answers egui's request for
    /// an immediate viewport by drawing it into a window of its own; this one
    /// draws it into a recording, so a test can read what a torn-off window
    /// shows and answer for what the user does to it.
    #[derive(Default)]
    struct Desktop {
        events: Vec<egui::Event>,
        focused: bool,
        closing: bool,
        windows: Vec<Window>,
    }
    #[derive(Clone)]
    struct Window {
        builder: egui::ViewportBuilder,
        shapes: Vec<egui::epaint::ClippedShape>,
    }
    thread_local! {
        static DESKTOP: RefCell<Desktop> = RefCell::new(Desktop::default());
    }
    fn with_a_desktop(ctx: &egui::Context) {
        ctx.set_embed_viewports(false);
        egui::Context::set_immediate_viewport_renderer(|ctx, viewport| {
            let egui::ImmediateViewport {
                ids,
                builder,
                mut viewport_ui_cb,
            } = viewport;
            let (events, focused, closing) = DESKTOP.with(|desktop| {
                let desktop = desktop.borrow();
                (desktop.events.clone(), desktop.focused, desktop.closing)
            });
            let info = egui::ViewportInfo {
                parent: Some(ids.parent),
                title: builder.title.clone(),
                focused: Some(focused),
                events: if closing {
                    vec![egui::ViewportEvent::Close]
                } else {
                    Vec::new()
                },
                ..Default::default()
            };
            let size = builder.inner_size.unwrap_or(vec2(400.0, 300.0));
            let input = egui::RawInput {
                viewport_id: ids.this,
                viewports: std::iter::once((ids.this, info)).collect(),
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                focused,
                events,
                ..Default::default()
            };
            let output = ctx.run(input, |ctx| viewport_ui_cb(ctx));
            DESKTOP.with(|desktop| {
                desktop.borrow_mut().windows.push(Window {
                    builder,
                    shapes: output.shapes,
                })
            });
        });
    }
    fn opened() -> Vec<Window> {
        DESKTOP.with(|desktop| desktop.borrow().windows.clone())
    }
    fn click(point: Pos2, pressed: bool) -> Vec<egui::Event> {
        vec![
            egui::Event::PointerMoved(point),
            egui::Event::PointerButton {
                pos: point,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ]
    }
    fn arrow_up() -> egui::Event {
        egui::Event::Key {
            key: egui::Key::ArrowUp,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    #[test]
    fn attached_chat_sections_cannot_be_torn_apart_and_restore_old_windows() {
        let mut h = Harness::new(DockLayout::rows(&[(1, 1.0), (2, 1.0), (3, 1.0)]));
        h.attached = vec![1, 2, 3];
        h.idle();
        let output = h.idle();
        assert!(painted(&output.shapes, "⇱").is_none());
        let at = caption(&output, "Alpha").center();
        h.pointer(at, Some(true), egui::Modifiers::ALT);
        h.pointer(at + vec2(150.0, 120.0), None, egui::Modifiers::ALT);
        h.pointer(at + vec2(150.0, 120.0), Some(false), egui::Modifiers::ALT);
        assert!(h.layout.floating.is_empty());
        assert!(h.layout.drag.is_none());
        // A previously detached section rejoins its chat on the next frame.
        h.layout
            .float(2, Rect::from_min_size(pos2(30.0, 50.0), vec2(380.0, 280.0)));
        h.idle();
        assert!(h.layout.floating.is_empty());
        assert_eq!(h.rendered, [1, 2, 3]);
        let mut leaves = Vec::new();
        h.layout
            .root
            .as_ref()
            .unwrap()
            .leaves(h.rect, &panels(), &mut leaves);
        let before = leaves[0].rect.height();
        let divider = pos2(h.rect.center().x, leaves[0].rect.bottom() + GAP * 0.5);
        h.pointer(divider, Some(true), egui::Modifiers::NONE);
        h.pointer(divider + vec2(0.0, 35.0), None, egui::Modifiers::NONE);
        h.pointer(
            divider + vec2(0.0, 35.0),
            Some(false),
            egui::Modifiers::NONE,
        );
        leaves.clear();
        h.layout
            .root
            .as_ref()
            .unwrap()
            .leaves(h.rect, &panels(), &mut leaves);
        assert!(
            leaves[0].rect.height() > before + 20.0,
            "attached sections still resize"
        );
    }

    #[test]
    fn a_detached_chat_carries_transcript_and_composer_in_one_native_window() {
        let ctx = egui::Context::default();
        with_a_desktop(&ctx);
        let mut outer = DockLayout::columns(&[(1, 1.0)]);
        let panels = [Panel::new(1, "Abraxas", [400.0, 500.0])];
        let mut draft = "DRAFT_STAYS_WITH_TRANSCRIPT".to_string();
        let mut widget = None;
        let mut frame = |outer: &mut DockLayout, closing: bool| {
            DESKTOP.with(|desktop| {
                *desktop.borrow_mut() = Desktop {
                    focused: true,
                    closing,
                    ..Default::default()
                };
            });
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen()),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        outer.show(ui, "chat-window", &panels, |ui, _| {
                            DockLayout::stored(
                                ui,
                                "chat-sections",
                                || DockLayout::rows(&[(0, 3.0), (1, 1.0)]),
                                &[
                                    Panel::new(0, "Conversation", [200.0, 120.0]).attached(),
                                    Panel::new(1, "Message", [200.0, 120.0]).attached(),
                                ],
                                None,
                                |ui, id| {
                                    if id == 0 {
                                        ui.label("TRANSCRIPT_STAYS_WITH_DRAFT");
                                    } else {
                                        widget = Some(
                                            ui.add(
                                                egui::TextEdit::multiline(&mut draft)
                                                    .id_salt("draft"),
                                            )
                                            .id,
                                        );
                                    }
                                },
                            );
                        });
                    });
                },
            );
            (output, widget.unwrap())
        };
        let (_, before) = frame(&mut outer, false);
        let mut state = egui::TextEdit::load_state(&ctx, before).unwrap();
        let caret = Some(egui::text::CCursorRange::one(egui::text::CCursor::new(7)));
        state.cursor.set_char_range(caret);
        state.store(&ctx, before);
        outer.float(1, Rect::from_min_size(pos2(20.0, 40.0), vec2(550.0, 680.0)));
        let (main, after) = frame(&mut outer, false);
        let windows = opened();
        assert_eq!(windows.len(), 1, "the whole chat opens in one window");
        assert_eq!(windows[0].builder.title.as_deref(), Some("Abraxas"));
        for text in ["TRANSCRIPT_STAYS_WITH_DRAFT", "DRAFT_STAYS_WITH_TRANSCRIPT"] {
            assert!(
                painted(&windows[0].shapes, text).is_some(),
                "{text} must travel with the chat"
            );
            assert!(
                painted(&main.shapes, text).is_none(),
                "{text} must not be left behind"
            );
        }
        assert_eq!(before, after);
        assert_eq!(
            egui::TextEdit::load_state(&ctx, after)
                .unwrap()
                .cursor
                .char_range(),
            caret
        );
        frame(&mut outer, true);
        let (returned, id) = frame(&mut outer, false);
        assert!(outer.floating.is_empty());
        assert_eq!(before, id);
        assert!(painted(&returned.shapes, "TRANSCRIPT_STAYS_WITH_DRAFT").is_some());
        assert!(painted(&returned.shapes, "DRAFT_STAYS_WITH_TRANSCRIPT").is_some());
    }

    #[test]
    fn a_panel_taken_out_of_the_dock_opens_a_window_of_the_operating_system() {
        let mut h = Harness::new(DockLayout::default());
        with_a_desktop(&h.ctx);
        h.layout.sync(&panels(), Some(1));
        h.desktop = Some(Rect::from_min_size(pos2(300.0, 120.0), screen().size()));
        h.idle();
        let placement = Rect::from_min_size(pos2(60.0, 40.0), vec2(420.0, 360.0));
        h.layout.float(1, placement);
        let main = h.idle();
        let windows = opened();
        assert_eq!(windows.len(), 1, "one panel out, one window");
        assert_eq!(windows[0].builder.title.as_deref(), Some("Alpha"));
        assert_eq!(
            windows[0].builder.position,
            Some(pos2(360.0, 160.0)),
            "the window opens on the desktop where the panel was dropped in the app"
        );
        assert_eq!(windows[0].builder.inner_size, Some(placement.size()));
        assert_eq!(windows[0].builder.min_inner_size, Some(panels()[0].min));
        assert_eq!(
            h.rendered.iter().filter(|id| **id == 1).count(),
            1,
            "the panel is drawn once, and drawn in its own window"
        );
        assert!(
            painted(&windows[0].shapes, "Alpha").is_some(),
            "the window shows the panel it carries"
        );
        assert!(
            painted(&main.shapes, "↙").is_none(),
            "no imitation window is left behind in the main one"
        );
    }

    #[test]
    fn closing_the_window_returns_its_panel_to_the_dock() {
        let mut h = Harness::new(DockLayout::default());
        with_a_desktop(&h.ctx);
        h.layout.sync(&panels(), Some(1));
        h.idle();
        h.layout
            .float(1, Rect::from_min_size(pos2(60.0, 40.0), vec2(420.0, 360.0)));
        h.idle();
        assert_eq!(opened().len(), 1);
        h.window_closing = true;
        h.idle();
        assert!(h.layout.floating.is_empty(), "a panel is never thrown away");
        h.window_closing = false;
        h.idle();
        assert!(opened().is_empty(), "and its window is gone");
        assert!(leaves(&h.layout, h.rect)
            .iter()
            .any(|leaf| leaf.ids.contains(&1)));
        assert_unique(&h.layout, &[1, 2, 3]);
    }

    #[test]
    fn the_window_button_returns_its_panel_to_the_dock() {
        let mut h = Harness::new(DockLayout::default());
        with_a_desktop(&h.ctx);
        h.layout.sync(&panels(), Some(1));
        h.idle();
        h.layout
            .float(1, Rect::from_min_size(pos2(60.0, 40.0), vec2(420.0, 360.0)));
        h.idle();
        h.idle();
        let button = painted(&opened()[0].shapes, "↙")
            .expect("the window offers the panel a way back")
            .center();
        h.window_events = click(button, true);
        h.idle();
        h.window_events = click(button, false);
        h.idle();
        assert!(h.layout.floating.is_empty());
        assert_eq!(
            h.rendered.iter().filter(|id| **id == 1).count(),
            1,
            "the returning panel is drawn once, in the main window"
        );
        assert_unique(&h.layout, &[1, 2, 3]);
    }

    #[test]
    fn the_keyboard_reaches_a_window_only_while_the_desktop_gives_it_the_focus() {
        let mut h = Harness::new(DockLayout::default());
        with_a_desktop(&h.ctx);
        h.layout.sync(&panels(), Some(1));
        h.idle();
        h.layout
            .float(1, Rect::from_min_size(pos2(60.0, 40.0), vec2(420.0, 360.0)));
        h.idle();
        h.window_focused = false;
        h.window_events = vec![arrow_up()];
        h.idle();
        assert!(
            h.keyboard_hits.is_empty(),
            "an unfocused window is not typed into"
        );
        h.window_focused = true;
        h.window_events = vec![arrow_up()];
        h.idle();
        assert_eq!(
            h.keyboard_hits,
            [1],
            "and the focused one is, whatever the main window last focused"
        );
    }

    #[test]
    fn a_window_keeps_its_place_when_the_main_window_moves() {
        let mut h = Harness::new(DockLayout::default());
        with_a_desktop(&h.ctx);
        h.layout.sync(&panels(), Some(1));
        h.desktop = Some(Rect::from_min_size(pos2(300.0, 120.0), screen().size()));
        h.idle();
        h.layout
            .float(1, Rect::from_min_size(pos2(60.0, 40.0), vec2(420.0, 360.0)));
        h.idle();
        let placed = opened()[0].builder.position;
        h.desktop = Some(Rect::from_min_size(pos2(700.0, 400.0), screen().size()));
        h.idle();
        assert_eq!(
            opened()[0].builder.position,
            placed,
            "the desk the window sits on is the desktop, not the main window"
        );
    }

    #[test]
    fn pointer_split_resize_is_bounded_and_double_click_balances() {
        let mut h = Harness::new(DockLayout::columns(&[(1, 1.0), (2, 1.0)]));
        h.idle();
        h.idle();
        let divider_id = h.scope.with("divider");
        h.idle();
        let divider = h.ctx.read_response(divider_id).unwrap().rect.center();
        h.pointer(divider, Some(true), egui::Modifiers::NONE);
        h.pointer(pos2(100.0, divider.y), None, egui::Modifiers::NONE);
        h.pointer(pos2(100.0, divider.y), Some(false), egui::Modifiers::NONE);
        let items = leaves(&h.layout, h.rect);
        assert!((items[0].rect.width() - panels()[0].min.x).abs() < 1.0);
        h.idle();
        let divider = h.ctx.read_response(divider_id).unwrap().rect.center();
        h.pointer(divider, Some(true), egui::Modifiers::NONE);
        h.pointer(divider, Some(false), egui::Modifiers::NONE);
        h.pointer(divider, Some(true), egui::Modifiers::NONE);
        h.pointer(divider, Some(false), egui::Modifiers::NONE);
        let items = leaves(&h.layout, h.rect);
        // The third panel shares Beta's group, so both columns have ample space.
        assert!(
            (items[0].rect.width() - items[1].rect.width()).abs() < 2.0,
            "{items:?}"
        );
    }

    #[test]
    fn pointer_tab_detach_preview_move_and_dock_preserve_widget_memory() {
        let mut h = Harness::new(DockLayout::default());
        h.layout.sync(&panels(), Some(1));
        h.idle();
        let output = h.idle();
        let source = caption(&output, "Alpha").center();
        let original_widget = h.widgets[&1];
        let mut state = egui::text_edit::TextEditState::default();
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(
                egui::text::CCursor::new(4),
            )));
        state.store(&h.ctx, original_widget);
        h.pointer(source, Some(true), egui::Modifiers::ALT);
        let destination = pos2(440.0, 200.0);
        let preview = h.pointer(destination, None, egui::Modifiers::ALT);
        assert!(h.layout.drag.is_some());
        assert!(
            h.layout.floating.is_empty(),
            "a preview must not move content before release"
        );
        let drag = h.layout.drag.as_ref().unwrap();
        let expected = fit_window(
            Rect::from_min_size(destination - drag.offset, drag.size),
            panels()[0].min,
            screen(),
        );
        assert!(preview.shapes.iter().any(|shape| matches!(&shape.shape, egui::Shape::Rect(r) if r.rect == expected && r.stroke.width == 2.0)), "the live floating preview uses the actual drop bounds");
        h.pointer(destination, Some(false), egui::Modifiers::ALT);
        h.idle();
        h.idle();
        assert_eq!(h.layout.floating.len(), 1);
        assert_eq!(h.widgets[&1], original_widget);
        assert_eq!(h.texts[&1], "first draft");
        let state = egui::text_edit::TextEditState::load(&h.ctx, original_widget).unwrap();
        assert_eq!(state.cursor.char_range().unwrap().primary.index, 4);
        assert_eq!(h.rendered.iter().filter(|id| **id == 1).count(), 1);
        let window = h.layout.floating[0].rect;
        let title = pos2(window.left() + 70.0, window.top() + 14.0);
        h.pointer(title, Some(true), egui::Modifiers::NONE);
        h.pointer(pos2(20.0, 340.0), None, egui::Modifiers::NONE);
        assert!(h.layout.drag.is_some());
        h.pointer(pos2(20.0, 340.0), Some(false), egui::Modifiers::NONE);
        h.idle();
        assert!(h.layout.floating.is_empty());
        assert_eq!(leaves(&h.layout, h.rect).len(), 2);
        assert_eq!(h.widgets[&1], original_widget);
        assert_unique(&h.layout, &[1, 2, 3]);
    }

    #[test]
    fn floating_resize_uses_all_edges_and_escape_restores_a_move() {
        let mut h = Harness::new(DockLayout::default());
        h.idle();
        h.layout.float(
            1,
            Rect::from_min_size(pos2(120.0, 100.0), vec2(400.0, 300.0)),
        );
        h.idle();
        h.idle();
        let start = h.layout.floating[0].rect;
        let handle = start.right_bottom();
        h.pointer(handle, Some(true), egui::Modifiers::NONE);
        h.pointer(handle + vec2(90.0, 70.0), None, egui::Modifiers::NONE);
        h.pointer(
            handle + vec2(90.0, 70.0),
            Some(false),
            egui::Modifiers::NONE,
        );
        h.idle();
        let resized = h.layout.floating[0].rect;
        assert!(resized.width() > start.width() + 60.0);
        assert!(resized.height() > start.height() + 40.0);
        let title = resized.min + vec2(80.0, 14.0);
        h.pointer(title, Some(true), egui::Modifiers::ALT);
        h.pointer(title + vec2(130.0, 60.0), None, egui::Modifiers::ALT);
        h.idle();
        assert_ne!(h.layout.floating[0].rect.min, resized.min);
        h.frame(
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            egui::Modifiers::NONE,
        );
        assert_eq!(h.layout.floating[0].rect, resized);
        assert!(h.layout.drag.is_none());
    }
    #[test]
    fn every_floating_edge_and_corner_can_be_resized_with_the_pointer() {
        for (x, y) in [
            (-1, 0),
            (1, 0),
            (0, -1),
            (0, 1),
            (-1, -1),
            (1, -1),
            (-1, 1),
            (1, 1),
        ] {
            let mut h = Harness::new(DockLayout::default());
            h.idle();
            let initial = Rect::from_min_size(pos2(260.0, 200.0), vec2(360.0, 280.0));
            h.layout.float(1, initial);
            h.idle();
            h.idle();
            let handle = pos2(
                if x < 0 {
                    initial.left()
                } else if x > 0 {
                    initial.right()
                } else {
                    initial.center().x
                },
                if y < 0 {
                    initial.top()
                } else if y > 0 {
                    initial.bottom()
                } else {
                    initial.center().y
                },
            );
            let destination = handle + vec2(x as f32 * 45.0, y as f32 * 40.0);
            h.pointer(handle, Some(true), egui::Modifiers::NONE);
            h.pointer(destination, None, egui::Modifiers::NONE);
            h.pointer(destination, Some(false), egui::Modifiers::NONE);
            let resized = h.layout.floating[0].rect;
            assert!(
                (resized.width() - initial.width() - if x == 0 { 0.0 } else { 45.0 }).abs() < 1.0,
                "handle {x}, {y}: {resized:?}"
            );
            assert!(
                (resized.height() - initial.height() - if y == 0 { 0.0 } else { 40.0 }).abs() < 1.0,
                "handle {x}, {y}: {resized:?}"
            );
        }
    }
    #[test]
    fn float_and_return_buttons_render_content_once_and_keep_the_same_ids() {
        let mut h = Harness::new(DockLayout::default());
        h.layout.sync(&panels(), Some(1));
        h.idle();
        let output = h.idle();
        let button = caption(&output, "⇱").center();
        h.pointer(button, Some(true), egui::Modifiers::NONE);
        h.pointer(button, Some(false), egui::Modifiers::NONE);
        assert_eq!(h.rendered.iter().filter(|id| **id == 1).count(), 1);
        assert_eq!(h.layout.floating.len(), 1);
        h.idle();
        let output = h.idle();
        let button = caption(&output, "↙").center();
        h.pointer(button, Some(true), egui::Modifiers::NONE);
        h.pointer(button, Some(false), egui::Modifiers::NONE);
        assert_eq!(h.rendered.iter().filter(|id| **id == 1).count(), 1);
        assert!(h.layout.floating.is_empty());
        assert_unique(&h.layout, &[1, 2, 3]);
    }

    #[test]
    fn a_floating_tab_can_return_onto_its_own_application_tab() {
        let mut layout = DockLayout::default();
        layout.sync(&panels(), Some(1));
        layout.float(1, screen());
        layout.place(1, dock(1, Edge::Center));
        assert!(layout.floating.is_empty());
        assert_unique(&layout, &[1, 2, 3]);
    }
    #[test]
    fn closing_a_floating_window_returns_the_panel_where_it_was_docked() {
        let window = Rect::from_min_size(pos2(90.0, 70.0), vec2(400.0, 300.0));
        let mut layout = DockLayout::columns(&[(1, 2.0), (2, 1.0), (3, 1.0)]);
        layout.sync(&panels(), Some(1));
        layout.place(3, dock(2, Edge::Bottom));
        let before = layout.root.clone().unwrap();

        // Nothing else moved: the arrangement comes back exactly.
        layout.float(2, window);
        layout.float(2, window.translate(vec2(40.0, 40.0)));
        layout.return_home(2);
        assert!(layout.floating.is_empty());
        assert!(layout.root.as_ref().unwrap().same_shape(&before));
        let rects = |layout: &DockLayout| {
            leaves(layout, screen())
                .into_iter()
                .map(|l| (l.ids, l.rect))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            rects(&layout),
            rects(&DockLayout {
                root: Some(before.clone()),
                ..DockLayout::default()
            }),
            "ratios too"
        );

        // A tab returns to its slot in its group, not to the end of it.
        layout.place(3, dock(2, Edge::Center));
        layout.place(
            1,
            Destination::Dock {
                anchor: Some(2),
                edge: Edge::Center,
                before: true,
            },
        );
        assert_eq!(layout.panel_order(), [1, 2, 3]);
        layout.float(2, window);
        layout.return_home(2);
        assert_eq!(layout.panel_order(), [1, 2, 3]);

        // A tab that comes back under a new id finds the same place.
        let home = layout.home_of(2).unwrap();
        layout.root = layout.root.take().and_then(|root| root.retain(&|x| x != 2));
        layout.dock_home(9, &home);
        assert_eq!(layout.panel_order(), [1, 9, 3]);

        // The rest was rearranged while it floated: it returns beside the
        // neighbour it left, on the same side.
        let mut layout = DockLayout::columns(&[(1, 1.0), (2, 1.0), (3, 1.0)]);
        layout.sync(&panels(), Some(1));
        layout.float(1, window);
        layout.place(3, dock(2, Edge::Center));
        layout.return_home(1);
        assert!(layout.floating.is_empty());
        let docked = leaves(&layout, screen());
        assert_eq!(docked.len(), 2);
        assert_eq!(docked[0].ids, [1]);
        assert_eq!(docked[1].ids, [2, 3]);
    }

    #[test]
    fn global_keyboard_handlers_run_only_in_the_focused_docked_or_floating_panel() {
        let mut h = Harness::new(DockLayout::columns(&[(1, 1.0), (2, 1.0)]));
        h.layout.sync(&panels(), Some(1));
        h.layout.root.as_mut().unwrap().select(2);
        h.idle();
        h.idle();
        let key = || egui::Event::Key {
            key: egui::Key::ArrowUp,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        h.frame(vec![key()], egui::Modifiers::NONE);
        assert_eq!(h.keyboard_hits, [1]);
        let target = leaves(&h.layout, h.rect)[1].rect.center_bottom() - vec2(20.0, 20.0);
        h.pointer(target, Some(true), egui::Modifiers::NONE);
        h.pointer(target, Some(false), egui::Modifiers::NONE);
        h.frame(vec![key()], egui::Modifiers::NONE);
        assert_eq!(h.keyboard_hits, [2]);
        h.layout.float(
            1,
            Rect::from_min_size(pos2(120.0, 120.0), vec2(400.0, 320.0)),
        );
        h.idle();
        h.idle();
        let target = h.layout.floating[0].rect.center_bottom() - vec2(20.0, 20.0);
        h.pointer(target, Some(true), egui::Modifiers::NONE);
        h.pointer(target, Some(false), egui::Modifiers::NONE);
        h.frame(vec![key()], egui::Modifiers::NONE);
        assert_eq!(h.keyboard_hits, [1]);
    }
    #[test]
    fn releasing_alt_after_the_mouse_in_one_frame_keeps_the_previewed_float() {
        let mut h = Harness::new(DockLayout::default());
        h.layout.sync(&panels(), Some(1));
        h.idle();
        let output = h.idle();
        let source = caption(&output, "Alpha").center();
        let destination = pos2(420.0, 230.0);
        h.pointer(source, Some(true), egui::Modifiers::ALT);
        h.pointer(destination, None, egui::Modifiers::ALT);
        h.frame(
            vec![egui::Event::PointerButton {
                pos: destination,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::ALT,
            }],
            egui::Modifiers::NONE,
        );
        assert_eq!(h.layout.floating.len(), 1);
        assert_unique(&h.layout, &[1, 2, 3]);
    }
    #[test]
    fn a_nested_floating_panel_routes_keyboard_focus_back_to_its_document() {
        let ctx = egui::Context::default();
        let mut outer = DockLayout::columns(&[(1, 1.0), (2, 1.0)]);
        let mut inner = DockLayout::default();
        let outer_panels = panels()[..2].to_vec();
        let inner_panels = [Panel::new(10, "Nested", [180.0, 120.0])];
        outer.sync(&outer_panels, Some(1));
        inner.sync(&inner_panels, Some(10));
        inner.float(
            10,
            Rect::from_min_size(pos2(30.0, 150.0), vec2(300.0, 260.0)),
        );
        let mut hits = Vec::new();
        let mut frame = |outer: &mut DockLayout, events: Vec<egui::Event>| {
            hits.clear();
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen()),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        outer.show(ui, "outer", &outer_panels, |ui, id| {
                            if id == 1 {
                                if ui.input(|i| i.key_pressed(egui::Key::ArrowUp)) {
                                    hits.push(1);
                                }
                            } else {
                                inner.show(ui, "inner", &inner_panels, |ui, id| {
                                    if ui.input(|i| i.key_pressed(egui::Key::ArrowUp)) {
                                        hits.push(id);
                                    }
                                });
                            }
                        });
                    });
                },
            );
            hits.clone()
        };
        frame(&mut outer, vec![]);
        frame(&mut outer, vec![]);
        let pos = pos2(100.0, 320.0);
        for pressed in [true, false] {
            frame(
                &mut outer,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert_eq!(outer.keyboard_panel, Some(2));
        let hits = frame(
            &mut outer,
            vec![egui::Event::Key {
                key: egui::Key::ArrowUp,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(hits, [10]);
    }
    #[test]
    fn a_tab_that_wants_the_person_wears_a_dot_and_shows_it_only_while_unread() {
        let mut h = Harness::new(DockLayout::default());
        h.attention = vec![1];
        h.layout.sync(&panels(), Some(2));
        h.idle();
        let output = h.idle();
        let alpha = caption(&output, "Alpha");
        let beta = caption(&output, "Beta");
        assert!(
            painted_circles(&output).iter().any(|c| {
                c.center.x > alpha.left()
                    && c.center.x < beta.left()
                    && (c.center.y - alpha.center().y).abs() < BAR / 2.0
            }),
            "the inactive tab with attention carries the dot after its name"
        );
        // Selecting the tab answers it: the dot goes for good, not just while
        // the pointer happens to be over the strip.
        h.layout.root.as_mut().unwrap().select(1);
        let output = h.idle();
        let alpha = caption(&output, "Alpha");
        assert!(
            !painted_circles(&output)
                .iter()
                .any(|c| (c.center.x - alpha.center().x).abs() < 30.0),
            "a tab being read does not wear the dot"
        );
    }

    #[test]
    fn a_focused_splitter_keeps_the_user_ratio_across_viewport_constraints() {
        let mut h = Harness::new(DockLayout::columns(&[(1, 1.0), (2, 3.0)]));
        h.idle();
        h.idle();
        h.ctx
            .memory_mut(|memory| memory.request_focus(h.scope.with("divider")));
        h.viewport = Rect::from_min_size(Pos2::ZERO, vec2(240.0, 700.0));
        h.idle();
        h.viewport = screen();
        h.idle();
        let Some(Node::Split { ratio, .. }) = h.layout.root else {
            panic!("split vanished");
        };
        assert_eq!(
            ratio, 0.25,
            "automatic fitting must not rewrite the stored user ratio"
        );
    }

    #[test]
    fn rapid_border_resize_ignores_pointer_travel_before_the_press() {
        let mut h = Harness::new(DockLayout::default());
        h.idle();
        let initial = Rect::from_min_size(pos2(200.0, 150.0), vec2(400.0, 320.0));
        h.layout.float(1, initial);
        h.idle();
        h.idle();
        h.pointer(pos2(20.0, 20.0), None, egui::Modifiers::NONE);
        let handle = initial.right_center();
        h.pointer(handle, Some(true), egui::Modifiers::NONE);
        assert_eq!(
            h.layout.floating[0].rect, initial,
            "pressing a border must not jump the window"
        );
        h.pointer(handle + vec2(20.0, 0.0), None, egui::Modifiers::NONE);
        h.pointer(handle + vec2(20.0, 0.0), Some(false), egui::Modifiers::NONE);
        assert_eq!(h.layout.floating[0].rect.width(), 420.0);
        assert_eq!(h.layout.floating[0].rect.min, initial.min);
    }

    fn press(h: &mut Harness, point: Pos2) {
        h.pointer(point, Some(true), egui::Modifiers::NONE);
        h.pointer(point, Some(false), egui::Modifiers::NONE);
    }

    #[test]
    fn a_docked_tab_offers_close_only_when_its_owner_allows_it() {
        let mut h = Harness::new(DockLayout::default());
        h.layout.sync(&panels(), Some(1));
        h.idle();
        assert!(
            painted(&h.idle().shapes, "×").is_none(),
            "sections are not closable"
        );
        h.closable = vec![2];
        h.idle();
        let output = h.idle();
        // A tab that is neither chosen nor under the hand keeps its close
        // mark out of the way; reaching for it brings the mark.
        assert!(
            painted(&output.shapes, "×").is_none(),
            "a quiet tab shows no close mark"
        );
        let beta = caption(&output, "Beta");
        h.pointer(beta.center(), None, egui::Modifiers::NONE);
        let output = h.pointer(beta.center(), None, egui::Modifiers::NONE);
        let close = caption(&output, "×");
        h.pointer(close.center(), None, egui::Modifiers::NONE);
        assert!(
            close.left() >= beta.right() && (close.center().y - beta.center().y).abs() < 4.0,
            "the close button sits right after the tab name"
        );
        press(&mut h, close.center());
        assert_eq!(h.layout.take_closed(), Some(2));
        assert_eq!(h.layout.take_closed(), None, "a close is reported once");
        assert_unique(&h.layout, &[1, 2, 3]);
    }

    #[test]
    fn a_floating_window_offers_close_beside_its_title() {
        let mut h = Harness::new(DockLayout::default());
        h.closable = vec![1];
        h.layout.sync(&panels(), Some(1));
        h.idle();
        h.layout
            .float(1, Rect::from_min_size(pos2(60.0, 40.0), vec2(420.0, 360.0)));
        h.idle();
        let output = h.idle();
        let close = painted(&output.shapes, "×").expect("the window title bar offers close");
        assert!(close.top() < 40.0 + BAR, "in the title bar");
        assert!(close.right() <= caption(&output, "↙").left());
        press(&mut h, close.center());
        assert_eq!(h.layout.take_closed(), Some(1));
    }

    #[test]
    fn a_window_of_the_operating_system_offers_close() {
        let mut h = Harness::new(DockLayout::default());
        with_a_desktop(&h.ctx);
        h.closable = vec![1];
        h.layout.sync(&panels(), Some(1));
        h.idle();
        h.layout
            .float(1, Rect::from_min_size(pos2(60.0, 40.0), vec2(420.0, 360.0)));
        h.idle();
        h.idle();
        let close = painted(&opened()[0].shapes, "×")
            .expect("the native window bar offers close")
            .center();
        h.window_events = click(close, true);
        h.idle();
        h.window_events = click(close, false);
        h.idle();
        assert_eq!(h.layout.take_closed(), Some(1));
    }

    #[test]
    fn a_tab_dragged_past_the_main_window_opens_where_it_was_dropped() {
        let mut h = Harness::new(DockLayout::default());
        with_a_desktop(&h.ctx);
        h.layout.sync(&panels(), Some(1));
        h.idle();
        let output = h.idle();
        let tab = caption(&output, "Alpha").center();
        h.pointer(tab, Some(true), egui::Modifiers::NONE);
        for step in 1..=6 {
            h.pointer(
                tab + vec2(20.0 * step as f32, 10.0 * step as f32),
                None,
                egui::Modifiers::NONE,
            );
        }
        let outside = pos2(1400.0, 900.0);
        h.pointer(outside, None, egui::Modifiers::NONE);
        h.pointer(outside, Some(false), egui::Modifiers::NONE);
        let window = h
            .layout
            .floating
            .iter()
            .find(|f| f.id == 1)
            .expect("floated");
        assert!(
            window.rect.min.x > screen().right() && window.rect.min.y > screen().bottom() - BAR,
            "an operating-system window is not squeezed back inside the main one: {:?}",
            window.rect
        );
    }
}
