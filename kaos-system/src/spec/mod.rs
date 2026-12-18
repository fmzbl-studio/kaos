//! What a system *is*: its envelope, its graph, what it lowers to, and
//! what that costs.
//!
//! No module here draws anything, opens a socket, or spends money. That
//! separation is the point — the studio is one consumer of this model, the
//! command line is another, and the builder agent is a third, so none of
//! them can teach the others a private meaning.
//!
//! - [`system`] — the artifact: manifest, contract, profile, program.
//! - [`element`] — the parts a graph is made of.
//! - [`graph`] — the parts wired together.
//! - [`compile`] — lowering a graph to Rebis.
//! - [`cost`] — what the language says the result must spend.
//! - [`edit`] — the closed vocabulary an AI builds through.
//! - [`component`] — a finished system, reusable inside another.
//! - [`library`] — what the Rebis standard library offers.

pub mod compile;
pub mod component;
pub mod cost;
pub mod edit;
pub mod element;
pub mod graph;
pub mod library;
pub mod system;

pub use component::{Component, Components};
pub use cost::Price;
pub use edit::{Applied, Done, Edit, EditError, Endpoint, Position, Reply, Target};
pub use element::{Effort, Element, Family, Flow, Policy};
pub use graph::{Graph, Node, NodeId, Wire};
pub use system::{
    source_hash, Built, Contract, Expectation, Field, Manifest, Profile, ProfileErrors, Program,
    Provenance, System, SystemError, ValidationErrors, ValidationIssue, SPEC_VERSION,
};

#[cfg(test)]
mod tests {
    use super::*;

    /// Every element the palette offers compiles to source the language
    /// accepts.
    ///
    /// The cheapest test in the crate and the one that catches the most: a
    /// format-string slip produces source that does not parse, which prices
    /// at zero, which shows a free-looking element that is not free. It
    /// would be invisible without this.
    #[test]
    fn every_instrument_compiles_to_something_rebis_accepts() {
        for kind in Element::palette() {
            let source = format!(
                "(\n  {}\n)",
                compile::element(&kind, compile::Feed::Nothing)
            );
            assert!(
                rebis_lang::parse(&source).is_ok(),
                "{} did not parse:\n{source}",
                kind.kind()
            );
        }
    }

    /// The shapes cost what the language says they cost, and they rank the
    /// way the interface claims they rank.
    ///
    /// Asserted as an ORDER as well as by figure: the whole argument for
    /// reaching for escalate before panel is that it is cheaper on work
    /// that was never in doubt, and if that ever stopped being true the
    /// rail would be giving bad advice.
    #[test]
    fn the_shapes_rank_cheap_to_dear() {
        let price = |i: &Element| {
            cost::of_source(&format!(
                "(\n  {}\n)",
                compile::element(i, compile::Feed::Nothing)
            ))
            .fires
        };
        let agent = price(&Element::Agent {
            brief: "w".into(),
            effort: Effort::Low,
        });
        let escalate = price(&Element::Escalate {
            brief: "w".into(),
            effort: Effort::Low,
        });
        let panel = price(&Element::Panel {
            brief: "w".into(),
            voices: 3,
            effort: Effort::Low,
        });
        let verify = price(&Element::Verify {
            brief: "w".into(),
            effort: Effort::Low,
        });
        assert_eq!(agent, 1, "one prompt, one call");
        assert_eq!(escalate, 2, "a take and a triage; the second look is lazy");
        assert_eq!(panel, 4, "three takes and a judgment, every time");
        assert_eq!(verify, 4, "work, verify, gate, and one branch");
        assert!(
            agent < escalate && escalate < panel,
            "the palette promises escalate is cheaper than a panel: {agent} {escalate} {panel}"
        );
    }

    /// The free elements are free, and that is the language's word for
    /// it rather than this crate's.
    #[test]
    fn the_free_instruments_really_are_free() {
        for kind in [
            Element::Recall { topic: "t".into() },
            Element::Keep,
            Element::Recorder { armed: true },
            Element::Source { text: "ask".into() },
        ] {
            let p = cost::of_source(&format!(
                "(\n  {}\n)",
                compile::element(&kind, compile::Feed::Nothing)
            ));
            assert!(p.is_free(), "{} priced at {}", kind.kind(), p.fires);
        }
    }

    /// A panel's price follows its take count, because the takes are what
    /// it pays for.
    #[test]
    fn more_takes_costs_more() {
        let at = |n: u8| {
            cost::of_source(&format!(
                "(\n  {}\n)",
                compile::element(
                    &Element::Panel {
                        brief: "w".into(),
                        voices: n,
                        effort: Effort::Low
                    },
                    compile::Feed::Nothing
                )
            ))
            .fires
        };
        assert_eq!(at(2), 3);
        assert_eq!(at(3), 4);
        assert_eq!(at(5), 6);
    }

    /// Deliberation changes what a call costs, never how many run.
    ///
    /// This is the product quantale's two components pulling apart, and it
    /// is the distinction the meter shows: turning the rung up moves the
    /// weighted figure and leaves the count alone.
    #[test]
    fn effort_moves_the_weight_and_not_the_count() {
        let at = |e: Effort| {
            cost::of_source(&format!(
                "(\n  {}\n)",
                compile::element(
                    &Element::Panel {
                        brief: "w".into(),
                        voices: 3,
                        effort: e
                    },
                    compile::Feed::Nothing
                )
            ))
        };
        let low = at(Effort::Low);
        let high = at(Effort::High);
        assert_eq!(low.fires, high.fires, "the same calls run");
        assert!(high.weight > low.weight, "each one costs more");
    }

    /// A whole patch prices as the sum of what runs in it.
    #[test]
    fn a_patch_prices_end_to_end() {
        let mut p = Graph::new();
        let src = p.place(
            Element::Source {
                text: "review this".into(),
            },
            0.0,
            0.0,
        );
        let esc = p.place(
            Element::Escalate {
                brief: "Review it.".into(),
                effort: Effort::Low,
            },
            0.0,
            0.0,
        );
        let out = p.place(Element::Out, 0.0, 0.0);
        p.connect(src, 0, esc, 0);
        p.connect(esc, 0, out, 0);
        let price = cost::of_graph(&p);
        assert_eq!(price.fires, 2, "the source is free; escalate floors at two");
        assert!(!price.unbounded);
        assert!(
            cost::diagnostics(&p).is_empty(),
            "{:?}",
            cost::diagnostics(&p)
        );
    }

    #[test]
    fn a_router_compiles_both_outlets_inside_one_lazy_choice() {
        let mut p = Graph::new();
        let source = p.place(
            Element::Source {
                text: "the work".into(),
            },
            0.0,
            0.0,
        );
        let router = p.place(
            Element::Router {
                question: "is this code?".into(),
                lean: 0,
            },
            0.0,
            0.0,
        );
        let a = p.place(
            Element::Agent {
                brief: "review the code".into(),
                effort: Effort::Low,
            },
            0.0,
            0.0,
        );
        let b = p.place(
            Element::Agent {
                brief: "explain the concept".into(),
                effort: Effort::Low,
            },
            0.0,
            0.0,
        );
        let out = p.place(Element::Out, 0.0, 0.0);
        p.connect(source, 0, router, 0);
        p.connect(router, 0, a, 0);
        p.connect(router, 1, b, 0);
        p.connect(a, 0, out, 0);
        let source = compile::graph(&p);
        assert!(source.contains("review the code"));
        assert!(source.contains("explain the concept"));
        assert!(source.contains("Prefer route A"));
        assert!(rebis_lang::parse(&source).is_ok(), "{source}");
        assert!(
            cost::diagnostics(&p).is_empty(),
            "{:?}\n{source}",
            cost::diagnostics(&p)
        );
    }

    #[test]
    fn refinement_rounds_change_the_program_and_remain_bounded() {
        let at = |rounds| {
            compile::element(
                &Element::Refine {
                    brief: "tighten".into(),
                    until: "settled".into(),
                    rounds,
                },
                compile::Feed::Nothing,
            )
        };
        let one = at(1);
        let four = at(4);
        assert_ne!(one, four);
        assert!(
            one.matches("Refine the answer above once more").count()
                < four.matches("Refine the answer above once more").count()
        );
        assert!(rebis_lang::parse(&format!("(\n  {four}\n)")).is_ok());
    }

    /// A cycle is allowed, and it is reported as unbounded rather than
    /// counted — the language prices recursion at one pass, so the floor
    /// stays a property of the patch.
    #[test]
    fn a_loop_is_drawn_and_declared_unbounded() {
        let mut p = Graph::new();
        let a = p.place(
            Element::Agent {
                brief: "draft".into(),
                effort: Effort::Low,
            },
            0.0,
            0.0,
        );
        let b = p.place(
            Element::Refine {
                brief: "tighten".into(),
                until: "settled?".into(),
                rounds: 2,
            },
            0.0,
            0.0,
        );
        p.connect(a, 0, b, 0);
        p.connect(b, 0, a, 0);
        assert!(p.has_cycle());
        assert!(cost::of_graph(&p).unbounded);
    }

    /// A builder assembles a working system out of its own words.
    #[test]
    fn a_builder_can_assemble_a_system_from_its_own_words() {
        let reply = edit::parse(
            "I will run one take and only pay again if it doubts itself.\n\
             /place source as ask\n\
             /place escalate as review\n\
             /place out as answer\n\
             /wire ask -> review\n\
             /wire review -> answer\n\
             /brief review: Review this change and say whether it is sound.",
        );
        assert_eq!(reply.edits.len(), 6, "{:?}", reply.edits);
        assert!(reply.prose.starts_with("I will run one take"));

        let mut system = System::default();
        let applied = system.apply_each(reply.edits);
        assert!(applied.refused.is_empty(), "{:?}", applied.refused);
        let graph = system.graph().expect("a graph-backed system");
        assert_eq!(graph.nodes.len(), 3);
        assert_eq!(graph.wires.len(), 2);
        let built = system.build();
        assert_eq!(built.price.fires, 2);
        assert!(built.is_clean(), "{:?}", built.diagnostics);
    }

    /// An edit naming something absent is refused by name, and nothing
    /// half-applies. The builder is not trusted.
    #[test]
    fn an_edit_that_cannot_work_is_refused_by_name() {
        let mut system = System::default();
        let applied = system.apply_each([Edit::Connect {
            from: Endpoint::of("nothing"),
            to: Target::named("nowhere"),
        }]);
        assert!(applied.done.is_empty());
        assert_eq!(applied.refused.len(), 1);
        assert!(
            applied.refused[0].contains("nothing"),
            "{:?}",
            applied.refused
        );
    }

    /// A router's second outlet is addressable in the line syntax, because
    /// a builder that cannot reach the fallback path cannot build a branch.
    #[test]
    fn a_builder_can_address_a_router_outlet() {
        let reply = edit::parse("/wire route:1 -> fallback");
        match reply.edits.as_slice() {
            [Edit::Connect { from, to }] => {
                assert_eq!(from.node, Target::named("route"));
                assert_eq!(from.port, 1);
                assert_eq!(*to, Target::named("fallback"));
            }
            other => panic!("{other:?}"),
        }
    }

    /// A system a builder assembles reads left to right before anyone has
    /// moved anything.
    #[test]
    fn assembled_systems_are_laid_out_left_to_right() {
        let mut system = System::default();
        let applied = system.apply_each(
            edit::parse(
                "/place source as ask\n\
                 /place agent as work\n\
                 /place out as answer\n\
                 /wire ask -> work\n\
                 /wire work -> answer",
            )
            .edits,
        );
        assert!(applied.refused.is_empty(), "{applied:?}");
        let graph = system.graph().expect("a graph");
        let x = |name: &str| graph.node(graph.find(name).expect(name)).unwrap().x;
        assert!(x("ask") < x("work"), "{} {}", x("ask"), x("work"));
        assert!(x("work") < x("answer"));
    }

    /// Recording and the answer limit are guards a person declares, and the
    /// strictest declared limit is the one that holds.
    #[test]
    fn recording_and_limits_are_explicit_guards() {
        let mut p = Graph::new();
        let source = p.place(Element::Source { text: "ask".into() }, 0.0, 0.0);
        let recorder = p.place(Element::Recorder { armed: true }, 0.0, 0.0);
        let policy = p.place(
            Element::Policy(Policy {
                limit: Some(256),
                ..Policy::default()
            }),
            0.0,
            0.0,
        );
        let out = p.place(Element::Out, 0.0, 0.0);
        let stricter = p.place(
            Element::Policy(Policy {
                limit: Some(1),
                ..Policy::default()
            }),
            0.0,
            0.0,
        );
        p.connect(source, 0, recorder, 0);
        p.connect(recorder, 0, policy, 0);
        p.connect(policy, 0, out, 0);
        assert!(p.has_armed_recorder());
        assert_eq!(p.answer_limit(), Some(1));
        p.remove(stricter);
        assert_eq!(p.answer_limit(), Some(256));
    }

    /// A person's words cannot change the shape of the program they sit in.
    #[test]
    fn a_brief_full_of_quotes_stays_data() {
        let nasty = "say \")\" and (-> \"escape\" \"me\") then stop";
        let source = format!(
            "(\n  {}\n)",
            compile::element(
                &Element::Agent {
                    brief: nasty.into(),
                    effort: Effort::Low
                },
                compile::Feed::Nothing
            )
        );
        let parsed = rebis_lang::parse(&source).expect("still parses");
        assert_eq!(
            rebis_lang::solve(&parsed).program_cost.fires,
            1,
            "one prompt, however it is punctuated"
        );
    }
}

#[cfg(test)]
mod show {
    use super::*;

    /// Not an assertion — a window. Run with `--nocapture` to read the
    /// program a floor actually produces, which is the fastest way to tell
    /// whether an element means what its name says.
    #[test]
    fn what_a_floor_compiles_to() {
        let mut p = Graph::new();
        let src = p.place(
            Element::Source {
                text: "review the diff on branch fix/retry".into(),
            },
            0.0,
            0.0,
        );
        let work = p.place(
            Element::Escalate {
                brief: "Review this change and say whether it is sound.".into(),
                effort: Effort::Low,
            },
            0.0,
            0.0,
        );
        let tape = p.place(Element::Recorder { armed: true }, 0.0, 0.0);
        let out = p.place(Element::Out, 0.0, 0.0);
        p.connect(src, 0, work, 0);
        p.connect(work, 0, tape, 0);
        p.connect(tape, 0, out, 0);
        let source = compile::graph(&p);
        println!("\n{source}\n");
        println!("price: {:?}", cost::of_graph(&p));
        assert!(rebis_lang::parse(&source).is_ok());
    }
}

#[cfg(test)]
mod price_table {
    use super::*;

    /// The price table in `docs/SYSTEM.md` is a promise. This is the test
    /// that keeps it one — a documented floor that has quietly moved is
    /// worse than no documented floor, because a person plans against it.
    #[test]
    fn the_documented_floors_are_the_real_ones() {
        let price = |element: &Element| {
            cost::of_source(&format!(
                "(\n  {}\n)",
                compile::element(element, compile::Feed::Nothing)
            ))
            .fires
        };
        let brief = || "w".to_string();
        assert_eq!(
            price(&Element::Source { text: brief() }),
            0,
            "a request arriving is free"
        );
        assert_eq!(price(&Element::Out), 0, "an answer leaving is free");
        assert_eq!(
            price(&Element::Agent {
                brief: brief(),
                effort: Effort::Low
            }),
            1
        );
        assert_eq!(
            price(&Element::Escalate {
                brief: brief(),
                effort: Effort::Low
            }),
            2
        );
        for voices in 2..=5u8 {
            assert_eq!(
                price(&Element::Panel {
                    brief: brief(),
                    voices,
                    effort: Effort::Low
                }),
                u32::from(voices) + 1,
                "a panel of {voices} is those voices and one judgment"
            );
        }
        assert_eq!(
            price(&Element::Verify {
                brief: brief(),
                effort: Effort::Low
            }),
            4
        );
        assert_eq!(
            price(&Element::Router {
                question: brief(),
                lean: 1
            }),
            1,
            "the routing question always fires; exactly one branch follows"
        );
        // A refinement's floor does not follow its round count, and saying
        // so is the point: the rounds after the first are lazy branches the
        // checker cannot see through, so they contribute zero to a *lower*
        // bound. `rounds` caps what it may spend above the floor; it does
        // not raise the floor.
        for rounds in 1..=4u8 {
            assert_eq!(
                price(&Element::Refine {
                    brief: brief(),
                    until: brief(),
                    rounds
                }),
                2,
                "a draft and one settle check, whatever the round cap is"
            );
        }
        // Generation is the same shape of honesty. One call to write the
        // program is unavoidable; what that program then does is unseeable,
        // and unseeable counts as zero rather than as a guess.
        assert_eq!(
            price(&Element::Author {
                brief: brief(),
                scope: 3
            }),
            1
        );
        for free in [
            Element::Recall { topic: brief() },
            Element::Keep,
            Element::Private,
            Element::Recorder { armed: true },
            Element::Policy(Policy::default()),
        ] {
            assert_eq!(price(&free), 0, "{} is documented as free", free.kind());
        }
    }
}
