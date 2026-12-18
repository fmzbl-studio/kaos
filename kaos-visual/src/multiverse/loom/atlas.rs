//! The Atlas under the Loom: [`kaos_universe::atlas::Atlas`], read off the
//! window.
//!
//! A [`Reader`] keeps the open Pleroma's Atlas up to date. Once a second it
//! hands a job to a thread of its own — the households the Studio already
//! read, shared by `Arc`, and the sealed sections from the last build — and
//! the job `stat`s each section's file, reads only what moved, and builds a
//! new Atlas only when anything did. A landing forces the next job to read
//! everything again, so a bent clock shows the frame after it is written.
//! No draw path touches the disk: pages borrow `Loom.atlas` per frame and
//! never keep it.

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui;
use kaos_universe::atlas::{Atlas, Force, Inputs, Node, Sections};
use kaos_universe::cosmos::God;
use kaos_universe::simulation::Key;
use kaos_universe::time::{Scope, Window};
use kaos_universe::universes::Universe;
use kaos_universe::Multiverse;
use serde_json::Value;

use crate::multiverse::Studio;

/// How often the reader looks for moved sections.
const EVERY: Duration = Duration::from_secs(1);

/// What a job hands back: the sections, always, and an Atlas when anything
/// moved.
struct Built {
    sections: Sections,
    atlas: Option<Arc<Atlas>>,
}

/// Keeps `Loom.atlas` current without the window waiting on it.
#[derive(Default)]
pub(crate) struct Reader {
    job: Option<Receiver<Built>>,
    asked: Option<Instant>,
    /// The sections between jobs; a running job holds them.
    sections: Option<Sections>,
    force: Force,
    /// Which Pleroma's registry the Atlas is of.
    root: PathBuf,
    /// A test's fixture stands in for the disk: nothing is read.
    pinned: bool,
}

impl Reader {
    /// Collect a finished job into `atlas`, and start the next one when it
    /// is due. Cheap on every frame: a channel poll and a clock read.
    pub(super) fn follow(
        &mut self,
        atlas: &mut Option<Arc<Atlas>>,
        open: &Multiverse,
        universes: &[(Universe, Value)],
        gods: &[Arc<God>],
        wake: Option<&egui::Context>,
    ) {
        if self.pinned {
            return;
        }
        if let Some(job) = &self.job {
            match job.try_recv() {
                Ok(built) => {
                    self.sections = Some(built.sections);
                    if let Some(built) = built.atlas {
                        *atlas = Some(built);
                    }
                    self.job = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.job = None,
            }
        }
        if self.root != open.root {
            // Another Pleroma: nothing of the last one carries over.
            self.root = open.root.clone();
            self.sections = None;
            self.asked = None;
            *atlas = None;
        }
        let forced = self.force != Force::default();
        if !forced && self.asked.is_some_and(|at| at.elapsed() < EVERY) {
            return;
        }
        self.asked = Some(Instant::now());
        let force = std::mem::take(&mut self.force);
        let mut sections = self.sections.take().unwrap_or_default();
        let prev = atlas.clone();
        let pleroma = open.clone();
        let universes: Vec<Universe> = universes.iter().map(|(u, _)| u.clone()).collect();
        let gods: Vec<Arc<God>> = gods.to_vec();
        let wake = wake.cloned();
        let (send, receive) = channel();
        std::thread::spawn(move || {
            let moved = sections.refresh(&pleroma.root, &universes, force);
            let plane_depth = kaos_universe::atlas::plane_depth_of(&pleroma.root);
            let rebuild = moved
                || prev.as_ref().is_none_or(|prev| {
                    !prev.built_over(&universes, &gods) || prev.plane_depth != plane_depth
                });
            let atlas = rebuild.then(|| {
                Arc::new(Atlas::build(
                    Inputs {
                        pleroma,
                        universes,
                        gods,
                        sections: sections.clone(),
                        plane_depth,
                    },
                    prev.as_deref(),
                ))
            });
            let built = atlas.is_some();
            let _ = send.send(Built { sections, atlas });
            if built {
                if let Some(wake) = wake {
                    wake.request_repaint();
                }
            }
        });
        self.job = Some(receive);
    }

    /// Read every section again on the next job, whatever its seal says:
    /// after something landed that may have changed one.
    pub(crate) fn force(&mut self) {
        self.force = Force {
            time: true,
            cold: true,
        };
    }

    /// Stand a built Atlas in for the disk, for good: a fixture's.
    #[cfg(test)]
    pub(super) fn pin(&mut self, atlas: &mut Option<Arc<Atlas>>, built: Atlas) {
        self.pinned = true;
        *atlas = Some(Arc::new(built));
    }
}

impl Studio {
    /// The Atlas node a key names, if the Atlas is read and holds it.
    #[allow(dead_code)] // what the pages read their parts through
    pub(crate) fn loom_node(&self, key: &Key) -> Option<&Node> {
        self.loom.atlas.as_deref()?.find(key)
    }

    /// The clock a key's part keeps.
    pub(crate) fn loom_clock(&self, key: &Key) -> Option<Scope> {
        self.loom.atlas.as_deref()?.scope_of(key)
    }

    /// The clock the Time menu acts on: the selection's own, or the
    /// Pleroma's when nothing (or nothing with a clock) is selected.
    pub(crate) fn loom_time_scope(&self) -> Scope {
        self.selected
            .as_ref()
            .and_then(|key| self.loom_clock(key))
            .unwrap_or(Scope::Pleroma)
    }

    /// How far a person may bend time here: the Atlas's reach, or — before
    /// the Atlas is read — the bound this process itself applies.
    pub(crate) fn loom_reach(&self) -> Window {
        self.loom.atlas.as_deref().map_or_else(
            || Window::at(kaos_universe::time::plane_depth()),
            Atlas::reach,
        )
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use kaos_universe::atlas::Sections;
    use kaos_universe::time::{chain, Change, Rate, Time};

    /// The clocks of the time fixture, over `populate`'s Pleroma, with
    /// `now` pinned to the minute as `populate` pins it:
    /// - Aeon Kenoma runs ×2 since three hours ago;
    /// - Angel 0 of Archon 0.0 (Kenoma's first) runs ×1/2 under its lead
    ///   since two hours ago;
    /// - Archon 0.0 leapt an hour ahead an hour ago;
    /// - Archon 1.1 (`kenoma-1`) stands frozen since forty minutes ago.
    ///
    /// So Kenoma's Archons read ×2, `kenoma-0`'s Angel 0 ×1, `kenoma-1` and
    /// everything under it frozen; the Pleroma and the other Aeons run with
    /// the wall.
    pub(crate) fn fixture_time(now: u64) -> Time {
        let minute = 60_000;
        let mut time = Time::default();
        time.alter(
            &chain(Some("kenoma"), None, &[]),
            &Change::Dilate(Rate { num: 2, den: 1 }),
            now - 180 * minute,
        );
        time.alter(
            &chain(
                Some("kenoma"),
                Some("kenoma-0"),
                &["Lead".into(), "Angel 0".into()],
            ),
            &Change::Dilate(Rate { num: 1, den: 2 }),
            now - 120 * minute,
        );
        time.alter(
            &chain(Some("kenoma"), Some("kenoma-0"), &[]),
            &Change::Leap(3_600),
            now - 60 * minute,
        );
        time.alter(
            &chain(Some("kenoma"), Some("kenoma-1"), &[]),
            &Change::Freeze,
            now - 40 * minute,
        );
        time
    }

    /// Stand the time fixture in for the disk: call after `populate`. The
    /// Atlas is built from the Studio's own households, so every key the
    /// pages hold is in it, and it is pinned — the reader reads nothing
    /// for the rest of the test, so every frame of a shot sees the same.
    pub(crate) fn pin_time_fixture(studio: &mut Studio) {
        let now = super::super::now_ms() / 60_000 * 60_000;
        pin_atlas(studio, fixture_time(now));
    }

    /// Stand any clocks in for the disk, over the Studio's households.
    pub(crate) fn pin_atlas(studio: &mut Studio, time: Time) {
        let built = Atlas::build(
            Inputs {
                pleroma: studio.open.clone(),
                universes: studio.universes.iter().map(|(u, _)| u.clone()).collect(),
                gods: studio.world.gods.clone(),
                sections: Sections::of(time, Vec::new()),
                plane_depth: 0,
            },
            None,
        );
        let loom = &mut studio.loom;
        loom.atlas_reader.pin(&mut loom.atlas, built);
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "kaos-loom-atlas-{name}-{}-{}",
            std::process::id(),
            super::super::now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_fixture_reads_as_its_clocks_say() {
        let store = scratch("fixture");
        let mut studio = Studio::open_in(store.clone());
        super::super::tests::populate(&mut studio, &store);
        pin_time_fixture(&mut studio);
        let now = super::super::now_ms();
        let atlas = studio.loom.atlas.clone().unwrap();
        let rate = |key: Key| atlas.reading(atlas.find(&key).unwrap().id, now);
        assert!((rate(Key::Universe("kenoma".into())).rate - 2.0).abs() < 1e-9);
        assert!((rate(Key::God("kenoma-2".into())).rate - 2.0).abs() < 1e-9);
        assert!(
            (rate(Key::Being("kenoma-0".into(), 10)).rate - 1.0).abs() < 1e-9,
            "×2 above, ×1/2 its own"
        );
        assert_eq!(
            rate(Key::Being("kenoma-1".into(), 10)).frozen_by,
            Some(Scope::Archon("kenoma-1".into()))
        );
        assert!((rate(Key::God("origin-0".into())).rate - 1.0).abs() < 1e-9);
        let leapt = rate(Key::God("kenoma-0".into()));
        assert!(
            leapt.lead(now) > 3_600,
            "an hour leapt, and ×2 since: {}",
            leapt.lead(now)
        );
        // The selection's clock is what the Time menu acts on.
        assert_eq!(studio.loom_time_scope(), Scope::Pleroma);
        studio.loom_select(Key::God("kenoma-1".into()));
        assert_eq!(studio.loom_time_scope(), Scope::Archon("kenoma-1".into()));
        // Pinned, the reader leaves it be.
        let open = studio.open.clone();
        studio.loom.atlas_reader.follow(
            &mut studio.loom.atlas,
            &open,
            &studio.universes,
            &studio.world.gods,
            None,
        );
        assert!(Arc::ptr_eq(studio.loom.atlas.as_ref().unwrap(), &atlas));
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn the_reader_builds_off_the_window_and_only_when_something_moved() {
        let store = scratch("reader");
        let mut studio = Studio::open_in(store.clone());
        super::super::tests::populate(&mut studio, &store);
        let open = studio.open.clone();
        let mut reader = Reader::default();
        let mut atlas = None;
        let gods = studio.world.gods.clone();
        let wait = |reader: &mut Reader, atlas: &mut Option<Arc<Atlas>>| {
            for _ in 0..400 {
                reader.follow(atlas, &open, &studio.universes, &gods, None);
                if reader.job.is_none() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            panic!("the job never came back");
        };
        reader.follow(&mut atlas, &open, &studio.universes, &gods, None);
        assert!(atlas.is_none(), "the first frame does not wait");
        wait(&mut reader, &mut atlas);
        let first = atlas.clone().expect("built on its thread");
        assert_eq!(
            first
                .nodes()
                .iter()
                .filter(|n| n.kind == kaos_universe::atlas::Kind::Archon)
                .count(),
            12
        );
        // Nothing moved: the next job builds nothing.
        reader.asked = None;
        reader.follow(&mut atlas, &open, &studio.universes, &gods, None);
        wait(&mut reader, &mut atlas);
        assert!(Arc::ptr_eq(atlas.as_ref().unwrap(), &first));
        // A clock written, and forced: the next one sees it.
        let mut time = Time::of(&open.root);
        time.alter(&[Scope::Pleroma], &Change::Freeze, super::super::now_ms());
        time.save().unwrap();
        reader.force();
        reader.follow(&mut atlas, &open, &studio.universes, &gods, None);
        wait(&mut reader, &mut atlas);
        let after = atlas.clone().unwrap();
        assert!(after
            .reading(after.pleroma_node().id, super::super::now_ms())
            .frozen());
        assert_eq!(after.revs.time, first.revs.time + 1);
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }
}
