//! Controls that do something.
//!
//! A drawn knob you cannot turn is worse than no knob: it says a setting
//! is here and then refuses to be one, and the person learns not to trust
//! the picture. So every control drawn on a face has a hit area over it,
//! and every one of them moves a value that changes the program and the
//! price.
//!
//! The hit areas are declared here rather than inside the drawing, because
//! the drawing is a pure function of state and this is not — keeping them
//! apart is what lets a face be tested by looking at it and a control be
//! tested by moving it.

use crate::spec::{Effort, Element, NodeId};
use egui::{Rect, Vec2};

/// What a control changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Knob {
    /// How hard each call thinks. Moves the weighted price, never the
    /// call count.
    Deliberation,
    /// How many independent voices a panel converges. Moves both.
    Voices,
    /// What an author may reach for when it writes its own program.
    Scope,
    /// Which way a router leans. Costs nothing — the floor pays the
    /// cheaper side whichever way it points.
    Lean,
    /// Maximum additional passes through a refinement loop.
    Rounds,
    /// Whether a recorder captures completed runs.
    Record,
    /// Four wrappers on the sends unit.
    Space,
    Gate,
    Drive,
    Limit,
}

impl Knob {
    /// How many notches, and where the value sits now.
    fn steps(self) -> u8 {
        match self {
            Knob::Deliberation | Knob::Scope | Knob::Rounds => 4,
            Knob::Voices => 4, // 2..=5
            Knob::Lean => 3,
            Knob::Record | Knob::Space | Knob::Gate => 2,
            Knob::Drive | Knob::Limit => 5,
        }
    }

    /// What turning it says, for the badge that follows the pointer.
    #[must_use]
    pub fn reads(self, value: u8) -> String {
        match self {
            Knob::Deliberation => {
                let e = Effort::from_index(value as usize);
                format!("deliberation {} · ×{} per call", e.label(), e.weight())
            }
            Knob::Voices => {
                let n = value + 2;
                format!("{n} takes · {} calls", n + 1)
            }
            Knob::Scope => format!(
                "scope: {}",
                ["chains only", "adds choice", "adds products", "everything"]
                    [value.min(3) as usize]
            ),
            Knob::Lean => ["leans A", "even", "leans B"][value.min(2) as usize].to_string(),
            Knob::Rounds => format!(
                "at most {} refinement round{}",
                value + 1,
                if value == 0 { "" } else { "s" }
            ),
            Knob::Record => if value == 0 {
                "recorder off"
            } else {
                "recorder armed"
            }
            .into(),
            Knob::Space => if value == 0 {
                "shared context off"
            } else {
                "shared context on"
            }
            .into(),
            Knob::Gate => if value == 0 {
                "invariant off"
            } else {
                "invariant on"
            }
            .into(),
            Knob::Drive => match value.min(4) {
                0 => "drive off".into(),
                n => {
                    let effort = Effort::from_index((n - 1) as usize);
                    format!("drive {} · ×{} per call", effort.label(), effort.weight())
                }
            },
            Knob::Limit => format!(
                "answer limit {}",
                ["off", "256 chars", "512 chars", "1024 chars", "2048 chars"]
                    [value.min(4) as usize]
            ),
        }
    }

    #[must_use]
    pub fn next(self, value: u8) -> u8 {
        (value + 1) % self.steps()
    }
}

/// A control on a face: where it is, and what it moves.
pub struct Control {
    /// Where it sits, relative to the face's top-left.
    pub at: Rect,
    pub knob: Knob,
    /// Which way it is dragged.
    pub vertical: bool,
}

/// Every control an element has, in face coordinates.
///
/// The positions match [`crate::ui::card`] by hand, and the test at the
/// bottom of this file keeps them honest: a control that has drifted off
/// its knob is invisible until someone tries to turn it and nothing
/// happens, which is exactly the failure this module exists to prevent.
#[must_use]
pub fn of(kind: &Element, face: Vec2) -> Vec<Control> {
    let r =
        |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(egui::pos2(x, y), egui::vec2(w, h));
    match kind {
        Element::Agent { .. } => vec![Control {
            at: r(face.x - 46.0, face.y * 0.36 + 6.0, 32.0, 32.0),
            knob: Knob::Deliberation,
            vertical: true,
        }],
        Element::Author { .. } => vec![Control {
            at: r(face.x - 44.0, face.y * 0.34 + 8.0, 32.0, 32.0),
            knob: Knob::Scope,
            vertical: true,
        }],
        Element::Panel { .. } => vec![
            // The faders set deliberation; the whole strip is one control,
            // because a panel's takes all think alike.
            Control {
                at: r(12.0, 8.0, face.x - 24.0, face.y - 52.0),
                knob: Knob::Deliberation,
                vertical: true,
            },
            // and the width of the box is how many there are
            Control {
                at: r(12.0, face.y - 26.0, face.x - 24.0, 14.0),
                knob: Knob::Voices,
                vertical: false,
            },
        ],
        Element::Escalate { .. } => vec![Control {
            at: r(face.x - 42.0, face.y - 50.0, 32.0, 32.0),
            knob: Knob::Deliberation,
            vertical: true,
        }],
        Element::Verify { .. } => vec![Control {
            at: r(face.x - 38.0, face.y - 36.0, 28.0, 28.0),
            knob: Knob::Deliberation,
            vertical: true,
        }],
        Element::Refine { .. } => vec![Control {
            at: r(face.x * 0.5 - 34.0, face.y * 0.42 - 34.0, 68.0, 68.0),
            knob: Knob::Rounds,
            vertical: true,
        }],
        Element::Router { .. } => vec![Control {
            at: r(15.0, face.y * 0.5 - 13.0, face.x - 30.0, 26.0),
            knob: Knob::Lean,
            vertical: false,
        }],
        Element::Recorder { .. } => vec![Control {
            at: r(face.x * 0.5 - 30.0, face.y - 36.0, 60.0, 24.0),
            knob: Knob::Record,
            vertical: false,
        }],
        Element::Policy(_) => {
            let width = (face.x - 16.0) / 4.0;
            [Knob::Space, Knob::Gate, Knob::Drive, Knob::Limit]
                .into_iter()
                .enumerate()
                .map(|(i, knob)| Control {
                    at: r(8.0 + width * (i as f32 + 0.5) - 14.0, 18.0, 28.0, 36.0),
                    knob,
                    vertical: true,
                })
                .collect()
        }
        _ => Vec::new(),
    }
}

/// Read a control's current notch off the element.
#[must_use]
pub fn value(kind: &Element, knob: Knob) -> u8 {
    match (kind, knob) {
        (Element::Agent { effort, .. }, Knob::Deliberation)
        | (Element::Panel { effort, .. }, Knob::Deliberation)
        | (Element::Escalate { effort, .. }, Knob::Deliberation)
        | (Element::Verify { effort, .. }, Knob::Deliberation) => effort.index() as u8,
        (Element::Panel { voices, .. }, Knob::Voices) => voices.saturating_sub(2),
        (Element::Author { scope, .. }, Knob::Scope) => *scope,
        (Element::Refine { rounds, .. }, Knob::Rounds) => rounds.saturating_sub(1).min(3),
        (Element::Router { lean, .. }, Knob::Lean) => (*lean).min(2),
        (Element::Recorder { armed }, Knob::Record) => u8::from(*armed),
        (Element::Policy(policy), Knob::Space) => u8::from(policy.context.is_some()),
        (Element::Policy(policy), Knob::Gate) => u8::from(policy.gate.is_some()),
        (Element::Policy(policy), Knob::Drive) => {
            policy.effort.map_or(0, |effort| effort.index() as u8 + 1)
        }
        (Element::Policy(policy), Knob::Limit) => match &policy.limit {
            None => 0,
            Some(0..=256) => 1,
            Some(257..=512) => 2,
            Some(513..=1024) => 3,
            Some(_) => 4,
        },
        _ => 0,
    }
}

/// Turn one. Returns whether anything actually changed, so a drag that
/// stays inside a notch does not fill the undo history with nothing.
pub fn set(kind: &mut Element, knob: Knob, notch: u8) -> bool {
    let notch = notch.min(knob.steps().saturating_sub(1));
    match (kind, knob) {
        (Element::Agent { effort, .. }, Knob::Deliberation)
        | (Element::Panel { effort, .. }, Knob::Deliberation)
        | (Element::Escalate { effort, .. }, Knob::Deliberation)
        | (Element::Verify { effort, .. }, Knob::Deliberation) => {
            let want = Effort::from_index(notch as usize);
            let changed = *effort != want;
            *effort = want;
            changed
        }
        (Element::Panel { voices, .. }, Knob::Voices) => {
            let want = (notch + 2).clamp(2, 5);
            let changed = *voices != want;
            *voices = want;
            changed
        }
        (Element::Author { scope, .. }, Knob::Scope) => {
            let changed = *scope != notch;
            *scope = notch;
            changed
        }
        (Element::Refine { rounds, .. }, Knob::Rounds) => {
            let want = notch + 1;
            let changed = *rounds != want;
            *rounds = want;
            changed
        }
        (Element::Router { lean, .. }, Knob::Lean) => {
            let changed = *lean != notch;
            *lean = notch;
            changed
        }
        (Element::Recorder { armed }, Knob::Record) => {
            let want = notch > 0;
            let changed = *armed != want;
            *armed = want;
            changed
        }
        (Element::Policy(policy), Knob::Space) => {
            let want = (notch > 0).then(|| {
                policy.context.clone().unwrap_or_else(|| {
                    "Carry the request and established context through every stage.".into()
                })
            });
            let changed = policy.context != want;
            policy.context = want;
            changed
        }
        (Element::Policy(policy), Knob::Gate) => {
            let want = (notch > 0).then(|| {
                policy.gate.clone().unwrap_or_else(|| {
                    "Preserve every explicit requirement from the request.".into()
                })
            });
            let changed = policy.gate != want;
            policy.gate = want;
            changed
        }
        (Element::Policy(policy), Knob::Drive) => {
            let want = (notch > 0).then(|| Effort::from_index((notch - 1) as usize));
            let changed = policy.effort != want;
            policy.effort = want;
            changed
        }
        (Element::Policy(policy), Knob::Limit) => {
            let want = [None, Some(256), Some(512), Some(1024), Some(2048)][notch.min(4) as usize];
            let changed = policy.limit != want;
            policy.limit = want;
            changed
        }
        _ => false,
    }
}

/// What a drag of `delta` pixels does to a notch.
///
/// Twenty-six pixels a notch: far enough that a hand resting on a trackpad
/// does not change a setting, close enough that a knob crosses its whole
/// range in one comfortable movement.
#[must_use]
pub fn notch_from_drag(start: u8, delta: f32, vertical: bool, knob: Knob) -> u8 {
    let travelled = if vertical { -delta } else { delta };
    let moved = f32::from(start) + travelled / 26.0;
    moved
        .round()
        .clamp(0.0, f32::from(knob.steps().saturating_sub(1))) as u8
}

/// A drag in progress.
#[derive(Clone, Copy)]
pub struct Turning {
    pub node: NodeId,
    pub knob: Knob,
    pub from: u8,
    pub vertical: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::cost;

    /// Every control sits inside the face it is drawn on.
    ///
    /// A control that has drifted off its knob is invisible until someone
    /// tries to turn it and nothing happens — the exact failure this
    /// module exists to prevent, and the one a picture cannot show.
    #[test]
    fn every_control_is_somewhere_you_can_reach() {
        for kind in Element::palette() {
            let size = crate::ui::card::size(&kind);
            let face = Vec2::new(size.x, size.y - 30.0);
            for control in of(&kind, face) {
                assert!(
                    control.at.min.x >= 0.0 && control.at.min.y >= 0.0,
                    "{}: a control starts off the plate at {:?}",
                    kind.kind(),
                    control.at
                );
                assert!(
                    control.at.max.x <= face.x + 1.0 && control.at.max.y <= face.y + 1.0,
                    "{}: a control runs off the plate — {:?} on a {face:?} face",
                    kind.kind(),
                    control.at
                );
            }
        }
    }

    /// Turning deliberation up really does move the price, and the right
    /// one: the weighted figure, not the call count.
    #[test]
    fn a_knob_that_says_it_costs_more_costs_more() {
        let mut kind = Element::Panel {
            brief: "w".into(),
            voices: 3,
            effort: Effort::Low,
        };
        let price = |k: &Element| {
            cost::of_source(&format!(
                "(\n  {}\n)",
                crate::spec::compile::element(k, crate::spec::compile::Feed::Nothing)
            ))
        };
        let before = price(&kind);
        assert!(set(&mut kind, Knob::Deliberation, 2), "it moved");
        let after = price(&kind);
        assert_eq!(after.fires, before.fires, "the same calls run");
        assert!(after.weight > before.weight, "each one costs more");
    }

    /// Turning takes up moves the call count, because takes are what a
    /// panel pays for.
    #[test]
    fn more_takes_is_more_calls() {
        let mut kind = Element::Panel {
            brief: "w".into(),
            voices: 2,
            effort: Effort::Low,
        };
        let price = |k: &Element| {
            cost::of_source(&format!(
                "(\n  {}\n)",
                crate::spec::compile::element(k, crate::spec::compile::Feed::Nothing)
            ))
            .fires
        };
        let before = price(&kind);
        set(&mut kind, Knob::Voices, 3);
        assert_eq!(
            price(&kind),
            before + 3,
            "three more takes, three more calls"
        );
    }

    /// A drag stays inside its range, and a small one changes nothing.
    #[test]
    fn a_knob_cannot_be_turned_past_its_stops() {
        assert_eq!(notch_from_drag(0, -999.0, true, Knob::Deliberation), 3);
        assert_eq!(notch_from_drag(3, 999.0, true, Knob::Deliberation), 0);
        assert_eq!(
            notch_from_drag(1, 4.0, true, Knob::Deliberation),
            1,
            "a hand resting on a trackpad must not change a setting"
        );
    }

    /// Every knob says what it is doing while you turn it.
    #[test]
    fn every_knob_can_say_what_it_is_doing() {
        for knob in [
            Knob::Deliberation,
            Knob::Voices,
            Knob::Scope,
            Knob::Lean,
            Knob::Rounds,
            Knob::Record,
            Knob::Space,
            Knob::Gate,
            Knob::Drive,
            Knob::Limit,
        ] {
            for notch in 0..knob.steps() {
                let said = knob.reads(notch);
                assert!(!said.is_empty(), "{knob:?} at {notch} says nothing");
            }
        }
    }
}
