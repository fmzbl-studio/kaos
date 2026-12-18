//! The surfaces. One module per thing you look at, and none of them owns
//! the model — they read [`crate::spec`] and emit intents back.

pub mod canvas;
pub mod card;
pub mod chat;
pub mod controls;
pub mod docking;
pub mod editor;
pub mod meter;
pub mod palette;
pub mod sessions;
pub mod settings;
pub mod theme;

pub mod confirmation;

/// What a surface asks the application to do.
///
/// Surfaces do not mutate the system themselves. They say what happened and
/// the application decides — which is what keeps undo, recording and the
/// god agent working the same way whether an edit came from a pointer or
/// from a sentence.
#[derive(Clone, Debug)]
pub enum Intent {
    Select(Option<crate::spec::NodeId>),
    Move {
        id: crate::spec::NodeId,
        x: f32,
        y: f32,
    },
    Place {
        element: crate::spec::Element,
        x: f32,
        y: f32,
    },
    Connect {
        from: crate::spec::NodeId,
        out: usize,
        to: crate::spec::NodeId,
        inlet: usize,
    },
    Disconnect {
        at: crate::spec::NodeId,
        inlet: usize,
    },
    Remove(crate::spec::NodeId),
    /// A control on a face was turned.
    Turn {
        id: crate::spec::NodeId,
        knob: crate::ui::controls::Knob,
        notch: u8,
    },
    Ask(String),
    /// Stop the active Kaos chat turn.
    Interrupt,
    Run,
    /// Publish what is on the canvas as a reusable component.
    Publish,
}

pub mod app;
