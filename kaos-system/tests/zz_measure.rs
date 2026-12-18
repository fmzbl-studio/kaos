//! TEMPORARY measurement harness: how big does each modal builder chain get?
use egui::Vec2;

fn screen() -> egui::Rect {
    egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 900.0))
}

fn run(label: &str, message: &str, chain: impl Fn(&egui::Context, &str) -> Option<Vec2>) {
    let ctx = egui::Context::default();
    let mut sizes = vec![];
    for _ in 0..4 {
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen()),
                ..Default::default()
            },
            |ctx| {
                sizes.push(chain(ctx, message));
            },
        );
        let _ = out;
    }
    let last = sizes.last().and_then(|s| *s);
    println!("{label:<34} msg={message:?}");
    for (i, s) in sizes.iter().enumerate() {
        println!("    frame {i}: {:?}", s.map(|v| [v.x.round(), v.y.round()]));
    }
    println!("    => {:?}", last.map(|v| [v.x.round(), v.y.round()]));
}

fn window_size(
    ctx: &egui::Context,
    id: u64,
    message: &str,
    tune: impl Fn(egui::Window) -> egui::Window,
    content: impl Fn(&mut egui::Ui, &str),
) -> Option<Vec2> {
    let win = egui::Window::new("REMOVE ELEMENT?")
        .id(egui::Id::new(id))
        .order(egui::Order::Foreground)
        .collapsible(false)
        .resizable(false)
        .movable(false)
        .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO);
    tune(win)
        .show(ctx, |ui| content(ui, message))
        .map(|r| r.response.rect.size())
}

#[test]
fn measure_modal_sizes() {
    let short = "Remove element NodeId(7) and its connections?";
    let long = "Permanently delete every saved system session and stop work in the current system?";

    // A: today's app.rs confirmation_modal (max_size + set_min_width(360))
    run("A app.rs today", short, |ctx, m| {
        window_size(
            ctx,
            1,
            m,
            |w| {
                w.max_size(egui::vec2(
                    (screen().width() - 64.0).max(180.0),
                    (screen().height() - 48.0).max(96.0),
                ))
            },
            |ui, m| {
                ui.set_min_width(360.0);
                ui.label(m);
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let _ = ui.button("remove element");
                    let _ = ui.button("keep element · Esc");
                });
            },
        )
    });

    // B: today's confirmation.rs (max_size + set_width(clamp 180..460))
    run("B confirmation.rs today", short, |ctx, m| {
        window_size(
            ctx,
            2,
            m,
            |w| {
                w.max_size(egui::vec2(
                    (screen().width() - 64.0).clamp(180.0, 460.0),
                    (screen().height() - 48.0).max(96.0),
                ))
            },
            |ui, m| {
                ui.set_width((screen().width() - 64.0).clamp(180.0, 460.0));
                ui.label(m);
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let _ = ui.button("cancel · Esc");
                    let _ = ui.button("confirm");
                });
            },
        )
    });

    // C: auto_sized + max_size, no forced width
    run("C auto_sized+max_size", short, |ctx, m| {
        window_size(
            ctx,
            3,
            m,
            |w| {
                w.auto_sized()
                    .max_size(egui::vec2(460.0, (screen().height() - 48.0).max(96.0)))
            },
            |ui, m| {
                ui.label(m);
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let _ = ui.button("remove element");
                    let _ = ui.button("keep element · Esc");
                });
            },
        )
    });

    // D: auto_sized + max_size, long message
    run("D auto_sized+max_size long", long, |ctx, m| {
        window_size(
            ctx,
            4,
            m,
            |w| {
                w.auto_sized()
                    .max_size(egui::vec2(460.0, (screen().height() - 48.0).max(96.0)))
            },
            |ui, m| {
                ui.label(m);
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let _ = ui.button("delete all");
                    let _ = ui.button("keep sessions · Esc");
                });
            },
        )
    });

    // E: auto_sized + max_size + vscroll(true) restored each frame
    run("E auto_sized+max_size+vscroll", long, |ctx, m| {
        window_size(
            ctx,
            5,
            m,
            |w| {
                w.auto_sized()
                    .vscroll(true)
                    .max_size(egui::vec2(460.0, (screen().height() - 48.0).max(96.0)))
            },
            |ui, m| {
                ui.label(m);
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let _ = ui.button("delete all");
                    let _ = ui.button("keep sessions · Esc");
                });
            },
        )
    });

    // F: max_size only, no forced min width, plain label
    run("F max_size only", short, |ctx, m| {
        window_size(
            ctx,
            6,
            m,
            |w| w.max_size(egui::vec2(460.0, (screen().height() - 48.0).max(96.0))),
            |ui, m| {
                ui.label(m);
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let _ = ui.button("remove element");
                    let _ = ui.button("keep element · Esc");
                });
            },
        )
    });

    let huge =
        "Permanently delete every saved system session and stop work in the current system? "
            .repeat(12);

    // G: what the kaos-visual run modal does today: vscroll(true) + max_height, no max_size
    run("G vscroll+max_height today", short, |ctx, m| {
        window_size(
            ctx,
            7,
            m,
            |w| {
                w.vscroll(true)
                    .max_height((screen().height() - 48.0).max(96.0))
            },
            |ui, m| {
                ui.label(m);
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let _ = ui.button("remove element");
                    let _ = ui.button("keep element · Esc");
                });
            },
        )
    });

    // H: max_size + vscroll(true): fits content, still scrolls on overflow
    run("H max_size+vscroll short", short, |ctx, m| {
        window_size(
            ctx,
            8,
            m,
            |w| {
                w.max_size(egui::vec2(460.0, (screen().height() - 48.0).max(96.0)))
                    .vscroll(true)
            },
            |ui, m| {
                ui.label(m);
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let _ = ui.button("remove element");
                    let _ = ui.button("keep element · Esc");
                });
            },
        )
    });
    run("H max_size+vscroll huge", &huge, |ctx, m| {
        window_size(
            ctx,
            9,
            m,
            |w| {
                w.max_size(egui::vec2(460.0, (screen().height() - 48.0).max(96.0)))
                    .vscroll(true)
            },
            |ui, m| {
                ui.label(m);
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let _ = ui.button("remove element");
                    let _ = ui.button("keep element · Esc");
                });
            },
        )
    });

    // I: max_size without vscroll on the same huge message: content clipped?
    run("I max_size no vscroll huge", &huge, |ctx, m| {
        window_size(
            ctx,
            10,
            m,
            |w| w.max_size(egui::vec2(460.0, (screen().height() - 48.0).max(96.0))),
            |ui, m| {
                ui.label(m);
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let _ = ui.button("remove element");
                    let _ = ui.button("keep element · Esc");
                });
            },
        )
    });

    // K: auto_sized + vscroll(true) + max_size, short message: fits content?
    run("K auto+vscroll short", short, |ctx, m| {
        window_size(
            ctx,
            12,
            m,
            |w| {
                w.auto_sized()
                    .vscroll(true)
                    .max_size(egui::vec2(460.0, (screen().height() - 48.0).max(96.0)))
            },
            |ui, m| {
                ui.label(m);
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let _ = ui.button("remove element");
                    let _ = ui.button("keep element · Esc");
                });
            },
        )
    });

    // L: the same chain with content far taller than the bound: does it cap and scroll?
    run("L auto+vscroll huge", &huge, |ctx, m| {
        window_size(
            ctx,
            13,
            m,
            |w| {
                w.auto_sized()
                    .vscroll(true)
                    .max_size(egui::vec2(460.0, (screen().height() - 48.0).max(96.0)))
            },
            |ui, m| {
                ui.label(m);
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let _ = ui.button("remove element");
                    let _ = ui.button("keep element · Esc");
                });
            },
        )
    });

    // M: auto_sized + max_size, NO vscroll, huge content: clipped or overflowing?
    run("M auto no-vscroll huge", &huge, |ctx, m| {
        window_size(
            ctx,
            14,
            m,
            |w| {
                w.auto_sized()
                    .max_size(egui::vec2(460.0, (screen().height() - 48.0).max(96.0)))
            },
            |ui, m| {
                ui.label(m);
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let _ = ui.button("remove element");
                    let _ = ui.button("keep element · Esc");
                });
            },
        )
    });

    // J: forced min width (app.rs today) on a narrow screen: does it overflow?
    let ctx = egui::Context::default();
    let mut sizes: Vec<Option<Vec2>> = vec![];
    for _ in 0..3 {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(300.0, 500.0),
                )),
                ..Default::default()
            },
            |ctx| {
                sizes.push(
                    egui::Window::new("T")
                        .id(egui::Id::new(11))
                        .collapsible(false)
                        .resizable(false)
                        .movable(false)
                        .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                        .max_size(egui::vec2(236.0, 452.0))
                        .show(ctx, |ui| {
                            ui.set_min_width(360.0);
                            ui.label(short);
                            ui.horizontal(|ui| {
                                let _ = ui.button("a");
                                let _ = ui.button("b");
                            });
                        })
                        .map(|r| r.response.rect.size()),
                );
            },
        );
    }
    println!(
        "J narrow screen 300x500, set_min_width(360): last={:?}",
        sizes
            .last()
            .cloned()
            .flatten()
            .map(|v| [v.x.round(), v.y.round()])
    );
}
