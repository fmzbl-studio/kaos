//! Imaginary planes, in the window: every plane on this machine — a fork of a
//! Pleroma where everything runs and nothing is kept — with the planes inside
//! it, what each world holds, and the acts a person does to one: open, cast
//! into, read its Logos, raise its host, dissolve. And the proof that the
//! multiverse generates itself: unfold this Pleroma's Logos into a blank plane
//! and see whether it speaks itself back.
//!
//! One instrument for Classic's Planes inspector, Loom's Planes shelf and the
//! Home row. Each plane says how far down the chain it puts the people in it,
//! and the time window that leaves them; a fast dream — a plane whose whole
//! time runs faster, an Archon at work in it — is composed here too. Nothing
//! slow runs on the window's thread: forking, casting and
//! the fixed-point proof run on threads of their own, and the list is read at
//! most every few seconds, never every frame.

use super::*;
use kaos_universe::plane::Plane;

/// How long the list of planes is trusted before it is read again.
const FRESH: Duration = Duration::from_secs(3);

/// One plane as the list shows it, read when the list was refreshed.
#[derive(Clone)]
struct Row {
    plane: Plane,
    depth: usize,
    aeons: usize,
    archons: usize,
    beings: usize,
    running: usize,
}

#[derive(Default)]
pub(crate) struct PlanesUi {
    rows: Option<(Instant, Vec<Row>)>,
    name: String,
    blank: bool,
    /// The plane whose card is open, and the mystery being written for it.
    open: Option<String>,
    draft: String,
    /// The Logos of the open plane, read when it was opened.
    logos: Option<(String, String)>,
    /// One act at a time: what it is, and its answer on the way.
    busy: Option<(String, std::sync::mpsc::Receiver<Result<String, String>>)>,
    said: Option<(String, Result<String, String>)>,
    /// The fast dream being written, while its composer is open.
    dream: Option<loom::insert::Dream>,
}

/// What a plane at chain depth shift `depth` lets the people in it do with
/// time: "+1 level · time ×1/32–×32, leaps 3d" — or nothing at all.
fn time_window(depth: usize) -> (String, String) {
    let window =
        kaos_universe::time::Window::at(u32::try_from(depth).unwrap_or(kaos_universe::time::CHAIN));
    let shift = format!("+{depth} level{}", if depth == 1 { "" } else { "s" });
    if !window.open() {
        return (shift, "time cannot be bent inside".into());
    }
    (
        shift,
        format!(
            "time ×1/{}–×{}, leaps {}",
            window.fastest,
            window.fastest,
            kaos_universe::time::span(window.horizon)
        ),
    )
}

fn rows() -> Vec<Row> {
    fn walk(plane: Plane, depth: usize, out: &mut Vec<Row>) {
        let (aeons, archons, beings) = plane.census();
        let running = plane.running().len();
        let within = plane.within();
        out.push(Row {
            plane,
            depth,
            aeons,
            archons,
            beings,
            running,
        });
        for inner in within {
            walk(inner, depth + 1, out);
        }
    }
    let mut out = Vec::new();
    for plane in Plane::all() {
        walk(plane, 0, &mut out);
    }
    out
}

impl Studio {
    /// How many planes are open, for the Home row.
    pub(crate) fn planes_count(&mut self) -> usize {
        self.planes_rows().len()
    }

    fn planes_rows(&mut self) -> Vec<Row> {
        let stale = self
            .planes
            .rows
            .as_ref()
            .is_none_or(|(at, _)| at.elapsed() > FRESH);
        if stale {
            self.planes.rows = Some((Instant::now(), rows()));
        }
        self.planes
            .rows
            .as_ref()
            .map(|(_, rows)| rows.clone())
            .unwrap_or_default()
    }

    /// Run `act` on a thread; its answer is shown when it lands.
    fn planes_act(
        &mut self,
        label: String,
        act: impl FnOnce(&Path) -> Result<String, String> + Send + 'static,
    ) {
        if self.planes.busy.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let wake = self.wake.clone();
        std::thread::spawn(move || {
            let result = std::env::current_exe()
                .map_err(|e| e.to_string())
                .and_then(|exe| act(&exe));
            let _ = tx.send(result);
            if let Some(ctx) = wake {
                ctx.request_repaint();
            }
        });
        self.planes.said = None;
        self.planes.busy = Some((label, rx));
    }

    fn planes_collect(&mut self) {
        let Some((label, rx)) = &self.planes.busy else {
            return;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                Err("the act ended without an answer".into())
            }
        };
        let label = label.clone();
        self.planes.busy = None;
        self.planes.rows = None;
        self.planes.said = Some((label, result));
    }

    pub(crate) fn planes_tab(&mut self, ui: &mut egui::Ui, ink: Ink) {
        self.planes_collect();
        ui.label(
            "Imaginary planes: forks of the Pleroma where everything really runs — Aeons, Archons, Angels, rites, the Demiurge — and nothing is kept. A plane holds planes of its own, three deep. Abraxas uses them as its sandbox.",
        );
        ui.add_space(8.0);
        // Opening one, and the proof.
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.planes.name)
                    .hint_text("plane name")
                    .desired_width(160.0),
            );
            ui.checkbox(&mut self.planes.blank, "blank")
                .on_hover_text("An empty Pleroma instead of a fork of this one — for unfolding a pattern from nothing");
            let name = self.planes.name.trim().to_string();
            if ui
                .add_enabled(!name.is_empty() && self.planes.busy.is_none(), egui::Button::new("Open plane"))
                .clicked()
            {
                let blank = self.planes.blank;
                let from = kaos_universe::root::Root::for_registry(&self.open.root);
                self.planes.name.clear();
                self.planes_act(format!("open {name}"), move |_| {
                    let plane = if blank { Plane::blank(&name)? } else { Plane::named(&from, &name, None)? };
                    Ok(format!("Imaginary plane {} is open at {}", plane.id, plane.dir.display()))
                });
            }
            if ui
                .add_enabled(self.planes.dream.is_none(), egui::Button::new("Fast dream…"))
                .on_hover_text("A plane with an Archon at work in it, its whole time running faster than this one")
                .clicked()
            {
                self.planes.dream = Some(loom::insert::Dream::default());
            }
            if ui
                .add_enabled(self.planes.busy.is_none(), egui::Button::new("Prove the fixed point"))
                .on_hover_text("Unfold this Pleroma's Logos into a blank plane, let it bring forth all it says, speak it back and compare. Its Archons run there while it is checked.")
                .clicked()
            {
                self.planes_act("the fixed point".into(), |exe| {
                    kaos_universe::plane::unfold_logos(exe, Duration::from_secs(120), false)
                });
            }
        });
        if let Some(mut dream) = self.planes.dream.take() {
            let here = kaos_universe::time::Window::at(kaos_universe::time::plane_depth());
            let mut keep = true;
            egui::Frame::none()
                .fill(ink.ground)
                .stroke(egui::Stroke::new(1.0, ink.control()))
                .rounding(8.0)
                .inner_margin(egui::Margin::symmetric(12.0, 10.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("Fast dream").strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("Cancel").clicked() {
                                keep = false;
                            }
                        });
                    });
                    if loom::insert::dream_fields(ui, ink, &mut dream, here, "planes-dream") {
                        match self.loom_dream(&dream) {
                            Ok(()) => {
                                self.planes.said = Some((format!("fast dream {}", dream.name.trim()), Ok(format!("Cast: plane {} opens with its time at ×{} and an Archon enthroned in it", dream.name.trim(), dream.rate.label()))));
                                self.planes.rows = None;
                                keep = false;
                            }
                            Err(why) => self.planes.said = Some(("fast dream".into(), Err(why))),
                        }
                    }
                });
            if keep {
                self.planes.dream = Some(dream);
            }
            ui.add_space(6.0);
        }
        if let Some((label, _)) = &self.planes.busy {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.colored_label(ink.faint, format!("{label}…"));
            });
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        }
        if let Some((label, result)) = &self.planes.said {
            ui.add_space(4.0);
            match result {
                Ok(text) => {
                    ui.label(egui::RichText::new(label).strong());
                    ui.label(egui::RichText::new(text).monospace().small());
                }
                Err(error) => {
                    ui.colored_label(ink.danger, format!("{label}: {error}"));
                }
            }
        }
        ui.add_space(8.0);
        let rows = self.planes_rows();
        if rows.is_empty() {
            ui.colored_label(ink.faint, "No planes open. Open one above, or let Abraxas open one — (plane \"name\") in a mystery applies without asking.");
            return;
        }
        let mut dissolve = None;
        let mut raise = None;
        let mut cast = None;
        let mut toggle = None;
        for row in &rows {
            let id = row.plane.id.clone();
            ui.horizontal(|ui| {
                ui.add_space(22.0 * row.depth as f32);
                egui::Frame::none()
                    .fill(ink.ground)
                    .stroke(egui::Stroke::new(1.0, ink.control()))
                    .rounding(8.0)
                    .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                    .show(ui, |ui| ui.vertical(|ui| {
                        ui.set_width((ui.available_width() - 4.0).max(200.0));
                        ui.horizontal_wrapped(|ui| {
                            ui.label(egui::RichText::new(format!("{} {}", if row.depth == 0 { "✧" } else { "↳" }, id)).strong());
                            let (shift, window) = time_window(row.plane.depth());
                            ui.label(egui::RichText::new(shift).monospace().size(10.5).color(ink.secondary))
                                .on_hover_text("Everyone inside stands this many levels further down the chain than in the real Pleroma");
                            ui.colored_label(ink.faint, window)
                                .on_hover_text("What Abraxas inside the plane may set: each level down halves the rates and the leap");
                            ui.colored_label(
                                ink.faint,
                                format!(
                                    "{} · {} Aeon(s) · {} Archon(s) · {} being(s){}",
                                    if row.plane.from == "blank" { "blank".to_string() } else { "fork".to_string() },
                                    row.aeons,
                                    row.archons,
                                    row.beings,
                                    if row.running > 0 { format!(" · {} running", row.running) } else { String::new() }
                                ),
                            );
                        });
                        // The acts, on a row of their own, so a narrow inspector
                        // never squeezes them into columns of letters.
                        ui.horizontal_wrapped(|ui| {
                            let open = self.planes.open.as_deref() == Some(id.as_str());
                            if row.depth == 0 && ui.small_button(if open { "Close" } else { "Open" }).clicked() {
                                toggle = Some(id.clone());
                            }
                            if row.depth == 0 && ui.small_button("Raise host").clicked() {
                                raise = Some(id.clone());
                            }
                            if ui.small_button("Dissolve").on_hover_text("Stop all it started, and every plane within it, and erase it").clicked() {
                                dissolve = Some(id.clone());
                            }
                        });
                        if self.planes.open.as_deref() == Some(id.as_str()) {
                            ui.add_space(4.0);
                            ui.add(
                                egui::TextEdit::multiline(&mut self.planes.draft)
                                    .hint_text("A mystery to cast in this plane — e.g. (enthrone \"Scout\" \"Survey the plane.\")")
                                    .code_editor()
                                    .desired_rows(3)
                                    .desired_width(f32::INFINITY),
                            );
                            if ui
                                .add_enabled(!self.planes.draft.trim().is_empty() && self.planes.busy.is_none(), egui::Button::new("Cast in the plane"))
                                .clicked()
                            {
                                cast = Some((id.clone(), self.planes.draft.clone()));
                            }
                            if let Some((plane, logos)) = &self.planes.logos {
                                if *plane == id {
                                    egui::CollapsingHeader::new("Its Logos — the plane as the Rebis that brings it forth")
                                        .id_salt(("plane-logos", plane))
                                        .show(ui, |ui| {
                                            ui.label(egui::RichText::new(logos).monospace().small());
                                        });
                                }
                            }
                        }
                    }));
            });
            ui.add_space(4.0);
        }
        if let Some(id) = toggle {
            if self.planes.open.as_deref() == Some(id.as_str()) {
                self.planes.open = None;
                self.planes.logos = None;
            } else {
                // The Logos of the plane, spoken from its own store.
                let logos = Plane::find(&id)
                    .map(|plane| {
                        plane.root().scoped(|| {
                            let catalog = kaos_universe::Catalog::open().ok()?;
                            let open = catalog.open_one();
                            let registry = open.registry().ok()?;
                            let cosmos = kaos_universe::cosmos::Cosmos::read_in(
                                &kaos_universe::god_store_of(&registry.root),
                                &registry,
                            );
                            Some(
                                kaos_universe::logos::speak(
                                    &open.name,
                                    &registry,
                                    &cosmos,
                                    &kaos_universe::host::running(),
                                )
                                .source,
                            )
                        })
                    })
                    .ok()
                    .flatten()
                    .unwrap_or_else(|| "(the plane could not be spoken)".into());
                self.planes.logos = Some((id.clone(), logos));
                self.planes.open = Some(id);
                self.planes.draft.clear();
            }
        }
        if let Some(id) = dissolve {
            if self.planes.open.as_deref() == Some(id.as_str()) {
                self.planes.open = None;
                self.planes.logos = None;
            }
            self.planes_act(format!("dissolve {id}"), move |_| {
                Plane::find(&id)?.dissolve()
            });
        }
        if let Some(id) = raise {
            self.planes_act(format!("raise the host of {id}"), move |exe| {
                Plane::find(&id)?
                    .command(exe, &["pleroma".into(), "demiurge".into(), "raise".into()])
            });
        }
        if let Some((id, mystery)) = cast {
            self.planes.draft.clear();
            self.planes.logos = None;
            self.planes_act(format!("cast in {id}"), move |exe| {
                Plane::find(&id)?.cast(exe, &mystery)
            });
        }
    }
}
