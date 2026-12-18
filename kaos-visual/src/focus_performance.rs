//! Regressions for the long-running Focus view.
use super::*;

#[test]
fn stream_cache_bounds_live_generations_and_reuses_unchanged_content() {
    let mut cache = StreamCache::default();
    let mut lines = vec!["x".repeat(1024); 2000];
    let first = cache.get(&lines, "run");
    assert!(std::rc::Rc::ptr_eq(&first, &cache.get(&lines, "run")));
    let old = std::rc::Rc::downgrade(&first);
    drop(first);
    for n in 0..70 {
        lines[1000] = format!("middle correction {n:02}");
        let parsed = cache.get(&lines, "run");
        assert!(stream_section_text(&parsed.items).contains(&lines[1000]));
        assert!(cache.bytes <= 8 * 1024 * 1024);
    }
    assert!(old.upgrade().is_none(), "obsolete transcripts are released");
    assert!(cache.entries.len() < 5);
}

#[test]
fn collapsed_preview_borrows_only_the_requested_end_in_order() {
    let body = vec![
        StreamSection::Line("first".into()),
        StreamSection::Fold {
            title: "nested".into(),
            body: (0..1000)
                .map(|n| StreamSection::Line(format!("line {n}")))
                .collect(),
        },
        StreamSection::Line("last".into()),
    ];
    let (total, first) = section_preview(&body, false);
    let (_, last) = section_preview(&body, true);
    assert_eq!(total, 1002);
    assert_eq!(
        first.into_iter().collect::<Vec<_>>(),
        ["first", "line 0", "line 1"]
    );
    assert_eq!(
        last.into_iter().collect::<Vec<_>>(),
        ["line 998", "line 999", "last"]
    );
}

fn long_stream() -> Vec<String> {
    (0..1500)
        .flat_map(|n| {
            [
                kaos_core::fold::open(&format!("model turn {n}")),
                format!("model    step {n}: {}", "output ".repeat(160)),
                kaos_core::fold::close(),
            ]
        })
        .collect()
}

fn draw_stream(ctx: &egui::Context, lines: &[String]) -> egui::FullOutput {
    ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(900.0, 600.0),
            )),
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    paint_stream_sections(ui, lines, theme::Ink::load(), "long-focus");
                });
            });
        },
    )
}

#[test]
fn long_focus_draws_only_nearby_sections() {
    let ctx = test_context();
    let lines = long_stream();
    let _ = draw_stream(&ctx, &lines);
    let output = draw_stream(&ctx, &lines);
    assert!(
        output.shapes.len() < 1000,
        "off-screen folds must not generate thousands of widgets: {}",
        output.shapes.len()
    );
}

#[test]
#[ignore = "prints long Focus frame timings"]
fn performance_audit_long_focus() {
    let ctx = test_context();
    let lines = long_stream();
    let _ = draw_stream(&ctx, &lines);
    let mut times = Vec::new();
    for _ in 0..30 {
        let start = std::time::Instant::now();
        let _ = draw_stream(&ctx, &lines);
        times.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    times.sort_by(f64::total_cmp);
    println!(
        "long Focus: {} lines, p50 {:.2} ms, p95 {:.2} ms",
        lines.len(),
        times[15],
        times[28]
    );
}
