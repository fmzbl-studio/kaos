//! Status filters share the map's membership, so a matching worker keeps its
//! God, universe and multiverse reachable. Counts refresh with the snapshot.
use super::{tree, Key, World};
use kaos_universe::cosmos::Being;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Status {
    #[default]
    All,
    Working,
    Queued,
    Stalled,
    Stopped,
    Paused,
    Waiting,
    Idle,
    Done,
    Other,
}

impl Status {
    pub(super) const ALL: [Self; 10] = [
        Self::All,
        Self::Working,
        Self::Queued,
        Self::Stalled,
        Self::Stopped,
        Self::Paused,
        Self::Waiting,
        Self::Idle,
        Self::Done,
        Self::Other,
    ];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::All => "All statuses",
            Self::Working => "Working",
            Self::Queued => "Queued",
            Self::Stalled => "Stalled",
            Self::Stopped => "Stopped",
            Self::Paused => "Paused",
            Self::Waiting => "Waiting for input",
            Self::Idle => "Idle",
            Self::Done => "Done",
            Self::Other => "Other",
        }
    }

    pub(super) fn of(being: &Being) -> Self {
        if matches!(being.status.as_str(), "stopped" | "cancelled" | "banished") {
            Self::Stopped
        } else if being.paused || being.status == "paused" {
            Self::Paused
        } else if being.held {
            Self::Stopped
        } else {
            match being.status.as_str() {
                "running" | "working" | "starting" => Self::Working,
                "awaiting confirmation"
                | "awaiting input"
                | "waiting for input"
                | "needs review" => Self::Waiting,
                "failed" | "interrupted" | "blocked" | "stalled" => Self::Stalled,
                "queued" | "pending" => Self::Queued,
                _ if being.queued > 0 => Self::Queued,
                "idle" => Self::Idle,
                "done" | "completed" | "finished" => Self::Done,
                _ => Self::Other,
            }
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Counts([usize; 10]);
impl Counts {
    pub(super) fn count(self, status: Status) -> usize {
        self.0[status as usize]
    }
    fn add(&mut self, other: Self) {
        for (to, from) in self.0.iter_mut().zip(other.0) {
            *to += from;
        }
    }
}

#[derive(Default)]
pub(super) struct Index(HashMap<tree::Spot, Counts>);
impl Index {
    pub(super) fn of(grove: &tree::Grove, world: &World) -> Self {
        let agents: HashMap<_, _> = world
            .gods
            .iter()
            .flat_map(|god| {
                god.beings
                    .iter()
                    .map(|being| ((god.id.as_str(), being.id), Status::of(being)))
            })
            .collect();
        fn walk(
            limb: &tree::Limb,
            agents: &HashMap<(&str, u64), Status>,
            index: &mut Index,
        ) -> Counts {
            let mut own = Counts::default();
            let is_agent = if let Some(Key::Being(god, id)) = &limb.spot.key {
                if let Some(status) = agents.get(&(god.as_str(), *id)) {
                    own.0[*status as usize] = 1;
                    own.0[Status::All as usize] = 1;
                }
                true
            } else {
                false
            };
            let mut total = own;
            for child in &limb.children {
                total.add(walk(child, agents, index));
            }
            // Agent rows match their own status; parent containers match any
            // agent in their subtree, including subordinate managers.
            index
                .0
                .insert(limb.spot.clone(), if is_agent { own } else { total });
            total
        }
        let mut index = Self::default();
        for root in &grove.roots {
            walk(root, &agents, &mut index);
        }
        index
    }
    pub(super) fn counts(&self, spot: &tree::Spot) -> Counts {
        self.0.get(spot).copied().unwrap_or_default()
    }
    pub(super) fn accepts(&self, spot: &tree::Spot, status: Status) -> bool {
        status == Status::All || self.counts(spot).count(status) > 0
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn chain_names_details_and_status_badges_never_overlap_when_narrow() {
        use crate::theme::Ink;
        use eframe::egui;
        let ink = Ink::load();
        let chips = [
            ("Working", ink.secondary),
            ("Stalled", ink.danger),
            ("Stopped", ink.faint),
            ("Paused", ink.faint),
            ("Waiting for input", ink.accent),
            ("open", ink.accent),
        ];
        for width in [160.0, 260.0, 330.0, 700.0] {
            for indent in [0, 3, 6] {
                let ctx = crate::test_context();
                let mut rows = Vec::new();
                let mut atlas = super::super::shot::Atlas::default();
                let mut final_output = None;
                for _ in 0..3 {
                    rows.clear();
                    let output = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(width, 1000.0),
                            )),
                            ..Default::default()
                        },
                        |ctx| {
                            egui::CentralPanel::default().show(ctx, |ui| {
                                for name in ["Bot Stewardship", "Release verification coordinator"]
                                {
                                    rows.push(
                                        super::super::Studio::row(
                                            ui,
                                            ink,
                                            indent,
                                            crate::icons::Icon::Sun,
                                            name,
                                            "168 agents · 1 working · 465.9M in · 4.2M out",
                                            &chips,
                                            ink.ink,
                                            false,
                                        )
                                        .rect,
                                    );
                                }
                            });
                        },
                    );
                    atlas.absorb(&output);
                    final_output = Some(output);
                }
                let output = final_output.unwrap();
                let texts: Vec<_> = output
                    .shapes
                    .iter()
                    .filter_map(|shape| match &shape.shape {
                        egui::Shape::Text(text) => Some((
                            text.galley.text(),
                            text.galley.rect.translate(text.pos.to_vec2()),
                        )),
                        _ => None,
                    })
                    .collect();
                assert_eq!(texts.len(), 16);
                for (i, (text, rect)) in texts.iter().enumerate() {
                    assert!(rows.iter().any(|row| row.expand(0.5).contains_rect(*rect)),
                        "text {text} escapes its row at {width}, indent {indent}: {rect:?}, {rows:?}");
                    for (other, bounds) in texts.iter().skip(i + 1) {
                        assert!(
                            !rect.intersects(*bounds),
                            "{text} overlaps {other} at {width}, indent {indent}"
                        );
                    }
                }
                assert!(rows[0].bottom() < rows[1].top());
                if let Some(dir) = std::env::var_os("KAOS_LAYOUT_SHOTS") {
                    let dir = std::path::PathBuf::from(dir);
                    std::fs::create_dir_all(&dir).unwrap();
                    super::super::shot::rasterise(&ctx, output, ink, &atlas)
                        .save_png(dir.join(format!("chain-{width}-{indent}.png")))
                        .unwrap();
                }
            }
        }
    }

    use super::*;
    fn being(id: u64, status: &str) -> Being {
        Being {
            id,
            name: format!("Agent {id}"),
            role: "worker".into(),
            manager: None,
            task: String::new(),
            status: status.into(),
            model: String::new(),
            paused: false,
            held: false,
            queued: 0,
            runtime_pid: None,
            vigil: None,
            tokens: Default::default(),
        }
    }
    #[test]
    fn chain_status_never_calls_held_paused_failed_or_queued_work_running() {
        let mut agent = being(0, "running");
        assert_eq!(Status::of(&agent), Status::Working);
        agent.paused = true;
        assert_eq!(Status::of(&agent), Status::Paused);
        agent.paused = false;
        agent.held = true;
        assert_eq!(Status::of(&agent), Status::Stopped);
        for status in ["failed", "interrupted", "blocked"] {
            let mut agent = being(0, status);
            agent.queued = 2;
            assert_eq!(Status::of(&agent), Status::Stalled);
        }
        let mut agent = being(0, "done");
        agent.queued = 2;
        assert_eq!(Status::of(&agent), Status::Queued);
        agent.status = "awaiting confirmation".into();
        assert_eq!(Status::of(&agent), Status::Waiting);
        agent.status = "stopped".into();
        assert_eq!(Status::of(&agent), Status::Stopped);
    }
    #[test]
    fn chain_filter_keeps_matching_ancestors_without_matching_unrelated_agents() {
        let store = super::super::tests::scratch("chain-status");
        super::super::tests::write_god(&store, "a1b2", "Builder");
        let mut studio = super::super::Studio::open_in(store.clone());
        studio.await_reading(true);
        let god = std::sync::Arc::make_mut(
            studio
                .world
                .gods
                .iter_mut()
                .find(|god| god.id == "a1b2")
                .unwrap(),
        );
        god.beings[0].status = "idle".into();
        god.beings[1].status = "failed".into();
        studio.chain_index = Index::of(&studio.grove, &studio.world);
        let mv = studio.open.id.clone();
        for spot in [
            tree::Spot::multiverse(&mv),
            tree::Spot::at(&mv, Key::Universe("origin".into())),
            tree::Spot::at(&mv, Key::God("a1b2".into())),
            tree::Spot::at(&mv, Key::Being("a1b2".into(), 1)),
        ] {
            assert!(
                studio.chain_index.accepts(&spot, Status::Stalled),
                "{spot:?}"
            );
            assert!(!studio.chain_index.accepts(&spot, Status::Working));
        }
        assert!(!studio.chain_index.accepts(
            &tree::Spot::at(&mv, Key::Being("a1b2".into(), 0)),
            Status::Stalled
        ));
        assert!(!studio
            .chain_index
            .accepts(&tree::Spot::multiverse("elsewhere"), Status::Stalled));
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }
}
