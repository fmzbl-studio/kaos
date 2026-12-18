//! The rack: the whole Multiverse as modules on the Map's patch canvas.
//!
//! The expanded Map is one instrument. The hierarchy is its oscillator bank
//! (every universe, God and agent a module) and the rest of the place sits
//! beside it as modules of the same canvas: Abraxas to ask, the Chain to walk,
//! and every inspector instrument. Output and Controls take an input jack, so
//! a patch cable from any God or agent gives that module a source of its own,
//! and several scopes can watch several agents at once. An unpatched module
//! follows the selection. Every module moves, resizes and closes, and the
//! arrangement is saved with the Map's layouts.
//!
//! The canvas owns only geometry and sources; what a module shows is the
//! Studio's existing panel, drawn by the Studio into the frame the canvas
//! hands back, scaled with the canvas so zooming zooms the whole instrument.

use eframe::egui::{vec2, Pos2, Rect, Vec2};
use kaos_universe::simulation::Key;

use super::tree::Spot;
use super::Inspector;

/// Below this zoom a module's panel would be unreadable, so the canvas draws
/// the module's face and the Studio draws nothing into it.
pub(crate) const PLAYABLE: f32 = 0.3;
/// The band across the top of a module: its name, its source, its jack.
pub(crate) const TITLE: f32 = 28.0;
pub(crate) const SMALLEST: Vec2 = vec2(240.0, 150.0);
pub(crate) const LARGEST: Vec2 = vec2(4000.0, 4000.0);

/// What a rack module is.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Kind {
    Abraxas,
    Chain,
    Output,
    Controls,
    Activity,
    Laws,
    Memory,
    Rituals,
    Genesis,
    Imaginary,
    Matrix,
}

impl Kind {
    pub(crate) const ALL: [Self; 11] = [
        Self::Abraxas,
        Self::Chain,
        Self::Output,
        Self::Controls,
        Self::Activity,
        Self::Laws,
        Self::Memory,
        Self::Rituals,
        Self::Genesis,
        Self::Imaginary,
        Self::Matrix,
    ];

    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Abraxas => "Abraxas",
            Self::Chain => "Chain",
            Self::Output => "Output",
            Self::Controls => "Controls",
            Self::Activity => "Activity",
            Self::Laws => "Laws",
            Self::Memory => "Memory",
            Self::Rituals => "Rituals",
            Self::Genesis => "Genesis",
            Self::Imaginary => "Imaginary",
            Self::Matrix => "Matrix",
        }
    }

    pub(crate) fn hint(self) -> &'static str {
        match self {
            Self::Abraxas => "Ask Abraxas; its answers and staged rites",
            Self::Chain => "Walk the chain: multiverse, universe, God, agent",
            Self::Output => "A scope: one God or agent's conversation and live output",
            Self::Controls => "Details and controls of one item",
            Self::Activity => "Rites cast from here and the chronicle of the focused universe",
            Self::Laws => "Laws in force in the focused universe",
            Self::Memory => "What the focused universe remembers",
            Self::Rituals => "Rituals of the focused universe",
            Self::Genesis => "How the focused universe grows",
            Self::Imaginary => "Ideas the focused universe holds without casting them",
            Self::Matrix => "The whole Pleroma as its Rebis program",
        }
    }

    pub(crate) fn saved(self) -> &'static str {
        match self {
            Self::Abraxas => "abraxas",
            Self::Chain => "chain",
            Self::Output => "output",
            Self::Controls => "controls",
            Self::Activity => "activity",
            Self::Laws => "laws",
            Self::Memory => "memory",
            Self::Rituals => "rituals",
            Self::Genesis => "genesis",
            Self::Imaginary => "imaginary",
            Self::Matrix => "matrix",
        }
    }

    pub(crate) fn restored(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.saved() == text)
    }

    /// Scopes and control panels can be patched to a source and there can be
    /// any number of them. The rest hold one draft or one view of the place,
    /// so the rack holds one of each.
    pub(crate) fn patchable(self) -> bool {
        matches!(self, Self::Output | Self::Controls)
    }

    /// Whether a cable from this item can feed this module.
    pub(crate) fn accepts(self, spot: &Spot) -> bool {
        match self {
            Self::Output => matches!(spot.key, Some(Key::God(_) | Key::Being(..))),
            Self::Controls => spot.key.is_some(),
            _ => false,
        }
    }

    /// The inspector instrument this module plays, if it is one.
    pub(crate) fn inspector(self) -> Option<Inspector> {
        Some(match self {
            Self::Output => Inspector::Output,
            Self::Controls => Inspector::Detail,
            Self::Activity => Inspector::Activity,
            Self::Laws => Inspector::Laws,
            Self::Memory => Inspector::Memory,
            Self::Rituals => Inspector::Rituals,
            Self::Genesis => Inspector::Genesis,
            Self::Imaginary => Inspector::Imaginary,
            Self::Matrix => Inspector::Matrix,
            Self::Abraxas | Self::Chain => return None,
        })
    }

    pub(crate) fn size(self) -> Vec2 {
        match self {
            Self::Abraxas => vec2(460.0, 640.0),
            Self::Chain => vec2(460.0, 420.0),
            Self::Output | Self::Controls => vec2(520.0, 420.0),
            Self::Matrix => vec2(560.0, 420.0),
            _ => vec2(400.0, 380.0),
        }
    }
}

/// One module in the rack, in canvas coordinates.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Module {
    pub(crate) id: u64,
    pub(crate) kind: Kind,
    pub(crate) at: Pos2,
    pub(crate) size: Vec2,
    /// What feeds it. None follows the selection.
    pub(crate) source: Option<Spot>,
}

impl Module {
    pub(crate) fn rect(&self) -> Rect {
        Rect::from_min_size(self.at, self.size)
    }
}

/// Where a module's panel is on screen this frame, for the Studio to play it.
#[derive(Clone, Debug)]
pub(crate) struct Frame {
    pub(crate) id: u64,
    pub(crate) kind: Kind,
    pub(crate) source: Option<Spot>,
    /// The panel's whole rect on screen, scaled with the canvas.
    pub(crate) body: Rect,
    /// The part of it inside the canvas.
    pub(crate) clip: Rect,
    pub(crate) zoom: f32,
}

/// The full rack around a hierarchy that covers `extent`: Abraxas and the
/// Chain on its left, two follow scopes on its right, the instruments of the
/// focused universe in a row beneath. Ids start at `next`.
pub(crate) fn full(extent: Rect, next: u64) -> Vec<Module> {
    let extent = if extent.is_positive() {
        extent
    } else {
        Rect::from_min_size(Pos2::ZERO, vec2(244.0, 96.0))
    };
    const GAP: f32 = 60.0;
    let left = extent.left() - GAP - Kind::Abraxas.size().x;
    let right = extent.right() + GAP;
    let mut modules = vec![
        (Kind::Abraxas, Pos2::new(left, extent.top())),
        (
            Kind::Chain,
            Pos2::new(left, extent.top() + Kind::Abraxas.size().y + 24.0),
        ),
        (Kind::Output, Pos2::new(right, extent.top())),
        (
            Kind::Controls,
            Pos2::new(right, extent.top() + Kind::Output.size().y + 24.0),
        ),
    ];
    let column = Kind::Abraxas.size().y + 24.0 + Kind::Chain.size().y;
    let y = extent.bottom().max(extent.top() + column) + GAP;
    let mut x = left;
    for kind in [
        Kind::Activity,
        Kind::Laws,
        Kind::Memory,
        Kind::Rituals,
        Kind::Imaginary,
        Kind::Genesis,
        Kind::Matrix,
    ] {
        modules.push((kind, Pos2::new(x, y)));
        x += kind.size().x + 24.0;
    }
    modules
        .into_iter()
        .enumerate()
        .map(|(i, (kind, at))| Module {
            id: next + i as u64,
            kind,
            at,
            size: kind.size(),
            source: None,
        })
        .collect()
}
