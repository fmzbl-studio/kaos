//! Lexer, parser, formatter, and public syntax-type edge cases.

use rebis_lang::{
    format, parse, pretty_format, tokens, Expr, ModelSelector, ModuleName, TokenKind,
    MAX_SOURCE_BYTES, MAX_SYNTAX_DEPTH,
};

fn assert_round_trip(source: &str) {
    let expression = parse(source).unwrap_or_else(|error| panic!("{source:?}: {error}"));
    let compact = format(&expression);
    assert_eq!(parse(&compact).unwrap(), expression, "compact: {compact}");
    let pretty = pretty_format(&expression);
    assert_eq!(parse(&pretty).unwrap(), expression, "pretty:\n{pretty}");
}

#[test]
fn module_names_accept_every_documented_segment_shape() {
    for name in [
        "a",
        "A0",
        "snake_case",
        "kebab-case",
        "std/loops",
        "org/team_2/review-tools",
    ] {
        let module = ModuleName::try_from(name).unwrap();
        assert_eq!(module.as_str(), name);
        assert_eq!(module.to_string(), name);
        assert_round_trip(&format!("(# {name})"));
    }
}

#[test]
fn module_names_reject_traversal_empty_segments_and_non_ascii_text() {
    for name in [
        "", ".", "..", "/root", "root/", "a//b", "a/./b", "a/../b", "a b", "a.b", "a\\b", "módulo",
        "模块", "#",
    ] {
        assert!(ModuleName::try_from(name).is_err(), "accepted {name:?}");
    }
}

#[test]
fn model_binding_forms_round_trip_on_every_block_shape() {
    for source in [
        r#"(/ ollama:qwen4:4b "prompt")"#,
        r#"(/ ollama:qwen4:4b ("prompt"))"#,
        r#"(/ claude:opus5 (-> "first" "second"))"#,
        r#"(/ openrouter:anthropic/claude-opus-4 (["judge"] "one" "two"))"#,
        r#"(/ claude:opus5 ((-> "outer" (/ ollama:qwen4:4b "inner"))))"#,
    ] {
        assert_round_trip(source);
    }

    let expression = parse(r#"(/ claude:opus5 (-> "a" "b"))"#).unwrap();
    let Expr::Model { selector, body } = expression else {
        panic!("route form did not produce a model binding");
    };
    assert_eq!(selector.as_str(), "claude:opus5");
    assert!(matches!(*body, Expr::Forward(..)));
}

#[test]
fn model_selectors_are_opaque_but_lexically_safe() {
    for selector in [
        "claude:opus5",
        "ollama:qwen4:4b",
        "openrouter:anthropic/claude-opus-4",
        "hf.co/team/model:Q4_K_M",
    ] {
        assert_eq!(
            ModelSelector::try_from(selector).unwrap().as_str(),
            selector
        );
    }
    for selector in ["", "has space", "model)", "módulo", "model@latest"] {
        assert!(
            ModelSelector::try_from(selector).is_err(),
            "accepted {selector:?}"
        );
    }

    let source = r#"(# std/loops) (/ ollama:qwen4:4b ("work"))"#;
    let views = tokens(source)
        .into_iter()
        .map(|token| (token.kind, &source[token.start..token.end]))
        .collect::<Vec<_>>();
    // `/` inside a word is part of the word: `std/loops` is one module name.
    // Only a `/` immediately after `(` heads a routing form, and its selector
    // is the ordinary word after it.
    assert!(views.contains(&(TokenKind::Symbol, "std/loops")));
    assert!(views.contains(&(TokenKind::Model, "/")));
    assert!(views.contains(&(TokenKind::Symbol, "ollama:qwen4:4b")));
}

#[test]
fn a_route_needs_a_valid_selector_and_something_to_route() {
    // A malformed selector is reported where the selector is, not where the
    // form began — the `/` is fine, the word after it is not.
    //
    // Changed FOUR times now — `@`, `*`, `|`, then `\`. The first three became
    // punctuation and started BREAKING the word rather than poisoning it; `\`
    // went the other way and joined the selector charset, to mark the host a
    // model is served from. Either way this stopped being an invalid selector,
    // and either way the comment said it would fail loudly and it did.
    //
    // That is four characters consumed by one language in one lifetime, which
    // is worth noticing: the supply of marks that are neither structural nor
    // meaningful is not large, and this test is the thing that keeps count.
    //
    // `<` is a word character and is outside the selector charset. When it
    // becomes either structural or legal in a selector, this fails again and
    // should be changed again.
    let source = r#"(/ model<latest ("work"))"#;
    let error = parse(source).expect_err(source);
    assert!(error.message.contains("model selectors"), "{error}");
    assert_eq!(error.offset, source.find("model<"));

    // No selector at all, and nothing to route, are both refused — with the
    // fix in the message rather than only the complaint.
    let error = parse(r#"(/ ("work"))"#).expect_err("no selector");
    assert!(error.message.contains("bare model selector"), "{error}");
    let error = parse("(/ ollama:qwen4:4b)").expect_err("nothing routed");
    assert!(error.message.contains("something to route"), "{error}");
}

#[test]
fn all_rust_whitespace_is_ignored_between_forms() {
    let expected = parse("(-> \"a\" \"b\")").unwrap();
    for whitespace in [' ', '\t', '\n', '\r', '\u{000B}', '\u{000C}', '\u{00A0}'] {
        let source = format!("({whitespace}->{whitespace}\"a\"{whitespace}\"b\"{whitespace})");
        assert_eq!(
            parse(&source).unwrap(),
            expected,
            "whitespace U+{:04X}",
            whitespace as u32
        );
    }
}

#[test]
fn prompts_preserve_recognized_escapes_unicode_and_structural_text() {
    let expression = parse(r#""line\n\t\r\"quote\"\\ λ 🜍 ()[]~,'#$^ -> <-""#).unwrap();
    assert_eq!(
        expression,
        Expr::Prompt("line\n\t\r\"quote\"\\ λ 🜍 ()[]~,'#$^ -> <-".to_string())
    );
    assert_round_trip(&format(&expression));
}

#[test]
fn unknown_and_unfinished_prompt_escapes_are_rejected() {
    for source in [r#""bad\qescape""#, r#""bad\0escape""#, r#""unfinished\"#] {
        let error = parse(source).expect_err(source);
        assert!(
            error.message.contains("escape"),
            "unexpected error for {source:?}: {error}"
        );
        assert!(error.offset.is_some());
    }
}

#[test]
fn escaped_quotes_do_not_end_a_prompt() {
    assert_eq!(
        parse(r#""before \"(still prompt)\" after""#).unwrap(),
        Expr::Prompt("before \"(still prompt)\" after".to_string())
    );
}

#[test]
fn arrow_tokens_are_recognized_without_surrounding_spaces() {
    assert_eq!(
        parse(r#"(->"left""right")"#).unwrap(),
        parse(r#"(-> "left" "right")"#).unwrap()
    );
    assert_eq!(
        parse(r#"(<-"left""right")"#).unwrap(),
        parse(r#"(<- "left" "right")"#).unwrap()
    );
    // `->`/`<-` mid-list are legal bare values since a bare operator glyph
    // became a value a macro parameter can hold (`syntax::operator_symbol`)
    // — `left`, `->`, `right` lex as three separate items with no space
    // needed between any of them, the same recognition-without-spaces this
    // test's name is about, just for the new item-position reading rather
    // than the head-position one above.
    assert_eq!(
        parse("(left->right)").unwrap(),
        parse("(left -> right)").unwrap()
    );
    assert_eq!(
        parse("(left<-right)").unwrap(),
        parse("(left <- right)").unwrap()
    );
    // A glyph the grammar does not accept as a bare value still refuses —
    // `[` has no single-token "unapplied" form to become a `Symbol`.
    assert!(parse("(left[right)").is_err());
}

#[test]
fn exact_parser_depth_boundaries_are_deterministic() {
    let accepted = format!(
        "{}\"core\"{}",
        "(".repeat(MAX_SYNTAX_DEPTH),
        ")".repeat(MAX_SYNTAX_DEPTH)
    );
    assert!(parse(&accepted).is_ok());

    let rejected = format!("{}x", "'".repeat(MAX_SYNTAX_DEPTH + 1));
    let error = parse(&rejected).unwrap_err();
    assert_eq!(error.message, "maximum syntax depth exceeded");
}

#[test]
fn exact_source_size_boundary_is_accepted_and_next_byte_is_rejected() {
    let accepted = "x".repeat(MAX_SOURCE_BYTES);
    assert!(parse(&accepted).is_ok());
    let rejected = format!("{accepted}x");
    let error = parse(&rejected).unwrap_err();
    assert_eq!(error.message, "maximum source size exceeded");
    assert_eq!(error.offset, Some(MAX_SOURCE_BYTES));
}

#[test]
fn every_unmatched_delimiter_reports_a_byte_location() {
    for source in [
        ")",
        "]",
        "(",
        "([x]",
        "([x",
        "((x)",
        "(~ f (x) x",
        "(~ f (x",
    ] {
        let error = parse(source).expect_err(source);
        assert!(error.offset.is_some(), "missing offset for {source:?}");
    }
}

#[test]
fn function_definition_shape_is_strict() {
    let cases = [
        "(~)",
        "(~ \"name\" () x)",
        "(~ f)",
        "(~ f x x)",
        "(~ f (x \"y\") x)",
        "(~ f (x x) x)",
        "(~ f (x) x y)",
        "(~ # () x)",
    ];
    for source in cases {
        assert!(
            parse(source).is_err(),
            "accepted malformed definition {source}"
        );
    }
}

#[test]
fn import_shape_requires_one_bare_valid_name() {
    for source in [
        "(#)",
        "(# one two)",
        r#"(# "quoted")"#,
        "(# (computed))",
        "(# a//b)",
        "(# ../escape)",
    ] {
        assert!(parse(source).is_err(), "accepted malformed import {source}");
    }
}

#[test]
fn square_and_arrow_arity_is_strict_at_every_nesting_level() {
    for source in [
        "([] x)",
        "([a b] x)",
        "([a])",
        "(->)",
        "(-> x)",
        "(<-)",
        "(<- x)",
        "((-> x))",
        "([(<- x)] y)",
    ] {
        assert!(
            parse(source).is_err(),
            "accepted malformed operator {source}"
        );
    }
}

#[test]
fn canonical_formatting_round_trips_a_structural_corpus() {
    let corpus = [
        r#""atom""#,
        "symbol",
        "'symbol",
        ",symbol",
        "(^ (-> a (<- b c)))",
        "('(''symbol ,symbol))",
        r#"("one")"#,
        r#"(-> "a" "b" "c" "d")"#,
        r#"(<- (-> "a" "b") (["m"] "x" "y"))"#,
        r#"([(<- "judge" "evidence")] (-> "a" "b") "c")"#,
        "(~ zero () 'symbol)",
        r#"(~ higher (worker value) '(,worker (-> ,value "done")))"#,
        r#"((~ f (x) '(-> ,x ,x)) (# std/base) (f "work"))"#,
        r#"([((~ choose () "yes?") (choose))] "yes" "no")"#,
    ];
    for source in corpus {
        assert_round_trip(source);
    }
}

#[test]
fn pretty_formatter_never_orphans_a_closing_parenthesis() {
    let expression =
        parse(r#"((~ pipeline (x) '(-> ,x (["merge"] ,x "review"))) (pipeline "task"))"#).unwrap();
    let pretty = pretty_format(&expression);
    assert!(pretty.lines().count() > 5);
    assert!(
        pretty.lines().all(|line| line.trim() != ")"),
        "orphan closing parenthesis:\n{pretty}"
    );
}

#[test]
fn repeated_format_parse_cycles_are_stable() {
    let mut expression =
        parse(r#"((~ route (x) '(-> ,x (<- "review" (["merge"] ,x "test")))) (route "fix"))"#)
            .unwrap();
    let canonical = format(&expression);
    for _ in 0..32 {
        expression = parse(&format(&expression)).unwrap();
        expression = parse(&pretty_format(&expression)).unwrap();
    }
    assert_eq!(format(&expression), canonical);
}

#[test]
fn deterministic_hostile_input_corpus_never_panics_or_loses_valid_syntax() {
    let alphabet = [
        '(', ')', '[', ']', '~', '#', '$', '^', '-', '>', '<', '\'', ',', '"', '\\', ' ', '\n',
        '\t', '\r', '\0', 'a', 'Z', '0', '_', '/', '.', 'λ', '界', '🜍', '\u{0301}',
    ];
    let mut state = 0x9e37_79b9usize;
    for case in 0..4_096 {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let length = state % 96;
        let mut source = String::with_capacity(length);
        for _ in 0..length {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            source.push(alphabet[state % alphabet.len()]);
        }
        match parse(&source) {
            Ok(expression) => {
                assert_eq!(
                    parse(&format(&expression)).unwrap(),
                    expression,
                    "compact round trip failed for corpus case {case}: {source:?}"
                );
                assert_eq!(
                    parse(&pretty_format(&expression)).unwrap(),
                    expression,
                    "pretty round trip failed for corpus case {case}: {source:?}"
                );
            }
            Err(error) => assert!(
                error.offset.is_none_or(|offset| offset <= source.len()),
                "out-of-range offset in corpus case {case}: {source:?}: {error:?}"
            ),
        }
    }
}

// Comments --------------------------------------------------------------------

#[test]
fn semicolon_comments_run_to_end_of_line_and_are_whitespace() {
    let commented = r#"
; a full-line comment
(-> "reproduce" ; trailing comment with ) and ( and "quotes"
    "diagnose")  ; another
"#;
    assert_eq!(
        parse(commented).unwrap(),
        parse(r#"(-> "reproduce" "diagnose")"#).unwrap()
    );
}

#[test]
fn semicolon_terminates_a_word_like_whitespace() {
    assert_eq!(
        parse("(alpha;comment\n beta)").unwrap(),
        parse("(alpha beta)").unwrap()
    );
}

#[test]
fn semicolon_inside_a_prompt_is_prompt_text() {
    let expression = parse(r#""stay; this is not a comment""#).unwrap();
    assert_eq!(
        expression,
        Expr::Prompt("stay; this is not a comment".to_string())
    );
}

#[test]
fn semicolons_remain_text_in_multiline_prompts_after_escaped_quotes() {
    let expression = parse("\"first; line\nsecond \\\"quoted; text\\\"; end\"").unwrap();
    assert_eq!(
        expression,
        Expr::Prompt("first; line\nsecond \"quoted; text\"; end".to_string())
    );
}

#[test]
fn comment_at_end_of_source_without_newline_is_fine() {
    assert_eq!(
        parse("(\"work\") ; trailing").unwrap(),
        parse("(\"work\")").unwrap()
    );
}

#[test]
fn comment_only_source_is_an_empty_program_error() {
    assert!(parse("; nothing but a comment").is_err());
}

#[test]
fn commented_sources_still_round_trip_through_the_formatter() {
    // The formatter emits canonical source without comments; parsing its
    // output reproduces the same expression (comments are whitespace).
    let expression =
        parse("(~ twice (work) ; sequential re-application\n  '(-> ,work ,work))").unwrap();
    assert_round_trip("(~ twice (work) '(-> ,work ,work))");
    assert_eq!(
        expression,
        parse("(~ twice (work) '(-> ,work ,work))").unwrap()
    );
}

#[test]
fn the_flashback_sigil_parses_formats_and_round_trips() {
    assert_eq!(
        parse("(? retry queue)").unwrap(),
        Expr::Flashback(vec![
            Expr::Symbol("retry".to_string()),
            Expr::Symbol("queue".to_string()),
        ])
    );
    for source in [
        "(? topic)",
        r#"(? "the retry queue")"#,
        r#"($ "given " (? topic) " decide")"#,
        "(? ($ \"a \" \"built \" \"topic\"))",
        "(~ recall (topic) '(? ,topic))",
        "(-> (? topic) \"act on it\")",
        "(/ claude:opus5 (? topic))",
        "([(? topic)] \"one\" \"two\")",
    ] {
        assert_round_trip(source);
    }
    assert_eq!(
        format(&parse("(?  retry   queue )").unwrap()),
        "(? retry queue)"
    );
}

#[test]
fn a_flashback_needs_a_topic_and_question_marks_break_words() {
    assert!(
        parse("(?)").is_err(),
        "an empty flashback is a syntax error"
    );
    // `?` is structural now, so it terminates a bare word exactly like `$`.
    let kinds: Vec<TokenKind> = tokens("a?b").iter().map(|token| token.kind).collect();
    assert_eq!(
        kinds,
        vec![TokenKind::Symbol, TokenKind::Question, TokenKind::Symbol]
    );
    // Inside a prompt it is ordinary text.
    assert_eq!(
        parse("\"does this hold?\"").unwrap(),
        Expr::Prompt("does this hold?".to_string())
    );
}

#[test]
fn a_flashback_is_a_fixed_point_of_the_orientation_dual() {
    // Recall has no direction to exchange, like `$`.
    let source = "(^ (? topic))";
    let inverted = parse(source).unwrap();
    let Expr::Invert(inner) = &inverted else {
        panic!("expected an inverter");
    };
    assert_eq!(
        rebis_lang::invert_syntax(inner),
        parse("(? topic)").unwrap()
    );
}

#[test]
fn the_dream_sigil_parses_formats_and_round_trips() {
    assert_eq!(
        parse("(! (research topic))").unwrap(),
        Expr::Dream(Box::new(Expr::Call {
            name: "research".to_string(),
            args: vec![Expr::Symbol("topic".to_string())],
        }))
    );
    for source in [
        "(! topic)",
        r#"(! "draft the plan")"#,
        "(! (? topic))",
        "(! (-> brief \"draft it\"))",
        "(-> (! (research topic)) \"now design from that\")",
        "(~ keep (work) '(! ,work))",
        "(/ claude:opus5 (! \"draft\"))",
        "([(! judged)] \"one\" \"two\")",
        "(! ($ \"a \" \"built \" \"topic\"))",
    ] {
        assert_round_trip(source);
    }
    assert_eq!(format(&parse("(!   topic  )").unwrap()), "(! topic)");
}

#[test]
fn a_dream_keeps_exactly_one_expression_and_bangs_break_words() {
    // Nothing to keep, and more than one answer to keep, are both refusals —
    // the second with the fix in it, since `( )` is how you make two forms one.
    let empty = parse("(!)").unwrap_err();
    assert_eq!(empty.message, "a `!` dream needs one expression to keep");
    let two = parse("(! a b)").unwrap_err();
    assert_eq!(
        two.message,
        "a `!` dream keeps exactly one expression — group them with `( )`"
    );
    assert!(parse("(! (a b))").is_ok(), "grouping them is the fix");

    // `!` is structural now, so it terminates a bare word exactly like `?`.
    let kinds: Vec<TokenKind> = tokens("a!b").iter().map(|token| token.kind).collect();
    assert_eq!(
        kinds,
        vec![TokenKind::Symbol, TokenKind::Bang, TokenKind::Symbol]
    );
}

#[test]
fn the_binding_sigil_parses_formats_and_round_trips() {
    assert_eq!(
        parse("(= n (step x) (judge n))").unwrap(),
        Expr::Bind {
            name: "n".to_string(),
            value: Box::new(Expr::Call {
                name: "step".to_string(),
                args: vec![Expr::Symbol("x".to_string())],
            }),
            body: Box::new(Expr::Call {
                name: "judge".to_string(),
                args: vec![Expr::Symbol("n".to_string())],
            }),
        }
    );
    for source in [
        "(= n x n)",
        r#"(= draft "write it" (-> draft "now tighten it"))"#,
        "(= n (step x) (% (same x n) n (loop n)))",
        "(= n x (! n))",
        "(= n x ($ \"given \" n \" decide\"))",
        "(~ once (work) '(= n ,work n))",
        "(/ claude:opus5 (= n x n))",
        "([(= n x n)] \"one\" \"two\")",
    ] {
        assert_round_trip(source);
    }
    // Several body forms are one body, exactly as they are under `&`.
    assert_eq!(
        format(&parse("(= n x a b)").unwrap()),
        "(= n x (a b))",
        "a multi-form body did not become one group"
    );
}

#[test]
fn a_binding_needs_a_name_a_value_and_a_body() {
    for (source, message) in [
        ("(= )", "a `=` binding needs a bare name"),
        ("(= \"n\" x y)", "a `=` binding needs a bare name"),
        (
            "(= n)",
            "a `=` binding needs a value and a body — `(= name value body)`",
        ),
        (
            "(= n x)",
            "a `=` binding needs a value and a body — `(= name value body)`",
        ),
    ] {
        assert_eq!(
            parse(source).unwrap_err().message,
            message,
            "wrong refusal for {source}"
        );
    }
    // `=` is structural now, so it terminates a bare word exactly like `?`.
    let kinds: Vec<TokenKind> = tokens("a=b").iter().map(|token| token.kind).collect();
    assert_eq!(
        kinds,
        vec![TokenKind::Symbol, TokenKind::Equals, TokenKind::Symbol]
    );
}
